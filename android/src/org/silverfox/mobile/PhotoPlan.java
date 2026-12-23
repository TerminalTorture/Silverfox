package org.silverfox.mobile;

import java.util.Map;

/** Header-only decisions shared by the Android decoder and synthetic host tests. */
final class PhotoPlan {
    final String sensor;
    final int width, height, orientation;

    PhotoPlan(String header) throws WireModels.WireException {
        Map<String, Object> fields = WireModels.parseEnvelope(header);
        sensor = fields.containsKey("sensor") ? Json.reqString(fields, "sensor") : null;
        if (sensor != null && !sensor.matches("[A-Z0-9]{2,8}"))
            throw new WireModels.WireException("bad_header", "Unknown sensor type");
        width = Json.reqInt(fields, "width");
        height = Json.reqInt(fields, "height");
        orientation = Json.reqInt(fields, "orientation");
        if (!fits(width, height) || orientation < 1 || orientation > 8
                || Json.reqBoolean(fields, "oversized")) {
            throw new WireModels.WireException("bad_header", "Invalid image dimensions or orientation");
        }
    }

    static boolean fits(int w, int h) {
        return w > 0 && h > 0 && w <= 16384 && h <= 16384 && (long) w * h <= 64_000_000L;
    }

    int orientedWidth() { return orientation >= 5 ? height : width; }
    int orientedHeight() { return orientation >= 5 ? width : height; }

    // Supply at least 1024 pixels to the native resizer whenever the source has them.
    int previewSample() { return sampleToFit(2048); }
    int beforeSample() { return sampleToFit(1536); }

    private int sampleToFit(int edge) {
        int n = 1;
        while (Math.max(width, height) > edge * n) n *= 2;
        return n;
    }

    // Only an explicit smaller choice authorizes sampling. Halve each axis
    // at least once, and keep the fallback within a 4096 px long edge.
    int exportSample(boolean smaller) {
        if (!smaller || Math.max(width, height) == 1) return 1;
        return Math.max(2, sampleToFit(4096));
    }

    // BitmapFactory can round odd sampled axes either way. Exact on the
    // original path, an upper bound only when rounding is actually possible.
    String dimensions(int n) {
        String bound = sensor != null || width % n == 0 && height % n == 0 ? "" : "≤ ";
        return bound + ((orientedWidth() + n - 1) / n) + " × " + ((orientedHeight() + n - 1) / n);
    }

    boolean validSample(int n, int w, int h) {
        return n >= 1 && n <= 16384 && (n & (n - 1)) == 0 && fits(w, h)
                && w >= orientedWidth() / n && w <= (orientedWidth() + n - 1) / n
                && h >= orientedHeight() / n && h <= (orientedHeight() + n - 1) / n;
    }

    // Orthogonal EXIF transforms, including mirrored transpose (5) and transverse (7).
    float[] matrix() {
        int[][] axes = {{1,0,0,1}, {-1,0,0,1}, {-1,0,0,-1}, {1,0,0,-1},
                        {0,1,1,0}, {0,-1,1,0}, {0,-1,-1,0}, {0,1,-1,0}};
        int[] a = axes[orientation - 1];
        return new float[]{a[0], a[1], 0, a[2], a[3], 0, 0, 0, 1};
    }
}
