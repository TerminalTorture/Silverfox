package org.silverfox.mobile;

import java.util.Objects;

final class RenderSettings {
    public final String filmId;
    public final int development;
    public final double ev;
    public final double grain, halation;
    final WireModels.CreativeHalation creative;
    final WireModels.BlackMist blackMist;
    public final String printId;
    public final int grade;
    public final int seed;

    public RenderSettings(
            String filmId,
            int development,
            double ev,
            double grain,
            String printId,
            int grade,
            int seed
    ) {
        this(filmId, development, ev, grain, printId, grade, seed, 1.0);
    }

    RenderSettings(String filmId, int development, double ev, double grain,
                   String printId, int grade, int seed, double halation) {
        this(filmId, development, ev, grain, printId, grade, seed, halation, null);
    }

    RenderSettings(String filmId, int development, double ev, double grain,
                   String printId, int grade, int seed, double halation, WireModels.CreativeHalation creative) {
        this(filmId, development, ev, grain, printId, grade, seed, halation, creative, WireModels.BlackMist.OFF);
    }

    RenderSettings(String filmId, int development, double ev, double grain,
                   String printId, int grade, int seed, double halation, WireModels.CreativeHalation creative,
                   WireModels.BlackMist blackMist) {
        this.blackMist = blackMist != null ? blackMist : WireModels.BlackMist.OFF;
        this.creative = creative;
        this.halation = clamp(halation, 0, 5, 1);
        this.filmId = (filmId == null || filmId.isEmpty()) ? WireModels.DEFAULT_FILM_ID : filmId;
        this.development = Math.max(0, development);
        this.ev = clamp(ev, WireModels.MIN_EV, WireModels.MAX_EV, WireModels.DEFAULT_EV);
        this.grain = clamp(grain, WireModels.MIN_GRAIN, WireModels.MAX_GRAIN, WireModels.DEFAULT_GRAIN);
        this.printId = (printId == null || printId.isEmpty()) ? null : printId;
        this.grade = Math.max(0, grade);
        this.seed = WireModels.normalizeSeed(seed);
    }

    public static RenderSettings defaults() {
        return new RenderSettings(
                WireModels.DEFAULT_FILM_ID,
                0,
                WireModels.DEFAULT_EV,
                WireModels.DEFAULT_GRAIN,
                null,
                0,
                WireModels.DEFAULT_SEED
        );
    }

    RenderSettings withBlackMist(WireModels.BlackMist level) {
        return new RenderSettings(filmId, development, ev, grain, printId, grade, seed, halation, creative, level);
    }

    RenderSettings withHalation(double value) {
        return new RenderSettings(filmId, development, ev, grain, printId, grade, seed, value, creative, blackMist);
    }

    RenderSettings withCreative(WireModels.CreativeHalation effect) {
        return new RenderSettings(filmId, development, ev, grain, printId, grade, seed, halation, effect, blackMist);
    }

    RenderSettings stockComparison() {
        return withHalation(1).withCreative(null);
    }

    RenderSettings newSample() {
        int next = seed == Integer.MAX_VALUE || seed == -1 ? 1 : seed + 1;
        return new RenderSettings(filmId, development, ev, grain, printId, grade, next, halation, creative, blackMist);
    }

    public RenderSettings normalizeForCatalog(WireModels.Catalog catalog) {
        if (catalog == null || catalog.films.isEmpty()) {
            return this;
        }
        WireModels.FilmInfo film = catalog.findFilm(filmId);
        if (film == null) {
            film = catalog.defaultFilm();
        }
        int dev = (development >= 0 && development < film.developments.size()) ? development : 0;
        String resolvedPrint = catalog.resolvePrintForFilm(film, printId);
        int resolvedGrade = 0;
        if (resolvedPrint != null) {
            WireModels.PrintInfo print = catalog.findPrint(resolvedPrint);
            if (print != null && grade >= 0 && grade < print.grades.size()) {
                resolvedGrade = grade;
            }
        }
        return new RenderSettings(film.id, dev, ev, grain, resolvedPrint, resolvedGrade, seed, halation, creative, blackMist);
    }

    public WireModels.RenderRequest toWireRequest() {
        return new WireModels.RenderRequest(WireModels.MODE_STATISTICAL, filmId, development, ev, grain, printId, grade, seed, halation, creative, blackMist);
    }

    private static double clamp(double v, double lo, double hi, double def) {
        if (!Double.isFinite(v)) {
            return def;
        }
        if (v < lo) {
            return lo;
        }
        if (v > hi) {
            return hi;
        }
        return v == 0.0 ? 0.0 : v;
    }

    @Override
    public boolean equals(Object obj) {
        if (this == obj) {
            return true;
        }
        if (!(obj instanceof RenderSettings)) {
            return false;
        }
        RenderSettings other = (RenderSettings) obj;
        return development == other.development
                && Double.compare(ev, other.ev) == 0
                && Double.compare(grain, other.grain) == 0
                && Double.compare(halation, other.halation) == 0
                && blackMist == other.blackMist
                && Objects.equals(creative, other.creative)
                && grade == other.grade
                && seed == other.seed
                && Objects.equals(filmId, other.filmId)
                && Objects.equals(printId, other.printId);
    }

    @Override
    public int hashCode() {
        return Objects.hash(
                filmId,
                Integer.valueOf(development),
                Double.valueOf(ev),
                Double.valueOf(grain),
                Double.valueOf(halation),
                creative,
                blackMist,
                printId,
                Integer.valueOf(grade),
                Integer.valueOf(seed)
        );
    }
}
