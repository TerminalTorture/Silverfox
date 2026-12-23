package org.silverfox.mobile;

import java.awt.image.BufferedImage;
import java.io.ByteArrayInputStream;
import java.io.ByteArrayOutputStream;
import java.io.File;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.Arrays;
import java.util.HashSet;
import java.util.Set;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;
import java.util.concurrent.Future;
import java.util.concurrent.TimeUnit;
import java.util.zip.ZipEntry;
import java.util.zip.ZipInputStream;
import javax.imageio.ImageIO;

import org.silverfox.mobile.PhotoWorkflow.Item;
import org.silverfox.mobile.PhotoWorkflow.Status;

/** Runs on a host JDK against production workflow code and JNI, without an Android runtime. */
public final class WorkflowSmoke {
    private static void check(boolean ok, String label) {
        if (!ok) throw new AssertionError(label);
    }

    public static void main(String[] args) throws Exception {
        Path dir = Files.createTempDirectory("silverfox-workflow");
        try {
            testSamples();
            testGuidance();
            testGestures();
            byte[] photo = fixture();
            testStreams(dir, photo, args[0]);
            testSaveLifecycle(dir);
            testProviderCancellation(dir, photo);
            testCacheSweep(dir);
            testProgressiveJpeg(dir);
            testGenerations(dir);
            testDiffusionPreviewAndExport(dir, args[0]);
            testExports(dir, args[0]);
            testBatch(dir, args[0], photo);
            System.out.println("WorkflowSmoke passed: samples, JPEG, gestures, streams, cancellation, photo cache, save close, English UI, full and smaller exports, batch, ZIP retry");
        } finally {
            for (File file : dir.toFile().listFiles()) Files.delete(file.toPath());
            Files.delete(dir);
        }
    }

    private static PhotoPlan header(int w, int h, int orientation) throws Exception {
        return new PhotoPlan("{\"v\":1,\"ok\":true,\"width\":" + w + ",\"height\":" + h
                + ",\"orientation\":" + orientation + ",\"oversized\":" + !PhotoPlan.fits(w, h) + "}");
    }

    private static void testSamples() throws Exception {
        for (int edge : new int[]{1024, 1537, 2000, 2048, 2049, 3073, 4032, 4096, 4097, 8192, 16384}) {
            PhotoPlan plan = header(512, edge, 6);
            int n = plan.previewSample();
            check(edge / n >= 1024 && (edge + n - 1) / n <= 2048, "native preview detail " + edge);
            check((edge + plan.beforeSample() - 1) / plan.beforeSample() <= 1536, "bounded before image");
        }
        PhotoPlan camera = header(6720, 4480, 1);
        check(camera.exportSample(false) == 1 && camera.dimensions(1).equals("6720 × 4480")
                && camera.previewSample() == 4 && camera.beforeSample() == 8, "30 MP original independent of preview");
        check(camera.exportSample(true) == 2 && camera.dimensions(2).equals("3360 × 2240")
                && camera.exportSample(false) == 1, "explicit smaller does not change maximum");
        PhotoPlan portrait = header(6720, 4480, 6);
        check(portrait.dimensions(1).equals("4480 × 6720") && portrait.dimensions(2).equals("2240 × 3360")
                && !portrait.validSample(1, 1120, 1680), "real oriented dimensions");
        Strings w = Strings.EN;
        check(w.exportSize(portrait.dimensions(1)).contains("4480 × 6720")
                && w.previewSize(portrait.dimensions(1), null).contains("4480 × 6720"), "maximum before and after");
        for (int[] dimensions : new int[][]{{5000, 2501}, {16384, 100}, {7999, 8001}, {8000, 8000}}) {
            PhotoPlan plan = header(dimensions[0], dimensions[1], 6);
            int n = plan.exportSample(true);
            check(plan.exportSample(false) == 1 && plan.validSample(1, plan.height, plan.width), "maximum in batch");
            check(n >= 2 && (n & (n - 1)) == 0 && (Math.max(plan.width, plan.height) + n - 1) / n <= 4096,
                    "independent smaller sample");
            check(plan.validSample(n, (plan.height + n - 1) / n, (plan.width + n - 1) / n), "round up");
        }
        check(header(1, 1, 1).exportSample(true) == 1, "no smaller pixel grid");
        try {
            header(8001, 8000, 1);
            throw new AssertionError("over 64 MP");
        } catch (WireModels.WireException expectedError) {}
        int[][] expected = {{2,3}, {-2,3}, {-2,-3}, {2,-3}, {3,2}, {-3,2}, {-3,-2}, {3,-2}};
        for (int i = 1; i <= 8; i++) {
            float[] matrix = header(3001, 2000, i).matrix();
            check(2 * matrix[0] + 3 * matrix[1] == expected[i - 1][0]
                    && 2 * matrix[3] + 3 * matrix[4] == expected[i - 1][1], "EXIF " + i);
        }
        for (int width : new int[]{0, -1, Integer.MAX_VALUE, 16385}) {
            try {
                header(width, 1, 1);
                throw new AssertionError("hostile dimension");
            } catch (WireModels.WireException expectedError) {}
        }
    }

    private static void testGuidance() {
        Strings w = Strings.EN;
        check("0% · Off".equals(Strings.grainPercent(0))
                && "100% · As Shot on Film".equals(Strings.grainPercent(WireModels.DEFAULT_GRAIN))
                && "1000%".equals(Strings.grainPercent(WireModels.MAX_GRAIN)), "grain scale and reset");
        check("Diffusion Filter".equals(w.diffusionFilterLabel), "diffusion filter label");
        for (WireModels.BlackMist level : WireModels.BlackMist.values()) {
            check(("Diffusion Filter " + level.label).equals(w.diffusionFilterOption(level.label)),
                    "diffusion filter accessibility " + level);
        }
        String help = w.workflow(false, w.saveAction(false));
        check(help.contains(w.openPhoto + " → pick a film → " + w.saveAction(false))
                && help.contains("Android") && help.contains("preview updates automatically"), "photo steps");
        check(w.workflow(false, w.smallerPhoto()).contains(w.smallerPhoto())
                && w.workflow(false, w.sizeChoice()).contains(w.sizeChoice()), "reduced steps");
        check(w.workflow(true, w.saveAction(true)).contains("JPEG")
                && w.discardQuestion().contains("photo ZIP"), "batch archive");
        check(w.saved("renamed.jpg").endsWith("renamed.jpg") && w.saved(null).equals("Saved"), "save notice");
        check("Light mode".equals(w.lightMode) && "Dark mode".equals(w.darkMode), "theme labels");
        check(w.emptyBody.contains("96 MiB / 32 MP") && w.errRawNotSupported.contains("NEF and PEF")
                && w.allFiles().contains("All files"), "RAW guidance");
        check(RenderSettings.defaults().toWireRequest().toJson().contains("\"mode\":\"statistical\""), "Develop only");
    }

    private static void testSaveLifecycle(Path dir) throws Exception {
        PhotoWorkflow run = new PhotoWorkflow();
        run.reset(1);
        long id = run.start(false);
        run.record(id, 0, new Item("photo", Status.PREVIEW, null, ""));
        run.finish(id, false);
        File small = Files.write(dir.resolve("smaller.jpg"), new byte[]{1, 2}).toFile();
        Item reduced = new Item("photo", Status.REDUCED, small, "");
        check(run.completePhoto(id, reduced) && run.cachedSmaller(), "cache approved reduction");
        Item full = new Item("photo", Status.READY, Files.write(dir.resolve("full.jpg"), new byte[]{3, 4}).toFile(), "");
        run.cancelPreparation();
        check(!run.completePhoto(id, full) && run.snapshot().get(0) == reduced && run.exportable(run.generation),
                "cancel upgrade retains smaller for retry");
        for (java.util.List<Item> items : Arrays.asList(run.snapshot(), Arrays.asList(reduced, full))) {
            try {
                PhotoWorkflow.writeAndClose(items, run.request, new ByteArrayOutputStream() {
                    public void close() throws IOException { throw new IOException("late provider error"); }
                });
                throw new AssertionError("successful save despite failed close");
            } catch (IOException expected) {
                check("late provider error".equals(expected.getMessage()), "close failure propagated");
            }
        }
        check(run.completePhoto(run.generation, full) && !run.cachedSmaller()
                && run.snapshot().get(0) == full, "explicit full upgrade without reselect");
        check(run.completePhoto(run.generation, reduced) && run.cachedSmaller(),
                "explicit smaller also available after maximum");
        check("renamed.jpg".equals(PhotoImport.optionalName(() -> "renamed.jpg"))
                && PhotoImport.optionalName(() -> " ") == null
                && PhotoImport.optionalName(() -> { throw new SecurityException(); }) == null, "optional provider name");
        run.reset(2);
        id = run.start(false);
        run.record(id, 0, reduced);
        run.record(id, 1, full);
        run.finish(id, false);
        Files.write(small.toPath(), new byte[]{2, 1});
        check(run.complete() && !reduced.available(), "damaged review item");
        run.missing(Arrays.asList(0));
        check(run.generation != id && !run.complete() && run.snapshot().get(0).status == Status.FAILED
                && run.snapshot().get(1) == full, "review invalidates just one item");
        long retry = run.start(true);
        check(run.active(retry) && run.snapshot().get(1) == full, "review allows retry without losing success");
    }

    private static byte[] fixture() throws IOException {
        BufferedImage image = new BufferedImage(96, 48, BufferedImage.TYPE_INT_RGB);
        for (int x = 0; x < 96; x++) image.setRGB(x, 12, x * 123456);
        ByteArrayOutputStream bytes = new ByteArrayOutputStream();
        ImageIO.write(image, "png", bytes);
        return bytes.toByteArray();
    }

    private static void testStreams(Path dir, byte[] bytes, String profiles) throws Exception {
        File cache = dir.toFile();
        for (int i = 0; i < 3; i++) {
            try {
                InputMedia.stageToPrivateCache(new ByteArrayInputStream(new byte[17]), cache, "fake.jpg", "image/jpeg", 0);
                throw new AssertionError("fake image accepted");
            } catch (InputMedia.MediaException e) {
                check(e.kind == InputMedia.ErrorKind.FORMAT_NOT_SUPPORTED, "bad magic");
            }
        }
        InputStream huge = new InputStream() {
            public int read() { return 0xff; }
            public int read(byte[] b, int offset, int len) {
                System.arraycopy(bytes, 0, b, offset, Math.min(bytes.length, len));
                return len;
            }
        };
        try {
            InputMedia.stageToPrivateCache(huge, cache, "understated.png", null, 2);
            throw new AssertionError("stream cap");
        } catch (InputMedia.MediaException e) {
            check(e.kind == InputMedia.ErrorKind.TOO_LARGE, "size measured from bytes");
        }
        check(cache.list().length == 0, "failed copies cleaned up");
        // Trailing bytes after IEND exercise both actual caps with a tiny decoded raster.
        byte[] extended = Arrays.copyOf(bytes, 20 * 1024 * 1024 + 1);
        InputMedia.StagedInput staged = InputMedia.stageToPrivateCache(new ByteArrayInputStream(extended),
                cache, "camera.png", null, -1);
        PhotoPlan camera = new PhotoPlan(Native.inspectInput(staged.file.getPath()));
        check(camera.width == 96 && camera.height == 48 && staged.file.length() == extended.length,
                "over 20 MiB crosses staging and native probe unchanged");
        File export = dir.resolve("extended.jpg").toFile();
        PhotoRender.render(profiles, staged.file, export, RenderSettings.defaults(), camera, true,
                camera.exportSample(false), (f, h, n) -> { throw new AssertionError("unexpected sample"); }, null);
        check(ImageIO.read(export).getWidth() == 96 && Arrays.equals(extended, Files.readAllBytes(staged.file.toPath())),
                "full native render above old encoded limit leaves source intact");
        InputMedia.StagedInput valid = InputMedia.stageToPrivateCache(new ByteArrayInputStream(bytes),
                cache, "good.png", null, Long.MAX_VALUE);
        check(Arrays.equals(bytes, Files.readAllBytes(valid.file.toPath())), "reselect after repeated failures");
    }

    private static void testProviderCancellation(Path dir, byte[] photo) throws Exception {
        ExecutorService worker = Executors.newSingleThreadExecutor();
        try {
            for (boolean opened : new boolean[]{false, true}) {
                CountDownLatch blocked = new CountDownLatch(1);
                CountDownLatch cancelled = new CountDownLatch(1);
                CountDownLatch release = new CountDownLatch(1);
                File abandoned = dir.resolve("late-" + opened + ".png").toFile();
                Files.write(abandoned.toPath(), photo);
                Future<?> stalled = worker.submit(() -> PhotoImport.stage(job -> {
                    if (opened) job.track(cancelled::countDown);
                    blocked.countDown();
                    try {
                        release.await(); // simulate a provider ignoring even close or cancel
                    } catch (InterruptedException e) {
                        throw new IOException(e);
                    }
                    return new InputMedia.StagedInput(abandoned, "late", "png", photo.length);
                }, () -> { if (!opened) cancelled.countDown(); }));
                try {
                    check(blocked.await(3, TimeUnit.SECONDS), "entered provider");
                    stalled.cancel(true);
                    check(cancelled.await(3, TimeUnit.SECONDS), opened ? "close stream" : "cancel acquisition");
                    Future<InputMedia.StagedInput> fresh = worker.submit(() -> PhotoImport.stage(job ->
                            InputMedia.stageToPrivateCache(new ByteArrayInputStream(photo), dir.toFile(),
                                    "fresh.png", null, -1), () -> {}));
                    check(fresh.get(3, TimeUnit.SECONDS).file.isFile(), "reselect despite stalled provider");
                } finally {
                    release.countDown();
                }
                for (int i = 0; i < 300 && abandoned.exists(); i++) Thread.sleep(10);
                check(!abandoned.exists(), "late staged copy discarded");
            }
        } finally {
            worker.shutdownNow();
        }
    }

    private static void testCacheSweep(Path dir) throws Exception {
        String[] old = {"render-1.jpg", "before-2.jpg", "input-3.png.part", ".render-4.jpg.tmp.1.2",
                "input-5.jpg", "sample-6.jpg", "unrelated"};
        for (String name : old) {
            File file = Files.createFile(dir.resolve(name)).toFile();
            check(file.setLastModified(System.currentTimeMillis() - TimeUnit.DAYS.toMillis(2)), "age scratch");
        }
        Path fresh = Files.createFile(dir.resolve("render-7.jpg"));
        InputMedia.sweepOldScratch(dir.toFile());
        for (int i = 0; i < old.length; i++) {
            check(Files.exists(dir.resolve(old[i])) == (i >= 4), "sweep " + old[i]);
        }
        check(Files.exists(fresh), "preserve fresh output");
    }

    private static void testProgressiveJpeg(Path dir) throws Exception {
        Path path = dir.resolve("progressive.jpg");
        javax.imageio.ImageWriter writer = ImageIO.getImageWritersByFormatName("jpeg").next();
        try (javax.imageio.stream.ImageOutputStream out = ImageIO.createImageOutputStream(path.toFile())) {
            writer.setOutput(out);
            javax.imageio.ImageWriteParam params = writer.getDefaultWriteParam();
            params.setProgressiveMode(javax.imageio.ImageWriteParam.MODE_DEFAULT);
            BufferedImage image = new BufferedImage(96, 48, BufferedImage.TYPE_INT_RGB);
            writer.write(null, new javax.imageio.IIOImage(image, null, null), params);
        } finally {
            writer.dispose();
        }
        Files.write(path, new byte[]{0, 1, 2}, java.nio.file.StandardOpenOption.APPEND);
        check(new PhotoPlan(Native.inspectInput(path.toString())).width == 96, "progressive JPEG with trailer");
    }

    private static void testGestures() {
        PreviewGesture g = new PreviewGesture(5);
        g.layout(400, 400, 400, 300);
        g.down(50, 20);
        check(!g.comparing, "no compare flash on down");
        g.hold();
        check(g.comparing, "stationary hold");
        g.pointers(50, 20, 100);
        g.hold();
        check(!g.comparing, "second pointer cancels hold and timer");
        g.move(60, 30, 200);
        check(g.zoom == 2 && g.x == -40 && g.y == -10, "pinch anchor and translation");
        g.pointers(30, 0, 0);
        g.move(700, -700, 0);
        g.hold();
        check(!g.comparing && g.x == 200 && g.y == -100, "remaining finger pans and clamps");
        g.cancel();
        g.hold();
        check(!g.comparing && g.zoom == 2, "cancel ignores pending hold");
        g.down(1, 1);
        g.move(20, 1, 0);
        g.hold();
        check(!g.comparing, "drag cannot compare");
        g.pointers(0, 0, 100);
        g.move(0, 0, 1);
        check(g.zoom == 1 && g.x == 0 && g.y == 0, "pinch out to fit");
        g.move(0, 0, 100);
        check(g.zoom == 8, "zoom cap");
        g.reset();
        g.down(0, 0);
        g.hold();
        g.cancel();
        check(!g.comparing && g.zoom == 1, "release resets comparison");
    }

    private static void testGenerations(Path dir) {
        PhotoWorkflow photo = new PhotoWorkflow();
        photo.reset(1);
        RenderSettings chosen = new RenderSettings("kodak_portra_400", 0, 1.5, .7, null, 0, 19);
        check(RenderSettings.defaults().blackMist == WireModels.BlackMist.OFF, "default diffusion off");
        RenderSettings mist = chosen.withBlackMist(WireModels.BlackMist.MEDIUM);
        check(!chosen.equals(mist) && !chosen.toWireRequest().toJson().contains("blackMist"), "legacy Off");
        check(mist.withHalation(2).stockComparison().equals(mist), "stock comparison keeps the lens");
        for (boolean full : new boolean[]{false, true}) {
            check(!chosen.toWireRequest().toJson(full).contains("blackMist"), "legacy Off on preview and export");
            for (WireModels.BlackMist level : new WireModels.BlackMist[]{
                    WireModels.BlackMist.SUBTLE, WireModels.BlackMist.MEDIUM, WireModels.BlackMist.STRONG}) {
                String expected = "\"blackMist\":\"" + level.name().toLowerCase(java.util.Locale.ROOT) + "\"";
                check(chosen.withBlackMist(level).toWireRequest().toJson(full).contains(expected),
                        "diffusion on preview and export " + level + " full=" + full);
            }
        }
        RenderSettings strong = new RenderSettings(chosen.filmId, 0, 0, 10, null, 0, -1);
        check(strong.grain == 10 && strong.seed == -1, "extended grain and signed seed");
        check(WireModels.BlackMist.restore(null) == WireModels.BlackMist.OFF
                && WireModels.BlackMist.restore("OFF") == WireModels.BlackMist.OFF
                && WireModels.BlackMist.restore("SUBTLE") == WireModels.BlackMist.SUBTLE
                && WireModels.BlackMist.restore("MEDIUM") == WireModels.BlackMist.MEDIUM
                && WireModels.BlackMist.restore("STRONG") == WireModels.BlackMist.STRONG
                && WireModels.BlackMist.restore("UNKNOWN") == WireModels.BlackMist.OFF,
                "saved diffusion state compatibility");
        photo.edit(chosen);
        check(!photo.running && photo.request == null, "edits invalidate the request before the controller schedules a preview");
        long id = photo.start(false);
        Item preview = new Item("source", Status.PREVIEW, null, "");
        check(photo.record(id, 0, preview), "preview delivered");
        photo.finish(id, false);
        check(photo.previewReady() && !photo.exportable(id), "preview cannot leak to save");
        photo.cancelPreparation();
        Item ready = new Item("source", Status.READY, dir.resolve("result.jpg").toFile(), "");
        check(!photo.completePhoto(id, ready) && photo.previewReady(), "late full render rejected");
        photo.edit(new RenderSettings(chosen.filmId, 0, 1.5, .9, null, 0, 19));
        check(!photo.previewReady(), "grain strength invalidates preview");
        photo.edit(mist);
        long mistId = photo.start(false);
        check(photo.record(mistId, 0, preview), "diffusion preview delivered");
        photo.finish(mistId, false);
        check(photo.previewReady(), "diffusion preview ready");
        photo.edit(mist.withBlackMist(WireModels.BlackMist.STRONG));
        check(!photo.previewReady() && !photo.completePhoto(mistId, ready) && photo.generation != mistId,
                "diffusion edit invalidates stale preview/export");
        long develop = photo.start(false);
        RenderSettings next = chosen.newSample();
        check(next.equals(new RenderSettings(chosen.filmId, 0, 1.5, .7, null, 0, 20)),
                "only seed changes");
        photo.edit(next);
        check(!photo.record(develop, 0, ready) && !photo.running, "seed invalidates without auto-render");
        long failed = photo.start(false);
        photo.record(failed, 0, new Item("source", Status.FAILED, null, "bad"));
        photo.finish(failed, false);
        check(!photo.exportable(failed), "no fallback on failure");
        long newer = photo.start(false);
        photo.reset(1);
        check(!photo.record(newer, 0, ready) && !photo.exportable(newer), "failed replacement import");
    }

    private static void testDiffusionPreviewAndExport(Path dir, String profiles) throws Exception {
        BufferedImage edge = new BufferedImage(256, 96, BufferedImage.TYPE_INT_RGB);
        for (int y = 0; y < 96; y++) {
            for (int x = 0; x < 256; x++) {
                edge.setRGB(x, y, x < 128 ? 0xFFFFFF : 0x101010);
            }
        }
        File source = dir.resolve("diffusion-edge.png").toFile();
        ImageIO.write(edge, "png", source);
        PhotoPlan plan = new PhotoPlan(Native.inspectInput(source.getPath()));
        RenderSettings base = new RenderSettings("kodak_portra_400", 0, 0, 0, null, 0, 19, 0.0, null,
                WireModels.BlackMist.OFF);

        // Explicit legacy JSON without blackMist must match OFF byte-for-byte.
        File legacyOut = dir.resolve("diffusion-legacy.jpg").toFile();
        String legacyJson = base.toWireRequest().toJson(false);
        check(!legacyJson.contains("blackMist"), "OFF omits legacy key");
        WireModels.RenderResult.parseResponse(Native.render(profiles, source.getPath(), legacyOut.getPath(), legacyJson));
        byte[] legacyBytes = Files.readAllBytes(legacyOut.toPath());

        double prevGlow = -1.0;
        for (WireModels.BlackMist level : WireModels.BlackMist.values()) {
            RenderSettings s = base.withBlackMist(level);
            File previewOut = dir.resolve("diffusion-preview-" + level.name() + ".jpg").toFile();
            File exportOut = dir.resolve("diffusion-export-" + level.name() + ".jpg").toFile();
            PhotoRender.render(profiles, source, previewOut, s, plan, false, plan.previewSample(),
                    WorkflowSmoke::subsample, null);
            PhotoRender.render(profiles, source, exportOut, s, plan, true, plan.exportSample(false),
                    WorkflowSmoke::subsample, null);
            byte[] previewBytes = Files.readAllBytes(previewOut.toPath());
            byte[] exportBytes = Files.readAllBytes(exportOut.toPath());
            check(Arrays.equals(previewBytes, exportBytes),
                    "preview and export must match for Diffusion Filter " + level);
            if (level == WireModels.BlackMist.OFF) {
                check(Arrays.equals(previewBytes, legacyBytes), "OFF must match legacy render");
            }
            BufferedImage rendered = ImageIO.read(previewOut);
            double sum = 0.0;
            int count = 0;
            for (int y = 24; y < 72; y++) {
                for (int x = 130; x < 136; x++) {
                    sum += (rendered.getRGB(x, y) >> 8) & 0xFF;
                    count++;
                }
            }
            double glow = sum / count;
            check(glow > prevGlow + (level == WireModels.BlackMist.OFF ? 0.0 : 1.0),
                    "Diffusion Filter glow must increase at " + level + ": " + glow + " vs " + prevGlow);
            prevGlow = glow;
        }
    }

    // Exercise the production render and cache path. Only the Android-specific
    // sampled decoder is replaced here, by an ImageIO source subsampling read.
    static File subsample(File original, PhotoPlan plan, int factor) throws IOException {
        File copy = File.createTempFile("sample-", ".png", original.getParentFile());
        try (javax.imageio.stream.ImageInputStream stream = ImageIO.createImageInputStream(original)) {
            javax.imageio.ImageReader reader = ImageIO.getImageReaders(stream).next();
            try {
                reader.setInput(stream);
                javax.imageio.ImageReadParam params = reader.getDefaultReadParam();
                params.setSourceSubsampling(factor, factor, 0, 0);
                ImageIO.write(reader.read(0, params), "png", copy);
            } finally { reader.dispose(); }
        }
        return copy;
    }

    private static void testExports(Path dir, String profiles) throws Exception {
        File source = dir.resolve("whole.png").toFile();
        ImageIO.write(new BufferedImage(3072, 2048, BufferedImage.TYPE_INT_RGB), "png", source);
        byte[] original = Files.readAllBytes(source.toPath());
        PhotoPlan plan = new PhotoPlan(Native.inspectInput(source.getPath()));
        PhotoWorkflow photo = new PhotoWorkflow();
        photo.reset(1);
        RenderSettings settings = new RenderSettings("kodak_tri_x_400", 0, 0, 1, null, 0, 9);
        photo.edit(settings);
        long photoId = photo.start(false);
        File preview = dir.resolve("preview.jpg").toFile();
        WireModels.RenderResult small = PhotoRender.render(profiles, source, preview, photo.request, plan,
                false, plan.previewSample(), WorkflowSmoke::subsample, null);
        check(small.width == 1024 && small.height == 683, "sampled preview");
        photo.record(photoId, 0, new Item("source", Status.PREVIEW, null, "", null, small));
        photo.finish(photoId, false);
        Files.delete(preview.toPath());
        File full = dir.resolve("whole.jpg").toFile();
        WireModels.RenderResult result = PhotoRender.render(profiles, source, full, photo.request, plan,
                true, 1, WorkflowSmoke::subsample, null);
        Item whole = new Item("source", Status.READY, full, "", null, result);
        check(photo.completePhoto(photoId, whole) && result.width == 3072 && result.height == 2048,
                "export from original after preview removed");
        check(Arrays.equals(original, Files.readAllBytes(source.toPath())), "staged source pristine");
        for (int n = 0; n < 3; n++) {
            ByteArrayOutputStream saved = new ByteArrayOutputStream();
            photo.snapshot().get(0).copyTo(saved);
            check(Arrays.equals(Files.readAllBytes(full.toPath()), saved.toByteArray()), "unchanged photo copied");
            check(photo.exportable(photoId) && photo.snapshot().get(0) == whole, "photo retained");
            try {
                photo.start(false);
                throw new AssertionError("unexpected repeat simulation");
            } catch (IllegalStateException expected) {}
        }
        photo.reset(2);
        check(!photo.exportable(photoId), "new selection clears cache");
        long batch = photo.start(false);
        check(!photo.record(batch, 0, new Item("preview", Status.PREVIEW, null, "")), "batch rejects preview");
        photo.record(batch, 0, whole);
        File big = dir.resolve("large.png").toFile();
        ImageIO.write(new BufferedImage(5000, 2600, BufferedImage.TYPE_INT_RGB), "png", big);
        byte[] pristine = Files.readAllBytes(big.toPath());
        PhotoPlan large = new PhotoPlan(Native.inspectInput(big.getPath()));
        check(large.exportSample(false) == 1, "maximum is never sampled");
        // A real failed write must never trigger a smaller render or overwrite the input.
        try {
            PhotoRender.render(profiles, big, dir.toFile(), photo.request, large,
                    true, large.exportSample(false), (f, h, n) -> { throw new AssertionError("implicit retry"); }, null);
            throw new AssertionError("directory accepted as output");
        } catch (WireModels.WireException expected) {
            check("WRITE".equals(expected.code) && !preview.exists(), "maximum failure without substitution");
        }
        try {
            PhotoRender.render(profiles, big, big, photo.request, large,
                    true, large.exportSample(true), WorkflowSmoke::subsample, null);
            throw new AssertionError("reduced export overwrote original");
        } catch (IOException expected) {}
        int factor = large.exportSample(true);
        check(factor == 2 && large.previewSample() == 4, "distinct source samples");
        WireModels.RenderResult sampled = PhotoRender.render(profiles, big, preview, photo.request, large,
                false, large.previewSample(), WorkflowSmoke::subsample, null);
        check(sampled.width == 1024, "large input still previews");
        File reduced = dir.resolve("reduced.jpg").toFile();
        WireModels.RenderResult fallback = PhotoRender.render(profiles, big, reduced, photo.request, large,
                true, factor, WorkflowSmoke::subsample, null);
        check(fallback.width == 2500 && fallback.height == 1300, "smaller export bypasses preview");
        check(Arrays.equals(pristine, Files.readAllBytes(big.toPath())), "fallback leaves source pristine");
        check(dir.toFile().listFiles(f -> f.getName().startsWith("sample-")
                && f.getName().endsWith(".png")).length == 0, "samples removed");
        photo.record(batch, 1, new Item("large", Status.REDUCED, reduced, "", null, fallback));
        photo.finish(batch, false);
        ByteArrayOutputStream archive = new ByteArrayOutputStream();
        PhotoWorkflow.writeZip(photo.snapshot(), photo.request, archive);
        try (ZipInputStream zip = new ZipInputStream(new ByteArrayInputStream(archive.toByteArray()))) {
            for (int i = 0; i < 2; i++) {
                check(zip.getNextEntry().getName().contains("smaller-") == (i == 1), "reduction labelled");
                BufferedImage decoded = ImageIO.read(zip);
                check(decoded.getWidth() == (i == 0 ? 3072 : 2500)
                        && decoded.getHeight() == (i == 0 ? 2048 : 1300), "no preview substitution in ZIP");
            }
            check(zip.getNextEntry() == null, "two exports");
        }
    }

    private static void testBatch(Path dir, String profiles, byte[] photo) throws Exception {
        PhotoWorkflow run = new PhotoWorkflow();
        run.reset(4);
        long id = run.start(false);
        RenderSettings snapshot = run.request;
        for (int i = 0; i < 3; i++) {
            Path input = dir.resolve("source" + i + ".png");
            byte[] data = i == 1 ? new byte[10] : photo;
            Files.write(input, data);
            File output = dir.resolve("render" + i + ".jpg").toFile();
            try {
                PhotoPlan plan = new PhotoPlan(Native.inspectInput(input.toString()));
                WireModels.RenderResult result = PhotoRender.render(profiles, input.toFile(), output, snapshot,
                        plan, true, plan.exportSample(false), (f, h, n) -> { throw new AssertionError("batch sample"); }, null);
                check(result.width == 96 && result.height == 48, "maximum batch dimensions");
                run.record(id, i, new Item("../../same.png", Status.READY, output, "", null, result));
            } catch (WireModels.WireException e) {
                check(i == 1 && "INPUT".equals(e.code) && !output.exists(), "real batch input error");
                run.record(id, i, new Item("bad.png", Status.FAILED, null, e.code));
            }
            check(Arrays.equals(data, Files.readAllBytes(input)), "original untouched");
        }
        run.finish(id, true);
        check(run.successes() == 2 && run.exportable(id), "partial results survive cancel");
        check(run.snapshot().get(1).status == Status.FAILED && run.snapshot().get(3).status == Status.CANCELLED,
                "failure and cancellation distinct");
        long retry = run.start(true);
        check(run.request.equals(snapshot) && !run.exportable(id), "retry uses original snapshot");
        check(!run.record(id, 1, run.snapshot().get(0)), "old run cannot replace retried item");
        check(!run.record(retry, 0, run.snapshot().get(2)), "do not overwrite success");
        run.record(retry, 1, new Item("big.png", Status.FAILED, null, "LIMIT"));
        run.finish(retry, true);
        try {
            PhotoWorkflow.writeZip(run.snapshot(), snapshot, new OutputStream() {
                public void write(int value) throws IOException { throw new IOException("full"); }
            });
            throw new AssertionError("write failure");
        } catch (IOException expected) {}
        check(run.exportable(retry), "failed export retains outputs");
        ByteArrayOutputStream zip = new ByteArrayOutputStream();
        PhotoWorkflow.writeZip(run.snapshot(), snapshot, zip);
        Set<String> names = new HashSet<>();
        try (ZipInputStream in = new ZipInputStream(new ByteArrayInputStream(zip.toByteArray()))) {
            ZipEntry entry;
            while ((entry = in.getNextEntry()) != null) {
                check(!entry.getName().contains("/") && names.add(entry.getName()), "unique safe names");
                check(ImageIO.read(in) != null, "decodable JPEG");
            }
        }
        check(names.size() == 2, "only successes in ZIP");
        Files.write(run.snapshot().get(0).output.toPath(), new byte[]{1});
        check(!run.snapshot().get(0).available(), "detect cache truncation");
        try {
            run.snapshot().get(0).copyTo(new ByteArrayOutputStream());
            throw new AssertionError("accepted truncated copy after preflight");
        } catch (IOException expected) {}
        run.missing(PhotoWorkflow.unavailable(run.snapshot()));
        check(!run.exportable(retry) && run.successes() == 1, "eviction invalidates outstanding picker");
        check(run.exportable(run.generation), "other result survives eviction");
        Item intact = run.snapshot().get(2);
        long next = run.start(true);
        for (int i : new int[]{0, 1, 3}) {
            Path output = Files.write(dir.resolve("retry-" + i + ".jpg"), new byte[]{1, 2, 3});
            run.record(next, i, new Item("source", Status.READY, output.toFile(), ""));
            if (i == 0) Files.delete(output);
            else Files.write(output, i == 1 ? new byte[0] : new byte[]{1, 2, 4});
        }
        run.finish(next, false);
        check(PhotoWorkflow.unavailable(run.snapshot()).equals(Arrays.asList(0, 1, 3)), "find all losses");
        run.missing(PhotoWorkflow.unavailable(run.snapshot()));
        run.start(true);
        check(run.successes() == 1 && run.snapshot().get(2) == intact, "retry retains intact output");
    }
}
