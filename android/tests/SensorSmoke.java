package org.silverfox.mobile;

import java.awt.image.BufferedImage;
import java.io.*;
import java.nio.file.Files;
import java.security.MessageDigest;
import java.util.Arrays;
import java.util.Locale;
import java.util.zip.ZipFile;
import javax.imageio.ImageIO;
import javax.imageio.ImageReader;
import javax.imageio.stream.ImageInputStream;
import org.silverfox.mobile.PhotoWorkflow.Item;
import org.silverfox.mobile.PhotoWorkflow.Status;

/** Host-only readback through the production JNI library. All fixtures stay outside Git. */
public final class SensorSmoke {
    private static final String A7 = "250784580ea527442c09004417bb0eead484f2bf3ee8f9121a776ac65bb50d0f";
    private static final RenderSettings STOCK = new RenderSettings("vision3_500t_no_remjet", 0, 0, 0, null, 0, 9);
    private static String profiles;
    private static File dir;

    private static void check(boolean ok, String detail) {
        if (!ok) throw new AssertionError(detail);
    }

    private static String hash(File file) throws Exception {
        MessageDigest digest = MessageDigest.getInstance("SHA-256");
        try (InputStream stream = new FileInputStream(file)) {
            byte[] block = new byte[65536];
            int n;
            while ((n = stream.read(block)) > 0) digest.update(block, 0, n);
        }
        StringBuilder out = new StringBuilder();
        for (byte b : digest.digest()) out.append(String.format(Locale.ROOT, "%02x", b & 255));
        return out.toString();
    }

    private static void jpeg(File path, int width, int height) throws Exception {
        try (ImageInputStream stream = ImageIO.createImageInputStream(path)) {
            ImageReader reader = ImageIO.getImageReaders(stream).next();
            try {
                reader.setInput(stream);
                check("JPEG".equalsIgnoreCase(reader.getFormatName())
                        && reader.getWidth(0) == width && reader.getHeight(0) == height, path.toString());
                javax.imageio.ImageReadParam sample = reader.getDefaultReadParam();
                sample.setSourceSubsampling(8, 8, 0, 0);
                check(reader.read(0, sample) != null, "cannot read JPEG");
            } finally { reader.dispose(); }
        }
    }

    private static WireModels.RenderResult render(File input, File output, RenderSettings settings,
                                                   boolean export, boolean small) throws Exception {
        PhotoPlan header = new PhotoPlan(Native.inspectInput(input.getPath()));
        int factor = export ? header.exportSample(small) : header.previewSample();
        return PhotoRender.render(profiles, input, output, settings, header, export, factor,
                (original, plan, n) -> {
                    check(plan.sensor == null, "RAW reached bitmap sampler");
                    return WorkflowSmoke.subsample(original, plan, n);
                }, null);
    }

    private static double mean(BufferedImage image, boolean near) {
        double sum = 0;
        int count = 0;
        for (int y = 0; y < image.getHeight(); y++) for (int x = 0; x < image.getWidth(); x++) {
            double r = Math.hypot(x - 512, y - 288);
            if (near ? r >= 12 && r <= 35 : r >= 250) {
                sum += (image.getRGB(x, y) >> 16) & 255;
                count++;
            }
        }
        return sum / count;
    }

    private static void halation(File input) throws Exception {
        String legacy = STOCK.toWireRequest().toJson().replace(",\"halation\":1.0", "");
        check(!legacy.contains("halation"), legacy);
        File old = new File(dir, "legacy.jpg");
        WireModels.RenderResult.parseResponse(Native.render(profiles, input.getPath(), old.getPath(), legacy));
        double previous = -1, background = -1;
        for (int strength : new int[]{0, 1, 5}) {
            File out = new File(dir, "lamp-" + strength + ".jpg");
            render(input, out, STOCK.withHalation(strength), false, false);
            if (strength == 1) check(hash(out).equals(hash(old)), "v1 default changed");
            BufferedImage image = ImageIO.read(out);
            double red = mean(image, true), far = mean(image, false);
            System.out.printf(Locale.ROOT, "%dx lamp %.2f background %.2f%n", strength, red, far);
            check(red > previous && (background < 0 || Math.abs(far - background) < 1), "halation readback");
            previous = red;
            background = far;
        }
        for (String value : new String[]{"-0.1", "5.01", "null", "1e999", "NaN"}) {
            String bad = legacy.substring(0, legacy.length()-1) + ",\"halation\":" + value + "}";
            check(Native.render(profiles, input.getPath(), old.getPath(), bad).contains("BAD_REQUEST"), bad);
        }
        for (boolean smaller : new boolean[]{false,true}) {
            File a = new File(dir, "lamp-export-" + smaller + ".jpg");
            File b = new File(dir, "lamp-stock-" + smaller + ".jpg");
            render(input, a, STOCK.withHalation(5), true, smaller);
            render(input, b, STOCK, true, smaller);
            check(!hash(a).equals(hash(b)), "export ignored halation");
            jpeg(a, smaller ? 512 : 1024, smaller ? 288 : 576);
        }
        PhotoWorkflow photo = new PhotoWorkflow();
        photo.reset(1);
        photo.edit(STOCK);
        long id = photo.generation;
        photo.edit(STOCK.withHalation(5));
        check(photo.generation != id && photo.settings.newSample().halation == 5, "halation cache identity");
        PhotoWorkflow.Comparison<String> comparison = new PhotoWorkflow.Comparison<>();
        long first = comparison.begin(), next = comparison.begin();
        check(!comparison.finish(first, "old", "old") && comparison.active(next), "late slider result");
        check(comparison.finish(next, "stock", "five") && !comparison.finish(first, "old", "old")
                && "five".equals(comparison.selected), "comparison overwritten");
        long cancelled = comparison.begin();
        comparison.clear();
        check(!comparison.finish(cancelled, "old", "old") && comparison.selected == null, "selection changed");
    }

    private static final RenderSettings PORTRA = new RenderSettings("kodak_portra_400", 0, 0, 0, null, 0, 9);

    private static RenderSettings creative(double strength, double spread) {
        return PORTRA.withCreative(new WireModels.CreativeHalation(strength, spread));
    }

    private static int red(BufferedImage image, int x, int y) {
        return (image.getRGB(x, y) >>> 16) & 255;
    }

    // Measure added red outside the source relative to a real stock render.
    // r90 is the radius containing 90% of that signal, ignoring JPEG noise.
    private static double[] profile(File output, BufferedImage stock) throws Exception {
        BufferedImage image = ImageIO.read(output);
        int[] rings = new int[150];
        int sum = 0, far = 0, clipped = 0;
        for (int y = 0; y < image.getHeight(); y++) for (int x = 0; x < image.getWidth(); x++) {
            int r = (int) Math.hypot(x - 512, y - 288);
            if (r < 12) continue;
            int sample = red(image, x, y), delta = sample - red(stock, x, y);
            if (sample == 255) clipped++;
            if (r >= rings.length) far = Math.max(far, Math.abs(delta));
            else if (delta > 2) {
                rings[r] += delta;
                sum += delta;
            }
        }
        int radius = 0, accumulated = 0;
        while (accumulated < 0.9 * sum) accumulated += rings[radius++];
        double signal = mean(image, true) - mean(stock, true);
        System.out.printf(Locale.ROOT, "%s delta R[12,35] %.2f r90 %d px far max %d clipped %d%n",
                output.getName(), signal, radius, far, clipped);
        check(far <= 2 && clipped == 0, "haze or clipping outside lamp");
        return new double[]{signal, radius};
    }

    private static void lampProfiles(File lamp) throws Exception {
        File stockFile = new File(dir, "portra-stock.jpg");
        String old = PORTRA.toWireRequest().toJson().replace(",\"halation\":1.0", "");
        check(!old.contains("creativeHalation"), old);
        WireModels.RenderResult.parseResponse(Native.render(profiles, lamp.getPath(), stockFile.getPath(), old));
        BufferedImage stock = ImageIO.read(stockFile);
        // Pinned on the offline x86-64 release host, f59bf39, synthetic night.png.
        String[] v5 = {
            "0969f8e21ec86a8c1d357b9801a1ab6890e541a68aa430048714d64eb9f2b920",
            "fab43b559b0fef983c605899e11712bae90a2793085eeb9efd13927e48d15d7c",
            "9c5a77c0121fcf5ee76dc052f2943a00d97dc53f1d3121c78439eef73ce8c181",
            "01cda00f4782dd3f6e0c5234dbc6d8422621c7207d6d999c69b8c1b3d03881a1"
        };
        double five = 0;
        int index = 0;
        for (double multiplier : new double[]{0, 1, 3.7, 5}) {
            File file = new File(dir, "legacy-" + multiplier + ".jpg");
            render(lamp, file, PORTRA.withHalation(multiplier), false, false);
            if (Boolean.getBoolean("silverfox.checkV5"))
                check(v5[index].equals(hash(file)), "v5 golden changed at " + multiplier);
            if (multiplier == 1) check(hash(file).equals(hash(stockFile)), "old JSON changed");
            if (multiplier == 5) five = profile(file, stock)[0];
            index++;
        }
        double previous = 0, strong = 0;
        for (int strength : new int[]{0, 25, 60, 100}) {
            File file = new File(dir, "strength-" + strength + ".jpg");
            render(lamp, file, creative(strength, 0.45), false, false);
            strong = profile(file, stock)[0];
            if (strength == 0) check(hash(file).equals(hash(stockFile)), "zero strength changed stock");
            else check(strong > previous + 5, "strength did not increase halo");
            previous = strong;
        }
        check(five > 0 && strong > 2 * five && strong > five + 20, "Portra 400 too weak");
        double lastRadius = 0;
        for (double spread : new double[]{0.20, 0.45, 0.80, 1.20}) {
            File file = new File(dir, "spread-" + spread + ".jpg");
            render(lamp, file, creative(100, spread), false, false);
            double radius = profile(file, stock)[1];
            check(radius > lastRadius + 6, "spread did not extend halo");
            lastRadius = radius;
        }
    }

    // The synthetic DNG becomes a horizontal step after active crop and rotation.
    // Compare widths on film rather than counting pixels on three different grids.
    private static double rawEdgeWidth(File output, File baseline) throws Exception {
        BufferedImage image = ImageIO.read(output), stock = ImageIO.read(baseline);
        int h = image.getHeight(), w = image.getWidth(), far = 0;
        double sum = 0, moment = 0;
        for (int y = 0; y < h; y++) for (int x = w / 4; x < 3 * w / 4; x += 8) {
            int delta = red(image, x, y) - red(stock, x, y);
            if (y < h / 4 || y >= 3 * h / 4) far = Math.max(far, Math.abs(delta));
            if (y >= h / 2) continue;
            double distance = (h / 2 - y - 0.5) * 36.0 / h;
            double weight = Math.max(0, delta - 2);
            sum += weight;
            moment += weight * distance * distance;
        }
        double rms = Math.sqrt(moment / sum);
        System.out.printf(Locale.ROOT, "DNG %dx%d edge RMS %.4f mm far max %d%n", w, h, rms, far);
        check(far <= 2 && Math.abs(rms - 0.65) < 0.05, "RAW edge width or background");
        return rms;
    }

    private static void creativeWorkflow(File[] inputs) throws Exception {
        WireModels.Catalog catalog = WireModels.Catalog.parseResponse(Native.catalog(profiles));
        RenderSettings choice = creative(73, 0.65).normalizeForCatalog(catalog);
        check(choice.newSample().creative.equals(choice.creative), "seed lost optics");
        check(choice.stockComparison().equals(PORTRA.normalizeForCatalog(catalog)), "stock baseline");
        Strings words = Strings.EN;
        check(words.strengthValue(73).contains("73%") && words.spreadValue(0.65).contains("0.65 mm")
                && !words.creativeHelp().isEmpty(), "creative values");
        for (double bad : new double[]{Double.NaN, Double.POSITIVE_INFINITY, -1, 101}) {
            try { creative(bad, 0.45); throw new AssertionError("invalid strength"); }
            catch (IllegalArgumentException expected) {}
            try { creative(60, bad); throw new AssertionError("invalid spread"); }
            catch (IllegalArgumentException expected) {}
        }

        String[][] hashes = new String[inputs.length][2];
        for (int i = 0; i < inputs.length; i++) {
            File input = inputs[i];
            PhotoWorkflow photo = new PhotoWorkflow();
            photo.reset(1);
            photo.edit(choice);
            PhotoWorkflow.Comparison<File> comparison = new PhotoWorkflow.Comparison<>();
            long stale = comparison.begin(), latest = comparison.begin();
            File baseline = new File(dir, i + "-baseline.jpg"), selected = new File(dir, i + "-choice.jpg");
            render(input, baseline, choice.stockComparison(), false, false);
            render(input, selected, choice, false, false);
            check(!comparison.finish(stale, selected, baseline) && comparison.finish(latest, baseline, selected)
                    && !hash(comparison.stock).equals(hash(comparison.selected)), "comparison ignored creative");
            check(!photo.previewReady() && !photo.exportable(photo.generation), "comparison became exportable");
            double previewWidth = i == 1 ? rawEdgeWidth(selected, baseline) : 0;
            long id = photo.start(false);
            RenderSettings snapshot = photo.request;
            File preview = new File(dir, i + "-develop.jpg");
            WireModels.RenderResult result = render(input, preview, snapshot, false, false);
            check(result.creative.equals(choice.creative) && hash(preview).equals(hash(selected)), "Develop drift");
            check(photo.record(id, 0, new Item(input.getName(), Status.PREVIEW, null, "", null, result)), "preview");
            photo.finish(id, false);
            System.out.printf(Locale.ROOT, "%s source %dx%d Develop %dx%d strength %.0f spread %.2f%n",
                    input.getName(), result.sourceWidth, result.sourceHeight, result.width, result.height,
                    result.creative.strength, result.creative.spread);
            for (int size = 0; size < 2; size++) {
                File out = new File(dir, i + "-single-" + size + ".jpg");
                result = render(input, out, snapshot, true, size == 1);
                File reference = new File(dir, i + "-stock-" + size + ".jpg");
                render(input, reference, snapshot.stockComparison(), true, size == 1);
                if (i == 1) check(Math.abs(rawEdgeWidth(out, reference) / previewWidth - 1) < 0.05,
                        "RAW spread changed with render size");
                hashes[i][size] = hash(out);
                check(!hash(reference).equals(hashes[i][size]), "export ignored creative");
                check(photo.completePhoto(id, new Item(input.getName(), size == 0 ? Status.READY : Status.REDUCED,
                        out, "", null, result)) && photo.exportable(id), "single export");
                jpeg(out, (i == 0 ? 1024 : 768) >> size, (i == 0 ? 576 : 1280) >> size);
            }
            photo.edit(choice.withCreative(new WireModels.CreativeHalation(74, 0.65)));
            check(!photo.exportable(id) && photo.generation != id && snapshot.creative.strength == 73, "strength stale");
            id = photo.generation;
            photo.edit(choice.withCreative(new WireModels.CreativeHalation(74, 0.70)));
            check(photo.generation != id, "spread cache identity");
            long cancelled = comparison.begin();
            comparison.clear();
            check(!comparison.finish(cancelled, baseline, selected), "cancelled comparison");
        }
        for (int size = 0; size < 2; size++) {
            PhotoWorkflow batch = new PhotoWorkflow();
            batch.reset(inputs.length);
            batch.edit(choice);
            long id = batch.start(false);
            for (int i = 0; i < inputs.length; i++) {
                File out = new File(dir, i + "-batch-" + size + ".jpg");
                WireModels.RenderResult result = render(inputs[i], out, batch.request, true, size == 1);
                check(hashes[i][size].equals(hash(out)), "batch differs from single");
                check(batch.record(id, i, new Item(inputs[i].getName(), size == 0 ? Status.READY : Status.REDUCED,
                        out, "", null, result)), "batch item");
                System.out.println(inputs[i].getName() + " batch = single " + result.width + "x" + result.height);
            }
            batch.finish(id, false);
            check(batch.exportable(id) && batch.successes() == inputs.length, "batch incomplete");
        }
    }

    private static void streamCap() throws Exception {
        InputStream huge = new InputStream() {
            public int read() { return 0; }
            public int read(byte[] data, int offset, int len) {
                data[offset] = data[offset+1] = 73;
                data[offset+2] = 42;
                data[offset+3] = 0;
                return len;
            }
        };
        try {
            InputMedia.stageToPrivateCache(huge, dir, "photo.png", "image/png", 12);
            throw new AssertionError("unbounded RAW stream");
        } catch (InputMedia.MediaException e) {
            check(e.kind == InputMedia.ErrorKind.TOO_LARGE && e.getMessage().contains("96"), "RAW cap");
        }
    }

    private static void sensor(File source, PhotoPlan plan, boolean arw) throws Exception {
        int w = arw ? 6000 : 768, h = arw ? 4000 : 1280;
        int pw = arw ? 1024 : 614, ph = arw ? 683 : 1024;
        check(plan.orientedWidth() == w && plan.orientedHeight() == h && (arw ? "ARW" : "DNG").equals(plan.sensor),
                "wrong active crop or orientation");
        File before = new File(dir, plan.sensor + "-before.jpg");
        WireModels.parseEnvelope(Native.sensorPreview(source.getPath(), before.getPath()));
        jpeg(before, pw, ph);
        if (!arw) {
            BufferedImage image = ImageIO.read(before);
            check((image.getRGB(300, 900) & 255) > (image.getRGB(300, 100) & 255) + 60, "CFA rotation");
        }
        File developed = new File(dir, plan.sensor + "-develop.jpg");
        render(source, developed, STOCK.withHalation(5), false, false);
        jpeg(developed, pw, ph);
        File max = new File(dir, plan.sensor + "-max.jpg");
        render(source, max, STOCK.withHalation(5), true, false);
        jpeg(max, w, h);
        if (arw) {
            // On a private test copy only, destroy both JPEG payloads in CC0 item 2414.
            File stripped = new File(dir, "no-previews.raw");
            Files.copy(source.toPath(), stripped.toPath(), java.nio.file.StandardCopyOption.REPLACE_EXISTING);
            try (RandomAccessFile copy = new RandomAccessFile(stripped, "rw")) {
                copy.seek(151714); copy.write(new byte[1150105]);
                copy.seek(43242); copy.write(new byte[10456]);
            }
            File repeat = new File(dir, "no-previews.jpg");
            render(stripped, repeat, STOCK.withHalation(5), false, false);
            check(hash(repeat).equals(hash(developed)), "embedded preview affected Develop");
            Files.delete(stripped.toPath());
        }
        System.out.println(plan.sensor + " preview " + pw + "x" + ph + ", Max " + w + "x" + h);
    }

    // Offsets below are specific to the two pinned CC0 raw.pixls.us files.
    private static void a9(File source, boolean compressed) throws Exception {
        String expected = compressed
                ? "598bbc828c279528f504c51a10418521b17a90a25b198368f65e19cfda9e3711"
                : "22c2158c9796386dba28d7cf040a1ca70f4ec2c927ec50771b78bfb523e21c29";
        check(expected.equals(hash(source)), "unexpected ILCE-9 fixture " + source);
        File staged;
        try (InputStream in = new FileInputStream(source)) {
            staged = InputMedia.stageToPrivateCache(in, dir, source.getName(), "application/octet-stream", 0).file;
        }
        try {
            String name = source.getName();
            String[] original = a9Outputs(staged, name);
            try (RandomAccessFile copy = new RandomAccessFile(staged, "rw")) {
                copy.seek(151714);
                copy.write(new byte[compressed ? 398026 : 393347]);
                copy.seek(43056);
                copy.write(new byte[compressed ? 9432 : 9334]);
            }
            check(Arrays.equals(original, a9Outputs(staged, name + "-stripped")), "embedded JPEG affected " + name);
            System.out.println(name + " identical without both embedded JPEGs: before 1024x683 " + original[0]
                    + ", Develop 1024x683 " + original[1] + ", saved 6000x4000 " + original[2]);
            // Mutate one field at a time on the staged copy. Use the low byte
            // of each inline value, except for the out-of-line DefaultCropSize.
            int raw = compressed ? 147952 : 147854;
            try (RandomAccessFile copy = new RandomAccessFile(staged, "rw")) {
                copy.seek(raw + 394);
                int crop = Integer.reverseBytes(copy.readInt());
                for (int offset : new int[]{raw + 46, raw + 58, raw + 166, raw + 250, crop}) {
                    copy.seek(offset);
                    int old = copy.readUnsignedByte();
                    copy.seek(offset);
                    copy.writeByte(old ^ 1);
                    rejectArw(staged);
                    copy.seek(offset);
                    copy.writeByte(old);
                }
                copy.setLength(copy.length() - 1);
                rejectArw(staged);
            }
            check(expected.equals(hash(source)), "original changed");
        } finally {
            Files.delete(staged.toPath());
        }
    }

    private static void rejectArw(File file) throws Exception {
        try {
            new PhotoPlan(Native.inspectInput(file.getPath()));
            throw new AssertionError("accepted damaged ARW");
        } catch (WireModels.WireException e) {
            check("INPUT".equals(e.code) && e.wireMessage.contains("RAW"), e.toString());
        }
    }

    private static String[] a9Outputs(File input, String name) throws Exception {
        PhotoPlan plan = new PhotoPlan(Native.inspectInput(input.getPath()));
        check("ARW".equals(plan.sensor) && plan.orientation == 1 && plan.width == 6000 && plan.height == 4000,
                "wrong ILCE-9 header");
        File before = new File(dir, name + "-before.jpg"), preview = new File(dir, name + "-develop.jpg");
        File full = new File(dir, name + "-full.jpg"), saved = new File(dir, name + "-saved.jpg");
        WireModels.parseEnvelope(Native.sensorPreview(input.getPath(), before.getPath()));
        jpeg(before, 1024, 683);
        render(input, preview, STOCK, false, false);
        jpeg(preview, 1024, 683);
        check(!hash(before).equals(hash(preview)), "Develop bypassed film");
        WireModels.RenderResult result = render(input, full, STOCK, true, false);
        Item item = new Item(name, Status.READY, full, "", null, result);
        PhotoWorkflow.writeAndClose(java.util.Collections.singletonList(item), STOCK, new FileOutputStream(saved));
        jpeg(saved, 6000, 4000);
        check(hash(full).equals(hash(saved)), "save changed JPEG");
        return new String[]{hash(before), hash(preview), hash(saved)};
    }

    private static void rawReadback(File source, String format, int width, int height) throws Exception {
        File staged;
        try (InputStream in = new FileInputStream(source)) {
            staged = InputMedia.stageToPrivateCache(in, dir, "camera-file", "application/octet-stream", -1).file;
        }
        File before = new File(dir, "raw-before.jpg"), preview = new File(dir, "raw-preview.jpg");
        File full = new File(dir, "raw-full.jpg"), saved = new File(dir, "raw-saved.jpg");
        try {
            PhotoPlan plan = new PhotoPlan(Native.inspectInput(staged.getPath()));
            check(format.equals(plan.sensor) && plan.orientedWidth() == width && plan.orientedHeight() == height,
                    "wrong RAW header for " + format + " " + plan.dimensions(1));
            java.util.Map<String, Object> comparison = WireModels.parseEnvelope(
                    Native.sensorPreview(staged.getPath(), before.getPath()));
            int beforeW = Json.reqInt(comparison, "width"), beforeH = Json.reqInt(comparison, "height");
            check(Math.max(beforeW, beforeH) <= 1024, "comparison exceeds preview bounds");
            jpeg(before, beforeW, beforeH);
            WireModels.RenderResult developed = render(staged, preview, STOCK, false, false);
            jpeg(preview, developed.width, developed.height);
            check(developed.width == beforeW && developed.height == beforeH, "preview dimensions disagree");
            WireModels.RenderResult result = render(staged, full, STOCK, true, false);
            Item item = new Item("sensor", Status.READY, full, "", null, result);
            PhotoWorkflow.writeAndClose(java.util.Collections.singletonList(item), STOCK, new FileOutputStream(saved));
            jpeg(saved, width, height);
            check(hash(full).equals(hash(saved)), "saved JPEG changed");
            System.out.println(format + " comparison and Develop " + beforeW + "x" + beforeH
                    + ", saved " + width + "x" + height);
        } finally {
            for (File file : new File[]{staged, before, preview, full, saved}) Files.deleteIfExists(file.toPath());
        }
    }

    private static void mixedRawBatch(File fixtures) throws Exception {
        File[] sources = {new File(fixtures, "synthetic.nef"), new File(fixtures, "plain.tiff"),
                new File(fixtures, "synthetic.pef"), new File(fixtures, "ordinary.jpg")};
        PhotoWorkflow batch = new PhotoWorkflow();
        batch.reset(sources.length);
        batch.edit(STOCK);
        long id = batch.start(false);
        for (int i = 0; i < sources.length; i++) {
            File staged;
            try (InputStream in = new FileInputStream(sources[i])) {
                staged = InputMedia.stageToPrivateCache(in, dir, "camera.ARW", "image/x-nikon-nef", -1).file;
            }
            try {
                PhotoPlan plan = new PhotoPlan(Native.inspectInput(staged.getPath()));
                check(i != 1, "ordinary TIFF reached the batch renderer");
                check(java.util.Objects.equals(plan.sensor, i == 0 ? "NEF" : i == 2 ? "PEF" : null),
                        "batch detected the wrong input format");
                File out = new File(dir, "raw-batch-" + i + ".jpg");
                WireModels.RenderResult result = render(staged, out, batch.request, true, true);
                jpeg(out, (plan.orientedWidth() + 1) / 2, (plan.orientedHeight() + 1) / 2);
                check(batch.record(id, i, new Item(sources[i].getName(), Status.REDUCED, out, "", null, result)),
                        "cannot record batch render");
            } catch (WireModels.WireException error) {
                check(i == 1 && "INPUT".equals(error.code), error.toString());
                batch.record(id, i, new Item(sources[i].getName(), Status.FAILED, null, error.wireMessage));
            } finally {
                Files.delete(staged.toPath());
            }
        }
        batch.finish(id, false);
        File zip = new File(dir, "raw-batch.zip");
        PhotoWorkflow.writeAndClose(batch.snapshot(), batch.request, new FileOutputStream(zip));
        try (ZipFile saved = new ZipFile(zip)) { check(batch.successes() == 3 && saved.size() == 3, "mixed RAW ZIP"); }
    }

    private static void malformed(File fixtures) {
        for (String bad : new String[]{"cycle", "huge", "short", "outside", "crop", "jpeg", "black", "planes", "phase", "wrong-frame"}) {
            File file = new File(fixtures, bad + ".dng");
            String inspected = Native.inspectInput(file.getPath());
            String rendered = Native.render(profiles, file.getPath(), new File(dir, "bad.jpg").getPath(),
                    STOCK.toWireRequest().toJson());
            String code = "huge".equals(bad) ? "LIMIT" : "INPUT";
            check(inspected.contains("\"code\":\"" + code + "\"")
                    && rendered.contains("\"code\":\"" + code + "\""), bad);
        }
    }

    public static void main(String[] args) throws Exception {
        profiles = args[0];
        File fixtures = new File(args[1]), sony = new File(args[2]);
        dir = new File(args[3]);
        check(dir.mkdirs() || dir.isDirectory(), "scratch directory");
        if ("--file".equals(args[2])) {
            rawReadback(fixtures, args[4], Integer.parseInt(args[5]), Integer.parseInt(args[6]));
            return;
        }
        if ("--a9".equals(args[2])) {
            a9(new File(fixtures, "ilce9-compressed.ARW"), true);
            a9(new File(fixtures, "ilce9-uncompressed.ARW"), false);
            System.out.println("SensorSmoke ILCE-9 passed");
            return;
        }
        if ("--synthetic".equals(args[2])) {
            File lamp = new File(fixtures, "night.png");
            halation(lamp);
            lampProfiles(lamp);
            creativeWorkflow(new File[]{lamp, new File(fixtures, "rotated.dng")});
            for (String name : new String[]{"big-endian", "packed-12", "packed-14", "tiled", "lossless"}) {
                rawReadback(new File(fixtures, name + ".dng"), "DNG", 768, 1280);
            }
            rawReadback(new File(fixtures, "synthetic.nef"), "NEF", 784, 1248);
            rawReadback(new File(fixtures, "synthetic.pef"), "PEF", 1248, 780);
            malformed(fixtures);
            mixedRawBatch(fixtures);
            streamCap();
            System.out.println("SensorSmoke synthetic passed");
            return;
        }
        check(A7.equals(hash(sony)), "unexpected ARW");
        streamCap();
        File lamp = new File(fixtures, "night.png");
        halation(lamp);
        malformed(fixtures);
        File[] sources = {new File(fixtures, "plain.tiff"), new File(fixtures, "rotated.dng"),
                new File(fixtures, "mislabeled.arw"), sony, new File(fixtures, "outside.dng"), lamp};
        PhotoWorkflow batch = new PhotoWorkflow();
        batch.reset(sources.length);
        batch.edit(STOCK.withHalation(5));
        long id = batch.start(false);
        for (int i = 0; i < sources.length; i++) {
            File original = sources[i];
            String initial = hash(original);
            File file;
            try (InputStream in = new FileInputStream(original)) {
                file = InputMedia.stageToPrivateCache(in, dir, i == 5 ? "wrong.arw" : "wrong.jpg",
                        "application/octet-stream", 0).file;
            }
            try {
                PhotoPlan plan = new PhotoPlan(Native.inspectInput(file.getPath()));
                check(i % 2 == 1, "accepted a non-sensor TIFF");
                if (i != 5) sensor(file, plan, i == 3);
                File out = new File(dir, i + "-smaller.jpg");
                WireModels.RenderResult result = render(file, out, batch.request, true, true);
                jpeg(out, plan.orientedWidth() / 2, plan.orientedHeight() / 2);
                if (i == 5) check(hash(out).equals(hash(new File(dir, "lamp-export-true.jpg"))), "batch setting");
                check(batch.record(id, i, new Item(original.getName(), Status.REDUCED, out, "", null, result)), "batch success");
            } catch (WireModels.WireException error) {
                check(i % 2 == 0 && "INPUT".equals(error.code), error.toString());
                batch.record(id, i, new Item(original.getName(), Status.FAILED, null, error.getMessage()));
            }
            check(initial.equals(hash(original)) && initial.equals(hash(file)), "source modified");
            System.out.println(original.getName() + " " + initial + " " + batch.snapshot().get(i).status);
            Files.delete(file.toPath());
        }
        batch.finish(id, false);
        check(batch.successes() == 3, "mixed results");
        File zip = new File(dir, "mixed.zip");
        PhotoWorkflow.writeAndClose(batch.snapshot(), batch.request, new FileOutputStream(zip));
        try (ZipFile saved = new ZipFile(zip)) { check(saved.size() == 3, "ZIP success count"); }
        System.out.println("SensorSmoke passed");
    }
}
