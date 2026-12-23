package org.silverfox.mobile;

import android.content.ContentResolver;
import android.content.res.AssetFileDescriptor;
import android.database.Cursor;
import android.graphics.Bitmap;
import android.graphics.BitmapFactory;
import android.graphics.ColorSpace;
import android.graphics.Matrix;
import android.net.Uri;
import android.os.CancellationSignal;
import android.os.ParcelFileDescriptor;
import android.provider.OpenableColumns;

import java.io.File;
import java.io.FileOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;

/** Worker-only SAF operations. The staged original is read-only throughout its lifetime. */
final class PhotoFiles {
    private PhotoFiles() {}

    static InputMedia.StagedInput stage(ContentResolver resolver, Uri uri, File dir) throws IOException {
        if (!"content".equals(uri.getScheme())) throw new IOException("Expected a document URI");
        CancellationSignal signal = new CancellationSignal();
        return PhotoImport.stage(job -> {
            String name = null, mime = null;
            String[] columns = {OpenableColumns.DISPLAY_NAME, "mime_type"};
            try (Cursor cursor = resolver.query(uri, columns, null, null, null, signal)) {
                if (cursor != null && cursor.moveToFirst()) {
                    name = metadata(cursor, columns[0]);
                    mime = metadata(cursor, columns[1]);
                }
            } catch (RuntimeException ignored) {
                // Metadata is optional. Avoid getType(), which has no cancellation signal.
            }
            signal.throwIfCanceled();
            InputMedia.StagedInput input = null;
            try (AssetFileDescriptor fd = resolver.openAssetFileDescriptor(uri, "r", signal)) {
                if (fd == null) throw new IOException("Cannot open photo");
                job.track(fd);
                try (InputStream in = fd.createInputStream()) {
                    job.track(in);
                    input = InputMedia.stageToPrivateCache(in, dir, name, mime, -1);
                    return input;
                }
            } catch (IOException | RuntimeException e) {
                if (input != null) input.file.delete();
                throw e;
            }
        }, signal::cancel);
    }

    static String savedName(ContentResolver resolver, Uri uri) {
        return PhotoImport.optionalName(() -> {
            String[] columns = {OpenableColumns.DISPLAY_NAME};
            try (Cursor cursor = resolver.query(uri, columns, null, null, null)) {
                return cursor != null && cursor.moveToFirst() ? metadata(cursor, columns[0]) : null;
            }
        });
    }

    private static String metadata(Cursor cursor, String column) {
        int index = cursor.getColumnIndex(column);
        String value = index < 0 ? null : cursor.getString(index);
        return value != null && value.length() <= 256 ? value : null;
    }

    static PhotoPlan inspect(File file) throws WireModels.WireException {
        return new PhotoPlan(Native.inspectInput(file.getAbsolutePath()));
    }

    static Bitmap decode(File file, PhotoPlan plan, int sample) throws IOException {
        if (sample <= 0 || !plan.validSample(sample, (plan.orientedWidth() + sample - 1) / sample,
                (plan.orientedHeight() + sample - 1) / sample)) throw new IOException("Unsafe sample");
        // Android's TIFF support may decode an embedded JPEG. Only open the
        // independent, oriented sensor preview produced by our native decoder.
        if (plan.sensor != null) {
            if (sample != plan.beforeSample()) throw new IOException("Unexpected RAW display sample");
            File preview = File.createTempFile("before-", ".jpg", file.getParentFile());
            try {
                java.util.Map<String, Object> info = WireModels.parseEnvelope(
                        Native.sensorPreview(file.getPath(), preview.getPath()));
                int w = Json.reqInt(info, "width"), h = Json.reqInt(info, "height");
                if (!PhotoPlan.fits(w, h) || Math.max(w, h) > 1024) throw new IOException("Unsafe RAW preview");
                Bitmap result = BitmapFactory.decodeFile(preview.getPath());
                if (result == null || result.getWidth() != w || result.getHeight() != h)
                    throw new IOException("Invalid RAW preview");
                return result;
            } catch (WireModels.WireException e) {
                throw new IOException(e.getMessage(), e);
            } finally {
                preview.delete();
            }
        }
        String path = file.getAbsolutePath();
        BitmapFactory.Options opts = new BitmapFactory.Options();
        opts.inJustDecodeBounds = true;
        BitmapFactory.decodeFile(path, opts);
        if (opts.outWidth != plan.width || opts.outHeight != plan.height
                || !("image/jpeg".equals(opts.outMimeType) || "image/png".equals(opts.outMimeType))) {
            throw new IOException("Image headers disagree");
        }
        opts.inJustDecodeBounds = false;
        opts.inScaled = false;
        opts.inSampleSize = sample;
        opts.inPreferredColorSpace = ColorSpace.get(ColorSpace.Named.SRGB);
        Bitmap pixels = BitmapFactory.decodeFile(path, opts);
        if (pixels == null) throw new IOException("Cannot decode photo");
        Bitmap oriented = null;
        try {
            if (!PhotoPlan.fits(pixels.getWidth(), pixels.getHeight())
                    || pixels.getWidth() > (plan.width + opts.inSampleSize - 1) / opts.inSampleSize
                    || pixels.getHeight() > (plan.height + opts.inSampleSize - 1) / opts.inSampleSize) {
                throw new IOException("Decoder exceeded sample limits");
            }
            Matrix matrix = new Matrix();
            matrix.setValues(plan.matrix());
            oriented = Bitmap.createBitmap(pixels, 0, 0, pixels.getWidth(), pixels.getHeight(), matrix, false);
            if (!plan.validSample(sample, oriented.getWidth(), oriented.getHeight())) {
                if (oriented != pixels) oriented.recycle();
                oriented = null;
                throw new IOException("Unexpected sample dimensions");
            }
            return oriented;
        } finally {
            if (oriented != pixels) pixels.recycle();
        }
    }

    static File reduce(File original, PhotoPlan plan, int sample) throws IOException {
        File copy = File.createTempFile("sample-", ".jpg", original.getParentFile());
        boolean success = false;
        try {
            Bitmap pixels = decode(original, plan, sample);
            try (FileOutputStream out = new FileOutputStream(copy)) {
                if (!pixels.compress(Bitmap.CompressFormat.JPEG, 95, out)) throw new IOException("Sample failed");
            } finally {
                pixels.recycle();
            }
            success = true;
            return copy;
        } finally {
            if (!success) copy.delete();
        }
    }

    // Check the actual JPEG header without allocating the exported pixel grid.
    static void verifyOutput(File output, WireModels.RenderResult result) throws IOException {
        BitmapFactory.Options opts = new BitmapFactory.Options();
        opts.inJustDecodeBounds = true;
        BitmapFactory.decodeFile(output.getPath(), opts);
        if (opts.outWidth != result.width || opts.outHeight != result.height
                || !"image/jpeg".equals(opts.outMimeType)) throw new IOException("Invalid output size");
    }

    static Bitmap display(File output, WireModels.RenderResult result) throws IOException {
        verifyOutput(output, result);
        return displayVerified(output, result);
    }

    static Bitmap displayVerified(File output, WireModels.RenderResult result) throws IOException {
        BitmapFactory.Options opts = new BitmapFactory.Options();
        opts.inSampleSize = 1;
        while (Math.max(result.width, result.height) > 1536 * opts.inSampleSize) opts.inSampleSize *= 2;
        Bitmap after = BitmapFactory.decodeFile(output.getPath(), opts);
        if (after == null) throw new IOException("Cannot decode result");
        return after;
    }

    // Browsing a finished batch must not depend on the provider returning the same
    // bytes again. Keep small, already oriented previews on disk alongside the results.
    static File cachePreview(File dir, Bitmap bitmap) {
        File preview = null;
        try {
            preview = File.createTempFile("before-", ".jpg", dir);
            try (FileOutputStream out = new FileOutputStream(preview)) {
                if (!bitmap.compress(Bitmap.CompressFormat.JPEG, 92, out)) throw new IOException();
            }
            return preview;
        } catch (IOException | RuntimeException e) {
            if (preview != null) preview.delete();
            return null; // Low cache space should not prevent exporting a completed image.
        }
    }

    // ACTION_CREATE_DOCUMENT supplies a fresh document. Never truncate an existing file,
    // including when a provider returns a previous, partially written destination on retry.
    static OutputStream createEmpty(ContentResolver resolver, Uri uri) throws IOException {
        if (!"content".equals(uri.getScheme())) throw new IOException("Expected a new document");
        ParcelFileDescriptor fd = resolver.openFileDescriptor(uri, "rw");
        if (fd == null) throw new IOException("Cannot open destination");
        if (fd.getStatSize() != 0) {
            fd.close();
            throw new IOException("Choose a new, empty file on local storage");
        }
        return new ParcelFileDescriptor.AutoCloseOutputStream(fd);
    }
}
