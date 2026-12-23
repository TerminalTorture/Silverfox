import org.silverfox.mobile.Native;

import java.awt.Color;
import java.awt.Graphics2D;
import java.awt.image.BufferedImage;
import java.io.File;
import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import javax.imageio.ImageIO;

/**
 * Host JVM JNI smoke test exercising the production {@link org.silverfox.mobile.Native}
 * class against a synthetic generated PNG fixture in both statistical ("Develop")
 * and crystal ("Inspect crystals") modes, plus wire failure handling.
 *
 * <p>No mock runtime is used; {@code libsilverfox_mobile.so} (or platform equivalent) must be
 * available via {@code -Djava.library.path=...}.
 *
 * <p>Usage:
 * <pre>
 *   javac -source 8 -target 8 -d out android/src/org/silverfox/mobile/Native.java android/tests/HostSmoke.java
 *   java -Djava.library.path=target/release -cp out HostSmoke [profilesDir]
 * </pre>
 */
public final class HostSmoke {
    private static final int SYNTH_W = 320;
    private static final int SYNTH_H = 240;

    private HostSmoke() {
    }

    public static void main(String[] args) throws Exception {
        System.setProperty("java.awt.headless", "true");

        File profilesDir = resolveProfilesDir(args);
        System.out.println("[HostSmoke] profilesDir = " + profilesDir.getAbsolutePath());

        // 1. Test Native.catalog(profilesDir)
        String rawCatalog = Native.catalog(profilesDir.getAbsolutePath());
        Map<String, Object> catalog = requireOkEnvelope(rawCatalog, "catalog");

        List<Object> films = asArray(catalog.get("films"), "catalog.films");
        List<Object> prints = asArray(catalog.get("prints"), "catalog.prints");
        check(!films.isEmpty(), "catalog.films must not be empty");
        check(!prints.isEmpty(), "catalog.prints must not be empty");

        Map<String, Object> portra = null;
        for (int i = 0; i < films.size(); i++) {
            Map<String, Object> f = asObject(films.get(i), "catalog.films[" + i + "]");
            validateFilmSchema(f, i);
            if ("kodak_portra_400".equals(f.get("id"))) {
                portra = f;
            }
        }
        check(portra != null, "catalog.films must contain kodak_portra_400");

        for (int i = 0; i < prints.size(); i++) {
            Map<String, Object> p = asObject(prints.get(i), "catalog.prints[" + i + "]");
            validatePrintSchema(p, i);
        }

        String defaultPrint = optString(portra, "defaultPrint");
        System.out.println("[HostSmoke] catalog ok: " + films.size() + " films, "
                + prints.size() + " prints, portra defaultPrint=" + defaultPrint);

        // 2. Generate synthetic test PNG in a temporary directory
        Path tempDir = Files.createTempDirectory("silverfox-host-smoke-");
        try {
            File inputPng = tempDir.resolve("synthetic-input.png").toFile();
            writeSyntheticTestPng(inputPng, SYNTH_W, SYNTH_H);
            check(inputPng.isFile() && inputPng.length() > 0L, "Synthetic PNG was not written");

            Map<String, Object> header = requireOkEnvelope(Native.inspectInput(inputPng.getPath()), "inspect");
            check(!reqBoolean(header, "oversized") && reqInt(header, "width") == SYNTH_W, "PNG header");
            for (String format : new String[]{"png", "jpg"}) {
                File big = tempDir.resolve("large." + format).toFile();
                ImageIO.write(new BufferedImage(3001, 2000, BufferedImage.TYPE_INT_RGB), format, big);
                header = requireOkEnvelope(Native.inspectInput(big.getPath()), "large " + format);
                check(!reqBoolean(header, "oversized") && reqInt(header, "height") == 2000, "large image");
            }

            // 3. Statistical mode ("Develop", <= 1024 px)
            File statOut = tempDir.resolve("out-statistical.jpg").toFile();
            String statReq = buildRenderRequestJson("statistical", "kodak_portra_400", 0, 0.0, 1.0, defaultPrint, 0, 1);
            String statRespRaw = Native.render(
                    profilesDir.getAbsolutePath(),
                    inputPng.getAbsolutePath(),
                    statOut.getAbsolutePath(),
                    statReq
            );
            Map<String, Object> statResp = requireOkEnvelope(statRespRaw, "render(statistical)");
            check("statistical".equals(reqString(statResp, "mode")), "statistical mode mismatch");
            int statW = reqInt(statResp, "width");
            int statH = reqInt(statResp, "height");
            int srcW = reqInt(statResp, "sourceWidth");
            int srcH = reqInt(statResp, "sourceHeight");
            int workW = reqInt(statResp, "workingWidth");
            int workH = reqInt(statResp, "workingHeight");
            String statFilm = reqString(statResp, "film");
            double statMs = reqDouble(statResp, "elapsedMs");

            check(statW > 0 && statW <= 1024, "statistical width out of range: " + statW);
            check(statH > 0 && statH <= 1024, "statistical height out of range: " + statH);
            check(srcW == SYNTH_W && srcH == SYNTH_H, "source dimensions mismatch: " + srcW + "x" + srcH);
            check(workW > 0 && workH > 0, "working dimensions invalid: " + workW + "x" + workH);
            check("kodak_portra_400".equals(statFilm), "film id mismatch: " + statFilm);
            check(statMs >= 0.0, "elapsedMs must be non-negative");
            verifyRenderedImage(statOut, statW, statH, "statistical");
            System.out.println("[HostSmoke] statistical ok: " + statW + "x" + statH
                    + " (working " + workW + "x" + workH + ") in " + Math.round(statMs) + " ms");

            // 4. Crystal mode ("Inspect crystals", central 1 mm, 4 um/px)
            File crystalOut = tempDir.resolve("out-crystal.jpg").toFile();
            String crystalReq = buildRenderRequestJson("crystal", "kodak_portra_400", 0, 0.0, 1.0, defaultPrint, 0, 1);
            List<Double> progress = new ArrayList<>();
            String crystalRespRaw = Native.renderWithProgress(
                    profilesDir.getAbsolutePath(),
                    inputPng.getAbsolutePath(),
                    crystalOut.getAbsolutePath(),
                    crystalReq, progress::add
            );
            check(progress.size() > 3 && progress.get(0) == 0.0
                    && progress.get(progress.size() - 1) == 1.0, "missing dye progress");
            for (int i = 1; i < progress.size(); i++) {
                check(progress.get(i) > progress.get(i - 1), "out-of-order progress");
            }
            System.out.println("[HostSmoke] dye fractions " + progress);
            Map<String, Object> crystalResp = requireOkEnvelope(crystalRespRaw, "render(crystal)");
            check("crystal".equals(reqString(crystalResp, "mode")), "crystal mode mismatch");
            int cryW = reqInt(crystalResp, "width");
            int cryH = reqInt(crystalResp, "height");
            int crySrcW = reqInt(crystalResp, "sourceWidth");
            int crySrcH = reqInt(crystalResp, "sourceHeight");
            double cryMs = reqDouble(crystalResp, "elapsedMs");
            List<Object> areaMm = asArray(crystalResp.get("areaMm"), "crystal.areaMm");
            double crystalCount = reqDouble(crystalResp, "crystalCount");

            check(cryW > 0 && cryH > 0, "crystal output dimensions invalid: " + cryW + "x" + cryH);
            check(crySrcW == SYNTH_W && crySrcH == SYNTH_H, "crystal source dimensions mismatch");
            check(areaMm.size() == 4, "crystal areaMm must have 4 elements, got " + areaMm.size());
            check(crystalCount > 0.0, "crystalCount must be positive, got " + crystalCount);
            check(cryMs >= 0.0, "crystal elapsedMs must be non-negative");
            verifyRenderedImage(crystalOut, cryW, cryH, "crystal");
            System.out.println("[HostSmoke] crystal ok: " + cryW + "x" + cryH
                    + ", crystalCount=" + Math.round(crystalCount) + " in " + Math.round(cryMs) + " ms");

            // 5. Wire error envelope check (unknown film ID)
            File errOut = tempDir.resolve("out-error.jpg").toFile();
            String errReq = buildRenderRequestJson("statistical", "__invalid_smoke_film__", 0, 0.0, 1.0, null, 0, 1);
            String errRespRaw = Native.render(
                    profilesDir.getAbsolutePath(),
                    inputPng.getAbsolutePath(),
                    errOut.getAbsolutePath(),
                    errReq
            );
            Map<String, Object> errResp = parseObject(errRespRaw);
            check(reqInt(errResp, "v") == 1, "error response v must be 1");
            check(!reqBoolean(errResp, "ok"), "invalid film request must return ok=false");
            String errCode = reqString(errResp, "code");
            String errMessage = reqString(errResp, "message");
            check(!errCode.isEmpty() && !errMessage.isEmpty(), "error code and message must be non-empty");
            System.out.println("[HostSmoke] error envelope ok: code=" + errCode + " message=" + errMessage);

            System.out.println("[HostSmoke] ALL CHECKS PASSED");
        } finally {
            deleteRecursively(tempDir.toFile());
        }
    }

    private static File resolveProfilesDir(String[] args) {
        List<String> candidates = new ArrayList<String>();
        if (args != null && args.length > 0 && args[0] != null && !args[0].isEmpty()) {
            candidates.add(args[0]);
        }
        String prop = System.getProperty("silverfox.profiles");
        if (prop != null && !prop.isEmpty()) {
            candidates.add(prop);
        }
        String env = System.getenv("SILVERFOX_PROFILES");
        if (env != null && !env.isEmpty()) {
            candidates.add(env);
        }
        candidates.add("profiles");
        candidates.add("../profiles");

        for (int i = 0; i < candidates.size(); i++) {
            File dir = new File(candidates.get(i));
            if (new File(dir, "film").isDirectory() && new File(dir, "print").isDirectory()) {
                return dir;
            }
        }
        throw new IllegalStateException("Could not locate Silverfox profiles directory (film/ and print/). Pass path as argv[0].");
    }

    private static void writeSyntheticTestPng(File file, int w, int h) throws IOException {
        BufferedImage img = new BufferedImage(w, h, BufferedImage.TYPE_INT_RGB);
        // Smooth colour + tonal gradient across frame
        for (int y = 0; y < h; y++) {
            float ny = y / (float) Math.max(1, h - 1);
            for (int x = 0; x < w; x++) {
                float nx = x / (float) Math.max(1, w - 1);
                int r = clampByte(Math.round((0.12f + 0.78f * nx) * 255f));
                int g = clampByte(Math.round((0.14f + 0.72f * ny) * 255f));
                int b = clampByte(Math.round((0.75f - 0.55f * nx + 0.15f * ny) * 255f));
                img.setRGB(x, y, (r << 16) | (g << 8) | b);
            }
        }
        // Central neutral grey + colour reference patches so the 1 mm centre patch has clean structure
        Graphics2D g2 = img.createGraphics();
        try {
            int cx = w / 2;
            int cy = h / 2;
            g2.setColor(new Color(118, 118, 118));
            g2.fillRect(cx - 32, cy - 24, 64, 48);
            g2.setColor(new Color(196, 86, 62));
            g2.fillRect(cx - 12, cy - 12, 12, 24);
            g2.setColor(new Color(62, 148, 112));
            g2.fillRect(cx, cy - 12, 12, 24);
        } finally {
            g2.dispose();
        }
        if (!ImageIO.write(img, "png", file)) {
            throw new IOException("ImageIO PNG writer unavailable");
        }
    }

    private static void verifyRenderedImage(File file, int expectedW, int expectedH, String label) throws IOException {
        check(file.isFile() && file.length() > 0L, label + " output file missing or empty: " + file);
        BufferedImage img = ImageIO.read(file);
        check(img != null, label + " output could not be decoded by ImageIO");
        check(img.getWidth() == expectedW && img.getHeight() == expectedH,
                label + " decoded size " + img.getWidth() + "x" + img.getHeight()
                        + " != wire " + expectedW + "x" + expectedH);
        int first = img.getRGB(0, 0);
        boolean varies = false;
        for (int y = 0; y < img.getHeight() && !varies; y += Math.max(1, img.getHeight() / 16)) {
            for (int x = 0; x < img.getWidth(); x += Math.max(1, img.getWidth() / 16)) {
                if (img.getRGB(x, y) != first) {
                    varies = true;
                    break;
                }
            }
        }
        check(varies, label + " rendered image appears completely flat/blank");
    }

    private static void validateFilmSchema(Map<String, Object> f, int index) {
        String ctx = "films[" + index + "]";
        check(!reqString(f, "id").isEmpty(), ctx + ".id empty");
        reqString(f, "maker");
        reqString(f, "name");
        reqString(f, "process");
        reqString(f, "quality");
        check(f.containsKey("iso"), ctx + " missing iso key");
        reqBoolean(f, "reversal");
        reqBoolean(f, "bw");
        List<Object> devs = asArray(f.get("developments"), ctx + ".developments");
        check(!devs.isEmpty(), ctx + ".developments empty");
        check(f.containsKey("defaultPrint"), ctx + " missing defaultPrint key");
        asArray(f.get("printIds"), ctx + ".printIds");
        asObject(f.get("sources"), ctx + ".sources");
    }

    private static void validatePrintSchema(Map<String, Object> p, int index) {
        String ctx = "prints[" + index + "]";
        check(!reqString(p, "id").isEmpty(), ctx + ".id empty");
        reqString(p, "maker");
        reqString(p, "name");
        reqString(p, "quality");
        List<Object> grades = asArray(p.get("grades"), ctx + ".grades");
        check(!grades.isEmpty(), ctx + ".grades empty");
        asObject(p.get("sources"), ctx + ".sources");
    }

    private static String buildRenderRequestJson(
            String mode,
            String film,
            int development,
            double ev,
            double grain,
            String printId,
            int grade,
            int seed
    ) {
        StringBuilder sb = new StringBuilder(160);
        sb.append("{\"v\":1");
        sb.append(",\"mode\":").append(quote(mode));
        sb.append(",\"film\":").append(quote(film));
        sb.append(",\"development\":").append(development);
        sb.append(",\"ev\":").append(ev);
        sb.append(",\"grain\":").append(grain);
        sb.append(",\"print\":").append(printId == null ? "null" : quote(printId));
        sb.append(",\"grade\":").append(grade);
        sb.append(",\"seed\":").append(seed);
        sb.append('}');
        return sb.toString();
    }

    private static Map<String, Object> requireOkEnvelope(String raw, String label) {
        check(raw != null && !raw.trim().isEmpty(), label + " returned empty JSON");
        Map<String, Object> obj = parseObject(raw);
        check(reqInt(obj, "v") == 1, label + " wire v != 1");
        boolean ok = reqBoolean(obj, "ok");
        if (!ok) {
            throw new AssertionError(label + " returned ok=false: code="
                    + obj.get("code") + " message=" + obj.get("message"));
        }
        return obj;
    }

    private static int clampByte(int v) {
        return Math.max(0, Math.min(255, v));
    }

    private static void check(boolean cond, String message) {
        if (!cond) {
            throw new AssertionError(message);
        }
    }

    private static void deleteRecursively(File f) {
        if (f == null || !f.exists()) {
            return;
        }
        if (f.isDirectory()) {
            File[] children = f.listFiles();
            if (children != null) {
                for (int i = 0; i < children.length; i++) {
                    deleteRecursively(children[i]);
                }
            }
        }
        //noinspection ResultOfMethodCallIgnored
        f.delete();
    }

    private static String quote(String s) {
        StringBuilder sb = new StringBuilder(s.length() + 2);
        sb.append('"');
        for (int i = 0; i < s.length(); i++) {
            char c = s.charAt(i);
            if (c == '"' || c == '\\') {
                sb.append('\\').append(c);
            } else {
                sb.append(c);
            }
        }
        sb.append('"');
        return sb.toString();
    }

    // ---- Self-contained minimal JSON parser so HostSmoke compiles with Native.java alone ----

    @SuppressWarnings("unchecked")
    private static Map<String, Object> parseObject(String text) {
        MiniJsonParser p = new MiniJsonParser(text);
        Object val = p.parseValue();
        p.skipWs();
        check(p.pos == p.len, "Trailing characters in JSON at " + p.pos);
        return asObject(val, "root");
    }

    @SuppressWarnings("unchecked")
    private static Map<String, Object> asObject(Object o, String ctx) {
        check(o instanceof Map, ctx + " is not a JSON object");
        return (Map<String, Object>) o;
    }

    @SuppressWarnings("unchecked")
    private static List<Object> asArray(Object o, String ctx) {
        check(o instanceof List, ctx + " is not a JSON array");
        return (List<Object>) o;
    }

    private static String reqString(Map<String, Object> m, String key) {
        Object v = m.get(key);
        check(v instanceof String, "Missing string field: " + key);
        return (String) v;
    }

    private static String optString(Map<String, Object> m, String key) {
        Object v = m.get(key);
        if (v == null) {
            return null;
        }
        check(v instanceof String, "Non-string field: " + key);
        return (String) v;
    }

    private static boolean reqBoolean(Map<String, Object> m, String key) {
        Object v = m.get(key);
        check(v instanceof Boolean, "Missing boolean field: " + key);
        return ((Boolean) v).booleanValue();
    }

    private static int reqInt(Map<String, Object> m, String key) {
        Object v = m.get(key);
        check(v instanceof Number, "Missing integer field: " + key);
        return ((Number) v).intValue();
    }

    private static double reqDouble(Map<String, Object> m, String key) {
        Object v = m.get(key);
        check(v instanceof Number, "Missing numeric field: " + key);
        return ((Number) v).doubleValue();
    }

    private static final class MiniJsonParser {
        final String s;
        final int len;
        int pos;

        MiniJsonParser(String s) {
            this.s = s;
            this.len = s.length();
        }

        void skipWs() {
            while (pos < len) {
                char c = s.charAt(pos);
                if (c == ' ' || c == '\t' || c == '\r' || c == '\n') {
                    pos++;
                } else {
                    break;
                }
            }
        }

        Object parseValue() {
            skipWs();
            check(pos < len, "Unexpected end of JSON");
            char c = s.charAt(pos);
            if (c == '{') {
                return parseObj();
            }
            if (c == '[') {
                return parseArr();
            }
            if (c == '"') {
                return parseStr();
            }
            if (c == 't') {
                expect("true");
                return Boolean.TRUE;
            }
            if (c == 'f') {
                expect("false");
                return Boolean.FALSE;
            }
            if (c == 'n') {
                expect("null");
                return null;
            }
            return parseNum();
        }

        private Map<String, Object> parseObj() {
            pos++;
            skipWs();
            Map<String, Object> map = new LinkedHashMap<String, Object>();
            if (pos < len && s.charAt(pos) == '}') {
                pos++;
                return map;
            }
            while (true) {
                skipWs();
                String k = parseStr();
                skipWs();
                check(pos < len && s.charAt(pos) == ':', "Expected ':' at " + pos);
                pos++;
                map.put(k, parseValue());
                skipWs();
                check(pos < len, "Unterminated object");
                char c = s.charAt(pos++);
                if (c == '}') {
                    return map;
                }
                check(c == ',', "Expected ',' or '}' at " + (pos - 1));
            }
        }

        private List<Object> parseArr() {
            pos++;
            skipWs();
            List<Object> list = new ArrayList<Object>();
            if (pos < len && s.charAt(pos) == ']') {
                pos++;
                return list;
            }
            while (true) {
                list.add(parseValue());
                skipWs();
                check(pos < len, "Unterminated array");
                char c = s.charAt(pos++);
                if (c == ']') {
                    return list;
                }
                check(c == ',', "Expected ',' or ']' at " + (pos - 1));
            }
        }

        private String parseStr() {
            check(pos < len && s.charAt(pos) == '"', "Expected '\"' at " + pos);
            pos++;
            StringBuilder sb = new StringBuilder();
            while (pos < len) {
                char c = s.charAt(pos++);
                if (c == '"') {
                    return sb.toString();
                }
                if (c == '\\') {
                    check(pos < len, "Unterminated escape");
                    char e = s.charAt(pos++);
                    switch (e) {
                        case '"': sb.append('"'); break;
                        case '\\': sb.append('\\'); break;
                        case '/': sb.append('/'); break;
                        case 'b': sb.append('\b'); break;
                        case 'f': sb.append('\f'); break;
                        case 'n': sb.append('\n'); break;
                        case 'r': sb.append('\r'); break;
                        case 't': sb.append('\t'); break;
                        case 'u':
                            check(pos + 4 <= len, "Short unicode escape");
                            sb.append((char) Integer.parseInt(s.substring(pos, pos + 4), 16));
                            pos += 4;
                            break;
                        default:
                            throw new AssertionError("Bad escape \\" + e);
                    }
                } else {
                    sb.append(c);
                }
            }
            throw new AssertionError("Unterminated string");
        }

        private Number parseNum() {
            int start = pos;
            if (s.charAt(pos) == '-') {
                pos++;
            }
            while (pos < len && s.charAt(pos) >= '0' && s.charAt(pos) <= '9') {
                pos++;
            }
            boolean flt = false;
            if (pos < len && s.charAt(pos) == '.') {
                flt = true;
                pos++;
                while (pos < len && s.charAt(pos) >= '0' && s.charAt(pos) <= '9') {
                    pos++;
                }
            }
            if (pos < len && (s.charAt(pos) == 'e' || s.charAt(pos) == 'E')) {
                flt = true;
                pos++;
                if (pos < len && (s.charAt(pos) == '+' || s.charAt(pos) == '-')) {
                    pos++;
                }
                while (pos < len && s.charAt(pos) >= '0' && s.charAt(pos) <= '9') {
                    pos++;
                }
            }
            String num = s.substring(start, pos);
            if (!flt) {
                try {
                    return Long.valueOf(Long.parseLong(num));
                } catch (NumberFormatException ignored) {
                }
            }
            return Double.valueOf(Double.parseDouble(num));
        }

        private void expect(String lit) {
            check(s.startsWith(lit, pos), "Expected '" + lit + "' at " + pos);
            pos += lit.length();
        }
    }
}
