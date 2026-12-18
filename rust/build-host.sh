#!/usr/bin/env bash
# Builds the native core for this computer only and generates the UniFFI Kotlin bindings.
#   usage: build-host.sh [kotlin-out-dir]
# This is the host/shared-test path: no Android NDK, no cargo-ndk, no Android targets. The Android libraries are
# build-android.sh's job; Gradle chooses between them with -PhostOnly=true (see voffice-android/shared/build.gradle.kts).
# Needs: rustup toolchain >= 1.89.
set -euo pipefail
cd "$(dirname "$0")"
GEN="${1:-build/bindings/kotlin}"

fail() { echo "native core (host): $1" >&2; exit 1; }

command -v cargo >/dev/null 2>&1 || fail "cargo not found. Install Rust with rustup (https://rustup.rs)"
minor="$(rustc --version | sed -E 's/^rustc 1\.([0-9]+).*/\1/')"
[ "${minor:-0}" -ge 89 ] || fail "Rust 1.89 or newer is required (found: $(rustc --version)). Run: rustup update stable"

# UniFFI reads the interface description from the symbol table of a compiled library; the debug host build is
# unstripped, which is what binding generation needs (same source, same API as the Android release libraries).
cargo build -q -p documents-ffi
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
echo "native core (host) built: $lib ; bindings: $GEN"
