#!/usr/bin/env bash
# Direct Astra Android APK build for Silverfox (no Gradle, no AndroidX, no third-party deps).
# Pipeline: pinned JDK 17 (Java 8 bytecode) -> AAPT2 -> javac -> D8 -> ZIP -> zipalign -P 16 -> apksigner
# SDK targets: compileSdk 35 / targetSdk 35 / minSdk 26 / Build-Tools 35.0.0 / NDK r29 ARM64 .so
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"
ANDROID_DIR="$SCRIPT_DIR"
BUILD_DIR="$ANDROID_DIR/build"
OUT_APK="$ANDROID_DIR/out/Silverfox-debug.apk"

REQUIRED_JDK_MAJOR="17"
BUILD_TOOLS_VERSION="35.0.0"
COMPILE_SDK="35"
TARGET_SDK="35"
MIN_SDK="26"
NDK_VERSION="29.0.14206865"

die() {
    echo "ERROR: $*" >&2
    exit 1
}

die_blocker() {
    echo "BLOCKED: $*" >&2
    exit 2
}

# ---- 1. Pinned JDK 17 verification ----
find_jdk17() {
    local candidates=()
    if [[ -n "${SILVERFOX_JDK17:-}" ]]; then
        candidates+=("$SILVERFOX_JDK17")
    fi
    if [[ -n "${JAVA_HOME:-}" ]]; then
        candidates+=("$JAVA_HOME")
    fi
    candidates+=(
        "/usr/lib/jvm/java-17-openjdk-amd64"
        "/usr/lib/jvm/java-17-openjdk-arm64"
        "/usr/lib/jvm/java-17-openjdk"
        "/usr/lib/jvm/temurin-17-jdk-amd64"
        "/usr/lib/jvm/jdk-17"
    )

    local dir
    for dir in "${candidates[@]}"; do
        if [[ -x "$dir/bin/javac" && -x "$dir/bin/keytool" ]]; then
            local ver
            ver="$("$dir/bin/javac" -version 2>&1 | awk '$1 == "javac" {print $2}')"
            if [[ "$ver" == "${REQUIRED_JDK_MAJOR}."* || "$ver" == "$REQUIRED_JDK_MAJOR" ]]; then
                echo "$dir"
                return 0
            fi
        fi
    done

    if command -v javac >/dev/null 2>&1; then
        local ver
        ver="$(javac -version 2>&1 | awk '$1 == "javac" {print $2}')"
        if [[ "$ver" == "${REQUIRED_JDK_MAJOR}."* || "$ver" == "$REQUIRED_JDK_MAJOR" ]]; then
            local javac_real
            javac_real="$(readlink -f "$(command -v javac)")"
            dirname "$(dirname "$javac_real")"
            return 0
        fi
    fi
    return 1
}

JDK17_HOME="$(find_jdk17)" || die "Pinned JDK ${REQUIRED_JDK_MAJOR} is required (set JAVA_HOME or SILVERFOX_JDK17 to a JDK 17 installation)."
JAVAC="$JDK17_HOME/bin/javac"
KEYTOOL="$JDK17_HOME/bin/keytool"
echo "Using JDK 17: $JDK17_HOME ($("$JAVAC" -version 2>&1))"

# ---- 2. Android SDK & explicit license terms check (NEVER auto-accepted/bypassed) ----
SDK_ROOT="${ANDROID_SDK_ROOT:-${ANDROID_HOME:-}}"
if [[ -z "$SDK_ROOT" ]]; then
    for candidate in "$HOME/Android/Sdk" "/opt/android-sdk" "/usr/lib/android-sdk"; do
        if [[ -d "$candidate" ]]; then
            SDK_ROOT="$candidate"
            break
        fi
    done
fi

if [[ -z "$SDK_ROOT" || ! -d "$SDK_ROOT" ]]; then
    die_blocker "Android SDK not found (set ANDROID_SDK_ROOT). Install Android SDK Platform ${COMPILE_SDK} and Build-Tools ${BUILD_TOOLS_VERSION} after explicitly reviewing and accepting the Android SDK license terms."
fi

# SDK license terms are a confirmed human/legal gate and must never be bypassed by automation.
if [[ ! -s "$SDK_ROOT/licenses/android-sdk-license" ]]; then
    die_blocker "Android SDK license terms are not accepted ($SDK_ROOT/licenses/android-sdk-license missing). This script will not bypass or auto-accept SDK terms; accept them interactively via sdkmanager."
fi

ANDROID_JAR="$SDK_ROOT/platforms/android-${COMPILE_SDK}/android.jar"
BUILD_TOOLS_DIR="$SDK_ROOT/build-tools/${BUILD_TOOLS_VERSION}"
AAPT2="$BUILD_TOOLS_DIR/aapt2"
D8="$BUILD_TOOLS_DIR/d8"
ZIPALIGN="$BUILD_TOOLS_DIR/zipalign"
APKSIGNER="$BUILD_TOOLS_DIR/apksigner"

[[ -f "$ANDROID_JAR" ]] || die_blocker "Missing Android SDK Platform ${COMPILE_SDK}: $ANDROID_JAR"
[[ -x "$AAPT2" ]] || die_blocker "Missing Build-Tools ${BUILD_TOOLS_VERSION} aapt2: $AAPT2"
[[ -x "$D8" ]] || die_blocker "Missing Build-Tools ${BUILD_TOOLS_VERSION} d8: $D8"
[[ -x "$ZIPALIGN" ]] || die_blocker "Missing Build-Tools ${BUILD_TOOLS_VERSION} zipalign: $ZIPALIGN"
[[ -x "$APKSIGNER" ]] || die_blocker "Missing Build-Tools ${BUILD_TOOLS_VERSION} apksigner: $APKSIGNER"
command -v zip >/dev/null 2>&1 || die "zip utility is required on PATH."

if command -v sha256sum >/dev/null 2>&1; then
    sha256_file() { sha256sum "$1" | awk '{print $1}'; }
    sha256_stdin() { sha256sum | awk '{print $1}'; }
elif command -v shasum >/dev/null 2>&1; then
    sha256_file() { shasum -a 256 "$1" | awk '{print $1}'; }
    sha256_stdin() { shasum -a 256 | awk '{print $1}'; }
else
    die "sha256sum or shasum is required to generate the asset SHA-256 manifest."
fi

# ---- 3. Verify NDK r29 ARM64 libsilverfox_mobile.so (required, no mock/stub) ----
SO_PATH="${SILVERFOX_SO:-$REPO_ROOT/target/aarch64-linux-android/release/libsilverfox_mobile.so}"
if [[ ! -f "$SO_PATH" || ! -s "$SO_PATH" ]]; then
    die "Actual ARM64 native library required at $SO_PATH (build target aarch64-linux-android with Android NDK $NDK_VERSION or set SILVERFOX_SO)."
fi

# Verify ELF64 little-endian shared object (ET_DYN=0x0003) for AArch64 (EM_AARCH64=0x00b7)
ELF_HEADER="$(od -An -tx1 -N 20 "$SO_PATH" | tr -d ' \n')"
if [[ "${ELF_HEADER:0:12}" != "7f454c460201" || "${ELF_HEADER:32:8}" != "0300b700" ]]; then
    die "Native library $SO_PATH is not an ARM64 (AArch64) ELF64 shared library (header=${ELF_HEADER})."
fi

NDK_ROOT="${ANDROID_NDK_HOME:-$SDK_ROOT/ndk/$NDK_VERSION}"
[[ -f "$NDK_ROOT/source.properties" ]] || die_blocker "Install Android NDK $NDK_VERSION after accepting the SDK terms."
NDK_REV="$(awk -F= '/^Pkg\.Revision/ {gsub(/[[:space:]]/, "", $2); print $2}' "$NDK_ROOT/source.properties")"
[[ "$NDK_REV" == "$NDK_VERSION" ]] || die "Expected NDK $NDK_VERSION, found $NDK_REV."
READELF=""
for candidate in "$NDK_ROOT"/toolchains/llvm/prebuilt/*/bin/llvm-readelf; do
    if [[ -x "$candidate" ]]; then READELF="$candidate"; break; fi
done
[[ -n "$READELF" ]] || die "NDK llvm-readelf is required to verify the native library."
DYNSYMS="$(LC_ALL=C "$READELF" --wide --dyn-syms "$SO_PATH")"
for entry in catalog render renderWithProgress inspectInput sensorPreview; do
    awk -v sym="Java_org_silverfox_mobile_Native_$entry" \
        '$4 == "FUNC" && $5 == "GLOBAL" && $6 == "DEFAULT" && $7 != "UND" && $8 == sym { found=1 } END { exit !found }' \
        <<<"$DYNSYMS" || die "The native library must define Java_org_silverfox_mobile_Native_$entry."
done
PHDRS="$(LC_ALL=C "$READELF" --wide --program-headers "$SO_PATH")"
mapfile -t LOAD_ALIGN < <(awk '$1 == "LOAD" { print $NF }' <<<"$PHDRS")
(( ${#LOAD_ALIGN[@]} > 0 )) || die "No ELF LOAD segments found."
for align in "${LOAD_ALIGN[@]}"; do
    [[ "$align" =~ ^0x[0-9a-fA-F]+$ ]] && (( align >= 16384 )) || die "ELF LOAD alignment $align is below 16 KiB."
done
echo "Using ARM64 native library: $SO_PATH"

# ---- 4. Clean build dir & stage profiles + changelog + licenses + SHA-256 manifest ----
rm -rf "$BUILD_DIR"
mkdir -p \
    "$BUILD_DIR/gen" \
    "$BUILD_DIR/classes" \
    "$BUILD_DIR/dex" \
    "$BUILD_DIR/staged-assets/profiles/film" \
    "$BUILD_DIR/staged-assets/profiles/print" \
    "$BUILD_DIR/apk-overlay/lib/arm64-v8a"

STAGED_ASSETS="$BUILD_DIR/staged-assets"

[[ -f "$REPO_ROOT/LICENSES.md" ]] || die "Missing root LICENSES.md"
[[ -f "$REPO_ROOT/profiles/CHANGELOG.txt" ]] || die "Missing profiles/CHANGELOG.txt"
[[ -f "$REPO_ROOT/profiles/SPEKTRAFILM_LICENSE.txt" ]] || die "Missing profiles/SPEKTRAFILM_LICENSE.txt"

shopt -s nullglob
FILM_JSONS=("$REPO_ROOT"/profiles/film/*.json)
PRINT_JSONS=("$REPO_ROOT"/profiles/print/*.json)
shopt -u nullglob

(( ${#FILM_JSONS[@]} > 0 )) || die "No film profiles found in $REPO_ROOT/profiles/film/*.json"
(( ${#PRINT_JSONS[@]} > 0 )) || die "No print profiles found in $REPO_ROOT/profiles/print/*.json"

cp "$REPO_ROOT/LICENSES.md" "$STAGED_ASSETS/LICENSES.md"
cp "$REPO_ROOT/profiles/CHANGELOG.txt" "$STAGED_ASSETS/profiles/CHANGELOG.txt"
cp "$REPO_ROOT/profiles/SPEKTRAFILM_LICENSE.txt" "$STAGED_ASSETS/profiles/SPEKTRAFILM_LICENSE.txt"
cp "${FILM_JSONS[@]}" "$STAGED_ASSETS/profiles/film/"
cp "${PRINT_JSONS[@]}" "$STAGED_ASSETS/profiles/print/"

echo "Staged ${#FILM_JSONS[@]} film profiles, ${#PRINT_JSONS[@]} print profiles, changelog, and licenses."

MANIFEST_ENTRIES_TMP="$BUILD_DIR/manifest-entries.tmp"
: > "$MANIFEST_ENTRIES_TMP"
while IFS= read -r relpath; do
    hash="$(sha256_file "$STAGED_ASSETS/$relpath")"
    printf '%s  %s\n' "$hash" "$relpath" >> "$MANIFEST_ENTRIES_TMP"
done < <(cd "$STAGED_ASSETS" && find . -type f ! -name 'manifest.sha256' | sed 's|^\./||' | LC_ALL=C sort)

BUNDLE_VERSION="$(sha256_stdin < "$MANIFEST_ENTRIES_TMP")"
{
    echo "# silverfox-assets-manifest v1"
    echo "version ${BUNDLE_VERSION}"
    cat "$MANIFEST_ENTRIES_TMP"
} > "$STAGED_ASSETS/manifest.sha256"
rm -f "$MANIFEST_ENTRIES_TMP"
echo "Generated SHA-256 asset manifest (version ${BUNDLE_VERSION:0:12}…)."

# ---- 5. AAPT2 compile & link ----
"$AAPT2" compile --dir "$ANDROID_DIR/res" -o "$BUILD_DIR/res.zip"
"$AAPT2" link \
    -o "$BUILD_DIR/base.apk" \
    -I "$ANDROID_JAR" \
    --manifest "$ANDROID_DIR/AndroidManifest.xml" \
    -A "$STAGED_ASSETS" \
    --min-sdk-version "$MIN_SDK" \
    --target-sdk-version "$TARGET_SDK" \
    --java "$BUILD_DIR/gen" \
    --auto-add-overlay \
    "$BUILD_DIR/res.zip"

# ---- 6. javac (JDK 17 compiling Java 8 bytecode against Android API 35) ----
JAVA_SOURCES=()
while IFS= read -r src; do
    JAVA_SOURCES+=("$src")
done < <(find "$ANDROID_DIR/src" "$BUILD_DIR/gen" -type f -name '*.java' | LC_ALL=C sort)
(( ${#JAVA_SOURCES[@]} > 0 )) || die "No Java sources found."

# Use JDK 8 signatures for lambda bootstrapping. The SDK stub LambdaMetafactory
# lacks metafactory(), and D8 desugars the resulting call sites for minSdk 26.
"$JAVAC" \
    --release 8 \
    -encoding UTF-8 \
    -classpath "$ANDROID_JAR" \
    -d "$BUILD_DIR/classes" \
    "${JAVA_SOURCES[@]}"

# ---- 7. D8 DEX compilation ----
CLASS_FILES=()
while IFS= read -r cls; do
    CLASS_FILES+=("$cls")
done < <(find "$BUILD_DIR/classes" -type f -name '*.class' | LC_ALL=C sort)
(( ${#CLASS_FILES[@]} > 0 )) || die "No compiled class files found."

JAVA_HOME="$JDK17_HOME" "$D8" \
    --thread-count 2 \
    --min-api "$MIN_SDK" \
    --lib "$ANDROID_JAR" \
    --output "$BUILD_DIR/dex" \
    "${CLASS_FILES[@]}"

# ---- 8. ZIP packaging (classes.dex + stored/uncompressed ARM64 .so for 16 KiB alignment) ----
cp "$BUILD_DIR/base.apk" "$BUILD_DIR/unsigned.apk"
cp "$BUILD_DIR"/dex/classes*.dex "$BUILD_DIR/apk-overlay/"
cp "$SO_PATH" "$BUILD_DIR/apk-overlay/lib/arm64-v8a/libsilverfox_mobile.so"

(
    cd "$BUILD_DIR/apk-overlay"
    zip -q -u "$BUILD_DIR/unsigned.apk" classes*.dex
    # Store native .so uncompressed so zipalign -P 16 can align it to 16 KiB page boundaries
    zip -q -0 -u "$BUILD_DIR/unsigned.apk" lib/arm64-v8a/libsilverfox_mobile.so
)

# ---- 9. zipalign -P 16 (16 KiB ELF page alignment) ----
"$ZIPALIGN" -P 16 -f 4 "$BUILD_DIR/unsigned.apk" "$BUILD_DIR/aligned.apk"
"$ZIPALIGN" -c -P 16 4 "$BUILD_DIR/aligned.apk"

# ---- 10. Signing keystore OUTSIDE tracked repository + apksigner ----
mkdir -p "$ANDROID_DIR/out"
KEYSTORE="${SILVERFOX_KEYSTORE:-${XDG_DATA_HOME:-$HOME/.local/share}/silverfox-android/debug.keystore}"
KEY_ALIAS="${SILVERFOX_KEY_ALIAS:-silverfox-debug}"
export KS_PASS="${SILVERFOX_KS_PASS:-android}"
export KEY_PASS="${SILVERFOX_KEY_PASS:-$KS_PASS}"

KEYSTORE_DIR="$(dirname "$KEYSTORE")"
mkdir -p -m 700 "$KEYSTORE_DIR"
[[ ! -L "$KEYSTORE" ]] || die "Signing keystore must not be a symbolic link."
KEYSTORE_CANON="$(cd "$KEYSTORE_DIR" && pwd -P)/$(basename "$KEYSTORE")"
REPO_CANON="$(cd "$REPO_ROOT" && pwd -P)"
if [[ "$KEYSTORE_CANON" == "$REPO_CANON"/* ]]; then
    die "Signing keystore must be stored outside the tracked repository: $KEYSTORE_CANON"
fi

if [[ ! -f "$KEYSTORE" ]]; then
    echo "Creating local debug keystore outside repository: $KEYSTORE"
    "$KEYTOOL" -genkeypair \
        -v \
        -keystore "$KEYSTORE" \
        -storepass:env KS_PASS \
        -keypass:env KEY_PASS \
        -alias "$KEY_ALIAS" \
        -keyalg RSA \
        -keysize 2048 \
        -validity 10000 \
        -dname "CN=Silverfox Debug,O=Silverfox,C=US"
    chmod 600 "$KEYSTORE" || true
fi

JAVA_HOME="$JDK17_HOME" "$APKSIGNER" sign \
    --ks "$KEYSTORE" \
    --ks-key-alias "$KEY_ALIAS" \
    --ks-pass env:KS_PASS \
    --key-pass env:KEY_PASS \
    --out "$OUT_APK" \
    "$BUILD_DIR/aligned.apk"

"$ZIPALIGN" -c -P 16 4 "$OUT_APK"
JAVA_HOME="$JDK17_HOME" "$APKSIGNER" verify --verbose "$OUT_APK"

echo "Built and signed APK: $OUT_APK"
