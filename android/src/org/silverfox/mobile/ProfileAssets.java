package org.silverfox.mobile;

import android.content.Context;
import android.content.res.AssetManager;

import java.io.BufferedReader;
import java.io.File;
import java.io.FileInputStream;
import java.io.FileOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.InputStreamReader;
import java.nio.charset.StandardCharsets;
import java.nio.file.AtomicMoveNotSupportedException;
import java.nio.file.Files;
import java.nio.file.StandardCopyOption;
import java.security.MessageDigest;
import java.security.NoSuchAlgorithmException;
import java.util.ArrayList;
import java.util.Collections;
import java.util.List;
import java.util.Locale;

/**
 * Extracts bundled film/print profiles, changelog, and license documents from APK assets,
 * verifies every file against the build-generated SHA-256 manifest, and atomically promotes
 * them into an app-private versioned directory.
 */
public final class ProfileAssets {
    public static final String MANIFEST_ASSET_PATH = "manifest.sha256";
    private static final String ASSETS_ROOT_DIR = "silverfox_assets";
    private static final String VERIFIED_MARKER = ".verified";
    private static final int BUFFER_SIZE = 16 * 1024;
    private static final int MAX_TEXT_DOC_BYTES = 512 * 1024;
    private static final char[] HEX = "0123456789abcdef".toCharArray();

    private ProfileAssets() {
    }

    public static final class AssetBundle {
        public final String version;
        public final File rootDir;
        public final File profilesDir;
        public final File licensesFile;
        public final File changelogFile;
        public final File spektrafilmLicenseFile;

        public AssetBundle(String version, File rootDir) {
            this.version = version;
            this.rootDir = rootDir;
            this.profilesDir = new File(rootDir, "profiles");
            this.licensesFile = new File(rootDir, "LICENSES.md");
            this.changelogFile = new File(this.profilesDir, "CHANGELOG.txt");
            this.spektrafilmLicenseFile = new File(this.profilesDir, "SPEKTRAFILM_LICENSE.txt");
        }
    }

    private static final class ManifestEntry {
        final String sha256;
        final String relativePath;

        ManifestEntry(String sha256, String relativePath) {
            this.sha256 = sha256;
            this.relativePath = relativePath;
        }
    }

    private static final class Manifest {
        final String version;
        final List<ManifestEntry> entries;

        Manifest(String version, List<ManifestEntry> entries) {
            this.version = version;
            this.entries = Collections.unmodifiableList(entries);
        }
    }

    public static AssetBundle ensureVerifiedAssets(Context context) throws IOException {
        AssetManager am = context.getAssets();
        Manifest manifest = readManifest(am);
        File baseDir = new File(context.getFilesDir(), ASSETS_ROOT_DIR);
        if (!baseDir.isDirectory() && !baseDir.mkdirs()) {
            throw new IOException("Unable to create app-private assets directory: " + baseDir);
        }

        File versionDir = new File(baseDir, "v-" + manifest.version);
        if (verifyInstalledDirectory(versionDir, manifest)) {
            pruneOldDirectories(baseDir, versionDir.getName());
            return new AssetBundle(manifest.version, versionDir);
        }

        File stagingDir = new File(baseDir, "staging-" + manifest.version + "-" + System.nanoTime());
        if (!stagingDir.mkdirs()) {
            throw new IOException("Unable to create staging directory: " + stagingDir);
        }

        boolean promoted = false;
        try {
            for (int i = 0; i < manifest.entries.size(); i++) {
                ManifestEntry entry = manifest.entries.get(i);
                File target = resolveSafeChild(stagingDir, entry.relativePath);
                File parent = target.getParentFile();
                if (parent != null && !parent.isDirectory() && !parent.mkdirs()) {
                    throw new IOException("Unable to create parent directory for " + entry.relativePath);
                }
                String actualHash = copyAssetWithSha256(am, entry.relativePath, target);
                if (!constantTimeEquals(entry.sha256, actualHash)) {
                    throw new IOException("SHA-256 mismatch for asset " + entry.relativePath);
                }
            }

            // Copy manifest itself and write completion marker before atomic rename
            copyAssetRaw(am, MANIFEST_ASSET_PATH, new File(stagingDir, MANIFEST_ASSET_PATH));
            writeUtf8File(new File(stagingDir, VERIFIED_MARKER), manifest.version + "\n");

            if (versionDir.exists()) {
                File obsolete = new File(baseDir, "obsolete-" + System.nanoTime());
                if (!versionDir.renameTo(obsolete)) {
                    deleteRecursively(versionDir);
                } else {
                    deleteRecursively(obsolete);
                }
            }

            promoteAtomically(stagingDir, versionDir);
            promoted = true;

            if (!verifyInstalledDirectory(versionDir, manifest)) {
                throw new IOException("Post-promotion verification failed for version " + manifest.version);
            }
            pruneOldDirectories(baseDir, versionDir.getName());
            return new AssetBundle(manifest.version, versionDir);
        } finally {
            if (!promoted) {
                deleteRecursively(stagingDir);
            }
        }
    }

    private static Manifest readManifest(AssetManager am) throws IOException {
        InputStream in = am.open(MANIFEST_ASSET_PATH);
        try {
            BufferedReader br = new BufferedReader(new InputStreamReader(in, StandardCharsets.UTF_8));
            String version = null;
            List<ManifestEntry> entries = new ArrayList<ManifestEntry>();
            boolean hasLicenses = false;
            boolean hasChangelog = false;
            boolean hasSpektrafilmLicense = false;
            boolean hasFilm = false;
            boolean hasPrint = false;

            String line;
            while ((line = br.readLine()) != null) {
                String trimmed = line.trim();
                if (trimmed.isEmpty() || trimmed.startsWith("#")) {
                    continue;
                }
                if (trimmed.startsWith("version ")) {
                    version = trimmed.substring("version ".length()).trim().toLowerCase(Locale.US);
                    continue;
                }
                int sep = trimmed.indexOf("  ");
                if (sep < 0) {
                    sep = trimmed.indexOf(' ');
                }
                if (sep != 64) {
                    throw new IOException("Malformed SHA-256 manifest line: " + trimmed);
                }
                String hash = trimmed.substring(0, 64).toLowerCase(Locale.US);
                String path = trimmed.substring(sep).trim();
                if (!isHex64(hash)) {
                    throw new IOException("Invalid SHA-256 hex digest in manifest: " + hash);
                }
                validateRelativePath(path);
                entries.add(new ManifestEntry(hash, path));

                if ("LICENSES.md".equals(path)) {
                    hasLicenses = true;
                } else if ("profiles/CHANGELOG.txt".equals(path)) {
                    hasChangelog = true;
                } else if ("profiles/SPEKTRAFILM_LICENSE.txt".equals(path)) {
                    hasSpektrafilmLicense = true;
                } else if (path.startsWith("profiles/film/") && path.endsWith(".json")) {
                    hasFilm = true;
                } else if (path.startsWith("profiles/print/") && path.endsWith(".json")) {
                    hasPrint = true;
                }
            }
            if (version == null || !isHex64(version)) {
                throw new IOException("Manifest is missing a valid SHA-256 version digest");
            }
            if (entries.isEmpty() || !hasLicenses || !hasChangelog || !hasSpektrafilmLicense || !hasFilm || !hasPrint) {
                throw new IOException("Manifest is missing required Silverfox profile or license assets");
            }
            return new Manifest(version, entries);
        } finally {
            try {
                in.close();
            } catch (IOException ignored) {
            }
        }
    }

    private static boolean verifyInstalledDirectory(File versionDir, Manifest manifest) {
        if (!versionDir.isDirectory()) {
            return false;
        }
        File marker = new File(versionDir, VERIFIED_MARKER);
        if (!marker.isFile()) {
            return false;
        }
        try {
            String recorded = readUtf8File(marker).trim();
            if (!constantTimeEquals(manifest.version, recorded)) {
                return false;
            }
            for (int i = 0; i < manifest.entries.size(); i++) {
                ManifestEntry entry = manifest.entries.get(i);
                File f = resolveSafeChild(versionDir, entry.relativePath);
                if (!f.isFile()) {
                    return false;
                }
                String actual = sha256File(f);
                if (!constantTimeEquals(entry.sha256, actual)) {
                    return false;
                }
            }
            return true;
        } catch (IOException e) {
            return false;
        }
    }

    private static String copyAssetWithSha256(AssetManager am, String assetPath, File dst) throws IOException {
        MessageDigest md = sha256Digest();
        InputStream in = am.open(assetPath);
        try {
            FileOutputStream out = new FileOutputStream(dst);
            try {
                byte[] buf = new byte[BUFFER_SIZE];
                int n;
                while ((n = in.read(buf)) >= 0) {
                    if (n > 0) {
                        md.update(buf, 0, n);
                        out.write(buf, 0, n);
                    }
                }
                out.flush();
            } finally {
                try {
                    out.close();
                } catch (IOException ignored) {
                }
            }
        } finally {
            try {
                in.close();
            } catch (IOException ignored) {
            }
        }
        return toHex(md.digest());
    }

    private static void copyAssetRaw(AssetManager am, String assetPath, File dst) throws IOException {
        InputStream in = am.open(assetPath);
        try {
            FileOutputStream out = new FileOutputStream(dst);
            try {
                byte[] buf = new byte[BUFFER_SIZE];
                int n;
                while ((n = in.read(buf)) >= 0) {
                    if (n > 0) {
                        out.write(buf, 0, n);
                    }
                }
                out.flush();
            } finally {
                try {
                    out.close();
                } catch (IOException ignored) {
                }
            }
        } finally {
            try {
                in.close();
            } catch (IOException ignored) {
            }
        }
    }

    private static String sha256File(File file) throws IOException {
        MessageDigest md = sha256Digest();
        FileInputStream in = new FileInputStream(file);
        try {
            byte[] buf = new byte[BUFFER_SIZE];
            int n;
            while ((n = in.read(buf)) >= 0) {
                if (n > 0) {
                    md.update(buf, 0, n);
                }
            }
        } finally {
            try {
                in.close();
            } catch (IOException ignored) {
            }
        }
        return toHex(md.digest());
    }

    private static void promoteAtomically(File stagingDir, File targetDir) throws IOException {
        try {
            Files.move(stagingDir.toPath(), targetDir.toPath(), StandardCopyOption.ATOMIC_MOVE);
        } catch (AtomicMoveNotSupportedException e) {
            if (!stagingDir.renameTo(targetDir)) {
                throw new IOException("Atomic promotion failed from " + stagingDir + " to " + targetDir, e);
            }
        }
    }

    private static void pruneOldDirectories(File baseDir, String keepName) {
        File[] children = baseDir.listFiles();
        if (children == null) {
            return;
        }
        for (int i = 0; i < children.length; i++) {
            File child = children[i];
            if (!child.getName().equals(keepName)) {
                deleteRecursively(child);
            }
        }
    }

    private static void deleteRecursively(File file) {
        if (file == null || !file.exists()) {
            return;
        }
        if (file.isDirectory()) {
            File[] children = file.listFiles();
            if (children != null) {
                for (int i = 0; i < children.length; i++) {
                    deleteRecursively(children[i]);
                }
            }
        }
        //noinspection ResultOfMethodCallIgnored
        file.delete();
    }

    private static void validateRelativePath(String path) throws IOException {
        if (path == null || path.isEmpty() || path.startsWith("/") || path.contains("\\")) {
            throw new IOException("Unsafe asset path in manifest: " + path);
        }
        String[] parts = path.split("/");
        for (int i = 0; i < parts.length; i++) {
            if (parts[i].isEmpty() || ".".equals(parts[i]) || "..".equals(parts[i])) {
                throw new IOException("Invalid path segment in manifest: " + path);
            }
        }
    }

    private static File resolveSafeChild(File root, String relativePath) throws IOException {
        validateRelativePath(relativePath);
        File child = new File(root, relativePath);
        String rootCanon = root.getCanonicalPath();
        String childCanon = child.getCanonicalPath();
        if (!childCanon.startsWith(rootCanon + File.separator)) {
            throw new IOException("Asset path escapes target root: " + relativePath);
        }
        return child;
    }

    private static MessageDigest sha256Digest() throws IOException {
        try {
            return MessageDigest.getInstance("SHA-256");
        } catch (NoSuchAlgorithmException e) {
            throw new IOException("SHA-256 algorithm unavailable", e);
        }
    }

    private static boolean isHex64(String s) {
        if (s == null || s.length() != 64) {
            return false;
        }
        for (int i = 0; i < 64; i++) {
            char c = s.charAt(i);
            boolean ok = (c >= '0' && c <= '9') || (c >= 'a' && c <= 'f');
            if (!ok) {
                return false;
            }
        }
        return true;
    }

    private static boolean constantTimeEquals(String a, String b) {
        if (a == null || b == null || a.length() != b.length()) {
            return false;
        }
        int diff = 0;
        for (int i = 0; i < a.length(); i++) {
            diff |= (a.charAt(i) ^ b.charAt(i));
        }
        return diff == 0;
    }

    private static String toHex(byte[] bytes) {
        char[] out = new char[bytes.length * 2];
        for (int i = 0; i < bytes.length; i++) {
            int v = bytes[i] & 0xFF;
            out[i * 2] = HEX[v >>> 4];
            out[i * 2 + 1] = HEX[v & 0x0F];
        }
        return new String(out);
    }

    private static void writeUtf8File(File file, String content) throws IOException {
        FileOutputStream out = new FileOutputStream(file);
        try {
            out.write(content.getBytes(StandardCharsets.UTF_8));
            out.flush();
        } finally {
            try {
                out.close();
            } catch (IOException ignored) {
            }
        }
    }

    public static String readUtf8File(File file) throws IOException {
        if (file == null || !file.isFile()) {
            return "";
        }
        FileInputStream in = new FileInputStream(file);
        try {
            byte[] buf = new byte[BUFFER_SIZE];
            StringBuilder sb = new StringBuilder();
            int total = 0;
            int n;
            while ((n = in.read(buf)) >= 0) {
                if (n > 0) {
                    int take = Math.min(n, MAX_TEXT_DOC_BYTES - total);
                    if (take > 0) {
                        sb.append(new String(buf, 0, take, StandardCharsets.UTF_8));
                        total += take;
                    }
                    if (total >= MAX_TEXT_DOC_BYTES) {
                        break;
                    }
                }
            }
            return sb.toString();
        } finally {
            try {
                in.close();
            } catch (IOException ignored) {
            }
        }
    }
}
