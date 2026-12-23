package org.silverfox.mobile;

import android.content.Context;
import android.graphics.Bitmap;
import android.graphics.BitmapFactory;
import android.net.Uri;
import android.os.Handler;
import android.os.Looper;

import java.io.File;
import java.io.IOException;
import java.util.ArrayList;
import java.util.Collections;
import java.util.List;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;
import java.util.concurrent.Future;

import org.silverfox.mobile.PhotoWorkflow.Item;
import org.silverfox.mobile.PhotoWorkflow.Status;

/**
 * Retained across rotation. All transitions (including native callbacks) synchronize on this
 * controller. Provider reads are isolated from the serial render worker. Retains one sampled before/after pair.
 */
public final class RenderController {
    static final long NO_GENERATION = 0L;
    enum BusyState { IDLE, LOADING_PROFILES, IMPORTING_PHOTO, REVIEWING, RENDERING_STATISTICAL, PREPARING_PHOTO, SAVING }
    enum ErrorCategory { ASSETS_OR_CATALOG, INPUT_RAW_UNSUPPORTED, INPUT_FORMAT_UNSUPPORTED,
        INPUT_TOO_LARGE, INPUT_IO, CACHE_LOST, RENDER_FAILED, SAVE_FAILED }
    enum NoticeKind { NONE, CANCELLED, SAVED }

    static final class ErrorState {
        final ErrorCategory category;
        final String code, detail;
        final boolean retryable;

        ErrorState(ErrorCategory category, Throwable cause, boolean retryable) {
            this.category = category;
            this.code = cause instanceof WireModels.WireException ? ((WireModels.WireException) cause).code : "";
            this.detail = detail(cause);
            this.retryable = retryable;
        }
    }

    static final class RenderedOutput {
        final Bitmap bitmap, before;
        final WireModels.RenderResult result;
        final String name;

        RenderedOutput(Bitmap bitmap, Bitmap before, WireModels.RenderResult result, String name) {
            this.before = before;
            this.bitmap = bitmap;
            this.result = result;
            this.name = name;
        }
    }

    static final class ExportTarget {
        final long generation;
        final String filename;
        final boolean zip;

        ExportTarget(PhotoWorkflow run, String source) {
            generation = run.generation;
            zip = run.batch();
            filename = zip ? "Silverfox.zip"
                    : (run.snapshot().get(0).status == Status.REDUCED ? "smaller-" : "")
                    + InputMedia.suggestedExportFilename(source, run.request.filmId);
        }
    }

    static final class UiSnapshot {
        final ProfileAssets.AssetBundle assets;
        final WireModels.Catalog catalog;
        final File inputFile;
        final Bitmap before;
        final String sourceDisplayName;
        final RenderSettings settings;
        final RenderedOutput rendered;
        final Bitmap stock, selected;
        final boolean comparing, comparingBusy, previousPhoto;
        final long currentGeneration;
        final boolean canChoose, canSave, batch, locked, complete, chooseSize;
        final int successes;
        final List<Item> items;
        final BusyState busy;
        final ErrorState error;
        final NoticeKind noticeKind;
        final String savedName;
        final PhotoPlan plan;
        final int workingIndex, exportFactor;
        final RenderSettings request;

        UiSnapshot(RenderController c) {
            assets = c.assets;
            catalog = c.catalog;
            inputFile = c.inputFile;
            sourceDisplayName = c.sourceDisplayName;
            rendered = c.rendered;
            previousPhoto = rendered != null && c.previousPhoto;
            stock = c.comparison.stock;
            selected = c.comparison.selected;
            comparing = c.comparison.open;
            comparingBusy = c.comparison.loading;
            before = rendered == null ? c.before : rendered.before;
            settings = c.run.settings;
            request = c.run.request;
            currentGeneration = c.run.generation;
            canChoose = c.canChoose();
            canSave = c.canSave(currentGeneration);
            items = c.run.snapshot();
            batch = c.run.batch();
            successes = c.run.successes();
            locked = c.run.locked();
            complete = c.run.complete();
            workingIndex = c.workingIndex;
            exportFactor = c.exportFactor;
            busy = c.busy;
            error = c.currentError();
            noticeKind = c.notice;
            savedName = c.savedName;
            plan = c.plan;
            chooseSize = !batch && plan != null && plan.exportSample(true) > 1;
        }

        boolean isRendering() {
            return busy == BusyState.PREPARING_PHOTO || busy == BusyState.RENDERING_STATISTICAL;
        }
    }

    interface Listener { void onSnapshot(UiSnapshot snapshot); }

    private final Context context;
    private final File dir;
    private final Handler main = new Handler(Looper.getMainLooper());
    private final ExecutorService worker = Executors.newSingleThreadExecutor();
    private final PhotoWorkflow run = new PhotoWorkflow();
    private RenderedOutput rendered;
    private ErrorState renderFailure;
    private int workingIndex, exportFactor;
    private List<Uri> sources = Collections.emptyList();
    private List<Uri> pendingSelection;
    private ProfileAssets.AssetBundle assets;
    private WireModels.Catalog catalog;
    private Listener listener;
    private BusyState busy = BusyState.IDLE;
    private ErrorState error;
    private NoticeKind notice = NoticeKind.NONE;
    private String sourceDisplayName, savedName;
    private File inputFile;
    private PhotoPlan plan;
    private Bitmap before;
    private Future<?> task;
    private final PhotoWorkflow.Comparison<Bitmap> comparison = new PhotoWorkflow.Comparison<>();
    private Runnable delayedComparison, delayedPreview;
    private boolean previousPhoto;
    private boolean closed, posted;
    private long pendingSave;
    private ExportTarget readyPicker;

    RenderController(Context context) {
        this.context = context.getApplicationContext();
        dir = new File(this.context.getCacheDir(), "silverfox_work");
    }

    synchronized void attach(Listener l) {
        listener = l;
        l.onSnapshot(snapshot());
    }

    synchronized void detach(Listener l) {
        if (listener == l) listener = null;
    }

    synchronized UiSnapshot snapshot() { return new UiSnapshot(this); }

    // Coalesce updates and read current state at delivery time. Never queue whole bitmaps.
    private void publish() {
        if (posted || closed) return;
        posted = true;
        main.post(() -> {
            synchronized (RenderController.this) {
                posted = false;
                if (listener != null) listener.onSnapshot(snapshot());
            }
        });
    }

    private ErrorState currentError() {
        return error != null || busy != BusyState.IDLE ? error : renderFailure;
    }

    private void clearComparison() {
        if (delayedComparison != null) main.removeCallbacks(delayedComparison);
        delayedComparison = null;
        comparison.clear();
    }

    synchronized void toggleComparison() {
        if (comparison.open) clearComparison();
        else scheduleComparison();
        publish();
    }

    private void scheduleComparison() {
        if (closed || busy != BusyState.IDLE || pendingSave != 0
                || inputFile == null || plan == null || run.batch()) return;
        clearComparison();
        long id = comparison.begin();
        RenderSettings settings = run.settings;
        File source = inputFile;
        PhotoPlan header = plan;
        delayedComparison = () -> {
            synchronized (this) {
                if (!comparison.active(id)) return;
                worker.execute(() -> compare(id, settings, source, header));
            }
        };
        main.postDelayed(delayedComparison, 320);
    }

    private void compare(long id, RenderSettings settings, File source, PhotoPlan header) {
        synchronized (this) { if (!comparison.active(id)) return; }
        try {
            RenderSettings baseline = settings.stockComparison();
            Bitmap stock = comparisonFrame(baseline, source, header);
            synchronized (this) { if (!comparison.active(id)) return; }
            Bitmap selected = settings.equals(baseline) ? stock : comparisonFrame(settings, source, header);
            synchronized (this) {
                if (comparison.finish(id, stock, selected)) publish();
            }
        } catch (Throwable failure) {
            synchronized (this) {
                if (comparison.finish(id, null, null)) publish();
            }
        }
    }

    private Bitmap comparisonFrame(RenderSettings settings, File source, PhotoPlan header)
            throws IOException, WireModels.WireException {
        File output = File.createTempFile("render-", ".jpg", dir);
        try {
            WireModels.RenderResult result = PhotoRender.render(assets.profilesDir.getPath(),
                    source, output, settings, header, false, header.previewSample(), PhotoFiles::reduce, null);
            return PhotoFiles.display(output, result);
        } finally {
            output.delete();
        }
    }

    // A single photo uses the same generation-guarded Develop path for live
    // previews and explicit retries. Batch work and exports stay opt-in.
    private void schedulePreview() {
        if (inputFile == null || run.batch()) return;
        if (delayedPreview != null) main.removeCallbacks(delayedPreview);
        long generation = run.generation;
        delayedPreview = () -> process(generation, false, false);
        main.postDelayed(delayedPreview, 320);
    }

    private void begin(BusyState state) {
        if (delayedPreview != null) main.removeCallbacks(delayedPreview);
        delayedPreview = null;
        clearComparison();
        busy = state;
        error = null;
        renderFailure = null;
        notice = NoticeKind.NONE;
        savedName = null;
        publish();
    }

    synchronized void restorePersistedInputIfPresent(String path, String name, RenderSettings settings) {
        run.edit(settings);
        if (path != null) {
            File file = new File(path);
            if (dir.equals(file.getParentFile()) && file.getName().startsWith("input-") && file.isFile()) {
                inputFile = file;
                sourceDisplayName = name;
                run.reset(1);
            }
        }
    }

    synchronized void bootstrapIfNeeded() {
        if (closed || assets != null || busy != BusyState.IDLE) return;
        begin(BusyState.LOADING_PROFILES);
        worker.execute(() -> {
            try {
                InputMedia.sweepOldScratch(dir);
                ProfileAssets.AssetBundle bundle = ProfileAssets.ensureVerifiedAssets(context);
                WireModels.Catalog parsed = WireModels.Catalog.parseResponse(
                        Native.catalog(bundle.profilesDir.getAbsolutePath()));
                if (parsed.films.isEmpty()) throw new IOException("Empty catalog");
                synchronized (this) {
                    if (closed) return;
                    assets = bundle;
                    catalog = parsed;
                    run.edit(run.settings.normalizeForCatalog(parsed));
                    busy = BusyState.IDLE;
                    if (pendingSelection != null) {
                        List<Uri> selection = pendingSelection;
                        pendingSelection = null;
                        select(selection);
                    } else if (inputFile != null) {
                        loadSingle(inputFile);
                    }
                    publish();
                }
            } catch (Throwable e) {
                synchronized (this) {
                    busy = BusyState.IDLE;
                    error = new ErrorState(ErrorCategory.ASSETS_OR_CATALOG, e, true);
                    publish();
                }
            }
        });
    }

    private void clean(List<Item> items, File file) {
        worker.execute(() -> {
            if (file != null) file.delete();
            for (Item item : items) {
                if (item.output != null) item.output.delete();
                if (item.beforeFile != null) item.beforeFile.delete();
            }
        });
    }

    private boolean selectionBlocked() {
        return closed || busy == BusyState.PREPARING_PHOTO || busy == BusyState.SAVING || pendingSave != 0;
    }

    synchronized boolean canChoose() {
        return catalog != null && !selectionBlocked();
    }

    synchronized void select(List<Uri> uris) {
        if (selectionBlocked()
                || uris.isEmpty() || uris.size() > PhotoWorkflow.MAX_SELECTION) return;
        if (catalog == null) {
            // ACTION_OPEN_DOCUMENT can return before a recreated Activity finishes bootstrap.
            // Keep only this task's temporary grants, including across catalog retries.
            pendingSelection = new ArrayList<>(uris);
            return;
        }
        if (task != null) task.cancel(true);
        clean(run.snapshot(), inputFile);
        inputFile = null;
        sourceDisplayName = null;
        previousPhoto = false;
        rendered = null;
        renderFailure = null;
        before = null;
        plan = null;
        sources = new ArrayList<>(uris);
        run.reset(uris.size());
        begin(BusyState.IDLE);
        if (!run.batch()) loadSingle(null);
    }

    private void loadSingle(File cached) {
        begin(BusyState.IMPORTING_PHOTO);
        long id = run.generation;
        Uri source = sources.isEmpty() ? null : sources.get(0);
        String cachedName = sourceDisplayName;
        // Keep ownership of a queued cached file until the worker starts, so cancellation
        // before execution still cleans it up.
        task = worker.submit(() -> {
            File file = cached;
            try {
                String name = cachedName;
                if (file == null) {
                    InputMedia.StagedInput staged = PhotoFiles.stage(context.getContentResolver(), source, dir);
                    file = staged.file;
                    name = staged.displayName;
                }
                PhotoPlan header = PhotoFiles.inspect(file);
                Bitmap preview = PhotoFiles.decode(file, header, header.beforeSample());
                synchronized (this) {
                    if (closed || id != run.generation) return;
                    inputFile = file;
                    file = null;
                    sourceDisplayName = name;
                    before = preview;
                    plan = header;
                    busy = BusyState.IDLE;
                    schedulePreview();
                    publish();
                }
            } catch (Throwable e) {
                synchronized (this) {
                    if (closed || id != run.generation) return;
                    inputFile = null;
                    sourceDisplayName = null;
                    busy = BusyState.IDLE;
                    error = new ErrorState(inputCategory(e, file), e, source != null);
                    publish();
                }
            } finally {
                if (file != null) file.delete();
            }
        });
    }

    private static ErrorCategory inputCategory(Throwable e, File file) {
        Throwable nativeError = e instanceof WireModels.WireException ? e : e.getCause();
        if (nativeError instanceof WireModels.WireException) {
            String code = ((WireModels.WireException) nativeError).code;
            if ("LIMIT".equals(code)) return ErrorCategory.INPUT_TOO_LARGE;
            if ("INPUT".equals(code) && file != null && file.getName().endsWith(".raw"))
                return ErrorCategory.INPUT_RAW_UNSUPPORTED;
        }
        if (e instanceof InputMedia.MediaException) {
            switch (((InputMedia.MediaException) e).kind) {
                case RAW_NOT_SUPPORTED: return ErrorCategory.INPUT_RAW_UNSUPPORTED;
                case FORMAT_NOT_SUPPORTED: return ErrorCategory.INPUT_FORMAT_UNSUPPORTED;
                case TOO_LARGE: return ErrorCategory.INPUT_TOO_LARGE;
                default: break;
            }
        }
        return ErrorCategory.INPUT_IO;
    }

    synchronized void updateSettings(RenderSettings settings) {
        if (closed || catalog == null || pendingSave != 0 || busy == BusyState.SAVING
                || busy == BusyState.PREPARING_PHOTO || busy == BusyState.REVIEWING) {
            publish();
            return;
        }
        RenderSettings next = settings.normalizeForCatalog(catalog);
        if (run.settings.equals(next)) return;
        if (busy == BusyState.IMPORTING_PHOTO || run.locked()) {
            publish();
            return;
        }
        clearComparison();
        boolean wasRunning = run.running;
        clean(run.snapshot(), null);
        // Keep the last photo visible until its replacement is ready.
        previousPhoto = !run.batch() && rendered != null;
        if (!previousPhoto) rendered = null;
        renderFailure = null;
        run.edit(next);
        if (error != null && (error.category == ErrorCategory.CACHE_LOST
                || error.category == ErrorCategory.SAVE_FAILED)) error = null;
        notice = NoticeKind.NONE;
        if (wasRunning) {
            if (task != null) task.cancel(true);
            begin(BusyState.IDLE);
        }
        schedulePreview();
        publish();
    }

    synchronized void resetToRealFilm() {
        if (catalog == null) return;
        RenderSettings current = run.settings;
        WireModels.FilmInfo film = catalog.findFilm(current.filmId);
        updateSettings(new RenderSettings(current.filmId, 0, WireModels.DEFAULT_EV,
                WireModels.DEFAULT_GRAIN, film.defaultPrint, 0, WireModels.DEFAULT_SEED));
    }

    synchronized void discardBatch(long id) {
        if (closed || id != run.generation || !run.batch() || busy != BusyState.IDLE || pendingSave != 0) return;
        clean(run.snapshot(), null);
        run.reset(sources.size());
        previousPhoto = false;
        rendered = null;
        renderFailure = null;
        before = null;
        begin(BusyState.IDLE);
    }

    synchronized void process(long expected, boolean smaller, boolean retry) {
        if (closed || expected != run.generation || catalog == null || busy != BusyState.IDLE
                || pendingSave != 0 || run.complete() || (!run.batch() && inputFile == null)) return;
        if (retry ? run.request == null : run.successes() > 0) return;
        long id = run.start(retry);
        RenderSettings request = run.request;
        File input = inputFile;
        String name = sourceDisplayName;
        List<Uri> selection = sources;
        List<Item> items = run.snapshot();
        workingIndex = 0;
        begin(BusyState.RENDERING_STATISTICAL);
        task = worker.submit(() -> {
            try {
                for (int i = 0; i < items.size(); i++) {
                    if (items.get(i).output != null) continue;
                    synchronized (this) {
                        if (!run.active(id)) return;
                        workingIndex = i;
                        run.record(id, i, new Item(items.get(i).name, Status.WORKING, null, ""));
                        publish();
                    }
                    renderOne(id, i, request, input, name, input == null ? selection.get(i) : null, smaller);
                }
            } finally {
                synchronized (this) {
                    if (run.active(id)) {
                        run.finish(id, false);
                        busy = BusyState.IDLE;
                        publish();
                    }
                }
            }
        });
    }

    private void renderOne(long id, int index, RenderSettings request,
                           File single, String name, Uri uri, boolean smaller) {
        File input = single, output = null, cachedBefore = null;
        try {
            if (uri != null) {
                InputMedia.StagedInput staged = PhotoFiles.stage(context.getContentResolver(), uri, dir);
                input = staged.file;
                name = staged.displayName;
            }
            PhotoPlan header = PhotoFiles.inspect(input);
            boolean preview = uri == null;
            int factor = preview ? header.previewSample() : header.exportSample(smaller);
            synchronized (this) {
                if (!run.active(id)) return;
                run.record(id, index, new Item(name, Status.WORKING, null, preview ? "" : header.dimensions(factor)));
                publish();
            }
            output = File.createTempFile("render-", ".jpg", dir);
            WireModels.RenderResult result = PhotoRender.render(assets.profilesDir.getPath(), input,
                    output, request, header, !preview, factor, PhotoFiles::reduce, null);
            synchronized (this) {
                if (!run.active(id)) return;
            }
            Bitmap after = null;
            if (!preview) {
                PhotoFiles.verifyOutput(output, result);
                try {
                    after = PhotoFiles.displayVerified(output, result);
                } catch (IOException | RuntimeException | OutOfMemoryError unavailable) {
                    // A verified export can still be saved without a display bitmap.
                }
            } else {
                after = PhotoFiles.display(output, result);
            }
            Bitmap original = uri == null ? before : null;
            if (uri != null && after != null) {
                try {
                    original = PhotoFiles.decode(input, header, header.beforeSample());
                    cachedBefore = PhotoFiles.cachePreview(dir, original);
                } catch (IOException | RuntimeException | OutOfMemoryError unavailable) {
                    original = null; // Optional comparison must not discard a completed JPEG.
                }
            }
            Status status = preview ? Status.PREVIEW : factor > 1 ? Status.REDUCED : Status.READY;
            Item ready = new Item(name, status, preview ? null : output, "", cachedBefore, result);
            if (!preview && ready.checksum < 0) throw new IOException("Cannot verify the prepared JPEG");
            synchronized (this) {
                if (!run.record(id, index, ready)) return;
                if (!preview) output = null;
                cachedBefore = null;
                if (after != null) {
                    previousPhoto = false;
                    rendered = new RenderedOutput(after, original, result,
                            uri == null ? name : (index + 1) + ". " + name);
                }
                publish();
            }
        } catch (Throwable e) {
            synchronized (this) {
                if (!run.record(id, index, new Item(name, Status.FAILED, null, detail(e)))) return;
                if (uri == null) renderFailure = new ErrorState(ErrorCategory.RENDER_FAILED, e, true);
                publish();
            }
        } finally {
            if (uri != null && input != null) input.delete();
            if (output != null) output.delete();
            if (cachedBefore != null) cachedBefore.delete();
        }
    }

    synchronized void review(long id, int index) {
        if (closed || id != run.generation || !run.batch() || busy != BusyState.IDLE || pendingSave != 0) return;
        Item item = run.snapshot().get(index);
        if (item.output == null) return;
        begin(BusyState.REVIEWING);
        task = worker.submit(() -> {
            RenderedOutput display = null;
            Throwable failure = null;
            boolean damaged = false;
            try {
                if (!item.available()) throw new IOException("Cached result missing or damaged");
                Bitmap after;
                PhotoFiles.verifyOutput(item.output, item.result);
                try {
                    after = PhotoFiles.displayVerified(item.output, item.result);
                } catch (IOException unavailable) {
                    throw new IllegalStateException("Cannot display the verified JPEG", unavailable);
                }
                Bitmap original = item.beforeFile == null ? null : BitmapFactory.decodeFile(item.beforeFile.getPath());
                display = new RenderedOutput(after, original, item.result, (index + 1) + ". " + item.name);
            } catch (Throwable e) {
                failure = e;
                // Memory pressure alone is not evidence of a damaged export.
                damaged = e instanceof IOException;
            }
            synchronized (this) {
                if (closed || id != run.generation) return;
                if (damaged) {
                    run.missing(Collections.singletonList(index));
                    clean(Collections.singletonList(item), null);
                    if (rendered != null && rendered.result == item.result) rendered = null;
                    error = new ErrorState(ErrorCategory.CACHE_LOST, failure, false);
                } else if (failure != null) {
                    error = new ErrorState(ErrorCategory.INPUT_IO, failure, false);
                } else {
                    rendered = display;
                }
                // missing() advances the generation. Finish this review in the same transition.
                busy = BusyState.IDLE;
                publish();
            }
        });
    }

    synchronized void cancelActiveRender() {
        if (closed || (!run.running && busy != BusyState.IMPORTING_PHOTO
                && busy != BusyState.PREPARING_PHOTO)) return;
        if (task != null) task.cancel(true);
        if (run.running) {
            run.finish(run.generation, true);
        } else if (busy == BusyState.IMPORTING_PHOTO) {
            clean(run.snapshot(), inputFile);
            run.reset(0);
            inputFile = null;
            before = null;
            sourceDisplayName = null;
            plan = null;
        } else {
            // A cancelled native call can still finish after a new save starts.
            run.cancelPreparation();
        }
        busy = BusyState.IDLE;
        notice = NoticeKind.CANCELLED;
        publish();
    }

    private boolean canSave(long id) {
        return !closed && busy == BusyState.IDLE && pendingSave == 0
                && (run.exportable(id) || (run.previewReady() && inputFile != null));
    }

    synchronized boolean beginSavePicker(long expected, boolean smaller) {
        if (expected != run.generation || !canSave(expected)) return false;
        if (run.batch()) {
            if (smaller) return false;
            checkAndSave(null);
        } else {
            int factor = plan.exportSample(smaller);
            if (run.exportable(expected) && run.cachedSmaller() == (factor > 1)) {
                checkAndSave(null);
            } else {
                preparePhoto(expected, factor);
            }
        }
        return true;
    }

    private void preparePhoto(long id, int factor) {
        File source = inputFile;
        String name = sourceDisplayName;
        PhotoPlan header = plan;
        RenderSettings request = run.request;
        File previous = run.snapshot().get(0).output;
        exportFactor = factor;
        begin(BusyState.PREPARING_PHOTO);
        task = worker.submit(() -> {
            File output = null;
            try {
                output = File.createTempFile("render-", ".jpg", dir);
                WireModels.RenderResult result = PhotoRender.render(assets.profilesDir.getPath(),
                        source, output, request, header, true, factor, PhotoFiles::reduce, null);
                PhotoFiles.verifyOutput(output, result);
                Item item = new Item(name, factor > 1 ? Status.REDUCED : Status.READY, output, "", null, result);
                if (item.checksum < 0) throw new IOException("Cannot verify the prepared photo");
                synchronized (this) {
                    if (closed || !run.completePhoto(id, item)) return;
                    if (previous != null) previous.delete();
                    output = null;
                    checkAndSave(null);
                }
            } catch (Throwable e) {
                synchronized (this) {
                    if (closed || id != run.generation) return;
                    busy = BusyState.IDLE;
                    error = new ErrorState(ErrorCategory.SAVE_FAILED, e, true);
                    publish();
                }
            } finally {
                if (output != null) output.delete();
            }
        });
    }

    synchronized ExportTarget takeReadyPicker() {
        ExportTarget target = readyPicker;
        readyPicker = null;
        return target;
    }

    synchronized long getPendingSaveGeneration() { return pendingSave; }
    synchronized void clearPendingSaveGeneration() {
        readyPicker = null;
        pendingSave = 0;
        publish();
    }

    synchronized boolean saveRenderedToUri(Uri destination, long id) {
        if (pendingSave != id || id == 0) return false;
        clearPendingSaveGeneration();
        if (!canSave(id) || !run.exportable(id) || sources.contains(destination)) return false;
        checkAndSave(destination);
        return true;
    }

    // A null destination is the preflight before ACTION_CREATE_DOCUMENT. Recheck after
    // the picker returns, before opening its destination, and after a failed copy.
    private void checkAndSave(Uri destination) {
        List<Item> items = run.snapshot();
        RenderSettings request = run.request;
        begin(BusyState.SAVING);
        worker.execute(() -> {
            boolean writing = false;
            try {
                if (invalidateMissing(items)) throw new IOException("Cached results missing or damaged. Process again.");
                if (destination == null) {
                    synchronized (this) {
                        if (closed) return;
                        readyPicker = new ExportTarget(run, sourceDisplayName);
                        pendingSave = run.generation;
                    }
                    return;
                }
                writing = true;
                PhotoWorkflow.writeAndClose(items, request,
                        PhotoFiles.createEmpty(context.getContentResolver(), destination));
                String actualName = PhotoFiles.savedName(context.getContentResolver(), destination);
                synchronized (this) {
                    savedName = actualName;
                    notice = NoticeKind.SAVED;
                }
            } catch (Throwable e) {
                if (writing) invalidateMissing(items);
                synchronized (this) {
                    error = new ErrorState(ErrorCategory.SAVE_FAILED, e, run.exportable(run.generation));
                }
            } finally {
                synchronized (this) {
                    busy = BusyState.IDLE;
                    publish();
                }
            }
        });
    }

    private boolean invalidateMissing(List<Item> items) {
        List<Integer> missing = PhotoWorkflow.unavailable(items);
        if (missing.isEmpty()) return false;
        synchronized (this) {
            if (closed) return true;
            run.missing(missing);
            rendered = null;
        }
        for (int index : missing) {
            Item item = items.get(index);
            if (item.beforeFile != null) item.beforeFile.delete();
            item.output.delete();
        }
        return true;
    }

    synchronized void retryLastFailure() {
        ErrorState error = currentError();
        if (error == null || !error.retryable || busy != BusyState.IDLE || closed) return;
        if (error.category == ErrorCategory.ASSETS_OR_CATALOG) bootstrapIfNeeded();
        else if (error.category == ErrorCategory.RENDER_FAILED) process(run.generation, false, true);
        else if (error.category != ErrorCategory.SAVE_FAILED && !sources.isEmpty()) select(sources);
    }

    private static String detail(Throwable cause) {
        String message = cause.getMessage();
        return message == null ? cause.getClass().getSimpleName() : message.substring(0, Math.min(160, message.length()));
    }

    synchronized void shutdown() {
        closed = true;
        if (delayedPreview != null) main.removeCallbacks(delayedPreview);
        clearComparison();
        listener = null;
        if (task != null) task.cancel(true);
        clean(run.snapshot(), inputFile);
        run.reset(0);
        // Let any user-confirmed write finish before removing its source files.
        worker.shutdown();
    }
}
