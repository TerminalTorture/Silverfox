package org.silverfox.mobile;

import java.util.Locale;

/**
 * English copy for the Android app and Java host preview.
 */
public final class Strings {

    // Header & top actions
    public final String appName = "Silverfox";
    public final String openPhoto = "Choose photo";
    public final String savePhoto = "Save";
    public final String aboutSources = "Sources & About";
    public final String darkMode = "Dark mode";
    public final String lightMode = "Light mode";
    public final String resetRealFilm = "Back to the real film";
    public final String cancel = "Cancel";
    public final String retry = "Retry";
    public final String close = "Close";

    // Empty state & status
    public final String emptyTitle = "Your photo, on film";
    private static final String RAW_FORMATS = "supported Bayer DNG, ARW, NEF and PEF layouts.";
    public final String emptyBody = "JPEG or opaque PNG up to 64 MiB / 64 MP.\n"
            + "RAW up to 96 MiB / 32 MP for " + RAW_FORMATS;
    public final String noPhoto = "No photo";
    public final String loadingProfiles = "Verifying film data…";
    public final String loadingPhoto = "Reading photo…";
    public final String developingStatistical = "Developing photo…";
    public final String savingPhoto = "Preparing to save…";
    public final String renderCancelled = "Cancelled.";
    public final String savedPrefix = "Saved: ";
    public final String saveFailed = "The file could not be saved";
    public final String noResultToSave = "Develop a photo first.";

    // Physical section headings
    public final String sectionCamera = "Camera";
    public final String sectionFilm = "Film";
    public final String sectionPrint = "Print";

    // Controls: real term + plain explanation
    public final String exposureLabel = "Exposure";
    public final String exposureHelp = "Light reaching the film. One stop is double.";
    public final String filmStockLabel = "Film stock";
    public final String filmStockHelp = "Physical emulsion profile: spectral sensitivity, curves, dyes, and grain.";
    public final String developmentLabel = "Development";
    public final String developmentHelp = "The maker's own curves. Pushing adds contrast and grain.";
    public final String grainLabel = "Grain";
    public final String grainHelp = "The crystals that form the picture. 1.0 is the real film.";
    public final String seedLabel = "Grain sample";
    public final String seedHelp = "Changes the seed for your next render.";
    public final String nextSeed = "New sample";
    public final String printLabel = "Print on";
    public final String printHelp = "The paper, print film or scanner that receives the negative.";
    public final String gradeLabel = "Paper grade";
    public final String gradeHelp = "Contrast of the paper. 2 is normal, 5 is the hardest.";
    public final String slideNoPrint = "Slide film is looked at directly, so there is nothing to print.";

    // Film groups & badges
    public final String[] groups = new String[]{"All", "Colour", "Cinema", "Slide", "B&W"};
    public final String measured = "measured";
    public final String estimated = "estimated";

    // Validation & errors
    public final String errRawNotSupported = "Unsupported RAW or TIFF. Try " + RAW_FORMATS;
    public final String errFormatNotSupported = "Choose JPEG, opaque PNG or a supported camera RAW.";
    public final String errFileTooLarge = "Input exceeds the file size or image dimension limit.";
    public final String errReadFailed = "This file could not be opened.";
    public final String errPickerUnavailable = "No system file picker is available on this device.";
    public final String errNoProfiles = "Film profiles could not be verified or loaded.";
    public final String errDecodeOutput = "The rendered image could not be decoded.";

    // About / Sources dialog
    public final String aboutTitle = "Sources & Licenses";
    public final String aboutOfflineNote = "Silverfox runs completely offline with no network, camera, or broad storage permissions. Photos are opened and saved only through Android's system document picker.";
    public final String aboutFilmSources = "Current film profile sources";
    public final String aboutPrintSources = "Current print profile sources";
    public final String aboutLicensesTitle = "Data & libraries (LICENSES.md)";
    public final String aboutChangelogTitle = "Profile modifications (CHANGELOG.txt)";
    public final String aboutSpektrafilmTitle = "spektrafilm CC BY-SA 4.0 license";
    public final String previewAltStatistical = "The photo developed on the chosen film.";
    public static final Strings EN = new Strings();
    private Strings() {}

    public String shortDevelopment(String devName) {
        if (devName == null) {
            return "";
        }
        return devName.replace("Push to EI ", "EI ").replace("Pull to EI ", "EI ");
    }

    public String shortGrade(String gradeName) {
        if (gradeName == null) {
            return "";
        }
        return gradeName.replace("Grade ", "").trim();
    }

    public static String formatSignedEv(double ev) {
        double rounded = Math.round(ev * 10.0) / 10.0;
        if (Math.abs(rounded) < 0.05) {
            return "0.0 EV";
        }
        String sign = rounded < 0 ? "−" : "+";
        return String.format(Locale.US, "%s%.1f EV", sign, Double.valueOf(Math.abs(rounded)));
    }

    public static String formatGrain(double grain) {
        return String.format(Locale.US, "%.1f", Double.valueOf(grain));
    }

    public String formatRenderSummary(WireModels.RenderResult r, WireModels.Catalog catalog) {
        return formatRenderSummary(r, catalog, true);
    }

    String formatRenderSummary(WireModels.RenderResult r, WireModels.Catalog catalog, boolean showSource) {
        StringBuilder sb = new StringBuilder();
        sb.append(r.width).append("×").append(r.height).append(" px");
        if (showSource && r.sourceWidth > 0 && r.sourceHeight > 0
                && (r.sourceWidth != r.width || r.sourceHeight != r.height)) {
            sb.append(" (from ")
                    .append(r.sourceWidth).append("×").append(r.sourceHeight).append(")");
        }
        if (r.creative != null) sb.append(" · ").append(creativeSummary(r.creative));
        if (r.effectivePrint != null && catalog != null) {
            WireModels.PrintInfo p = catalog.findPrint(r.effectivePrint);
            if (p != null) {
                sb.append(" · ").append(p.fullDisplayName());
            }
        }
        sb.append(String.format(Locale.US, " · %.0f ms", Double.valueOf(r.elapsedMs)));
        return sb.toString();
    }

    String review() { return "Review results"; }
    String saved(String name) {
        return name == null ? "Saved" : savedPrefix + name;
    }
    String workflow(boolean batch, String saveLabel) {
        String steps = process(batch) + " → " + saveLabel + " → choose a folder and tap Save in Android’s picker.";
        if (batch) return steps + "\nThe ZIP includes only successfully developed JPEGs.";
        return openPhoto + " → " + steps + "\nDevelop shows a preview. It doesn’t save a file.";
    }
    String sizeChoice() { return "Choose export size"; }
    String maximum() { return "Maximum (original)"; }
    String smallerBatch() { return "Smaller copies (≤ ½, up to 4096 px)"; }
    String cacheLost() {
        return "A cached result is missing or damaged. Tap Retry remaining to render it again.";
    }
    String sampleInfo() { return "What does New sample change?"; }
    String sampleExplanation() {
        return "New sample changes only the seed. Film, settings and grain strength stay the same. Tap Develop to see a new grain pattern. At zero strength or without grain data, the photo stays the same.";
    }
    String saveAction(boolean batch) { return batch ? "Save Photos ZIP" : "Save Full Resolution"; }
    String exportSize(String dimensions) {
        return "Maximum export " + dimensions + " px";
    }
    String previewSize(String dimensions, WireModels.RenderResult export) {
        String size = exportSize(dimensions);
        if (export != null) size += " · Prepared " + export.width + "×" + export.height;
        return size + " · Preview ";
    }
    public String photoFormats() { return "JPEG · PNG · RAW"; }
    String allFiles() { return "All files (if RAW is missing)"; }
    String sensorPreview(String format) { return format + " sensor preview"; }
    String halation() { return "Halation"; }
    String resetHalation() { return "Reset to 1×"; }
    String halationHelp() {
        return "0× off · 1× stock · up to 5×. Glow around bright areas varies with the film and scene.";
    }
    String creative() { return "Creative Halation"; }
    String creativeSummary(WireModels.CreativeHalation effect) {
        return creative() + " " + strengthValue(effect.strength) + " · " + spreadValue(effect.spread);
    }
    String creativeHelp() {
        return "Develop only. This artistic glow goes beyond the film profile. Strength adds light to the setting above. Spread sets its reach on film. Tap a value to reset.";
    }
    String strength() { return "Strength"; }
    String spread() { return "Spread"; }
    String strengthValue(double percent) {
        return String.format(Locale.US, "%.0f%%", percent) + (percent == 100 ? " · Strong" : "");
    }
    String spreadValue(double mm) { return String.format(Locale.US, "%.2f mm", mm); }
    String resetCreative(String value) { return "Reset to " + value; }
    String comparisonAction(boolean open) {
        if (open) return "Close halation preview";
        return "Halation preview";
    }
    String comparisonLabel(String value, boolean loading, boolean failed) {
        if (loading) return "Preparing halation preview…";
        if (failed) return "Comparison unavailable. Close and retry.";
        return value + " preview · Hold for 1× stock. Pinch to zoom.";
    }
    String previousDevelop() { return "Previous Develop. Develop again to save your changes."; }
    String original() { return "Original preview"; }
    String holdBefore() { return "Hold to compare. Pinch to zoom."; }
    String process(boolean batch) { return batch ? "Develop batch" : "Develop photo"; }
    String renderingPhoto() { return "Developing from the original…"; }
    String smallerPhoto() { return "Save Smaller Photo"; }
    String retryRemaining() { return "Retry remaining"; }
    String editBatch() { return "Edit batch"; }
    String discard() { return "Discard results"; }
    String discardQuestion() {
        return "Discard cached photos? Save the photo ZIP first to keep successful JPEGs. Originals and saved files stay unchanged.";
    }
    String selection(int count) { return count + " photos selected"; }
    String selectionLimit() {
        return "Select up to 64 photos at a time.";
    }
    String batchSummary(java.util.List<PhotoWorkflow.Item> items, int successes) {
        StringBuilder text = new StringBuilder();
        text.append(successes).append(" / ").append(items.size()).append(" ready");
        for (int i = 0; i < items.size(); i++) {
            PhotoWorkflow.Item item = items.get(i);
            text.append('\n').append(i + 1).append(". ");
            if (item.name != null && !item.name.isEmpty()) text.append(item.name).append(" · ");
            switch (item.status) {
                case WORKING:
                    text.append("Processing…");
                    if (!item.detail.isEmpty()) text.append(" · ").append(item.detail);
                    break;
                case FAILED: text.append("Failed · ").append(item.detail); break;
                case CANCELLED: text.append("Cancelled"); break;
                case READY: text.append("Ready"); break;
                case REDUCED: text.append("Ready · reduced"); break;
                default: text.append("Waiting");
            }
            if (item.result != null) text.append(" · ").append(item.result.width).append("×").append(item.result.height);
        }
        return text.toString();
    }
}
