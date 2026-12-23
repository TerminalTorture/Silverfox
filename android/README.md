# Silverfox Android

Offline-only Android application for Silverfox built directly with the Android SDK and plain Java framework APIs (no Gradle or AndroidX, with a Rust engine including rawler 0.8.0).

## Architecture

- **Manifest & Resources**: `AndroidManifest.xml` (no network, camera, or storage permissions; `minSdk 26`, `targetSdk 35`, `extractNativeLibs="false"`) and `res/` (vector adaptive launcher icons, light and dark palette colors, English resources).
- **JNI Contract**: `src/org/silverfox/mobile/Native.java` (`final class Native`, loads `silverfox_mobile`, exposes `catalog`, `inspectInput`, `sensorPreview`, `render` and `renderWithProgress` with wire protocol `v=1` JSON).
- **Verified Asset Promotion**: `ProfileAssets.java` reads the build-generated `manifest.sha256`, verifies every staged film/print profile (`profiles/film/*.json`, `profiles/print/*.json`), `profiles/CHANGELOG.txt`, `profiles/SPEKTRAFILM_LICENSE.txt`, and root `LICENSES.md`, and atomically promotes them into an app-private versioned directory.
- **SAF Media Handling**: `InputMedia.java` uses Storage Access Framework (`ACTION_OPEN_DOCUMENT` / `ACTION_CREATE_DOCUMENT`), routes by file signature and counts actual stream bytes into private cache. JPEG/PNG allow 64 MiB and RAW allows 96 MiB. Native inspection validates the container before use.
- **Concurrency & Lifecycle**: `RenderController.java` uses a single background executor, immutable state snapshots, generation-based stale-result guarding, retained render output across rotation (`onRetainNonConfigurationInstance`), cooperative cancellation, and retry.
- **Controls** — `MainActivity.java` and `PreviewView.java` provide full-frame Develop previews, Film → Camera → Print controls, keyboard focus rings, reduced motion, Reset and Sources & About. Android and the Java host preview use English. Older activity state opens in English and Develop, ignoring the legacy `ko` and `mode` keys. **Light mode** and **Dark mode** keep the existing palettes and Android’s saved `dark` flag.

## Photo workflow

**Choose photo → pick a film → Save → choose a size.** The app starts a preview 320 ms after import or the last edit. Release a slider to apply its value. Hold the preview to see the original. Export develops the staged original at the chosen size. The app confirms the save when the destination stream closes successfully.

### Grain and Diffusion Filter

**Grain** runs from **0% · Off** to **1000%**. Tap the percentage to return to **100% · As Shot on Film**. This uses the selected film’s grain profile. Higher values exaggerate the effect. Saved multipliers and the internal seed are retained. Preview and export sample different pixel grids, so individual specks can move.

**Diffusion Filter** is optional pre-film lens diffusion. Try **Subtle**, **Medium** or **Strong** for glow around bright lights. **Off** is the default. It works on scene light before the film layers, independently of halation, using mobile-tuned strengths (`0.24` / `0.72` / `1.44`, compared to desktop's `0.12` / `0.36` / `0.72`) across both live preview and full export while keeping **Off** bit-identical to legacy output. For compatibility with saved Android activity state and JNI wire protocol v1, the legacy internal identifier `blackMist` is retained in both the optional v1 request field (`off`, `subtle`, `medium` or `strong`, omitted when `off`) and saved instance state. The wire value for `grain` is a multiplier from 0 through 10.

### Choosing and saving photos

Choose one to 64 JPEG, opaque static PNG or supported camera RAW documents. Choose **All files** if the provider hides RAW files under another MIME type. The picker reads each original into private storage without modifying the provider file. A single selection opens an oriented preview.

- The app makes a preview up to 1024 px on the long edge. The maximum export dimensions shown before and after preview come from the oriented original. For example, a 6720 × 4480 source offers **Maximum** at 6720 × 4480 and **Save Smaller Photo** at 3360 × 2240. EXIF rotation can swap those axes. The 1680 × 1120 preview input and 1024 × 683 preview result never set the export size.
- **Maximum** renders the pristine staged file as supplied, with no sampling or automatic reduction on failure. **Save Smaller Photo** separately samples the original by a power of two, at least 2 and enough to fit a 4096 px long edge. If the decoder can round an odd axis either way, the dialog shows an upper bound and the prepared result shows the actual dimensions. A one-pixel image has only one possible size. Changing sizes keeps the prior JPEG until the new one succeeds. Cancelling or a recoverable failure leaves the choice available.
- Hold still with one finger to compare the sampled original at the same position and scale. Pinch to zoom between fit and 8×, drag to pan, and double tap to reset. Dragging, another pointer, cancellation and leaving the view end comparison. Zoom and pan only affect the display.
- Changes to the source or render settings invalidate the photo export. Cached exports survive a cancelled picker and a failed destination write. Missing or damaged outputs require an explicit new render. Cancellation suppresses late output immediately. A running native call may finish before the worker takes the next job.

### RAW photos

Silverfox uses rawler 0.8.0's camera profiles and the same sensor development as Linux. The Android input check accepts selected Bayer layouts in DNG, Sony ARW, Nikon NEF and Pentax PEF. Camera and compression variants can differ within a format.

- DNG accepts 12-, 14- and 16-bit classic TIFF in either byte order, with bounded uncompressed or lossless JPEG strips or tiles. An RGB Bayer pattern, camera colour matrix and integer crop are required.
- Sony ARW accepts a single ARW2 strip or supported uncompressed 16-bit storage. The RX100 II and both tested α9 variants use rawler's calibration. Other Sony encodings need their own bounds.
- Nikon NEF and Pentax PEF accept selected Bayer strip layouts with bounded MakerNote directories. Host verification for these families used generated files.

The picker recognizes common vendor MIME types and generic binary files. The app checks file signatures, RAW layout and the selected decoder on the staged bytes. Ordinary TIFF, CR2, CR3, RAF, ORF and RW2 are outside the current Android support. The original comparison is a daylight-balanced sRGB render of the sensor data. Embedded JPEG previews are never decoded.

The RAW limit is 96 MiB encoded, with a raster of 16–16,384 px per axis and up to 32 MP, including tile padding. Native checks bound the TIFF graph to 16 directories with up to 512 entries each, a 4 MiB metadata budget and up to 4096 strips or tiles. The **Maximum** size uses the oriented sensor crop, such as 5472 × 3648 for the RX100 II.

Large previews bin Bayer samples before RGB conversion, with the sampling factor bounded using the entire sensor raster. Develop and the before view are capped at 1024 px. Maximum demosaics at original resolution. Smaller bins the original CFA by at least two, with a 4096 px maximum edge. Both sizes start again from the staged RAW.

### Halation

Move **Halation** from 0× (off) through 1× (stock) to 5× in 0.1× steps. Glow depends on the stock and the scene. On a single photo, tap **Halation preview** to compare against the stock. Hold the sampled image for the stock comparison. Both renders use the same source, settings and seed except for halation. Moving the slider, changing sources, starting another operation or closing the comparison invalidates late frames. The main preview refreshes automatically. The comparison never becomes a saveable result.

**Creative Halation** is an artistic option for Develop, off by default. It adds a second exposure to the setting above. For a strong lamp halo, keep Halation at 1×, enable Creative, and set Strength to 100% with Spread at 0.45 mm. Strength runs from 0 to 100% in 1% steps and defaults to 60%. Spread runs from 0.20 to 1.20 mm in 0.05 mm steps and defaults to 0.45 mm. Tap either value to reset it. Switching Creative off removes the extra exposure and resets both values. **Back to the real film** restores 1× and switches Creative off. Hold the comparison to see 1× with Creative off.

The extra pass works per emulsion layer before development. It averages light above a soft highlight threshold, blurs it with a normalized mirrored Gaussian approximation, and adds only the positive difference from the local highlight level. A soft shoulder limits the returned light. Each layer takes its relative weight from the film profile. A uniform field receives no extra exposure. The artistic spill adds energy around highlights, so the overall image integral can increase. Spread is the blur sigma in film millimetres on a 36 mm frame. Highlight isolation precedes area reduction to a grid of at most 1024 × 1024 samples. Bilinear interpolation maps the result back to pixel centres. The grid and two transposes together take at most 12 MiB plus small row buffers after each layer's stock FFT is released. Spread never increases the FFT dimensions.

The optional v1 JSON field `halation` defaults to 1.0 and accepts finite values from 0 through 5. Omit `creativeHalation` for legacy output. The optional object `"creativeHalation":{"strength":60,"spread":0.45}` requires both finite numbers within the slider bounds. Null, arrays, extra keys and creative settings on crystal requests are invalid. A successful creative photo result echoes this object. Both controls and the stock multiplier are part of photo cache identity and the immutable batch, Develop and export requests. The internal crystal API remains available to native clients. For RAW only, `smallerRaw: true` with `fullResolution: true` requests the complete explicitly reduced sensor grid.

### Batches

**Develop batch** uses one settings snapshot and renders originals sequentially. Choose **Maximum** for each original’s oriented resolution or explicitly choose **Smaller copies** for the entire run. Each row shows the planned dimensions during rendering and actual dimensions on success. The app records individual errors and continues. **Retry remaining** offers the same size choice for unfinished items only. Reduced items have a `smaller-` filename marker.

**Review results** samples cached outputs for display and marks missing or damaged JPEGs for retry. **Save Photos ZIP** writes only successful photos, with numbered names. **Edit batch** clears the results after confirmation and retains the selected URIs. The provider is read again for a new batch run or an unfinished item.

Use a destination provider with read/write file descriptors and a fresh empty file. A failed write can leave an incomplete document. The app never truncates or deletes it. Retry picks a new destination. Rotation retains the session. Process death and cache eviction can remove results or temporary URI access.

## Building the APK (`android/build.sh`)

Prerequisites:
- Pinned **JDK 17** (`JAVA_HOME` or `SILVERFOX_JDK17`) compiling Java 8 bytecode
- **Android SDK** (`ANDROID_SDK_ROOT`) with **Platform 35** and **Build-Tools 35.0.0** installed after explicit human acceptance of Android SDK license terms (`$ANDROID_SDK_ROOT/licenses/android-sdk-license` — never auto-accepted or bypassed by `build.sh`)
- **NDK r29** (`29.0.14206865`) and **Rust 1.95.0**, with an actual ARM64 `libsilverfox_mobile.so` at `target/aarch64-linux-android/release/libsilverfox_mobile.so` (or via `SILVERFOX_SO`)

On a Linux x86-64 build machine, after reviewing and accepting the SDK terms yourself, install `platforms;android-35`, `build-tools;35.0.0`, and `ndk;29.0.14206865` in `ANDROID_SDK_ROOT`. With the JDK and Rust toolchain available:

```sh
rustup target add --toolchain 1.95.0 aarch64-linux-android
export PATH="$JAVA_HOME/bin:$PATH"
export ANDROID_NDK_HOME="$ANDROID_SDK_ROOT/ndk/29.0.14206865"
export CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER="$ANDROID_NDK_HOME/toolchains/llvm/prebuilt/linux-x86_64/bin/aarch64-linux-android26-clang"
CARGO_BUILD_JOBS=1 CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_OPT_LEVEL=2 CARGO_PROFILE_RELEASE_CODEGEN_UNITS=32 \
  cargo +1.95.0 build --release --locked -p silverfox-mobile --lib --target aarch64-linux-android
./android/build.sh
```

Output: `android/out/Silverfox-debug.apk` (16 KiB page-aligned via `zipalign -P 16` and signed with a debug keystore kept outside the tracked repository under `${XDG_DATA_HOME:-$HOME/.local/share}/silverfox-android/debug.keystore`).

## Release and headless checks

Run from the repository root with JDK 17 and the pinned Rust toolchain. These checks use generated images and the production host JNI library. The workflow test uses ImageIO source subsampling in place of Android BitmapFactory. It exercises preview and full photo outputs, a mixed-size ZIP, source integrity, stale results, failed imports, cancellation and gesture math. HostSmoke also checks the internal crystal API.

```bash
export CARGO_BUILD_JOBS=1 CARGO_PROFILE_RELEASE_LTO=false
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$PWD/target}"
J=android/src/org/silverfox/mobile
cargo +1.95.0 test --release --locked -p silverfox-core --no-default-features --test engine one_shot_export
cargo +1.95.0 test --release --locked -p silverfox-mobile -- --test-threads=1
cargo +1.95.0 build --release --locked -p silverfox-mobile --lib
javac --release 8 -d android/build/host "$J/Native.java" android/tests/HostSmoke.java
java -Xcheck:jni -Djava.library.path="$CARGO_TARGET_DIR/release" -cp android/build/host HostSmoke profiles
javac --release 8 -d android/build/workflow "$J"/{Native,Json,WireModels,InputMedia,PhotoImport,PhotoPlan,PhotoRender,PhotoWorkflow,RenderSettings,PreviewGesture,Strings}.java android/tests/WorkflowSmoke.java
java -Xmx256m -Xcheck:jni -Djava.awt.headless=true -Djava.library.path="$CARGO_TARGET_DIR/release" -cp android/build/workflow org.silverfox.mobile.WorkflowSmoke profiles
javac --release 8 -cp "$ANDROID_SDK_ROOT/platforms/android-35/android.jar" -d android/build/check "$J"/*.java
```

Run the Creative and RAW checks with generated PNG, DNG, NEF and PEF inputs. The optional `silverfox.checkV5` flag checks release JPEG hashes captured at `f59bf39` on x86-64 Linux with Rust 1.95.0. Omit the flag on other architectures where FFT rounding may differ.

```bash
work=$(mktemp -d)
export RAYON_NUM_THREADS=2
cargo +1.95.0 test --offline --locked --release -p silverfox-core --lib creative -- --test-threads=1 --nocapture
cargo +1.95.0 test --offline --locked --release -p silverfox-core --test engine -- creative one_shot_export --test-threads=1 --nocapture
python3 android/tests/sensor_fixtures.py "$work/inputs"
javac --release 8 -cp android/build/workflow -d android/build/workflow android/tests/SensorSmoke.java
java -Xmx256m -Xcheck:jni -Djava.awt.headless=true -Dsilverfox.checkV5=true -Djava.library.path="$CARGO_TARGET_DIR/release" \
  -cp android/build/workflow org.silverfox.mobile.SensorSmoke profiles "$work/inputs" --synthetic "$work/results"
```

For the separate Sony sensor test use a scratch directory outside the checkout, Python with Pillow and the local CC0 Raw.pixls.us item 2414. Set `ARW` to that file. The harness verifies its pinned SHA-256 before reading any sensor data. It checks JPEG readback, v1 byte equality, comparison generations, source hashes, unsupported TIFF and damaged DNG rejection, both export sizes and a mixed batch ZIP.

```bash
work=$(mktemp -d)
python3 android/tests/sensor_fixtures.py "$work/inputs"
javac --release 8 -cp android/build/workflow -d android/build/workflow android/tests/SensorSmoke.java
java -Xmx256m -Xcheck:jni -Djava.awt.headless=true -Djava.library.path="$CARGO_TARGET_DIR/release" \
  -cp android/build/workflow org.silverfox.mobile.SensorSmoke profiles "$work/inputs" "$ARW" "$work/results"
```

To check the α9, put raw.pixls.us CC0 items 1541 and 1542 in a scratch directory named by `A9` as `ilce9-compressed.ARW` and `ilce9-uncompressed.ARW`. Keep the originals outside Git. After compiling SensorSmoke as above, run

```bash
java -Xmx256m -Xcheck:jni -Djava.awt.headless=true -Djava.library.path="$CARGO_TARGET_DIR/release" \
  -cp android/build/workflow org.silverfox.mobile.SensorSmoke profiles "$A9" --a9 "$work/results"
```

For each pinned source the harness checks the staged file, reads back the 1024 × 683 sensor and Develop previews and the saved 6000 × 4000 JPEG, then repeats after zeroing both embedded JPEGs on the private copy. All three outputs must be byte-identical to their respective first renders. It also checks rejection of altered layout fields and a truncated strip.

On a device, verify RAW selection and the All files fallback, halation slider updates and hold comparison across rotation, rotated and mirrored large JPEG/PNG sampling, maximum and smaller choices before and after a failed save, peak memory, the system picker, a stalled provider, restoration of the selected theme after rotation, press/release, pinch and pan inside the scroll view, TalkBack focus on the Grain reset and Diffusion Filter levels, and a mixed batch saved after cancelling the first destination.

## Host Swing Fallback

Interactive desktop fallback driving the same production `Native` JNI bridge, wire models, English copy, Light mode and Dark mode palettes, and bounded JPEG/PNG/RAW staging. Swing saves the preview JPEG. Use the Android workflow for original-resolution export.

```sh
javac -source 8 -target 8 -d /tmp/sf-host \
  android/src/org/silverfox/mobile/Native.java \
  android/src/org/silverfox/mobile/Json.java \
  android/src/org/silverfox/mobile/WireModels.java \
  android/src/org/silverfox/mobile/RenderSettings.java \
  android/src/org/silverfox/mobile/PhotoWorkflow.java \
  android/src/org/silverfox/mobile/Strings.java \
  android/src/org/silverfox/mobile/ThemePalette.java \
  android/src/org/silverfox/mobile/InputMedia.java \
  android/host/HostPreviewApp.java

java -Djava.library.path=target/release -cp /tmp/sf-host HostPreviewApp profiles
```

## Scope and limits

The `org.silverfox.mobile` app (version code 8, version 0.8.0) accepts JPEG and opaque static PNG files up to 64 MiB. Header checks reject dimensions above 16,384 px per axis or 64 MP, incomplete containers, alpha and animation before full pixel allocation. RAW has the separate limits above. Android samples JPEG/PNG preview inputs above 2048 px on the long edge by powers of two before native preview resizing. The separate before image is sampled above 1536 px. Sampled working copies use sRGB JPEG95, which can change color and fine detail. These temporary files are separate from the pristine staged input.

The mobile bridge checks metadata before decoder construction. It limits JPEG ICC segments to 4 MiB in total. PNG profiles and compressed text share a 4 MiB decompressed budget, with at most 1024 ancillary chunks per PNG. Accepted color profiles pass through unchanged to the decoder.

For JPEG/PNG, Android and native code use the same encoded byte, dimension and pixel limits for inspection and rendering. The maximum decoded raster is 64 million pixels at six bytes per pixel (opaque RGB16). The separate 80 MiB codec allocation setting applies to internal buffers where the decoder supports it. The app does not query phone RAM to decide eligibility.

Full statistical export releases the source and interleaved exposure buffers before halation. The kernel FFT transforms complete rows in groups and writes them directly into the transposed plane, keeping two full padded complex planes live at peak instead of three. The full image, padding, optical model, grain coordinates and JPEG quality are unchanged. Large renders can still exhaust memory or trigger process termination. A recoverable error is reported without substituting a preview or smaller export.

The v1 render request defaults to preview size. Only `statistical` accepts `"fullResolution": true`. This renders every pixel of the supplied oriented raster or explicitly requested smaller sensor grid. The bridge rejects over-limit input before allocating the raster. Android chooses either the original or an explicitly authorized source sample, checks its dimensions and verifies that source, working and output dimensions agree. The output is an sRGB JPEG95 with orientation baked into its pixels. Camera metadata is not copied.

Silverfox models its own film-stock profiles and simulates layer exposure, halation, and development. This is independent of AaronFilm: no original camera capture, proprietary film-stock equivalence, full 14.7-billion-crystal claim, or custom inverted-wavelength stock. The bundled profile data and source notices are exposed in-app; local debug builds are not a grant to redistribute the app.
