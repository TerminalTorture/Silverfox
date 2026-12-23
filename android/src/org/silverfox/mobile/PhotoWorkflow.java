package org.silverfox.mobile;

import java.io.File;
import java.io.FileInputStream;
import java.io.IOException;
import java.io.OutputStream;
import java.util.ArrayList;
import java.util.List;
import java.util.concurrent.atomic.AtomicLong;
import java.util.zip.CRC32;
import java.util.zip.CheckedOutputStream;
import java.util.zip.ZipEntry;
import java.util.zip.ZipOutputStream;

/** Serialized by RenderController. */
final class PhotoWorkflow {
    static final int MAX_SELECTION = 64;
    enum Status { WAITING, WORKING, FAILED, CANCELLED, PREVIEW, READY, REDUCED }

    // Picker and worker tokens must never alias across selections.
    private static final AtomicLong IDS = new AtomicLong();

    boolean locked() { return batch() && (running || successes() > 0); }

    /** Owns only the two sampled comparison frames, never a Developed item. */
    static final class Comparison<T> {
        private long generation;
        boolean open, loading;
        T stock, selected;

        void clear() {
            generation++;
            open = loading = false;
            stock = selected = null;
        }

        long begin() {
            clear();
            open = loading = true;
            return generation;
        }

        boolean active(long id) { return loading && id == generation; }

        boolean finish(long id, T baseline, T choice) {
            if (!active(id)) return false;
            stock = baseline;
            selected = choice;
            loading = false;
            return true;
        }
    }

    static final class Item {
        final String name;
        final Status status;
        final File output, beforeFile;
        final WireModels.RenderResult result;
        final long outputBytes, checksum;
        final String detail;

        Item(String name, Status status, File output, String detail) {
            this(name, status, output, detail, null, null);
        }

        Item(String name, Status status, File output, String detail, File beforeFile,
             WireModels.RenderResult result) {
            this.beforeFile = beforeFile;
            this.result = result;
            this.outputBytes = output == null ? 0 : output.length();
            this.checksum = output == null ? -1 : checksum(output, outputBytes);
            this.name = name;
            this.status = status;
            this.output = output;
            this.detail = detail;
        }

        // Only computed for completed outputs, on the worker. Detect same-size damage too.
        private static long checksum(File file, long expected) {
            if (expected <= 0 || !file.isFile() || file.length() != expected) return -1;
            CRC32 crc = new CRC32();
            try (FileInputStream in = new FileInputStream(file)) {
                byte[] buffer = new byte[32768];
                while (expected > 0) {
                    int n = in.read(buffer, 0, (int) Math.min(expected, buffer.length));
                    if (n <= 0) return -1;
                    crc.update(buffer, 0, n);
                    expected -= n;
                }
                return in.read() == -1 ? crc.getValue() : -1;
            } catch (IOException e) {
                return -1;
            }
        }

        boolean available() {
            return checksum >= 0 && checksum == checksum(output, outputBytes);
        }

        void copyTo(OutputStream out) throws IOException {
            // Detect eviction or truncation even during the copy. The caller owns out.
            CRC32 copied = new CRC32();
            InputMedia.copyFileToStream(output, new CheckedOutputStream(out, copied));
            if (copied.getValue() != checksum) throw new IOException("Cached result changed during export");
        }
    }

    RenderSettings settings = RenderSettings.defaults();
    RenderSettings request;
    long generation = IDS.incrementAndGet();
    boolean running;
    private final List<Item> items = new ArrayList<>();

    List<Item> snapshot() { return new ArrayList<>(items); }
    boolean batch() { return items.size() > 1; }
    int successes() {
        int count = 0;
        for (Item item : items) if (item.output != null) count++;
        return count;
    }

    // Called on a new selection, an edit, or an explicit new run. The caller owns file cleanup.
    void reset(int count) {
        generation = IDS.incrementAndGet();
        request = null;
        running = false;
        items.clear();
        for (int i = 0; i < count; i++) items.add(new Item("", Status.WAITING, null, ""));
    }

    boolean edit(RenderSettings next) {
        boolean changed = !settings.equals(next);
        settings = next;
        if (changed) reset(items.size());
        return changed;
    }

    boolean previewReady() {
        return items.size() == 1 && items.get(0).status == Status.PREVIEW && request != null
                && request.equals(settings) && !running;
    }

    void cancelPreparation() { generation = IDS.incrementAndGet(); }

    boolean cachedSmaller() {
        return items.size() == 1 && items.get(0).status == Status.REDUCED && exportable(generation);
    }

    boolean completePhoto(long id, Item photo) {
        // Keep the last good JPEG until a different size finishes successfully.
        boolean replacing = !batch() && exportable(id) && items.get(0).status != photo.status;
        if (generation != id || (!previewReady() && !replacing) || photo.output == null
                || (photo.status != Status.READY && photo.status != Status.REDUCED)) return false;
        items.set(0, photo);
        return true;
    }

    boolean complete() {
        return previewReady() || (!items.isEmpty() && successes() == items.size());
    }

    long start(boolean retry) {
        if (running || items.isEmpty() || complete() || (!retry && successes() > 0)) throw new IllegalStateException();
        if (retry) {
            if (request == null) throw new IllegalStateException();
            generation = IDS.incrementAndGet();
            for (int i = 0; i < items.size(); i++) {
                Item item = items.get(i);
                if (item.output == null) items.set(i, new Item(item.name, Status.WAITING, null, ""));
            }
        } else {
            reset(items.size());
            request = settings;
        }
        running = true;
        return generation;
    }

    boolean active(long id) { return running && id == generation; }

    boolean record(long id, int index, Item item) {
        if (!active(id) || items.get(index).output != null) return false;
        if (item.status == Status.PREVIEW && (batch() || item.output != null)) return false;
        if (item.result != null && !WireModels.MODE_STATISTICAL.equals(item.result.mode)) return false;
        items.set(index, item);
        return true;
    }

    void finish(long id, boolean cancelled) {
        if (!active(id)) return;
        running = false;
        if (cancelled) {
            for (int i = 0; i < items.size(); i++) {
                Item item = items.get(i);
                if (item.status == Status.WAITING || item.status == Status.WORKING) {
                    items.set(i, new Item(item.name, Status.CANCELLED, null, ""));
                }
            }
        }
    }

    // Scan a snapshot outside the controller lock, then invalidate all losses together.
    static List<Integer> unavailable(List<Item> snapshot) {
        List<Integer> missing = new ArrayList<>();
        for (int index = 0; index < snapshot.size(); index++) {
            Item item = snapshot.get(index);
            if (item.output != null && !item.available()) missing.add(index);
        }
        return missing;
    }

    void missing(List<Integer> indices) {
        for (int index : indices) {
            Item old = items.get(index);
            items.set(index, new Item(old.name, Status.FAILED, null, "Cached result missing or damaged"));
        }
        if (!indices.isEmpty()) generation = IDS.incrementAndGet();
    }

    boolean exportable(long id) {
        return id == generation && !running && successes() > 0 && request.equals(settings);
    }

    static void writeAndClose(List<Item> items, RenderSettings request, OutputStream stream) throws IOException {
        if (items.size() > 1) {
            writeZip(items, request, stream); // ZipOutputStream also closes its destination.
        } else {
            try (OutputStream out = stream) {
                items.get(0).copyTo(out);
            }
        }
    }

    static void writeZip(List<Item> items, RenderSettings request, OutputStream stream) throws IOException {
        try (ZipOutputStream zip = new ZipOutputStream(stream)) {
            zip.setLevel(0);
            for (int i = 0; i < items.size(); i++) {
                Item item = items.get(i);
                if (item.output == null) continue;
                String name = InputMedia.suggestedExportFilename(item.name, request.filmId);
                if (item.status == Status.REDUCED) name = "smaller-" + name;
                zip.putNextEntry(new ZipEntry((i + 1) + "-" + name));
                item.copyTo(zip);
                zip.closeEntry();
            }
        }
    }
}
