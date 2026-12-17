# Voffice Core

The shared logic of [Voffice](https://github.com/vishesh0x/voffice-android), the private office suite: documents,
spreadsheets, presentations, PDF tools and a document scanner, all on device. This repository holds everything that is
not platform UI, so each platform app (Android today; desktop later) adds only its screens, rendering and file handling.

[![License: Apache-2.0](https://img.shields.io/badge/license-Apache--2.0-blue)](LICENSE)

## Layout

- `shared/`: plain Kotlin/JVM, no Android classes. Document, sheet and slide models; readers and writers for every
  format (docx, doc, odt, fodt, rtf, txt, md, pptx, ppt, odp, fodp, xlsx, xls, ods, fods, csv); format detection; the
  Kotlin side of the Rust core. Pictures stay encoded (`Picture`) and the platform decodes them when drawing.
  A platform app depends on this module plus `jna` and `kxml2` (Android supplies its own JNA AAR and XmlPull parser).
- `rust/`: the native core (spreadsheet engine and codecs, PDF tools, imaging, scan clean-up), exposed to Kotlin and
  Swift through UniFFI (`rust/ffi`). See `rust/README.md`.

## Used by

- [voffice-android](https://github.com/vishesh0x/voffice-android) includes `shared/` as its `:shared` Gradle module,
  from a sibling checkout of this repository or from its `voffice-core` git submodule. Its `gradle.properties` sets
  `voffice.jniLibsDir` (where the Rust core's Android libraries are written) and `voffice.corpusDir` (the corpus its
  copy of the format tests opens); standalone, the libraries land in `shared/build/jniLibs` and the tests open the
  corpus copy in `shared/src/test/resources/corpus`.

## Building and tests

`./gradlew` needs a full JDK 17-25 and Rust 1.89 or newer (rustup). The shared JVM tests build only the host Rust
library (`-PhostOnly=true`, no Android NDK or cargo-ndk needed); building the Android native libraries additionally
needs `cargo-ndk` and the Android NDK r30 (30.0.16248370, see `voffice.ndkVersion` in `gradle.properties`). The build
scripts check each prerequisite and say what is missing. Dependency and plugin versions for every repository live in
`gradle/libs.versions.toml` here; app repositories point their version catalog at that file.

```
./gradlew :shared:test -PhostOnly=true   # shared module on a plain JVM: engines, codecs, every corpus format
cd rust && cargo test --workspace        # Rust core
```

See `docs/API.md` for the public API a platform app consumes, `docs/TESTING.md` for what is covered,
`docs/ARCHITECTURE.md` for how the repositories fit together,
and `docs/PROJECT_STATUS.md` for the history (both carried over from the original
monorepo, where this code lived next to the Android app).

## Licence

Apache-2.0, see `LICENSE`.
