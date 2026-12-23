package org.silverfox.mobile;

import java.util.ArrayList;
import java.util.Collections;
import java.util.Comparator;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.Objects;

/**
 * Immutable wire-protocol v1 models shared between Android and host JVM tools.
 */
public final class WireModels {
    public static final int WIRE_VERSION = 1;
    public static final String MODE_STATISTICAL = "statistical";
    public static final String MODE_CRYSTAL = "crystal";
    public static final String DEFAULT_FILM_ID = "kodak_portra_400";
    public static final double MIN_EV = -3.0;
    public static final double MAX_EV = 3.0;
    public static final double DEFAULT_EV = 0.0;
    public static final double MIN_GRAIN = 0.0;
    public static final double MAX_GRAIN = 10.0;
    public static final double DEFAULT_GRAIN = 1.0;
    public static final int DEFAULT_SEED = 1;

    private WireModels() {
    }

    /**
     * Keeps wire seed as a nonzero signed 32-bit integer ({@code i32}); maps only {@code 0} to {@link #DEFAULT_SEED}.
     */
    public static int normalizeSeed(int seed) {
        return seed != 0 ? seed : DEFAULT_SEED;
    }

    public static final class WireException extends Exception {
        public final String code;
        public final String wireMessage;

        public WireException(String code, String wireMessage) {
            super((code != null && !code.isEmpty() ? code + ": " : "") + (wireMessage != null ? wireMessage : ""));
            this.code = code != null ? code : "wire_error";
            this.wireMessage = wireMessage != null ? wireMessage : "Unknown error";
        }
    }

    static Map<String, Object> parseEnvelope(String rawJson) throws WireException {
        if (rawJson == null || rawJson.trim().isEmpty()) {
            throw new WireException("empty_response", "Native engine returned an empty response.");
        }
        final Map<String, Object> root;
        try {
            root = Json.parseObject(rawJson);
        } catch (Json.JsonException e) {
            throw new WireException("invalid_json", "Invalid JSON from native engine: " + e.getMessage());
        }
        int v;
        boolean ok;
        try {
            v = Json.reqInt(root, "v");
            ok = Json.reqBoolean(root, "ok");
        } catch (Json.JsonException e) {
            throw new WireException("invalid_envelope", e.getMessage());
        }
        if (v != WIRE_VERSION) {
            throw new WireException("unsupported_version", "Unsupported wire version: " + v);
        }
        if (!ok) {
            String code = safeOptString(root, "code", "native_error");
            String message = safeOptString(root, "message", "Native call failed.");
            throw new WireException(code, message);
        }
        return root;
    }

    private static String safeOptString(Map<String, Object> root, String key, String fallback) {
        Object v = root.get(key);
        if (v instanceof String && !((String) v).isEmpty()) {
            return (String) v;
        }
        return fallback;
    }

    public static final class FilmInfo {
        public static final int GROUP_ALL = 0;
        public static final int GROUP_COLOUR = 1;
        public static final int GROUP_CINEMA = 2;
        public static final int GROUP_SLIDE = 3;
        public static final int GROUP_BW = 4;

        public final String id;
        public final String maker;
        public final String name;
        public final String process;
        public final String quality;
        public final Double iso;
        public final boolean reversal;
        public final boolean bw;
        public final List<String> developments;
        public final String defaultPrint;
        public final List<String> printIds;
        public final Map<String, String> sources;

        public FilmInfo(
                String id,
                String maker,
                String name,
                String process,
                String quality,
                Double iso,
                boolean reversal,
                boolean bw,
                List<String> developments,
                String defaultPrint,
                List<String> printIds,
                Map<String, String> sources
        ) {
            this.id = id;
            this.maker = maker;
            this.name = name;
            this.process = process;
            this.quality = quality;
            this.iso = iso;
            this.reversal = reversal;
            this.bw = bw;
            this.developments = developments;
            this.defaultPrint = defaultPrint;
            this.printIds = printIds;
            this.sources = sources;
        }

        public int group() {
            if (bw) {
                return GROUP_BW;
            }
            if (reversal) {
                return GROUP_SLIDE;
            }
            if ("ECN-2".equals(process)) {
                return GROUP_CINEMA;
            }
            return GROUP_COLOUR;
        }

        public boolean isMeasured() {
            return "sheet".equals(quality);
        }

        public String cleanName() {
            int idx = name.indexOf(" (");
            return idx > 0 ? name.substring(0, idx) : name;
        }

        public String fullDisplayName() {
            if (maker == null || maker.isEmpty() || "Silverfox".equals(maker)) {
                return name;
            }
            return maker + " " + name;
        }

        public String isoLabel() {
            if (iso == null) {
                return "";
            }
            double val = iso.doubleValue();
            if (val == Math.rint(val)) {
                return "ISO " + ((long) val);
            }
            return "ISO " + iso;
        }
    }

    public static final class PrintInfo {
        public final String id;
        public final String maker;
        public final String name;
        public final String quality;
        public final List<String> grades;
        public final Map<String, String> sources;

        public PrintInfo(
                String id,
                String maker,
                String name,
                String quality,
                List<String> grades,
                Map<String, String> sources
        ) {
            this.id = id;
            this.maker = maker;
            this.name = name;
            this.quality = quality;
            this.grades = grades;
            this.sources = sources;
        }

        public boolean isMeasured() {
            return "sheet".equals(quality);
        }

        public String fullDisplayName() {
            if (maker == null || maker.isEmpty() || "Silverfox".equals(maker)) {
                return name;
            }
            return maker + " " + name;
        }

        /**
         * Returns zero-based grade indices ordered soft to hard (e.g. 00, 0, 1, 2, 3, 4, 5),
         * matching desktop Silverfox while preserving exact zero-based indices for the wire protocol.
         */
        public List<Integer> sortedGradeIndices() {
            List<Integer> indices = new ArrayList<Integer>(grades.size());
            for (int i = 0; i < grades.size(); i++) {
                indices.add(Integer.valueOf(i));
            }
            Collections.sort(indices, new Comparator<Integer>() {
                @Override
                public int compare(Integer a, Integer b) {
                    String ga = grades.get(a.intValue());
                    String gb = grades.get(b.intValue());
                    double na = parseGradeNumber(ga);
                    double nb = parseGradeNumber(gb);
                    int cmp = Double.compare(na, nb);
                    if (cmp != 0) {
                        return cmp;
                    }
                    // "Grade 00" is softer than "Grade 0"
                    return Integer.compare(gb.length(), ga.length());
                }
            });
            return indices;
        }

        private static double parseGradeNumber(String label) {
            String stripped = label.replace("Grade ", "").trim();
            try {
                return Double.parseDouble(stripped);
            } catch (NumberFormatException e) {
                return 0.0;
            }
        }
    }

    public static final class Catalog {
        public final List<FilmInfo> films;
        public final List<PrintInfo> prints;
        private final Map<String, FilmInfo> filmsById;
        private final Map<String, PrintInfo> printsById;

        public Catalog(List<FilmInfo> films, List<PrintInfo> prints) {
            this.films = Collections.unmodifiableList(new ArrayList<FilmInfo>(films));
            this.prints = Collections.unmodifiableList(new ArrayList<PrintInfo>(prints));
            Map<String, FilmInfo> fm = new LinkedHashMap<String, FilmInfo>();
            for (int i = 0; i < films.size(); i++) {
                FilmInfo f = films.get(i);
                fm.put(f.id, f);
            }
            Map<String, PrintInfo> pm = new LinkedHashMap<String, PrintInfo>();
            for (int i = 0; i < prints.size(); i++) {
                PrintInfo p = prints.get(i);
                pm.put(p.id, p);
            }
            this.filmsById = Collections.unmodifiableMap(fm);
            this.printsById = Collections.unmodifiableMap(pm);
        }

        public FilmInfo findFilm(String id) {
            return id == null ? null : filmsById.get(id);
        }

        public PrintInfo findPrint(String id) {
            return id == null ? null : printsById.get(id);
        }

        public FilmInfo defaultFilm() {
            FilmInfo portra = findFilm(DEFAULT_FILM_ID);
            if (portra != null) {
                return portra;
            }
            return films.isEmpty() ? null : films.get(0);
        }

        public List<PrintInfo> compatiblePrints(FilmInfo film) {
            if (film == null || film.reversal || film.printIds.isEmpty()) {
                return Collections.emptyList();
            }
            List<PrintInfo> out = new ArrayList<PrintInfo>(film.printIds.size());
            for (int i = 0; i < film.printIds.size(); i++) {
                PrintInfo p = findPrint(film.printIds.get(i));
                if (p != null) {
                    out.add(p);
                }
            }
            return out;
        }

        public String resolvePrintForFilm(FilmInfo film, String preferredPrintId) {
            if (film == null || film.reversal) {
                return null;
            }
            List<PrintInfo> compatible = compatiblePrints(film);
            if (compatible.isEmpty()) {
                return null;
            }
            if (preferredPrintId != null) {
                for (int i = 0; i < compatible.size(); i++) {
                    if (compatible.get(i).id.equals(preferredPrintId)) {
                        return preferredPrintId;
                    }
                }
            }
            if (film.defaultPrint != null) {
                for (int i = 0; i < compatible.size(); i++) {
                    if (compatible.get(i).id.equals(film.defaultPrint)) {
                        return film.defaultPrint;
                    }
                }
            }
            return compatible.get(0).id;
        }

        public static Catalog parseResponse(String rawJson) throws WireException {
            Map<String, Object> root = parseEnvelope(rawJson);
            try {
                List<Object> rawFilms = Json.asArray(root.get("films"), "films");
                List<FilmInfo> films = new ArrayList<FilmInfo>(rawFilms.size());
                for (int i = 0; i < rawFilms.size(); i++) {
                    Map<String, Object> f = Json.asObject(rawFilms.get(i), "films[" + i + "]");
                    films.add(new FilmInfo(
                            Json.reqString(f, "id"),
                            Json.reqString(f, "maker"),
                            Json.reqString(f, "name"),
                            Json.reqString(f, "process"),
                            Json.reqString(f, "quality"),
                            Json.optDouble(f, "iso"),
                            Json.reqBoolean(f, "reversal"),
                            Json.reqBoolean(f, "bw"),
                            Json.reqStringList(f, "developments"),
                            Json.optString(f, "defaultPrint"),
                            Json.reqStringList(f, "printIds"),
                            Json.reqStringMap(f, "sources")
                    ));
                }

                List<Object> rawPrints = Json.asArray(root.get("prints"), "prints");
                List<PrintInfo> prints = new ArrayList<PrintInfo>(rawPrints.size());
                for (int i = 0; i < rawPrints.size(); i++) {
                    Map<String, Object> p = Json.asObject(rawPrints.get(i), "prints[" + i + "]");
                    prints.add(new PrintInfo(
                            Json.reqString(p, "id"),
                            Json.reqString(p, "maker"),
                            Json.reqString(p, "name"),
                            Json.reqString(p, "quality"),
                            Json.reqStringList(p, "grades"),
                            Json.reqStringMap(p, "sources")
                    ));
                }
                return new Catalog(films, prints);
            } catch (Json.JsonException e) {
                throw new WireException("invalid_catalog", e.getMessage());
            }
        }
    }

    /** Absent for stock optics. Strength is percent, spread is sigma in film mm. */
    public static final class CreativeHalation {
        static final CreativeHalation DEFAULT = new CreativeHalation(60, 0.45);
        public final double strength, spread;

        public CreativeHalation(double strength, double spread) {
            if (!(strength >= 0 && strength <= 100 && spread >= 0.20 && spread <= 1.20))
                throw new IllegalArgumentException("Invalid creative halation");
            this.strength = strength == 0 ? 0 : strength;
            this.spread = spread;
        }

        @Override public boolean equals(Object obj) {
            if (!(obj instanceof CreativeHalation)) return false;
            CreativeHalation other = (CreativeHalation) obj;
            return strength == other.strength && spread == other.spread;
        }

        @Override public int hashCode() { return Objects.hash(strength, spread); }

        private Map<String, Object> fields() {
            Map<String, Object> fields = new LinkedHashMap<>();
            fields.put("strength", strength);
            fields.put("spread", spread);
            return fields;
        }

        private static CreativeHalation parse(Map<String, Object> root) {
            if (!root.containsKey("creativeHalation")) return null;
            Map<String, Object> fields = Json.asObject(root.get("creativeHalation"), "creativeHalation");
            try {
                return new CreativeHalation(Json.reqDouble(fields, "strength"), Json.reqDouble(fields, "spread"));
            } catch (IllegalArgumentException e) {
                throw new Json.JsonException(e.getMessage());
            }
        }
    }

    /** Pre-film Diffusion Filter levels (legacy internal identifier {@code blackMist} retained for JNI v1 and saved state). */
    enum BlackMist {
        OFF("Off"), SUBTLE("Subtle"), MEDIUM("Medium"), STRONG("Strong");

        final String label;

        BlackMist(String label) {
            this.label = label;
        }

        static BlackMist restore(String saved) {
            for (BlackMist level : values()) {
                if (level.name().equals(saved)) return level;
            }
            return OFF;
        }
    }

    public static final class RenderRequest {
        final BlackMist blackMist;
        public final String mode;
        public final String film;
        public final int development;
        public final double ev;
        public final double grain, halation;
        public final CreativeHalation creative;
        public final String printId;
        public final int grade;
        public final int seed;

        public RenderRequest(
                String mode,
                String film,
                int development,
                double ev,
                double grain,
                String printId,
                int grade,
                int seed
        ) {
            this(mode, film, development, ev, grain, printId, grade, seed, 1.0);
        }

        RenderRequest(String mode, String film, int development, double ev, double grain,
                      String printId, int grade, int seed, double halation) {
            this(mode, film, development, ev, grain, printId, grade, seed, halation, null);
        }

        RenderRequest(String mode, String film, int development, double ev, double grain,
                      String printId, int grade, int seed, double halation, CreativeHalation creative) {
            this(mode, film, development, ev, grain, printId, grade, seed, halation, creative, BlackMist.OFF);
        }

        RenderRequest(String mode, String film, int development, double ev, double grain,
                      String printId, int grade, int seed, double halation, CreativeHalation creative,
                      BlackMist blackMist) {
            this.blackMist = blackMist != null ? blackMist : BlackMist.OFF;
            this.creative = MODE_CRYSTAL.equals(mode) ? null : creative;
            this.halation = clampFinite(halation, 0, 5, 1);
            if (!MODE_STATISTICAL.equals(mode) && !MODE_CRYSTAL.equals(mode)) {
                throw new IllegalArgumentException("Invalid render mode: " + mode);
            }
            this.mode = mode;
            this.film = (film == null || film.isEmpty()) ? DEFAULT_FILM_ID : film;
            this.development = Math.max(0, development);
            this.ev = clampFinite(ev, MIN_EV, MAX_EV, DEFAULT_EV);
            this.grain = clampFinite(grain, MIN_GRAIN, MAX_GRAIN, DEFAULT_GRAIN);
            this.printId = (printId == null || printId.isEmpty()) ? null : printId;
            this.grade = Math.max(0, grade);
            this.seed = normalizeSeed(seed);
        }

        private static double clampFinite(double v, double lo, double hi, double def) {
            if (!Double.isFinite(v)) {
                return def;
            }
            if (v < lo) {
                return lo;
            }
            if (v > hi) {
                return hi;
            }
            return v;
        }

        public String toJson() { return toJson(false); }

        String toJson(boolean fullResolution) { return toJson(fullResolution, false); }

        String toJson(boolean fullResolution, boolean smallerRaw) {
            Map<String, Object> m = new LinkedHashMap<String, Object>();
            m.put("v", Integer.valueOf(WIRE_VERSION));
            m.put("mode", mode);
            if (fullResolution) m.put("fullResolution", true);
            m.put("film", film);
            m.put("development", Integer.valueOf(development));
            m.put("ev", Double.valueOf(ev));
            if (blackMist != BlackMist.OFF) m.put("blackMist", blackMist.name().toLowerCase(java.util.Locale.ROOT));
            m.put("grain", Double.valueOf(grain));
            m.put("halation", MODE_CRYSTAL.equals(mode) ? 1.0 : halation);
            if (creative != null) m.put("creativeHalation", creative.fields());
            if (smallerRaw) m.put("smallerRaw", true);
            m.put("print", printId);
            m.put("grade", Integer.valueOf(grade));
            m.put("seed", Integer.valueOf(seed));
            return Json.stringify(m);
        }
    }

    public static final class RenderResult {
        public final String mode;
        public final int width;
        public final int height;
        public final int sourceWidth;
        public final int sourceHeight;
        public final int workingWidth;
        public final int workingHeight;
        public final String film;
        public final String effectivePrint;
        public final double[] areaMm;
        public final Double crystalCount;
        public final double elapsedMs;
        public final CreativeHalation creative;

        public RenderResult(
                String mode,
                int width,
                int height,
                int sourceWidth,
                int sourceHeight,
                int workingWidth,
                int workingHeight,
                String film,
                String effectivePrint,
                double[] areaMm,
                Double crystalCount,
                double elapsedMs
        ) {
            this(mode, width, height, sourceWidth, sourceHeight, workingWidth, workingHeight,
                    film, effectivePrint, areaMm, crystalCount, elapsedMs, null);
        }

        private RenderResult(String mode, int width, int height, int sourceWidth, int sourceHeight,
                             int workingWidth, int workingHeight, String film, String effectivePrint,
                             double[] areaMm, Double crystalCount, double elapsedMs, CreativeHalation creative) {
            this.creative = creative;
            this.mode = mode;
            this.width = width;
            this.height = height;
            this.sourceWidth = sourceWidth;
            this.sourceHeight = sourceHeight;
            this.workingWidth = workingWidth;
            this.workingHeight = workingHeight;
            this.film = film;
            this.effectivePrint = effectivePrint;
            this.areaMm = areaMm == null ? null : areaMm.clone();
            this.crystalCount = crystalCount;
            this.elapsedMs = elapsedMs;
        }

        public static RenderResult parseResponse(String rawJson) throws WireException {
            Map<String, Object> root = parseEnvelope(rawJson);
            try {
                return new RenderResult(
                        Json.reqString(root, "mode"),
                        Json.reqInt(root, "width"),
                        Json.reqInt(root, "height"),
                        Json.reqInt(root, "sourceWidth"),
                        Json.reqInt(root, "sourceHeight"),
                        Json.reqInt(root, "workingWidth"),
                        Json.reqInt(root, "workingHeight"),
                        Json.reqString(root, "film"),
                        Json.optString(root, "effectivePrint"),
                        Json.optDoubleArray(root, "areaMm"),
                        Json.optDouble(root, "crystalCount"),
                        Json.reqDouble(root, "elapsedMs"),
                        CreativeHalation.parse(root)
                );
            } catch (Json.JsonException e) {
                throw new WireException("invalid_render_result", e.getMessage());
            }
        }
    }
}
