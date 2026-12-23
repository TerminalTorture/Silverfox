package org.silverfox.mobile;

/**
 * Production JNI bridge to {@code libsilverfox_mobile.so}.
 *
 * <p>No mock or fallback runtime exists here; the native library must be present on
 * {@code java.library.path} (host JVM) or packaged under {@code lib/arm64-v8a/} (Android).
 */
public final class Native {
    static {
        System.loadLibrary("silverfox_mobile");
    }

    private Native() {
    }

    public static native String catalog(String profilesDir);

    public static native String inspectInput(String inputPath);
    public static native String sensorPreview(String inputPath, String outputPath);

    /** Called serially from native pool threads during the crystal dye computation. */
    public interface Progress {
        void onProgress(double fraction);
    }

    public static native String renderWithProgress(
            String profilesDir, String inputPath, String outputPath, String requestJson,
            Progress progress
    );

    public static native String render(
            String profilesDir,
            String inputPath,
            String outputPath,
            String requestJson
    );
}
