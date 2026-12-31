# Voffice Core

The Rust engine of [Voffice](https://github.com/vishesh0x/voffice-android), the private office suite: documents,
spreadsheets, presentations, PDF tools and a document scanner, all on device. This repository is **pure Rust**
(since 2026-12-18): every format codec and all logic live here, exposed to platform apps through UniFFI
(`rust/ffi`), so Android (Kotlin), macOS/iOS (Swift) and Linux each add only their screens, rendering, model/state
and file handling.

[![License: Apache-2.0](https://img.shields.io/badge/license-Apache--2.0-blue)](LICENSE)

## Layout

- `rust/core` (`documents-core`): the engine — spreadsheet formulas (553 functions) and XLSX/ODS/CSV codecs,
  DOCX/ODT/RTF/HTML/EPUB/Markdown/text (with old code pages) and PPTX/ODP codecs, legacy .doc/.xls/.ppt/.wps readers, PDF operations, scanner imaging.
  - `file`: opens and saves a file from its bytes (format, password, template, what a save drops). The app does the disk work.
  - `edit`: the editors of documents and workbooks with undo, find, tables, formats and the clipboard, and no user interface.
  - `sheet_grid`: sizes of rows and columns, the cell at a point, printed pages and conditional formats.
  - `docs/thesaurus`, `docs/english`, `docs/grammar`: other words by meaning, forms of English words, and the grammar check. The
    words come from [Open English WordNet](https://en-word.net) (CC BY 4.0, derived from Princeton WordNet); see
    `rust/core/src/docs/words/LICENSE.txt`, and `rust/tools/words/make.py` to make the files again.
- `rust/ffi` (`documents-ffi`): thin UniFFI wrapper; builds the `.so` / `.a` and generates Kotlin/Swift bindings.
- `rust/build-android.sh`, `rust/build-host.sh`: build the native libraries + generate bindings (callers pass the
  output directories; defaults land in `rust/build/`).
- `VERSION`: the core version platform apps declare against (`voffice.coreVersion` in voffice-android).
- `docs/`: architecture, API, testing, robustness (`docs/ROBUSTNESS.md`), migration history.

History: this code began in the `voffice` monorepo, then lived here next to a Kotlin `shared/` module
(models + UniFFI glue). On 2026-12-18 that module moved to
[voffice-android](https://github.com/vishesh0x/voffice-android) (`shared/` there), leaving this repository pure
Rust. The move was a relocation, not a rewrite; git history for the Kotlin module is in this repository's past
and in voffice-android from the move on.

## Used by

- [voffice-android](https://github.com/vishesh0x/voffice-android) consumes this repository as a git submodule
  (or a sibling checkout for development): its `settings.gradle.kts` resolves the checkout
  (`-PvofficeCoreDir`, `$VOFFICE_CORE_DIR`, sibling `../voffice-core`, then the submodule), its `:shared` module
  runs `rust/build-android.sh` / `build-host.sh`, and `VERSION` here is checked against `voffice.coreVersion`
  there (warn by default, fail with `-Pvoffice.strictCoreVersion=true` in CI).
- [voffice-linux](https://github.com/vishesh0x/voffice-linux) is Rust too, so it uses `documents-core` as a crate, without UniFFI.
- macOS/iOS (Swift) apps consume the same `rust/ffi` surface with generated Swift bindings and a
  static library / XCFramework; no Kotlin is involved.

## Building and tests

Needs Rust 1.89 or newer (rustup). No JDK, Gradle or Android SDK is needed for this repository itself.

```
cd rust && cargo test --workspace   # engine, codecs, PDF, imaging: the whole core
bash rust/build-host.sh             # host library + Kotlin bindings into rust/build/bindings/kotlin
```

Building the Android native libraries additionally needs `cargo-ndk` and the Android NDK r30 (30.0.16248370);
`rust/build-android.sh` checks each prerequisite and says what is missing. CI also generates the Swift bindings
to prove that surface keeps working.

See `docs/API.md` for the FFI surface a platform app consumes, `docs/TESTING.md` for what is covered,
`docs/ARCHITECTURE.md` for how the repositories fit together, and `docs/PROJECT_STATUS.md` /
`docs/RUST_MIGRATION.md` for the history.

## Licence

Apache-2.0, see `LICENSE`.
