# Roadmap

> Note (2026-12-18): the Kotlin `shared/` module moved to voffice-android and this repository became pure Rust. References below to `shared/` in core are historical.


Deliberately not in the current split; each item is a project of its own, in rough order.

## Platforms (after core/android are settled)
- voffice-linux and voffice-mac: platform UI over `shared/` + `rust/` (jna + kxml2), following the connection
  contract in ARCHITECTURE.md. Needs a desktop PDF renderer/exporter and printing in core first (below).
- iOS: Swift UI over the UniFFI bindings (`rust/ffi` already generates Swift); `shared/` Kotlin would need
  Kotlin Multiplatform or a Swift reimplementation of the models — decide before starting.

## Core capabilities
- PDF export and printing in the Rust core (today Android's PdfDocument/PdfRenderer do this), so every platform
  exports identically and desktop is possible.
- OCR engine in core (today: ML Kit on Android only). Options: Tesseract via FFI, or a small
  ONNX model; must keep the no-network, bundled-models property and cover Devanagari/Chinese/Japanese/Korean.
- Legacy binary writers (.doc, .xls, .ppt): today they open read-only and save as modern copies. Writing the old
  formats is large and low-value unless users ask; revisit with real demand.
- Optional user-controlled sync/backup: export/import of the Documents folder to a user-chosen location (SAF on
  Android). No accounts, no servers, no INTERNET permission — anything more breaks the privacy promise.

## Engineering
- Run on real devices regularly (CI emulator smoke test is a start; camera, PdfRenderer, file picker and ML Kit
  still need hardware).
- Split the remaining very large files as they are touched; keep new files under ~45 KB.
- Consider Git LFS only if fixtures/screenshots grow past the CI 2 MB-per-file guard.
