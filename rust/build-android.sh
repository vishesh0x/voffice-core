#!/usr/bin/env bash
# Builds the native core for Android and generates the Kotlin bindings.
#   usage: build-android.sh [kotlin-out-dir] [jniLibs-out-dir]
#   env:   ABIS="arm64-v8a x86_64"   (same names as the app's -Pabis property, space separated)
#          NDK_VERSION=30.0.16248370  the NDK to use under <sdk>/ndk (Gradle passes voffice.ndkVersion from gradle.properties)
# Needs: rustup toolchain >= 1.89, `cargo install cargo-ndk`, the Android NDK (ANDROID_NDK_HOME, or the SDK in ../local.properties),
#        and rustup target add aarch64-linux-android armv7-linux-androideabi x86_64-linux-android i686-linux-android
set -euo pipefail
cd "$(dirname "$0")"
GEN="${1:-build/bindings/kotlin}"
JNI="${2:-build/jniLibs}"
ABIS="${ABIS:-arm64-v8a armeabi-v7a x86_64 x86}"

fail() { echo "native core: $1" >&2; exit 1; }

command -v cargo >/dev/null 2>&1 || fail "cargo not found. Install Rust with rustup (https://rustup.rs), or on Fedora: sudo dnf install rustup && rustup-init"
command -v rustup >/dev/null 2>&1 || fail "rustup not found; Android targets need rustup (not the distribution's plain rust package)"
minor="$(rustc --version | sed -E 's/^rustc 1\.([0-9]+).*/\1/')"
[ "${minor:-0}" -ge 89 ] || fail "Rust 1.89 or newer is required (found: $(rustc --version)). Run: rustup update stable"
command -v cargo-ndk >/dev/null 2>&1 || fail "cargo-ndk not found. Install it with: cargo install cargo-ndk"

# Find the NDK and hand cargo-ndk an explicit path. Order: ANDROID_NDK_HOME, then under <sdk>/ndk the version in NDK_VERSION (the app's
# ndkVersion, from voffice.ndkVersion in gradle.properties) or else the newest one, for the SDK from ANDROID_HOME, ANDROID_SDK_ROOT,
# ../local.properties (sdk.dir) or the default install location.
if [ -z "${ANDROID_NDK_HOME:-}" ] || [ ! -d "${ANDROID_NDK_HOME}/toolchains/llvm" ]; then
  unset ANDROID_NDK_HOME
  # local.properties lives in the app repository root: two levels up when voffice-core is a submodule of
  # voffice-android, or in the sibling voffice-android checkout; ../ covers a core-local copy.
  sdk_props=""
  for props in ../local.properties ../../local.properties ../../voffice-android/local.properties; do
    # Skip missing files: with pipefail, sed on a missing file would abort the script (exit 2)
    # before the next candidate is tried (the submodule layout has no ../local.properties).
    [ -f "$props" ] || continue
    sdk_props="$(sed -n 's/^sdk\.dir=//p' "$props" | head -n 1 | tr -d '\r')"
    [ -n "$sdk_props" ] && break
  done
  for root in "${ANDROID_HOME:-}" "${ANDROID_SDK_ROOT:-}" "$sdk_props" "$HOME/Android/Sdk" "$HOME/Library/Android/sdk"; do
    [ -n "$root" ] || continue
    if [ -n "${NDK_VERSION:-}" ] && [ -d "$root/ndk/$NDK_VERSION/toolchains/llvm" ]; then export ANDROID_NDK_HOME="$root/ndk/$NDK_VERSION"; break; fi
    while IFS= read -r d; do
      if [ -d "${d}toolchains/llvm" ]; then export ANDROID_NDK_HOME="${d%/}"; break; fi
    done < <(ls -d "$root"/ndk/*/ 2>/dev/null | sort -Vr)
    [ -n "${ANDROID_NDK_HOME:-}" ] && break
  done
fi
[ -n "${ANDROID_NDK_HOME:-}" ] || fail "no usable Android NDK found (looked for <sdk>/ndk/<version>/toolchains/llvm). In Android Studio open SDK Manager > SDK Tools and install \"NDK (Side by side)\", or run: <sdk>/cmdline-tools/latest/bin/sdkmanager \"ndk;${NDK_VERSION:-30.0.16248370}\" - or set ANDROID_NDK_HOME"
echo "native core: using NDK $ANDROID_NDK_HOME"

# Rust standard library for each requested ABI.
for a in $ABIS; do
  case "$a" in
    arm64-v8a) t=aarch64-linux-android ;; armeabi-v7a) t=armv7-linux-androideabi ;; x86_64) t=x86_64-linux-android ;; x86) t=i686-linux-android ;;
    *) fail "unknown ABI $a" ;;
  esac
  if ! rustup target list --installed | grep -qx "$t"; then
    echo "native core: installing Rust target $t"
    rustup target add "$t" || fail "could not install the Rust target. Run: rustup target add $t"
  fi
done

args=()
for a in $ABIS; do args+=(-t "$a"); done
# The libraries hold no folder of this computer (see paths.sh). Only this build gets the flags, not the one for the bindings below.
CARGO_ENCODED_RUSTFLAGS="$(bash paths.sh flags)" cargo ndk "${args[@]}" -o "$JNI" build --release -p documents-ffi
for a in $ABIS; do bash paths.sh check "$JNI/$a/libdocuments_ffi.so"; done

# UniFFI reads the interface description from the symbol table of a compiled library. The release libraries above are stripped
# (and would silently produce no bindings), so the bindings come from an unstripped build for this computer. Same source, same API.
cargo build -q -p documents-ffi
# (Not `ls a b | head`: ls exits 2 when one of the two names is missing, and pipefail then aborts the script without a message.)
lib=""
for f in target/debug/libdocuments_ffi.so target/debug/libdocuments_ffi.dylib; do
  if [ -f "$f" ]; then lib="$f"; break; fi
done
[ -n "$lib" ] || fail "the host build of documents-ffi produced no library under target/debug"
mkdir -p "$GEN"
cargo run -q -p uniffi-bindgen -- generate --library "$lib" --language kotlin --out-dir "$GEN" --no-format
# The generated code converts a Long to Long once (asByteBuffer); silence that one compiler warning in the generated file only.
sed -i.bak 's/^@file:Suppress("NAME_SHADOWING")$/@file:Suppress("NAME_SHADOWING", "REDUNDANT_CALL_OF_CONVERSION_METHOD")/' "$GEN/documents/core/documents_ffi.kt" 2>/dev/null && rm -f "$GEN/documents/core/documents_ffi.kt.bak"
if [ ! -f "$GEN/documents/core/documents_ffi.kt" ]; then
  echo "binding generation produced no Kotlin file in $GEN" >&2
  exit 1
fi
echo "native core built: $JNI ; bindings: $GEN"
