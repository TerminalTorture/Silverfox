package org.silverfox.mobile;

import java.io.File;
import java.io.IOException;

/** Worker-only bridge shared by single saves, batch renders and host regression tests. */
final class PhotoRender {
    private PhotoRender() {}

    interface Sampler {
        File reduce(File original, PhotoPlan header, int factor) throws IOException;
    }

    // A full photo always starts from the pristine input, including when consent
    // permits sampling. A preview is never an input to this API.
    static WireModels.RenderResult render(String profiles, File original, File output,
            RenderSettings settings, PhotoPlan plan, boolean photo, int factor,
            Sampler sampler, Native.Progress progress) throws IOException, WireModels.WireException {
        int expected = photo ? plan.exportSample(factor > 1) : plan.previewSample();
        if (factor != expected) throw new IOException("Invalid render plan");
        if (original.getCanonicalFile().equals(output.getCanonicalFile()))
            throw new IOException("Output must differ from original");
        File source = original;
        try {
            boolean reduceBitmap = factor > 1 && plan.sensor == null;
            boolean smallerRaw = photo && factor > 1 && plan.sensor != null;
            if (reduceBitmap) source = sampler.reduce(original, plan, factor);
            PhotoPlan actual = !reduceBitmap ? plan : new PhotoPlan(Native.inspectInput(source.getPath()));
            if (reduceBitmap && (actual.orientation != 1 || actual.sensor != null
                    || !plan.validSample(factor, actual.orientedWidth(), actual.orientedHeight())))
                throw new IOException("Invalid source sample");
            String raw = Native.renderWithProgress(profiles, source.getPath(), output.getPath(),
                    settings.toWireRequest().toJson(photo, smallerRaw), progress);
            WireModels.RenderResult result = WireModels.RenderResult.parseResponse(raw);
            if (!WireModels.MODE_STATISTICAL.equals(result.mode) || !settings.filmId.equals(result.film)
                    || !java.util.Objects.equals(settings.creative, result.creative)
                    || (smallerRaw ? !plan.validSample(factor, result.sourceWidth, result.sourceHeight)
                        : result.sourceWidth != actual.orientedWidth() || result.sourceHeight != actual.orientedHeight())
                    || (!photo && Math.max(result.width, result.height) > 1024)
                    || (photo && (result.width != result.sourceWidth || result.height != result.sourceHeight
                        || result.workingWidth != result.width || result.workingHeight != result.height))
                    || output.length() == 0) throw new IOException("Invalid render result");
            return result;
        } finally {
            if (!original.equals(source)) source.delete();
        }
    }
}
