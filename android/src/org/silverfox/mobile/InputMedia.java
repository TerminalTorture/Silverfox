package org.silverfox.mobile;

import java.io.File;
import java.io.FileInputStream;
import java.io.FileOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.nio.file.AtomicMoveNotSupportedException;
import java.nio.file.Files;
import java.nio.file.StandardCopyOption;
import java.util.Locale;
import java.util.UUID;
import java.util.concurrent.atomic.AtomicBoolean;

/**
 * Streams a magic-identified candidate under the matching byte cap. Native inspection
 * must validate the actual container before use.
 *
 * <p>Pure Java 8 so both Android SAF and the host Swing fallback share identical validation.
 */
public final class InputMedia {
    public static final long MAX_INPUT_BYTES = 64L * 1024L * 1024L;
    public static final long MAX_RAW_BYTES = 96L * 1024L * 1024L;
    private static final int BUFFER_SIZE = 32 * 1024;

    private static final String[] RAW_EXTENSIONS = new String[]{
            ".dng", ".nef", ".nrw", ".arw", ".cr2", ".cr3", ".raf",
            ".rw2", ".orf", ".pef", ".srw", ".3fr", ".iiq", ".tif", ".tiff"
    };

    static String[] pickerMimeTypes() {
        return new String[]{
                "image/jpeg", "image/png", "image/tiff", "image/x-tiff",
                "image/x-adobe-dng", "image/dng", "image/x-dng",
                "image/x-sony-arw", "image/arw", "image/x-arw",
                "image/x-nikon-nef", "image/nef", "image/x-nef",
                "image/x-pentax-pef", "image/pef", "image/x-pef",
                "image/x-raw", "image/raw", "application/x-raw", "application/octet-stream"
        };
    }

    private static final AtomicBoolean swept = new AtomicBoolean();

    // Only these scratch files are never restored. A completed input or sample may
    // still belong to a different Activity saved by Android, regardless of its age.
    static void sweepOldScratch(File dir) {
        if (!swept.compareAndSet(false, true)) return;
        long cutoff = System.currentTimeMillis() - 24L * 60 * 60 * 1000;
        File[] files = dir.listFiles();
        if (files == null) return;
        for (File file : files) {
            String name = file.getName();
            boolean scratch = ((name.startsWith("render-") || name.startsWith("before-")) && name.endsWith(".jpg"))
                    || (name.startsWith("input-") && name.endsWith(".part"))
                    || (name.startsWith(".render-") && name.contains(".jpg.tmp."));
            if (!scratch) continue;
            long modified = file.lastModified();
            if (modified > 0 && modified < cutoff && file.isFile()) file.delete();
        }
    }

    private InputMedia() {
    }

    public enum ErrorKind {
        RAW_NOT_SUPPORTED,
        FORMAT_NOT_SUPPORTED,
        TOO_LARGE,
        IO_ERROR
    }

    public static final class MediaException extends IOException {
        public final ErrorKind kind;

        public MediaException(ErrorKind kind, String detail) {
            super(detail);
            this.kind = kind;
        }

        public MediaException(ErrorKind kind, String detail, Throwable cause) {
            super(detail, cause);
            this.kind = kind;
        }
    }

    public static final class StagedInput {
        public final File file;
        public final String displayName;
        public final String formatExtension;
        public final long bytes;

        public StagedInput(File file, String displayName, String formatExtension, long bytes) {
            this.file = file;
            this.displayName = displayName;
            this.formatExtension = formatExtension;
            this.bytes = bytes;
        }
    }

    public static boolean looksLikeRawHint(String displayName, String mimeType) {
        if (mimeType != null) {
            String m = mimeType.toLowerCase(Locale.US);
            if (m.contains("dng") || m.contains("raw") || m.contains("tiff")
                    || m.contains("nef") || m.contains("cr2") || m.contains("cr3")
                    || m.contains("arw") || m.contains("raf") || m.contains("orf")
                    || m.contains("pef") || m.contains("nrw") || m.contains("rw2")) {
                return true;
            }
        }
        if (displayName != null) {
            String lower = displayName.toLowerCase(Locale.US);
            for (int i = 0; i < RAW_EXTENSIONS.length; i++) {
                if (lower.endsWith(RAW_EXTENSIONS[i])) {
                    return true;
                }
            }
        }
        return false;
    }

    public static boolean isJpegMagic(byte[] head, int len) {
        return len >= 3
                && (head[0] & 0xFF) == 0xFF
                && (head[1] & 0xFF) == 0xD8
                && (head[2] & 0xFF) == 0xFF;
    }

    public static boolean isPngMagic(byte[] head, int len) {
        return len >= 8
                && (head[0] & 0xFF) == 0x89
                && (head[1] & 0xFF) == 0x50
                && (head[2] & 0xFF) == 0x4E
                && (head[3] & 0xFF) == 0x47
                && (head[4] & 0xFF) == 0x0D
                && (head[5] & 0xFF) == 0x0A
                && (head[6] & 0xFF) == 0x1A
                && (head[7] & 0xFF) == 0x0A;
    }

    private static boolean isClassicTiff(byte[] head, int len) {
        return len >= 4 && (head[0] == 'I' && head[1] == 'I' && head[2] == 42 && head[3] == 0
                || head[0] == 'M' && head[1] == 'M' && head[2] == 0 && head[3] == 42);
    }

    public static boolean isRawOrTiffMagic(byte[] head, int len) {
        if (isClassicTiff(head, len)) return true;
        if (len >= 4) {
            int b0 = head[0] & 0xFF;
            int b1 = head[1] & 0xFF;
            int b2 = head[2] & 0xFF;
            int b3 = head[3] & 0xFF;
            // Olympus ORF ("IIRO" / "IIRS") or Panasonic RW2 ("IIU\0")
            if (b0 == 'I' && b1 == 'I'
                    && (b2 == 'R' && (b3 == 'O' || b3 == 'S') || b2 == 'U' && b3 == 0)) {
                return true;
            }
        }
        // Fujifilm RAF ("FUJIFILM")
        if (len >= 8
                && head[0] == 'F' && head[1] == 'U' && head[2] == 'J' && head[3] == 'I'
                && head[4] == 'F' && head[5] == 'I' && head[6] == 'L' && head[7] == 'M') {
            return true;
        }
        // Canon CR3 ISO BMFF ("....ftypcrx ")
        if (len >= 12
                && head[4] == 'f' && head[5] == 't' && head[6] == 'y' && head[7] == 'p'
                && head[8] == 'c' && head[9] == 'r' && head[10] == 'x') {
            return true;
        }
        return false;
    }

    public static StagedInput stageToPrivateCache(
            InputStream in,
            File cacheWorkDir,
            String displayName,
            String mimeType,
            long reportedSize
    ) throws MediaException {
        if (in == null) {
            throw new MediaException(ErrorKind.IO_ERROR, "Input stream is null");
        }
        // Provider sizes may be unknown, stale or forged. Count the actual stream instead.
        if (displayName != null && displayName.length() > 160) {
            displayName = displayName.substring(0, 120) + displayName.substring(displayName.length() - 40);
        }
        if (!cacheWorkDir.isDirectory() && !cacheWorkDir.mkdirs()) {
            throw new MediaException(ErrorKind.IO_ERROR, "Could not create private cache directory");
        }

        byte[] header = new byte[16];
        int headRead = 0;
        try {
            while (headRead < header.length) {
                int n = in.read(header, headRead, header.length - headRead);
                if (n < 0) {
                    break;
                }
                if (n == 0) throw new IOException("Empty header read");
                headRead += n;
            }
        } catch (IOException e) {
            throw new MediaException(ErrorKind.IO_ERROR, "Failed to read file header", e);
        }

        final String ext;
        if (isJpegMagic(header, headRead)) {
            ext = "jpg";
        } else if (isPngMagic(header, headRead)) {
            ext = "png";
        } else if (isClassicTiff(header, headRead)) {
            ext = "raw";
        } else if (isRawOrTiffMagic(header, headRead) || looksLikeRawHint(displayName, mimeType)) {
            throw new MediaException(ErrorKind.RAW_NOT_SUPPORTED, "Unsupported RAW or TIFF variant");
        } else {
            throw new MediaException(ErrorKind.FORMAT_NOT_SUPPORTED, "Unsupported image format");
        }

        long cap = "raw".equals(ext) ? MAX_RAW_BYTES : MAX_INPUT_BYTES;
        String token = UUID.randomUUID().toString().replace("-", "");
        File partFile = new File(cacheWorkDir, "input-" + token + "." + ext + ".part");
        File finalFile = new File(cacheWorkDir, "input-" + token + "." + ext);
        long total = 0L;
        boolean success = false;
        try {
            try (FileOutputStream out = new FileOutputStream(partFile)) {
                out.write(header, 0, headRead);
                total += headRead;
                byte[] buf = new byte[BUFFER_SIZE];
                int n;
                while ((n = in.read(buf)) >= 0) {
                    if (n == 0) throw new IOException("Empty stream read");
                    if (Thread.currentThread().isInterrupted()) throw new IOException("Cancelled");
                    total += n;
                    if (total > cap) {
                        throw new MediaException(ErrorKind.TOO_LARGE, "Stream exceeds " + (cap >> 20) + " MiB");
                    }
                    out.write(buf, 0, n);
                }
                out.flush();
            }
            moveAtomically(partFile, finalFile);
            success = true;
            String safeName = (displayName == null || displayName.trim().isEmpty())
                    ? ("photo." + ext)
                    : displayName.trim().replaceAll("[\\p{Cntrl}\u202a-\u202e\u2066-\u2069]", "_");
            return new StagedInput(finalFile, safeName, ext, total);
        } catch (MediaException e) {
            throw e;
        } catch (IOException e) {
            throw new MediaException(ErrorKind.IO_ERROR, "Failed copying input to private cache", e);
        } finally {
            if (!success) {
                //noinspection ResultOfMethodCallIgnored
                partFile.delete();
                //noinspection ResultOfMethodCallIgnored
                finalFile.delete();
            }
        }
    }

    public static void copyFileToStream(File source, OutputStream out) throws IOException {
        FileInputStream in = new FileInputStream(source);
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
                in.close();
            } catch (IOException ignored) {
            }
        }
    }

    public static void moveAtomically(File src, File dst) throws IOException {
        try {
            Files.move(src.toPath(), dst.toPath(),
                    StandardCopyOption.ATOMIC_MOVE,
                    StandardCopyOption.REPLACE_EXISTING);
        } catch (AtomicMoveNotSupportedException e) {
            Files.move(src.toPath(), dst.toPath(), StandardCopyOption.REPLACE_EXISTING);
        }
    }

    public static String suggestedExportFilename(String sourceDisplayName, String filmId) {
        String stem = "silverfox";
        if (sourceDisplayName != null && !sourceDisplayName.trim().isEmpty()) {
            String base = sourceDisplayName.trim();
            int slash = Math.max(base.lastIndexOf('/'), base.lastIndexOf('\\'));
            if (slash >= 0 && slash + 1 < base.length()) {
                base = base.substring(slash + 1);
            }
            int dot = base.lastIndexOf('.');
            if (dot > 0) {
                base = base.substring(0, dot);
            }
            base = base.replaceAll("[^A-Za-z0-9._-]", "_");
            if (!base.isEmpty()) {
                stem = base.substring(0, Math.min(96, base.length()));
            }
        }
        String suffix = (filmId != null && !filmId.isEmpty()) ? ("_" + filmId) : "";
        return stem + suffix + ".jpg";
    }
}
