# Roadmap

> Note (2026-12-18): the Kotlin `shared/` module moved to voffice-android and this repository became pure Rust. References below to `shared/` in core are historical.
>
> Update (2026-12-25): voffice-linux exists (GTK 4 / libadwaita, in its own repository) and uses the core
> editing layer directly. That layer is now also exposed over UniFFI, so Android can move to it editor by editor.

Deliberately not in the current split; each item is a project of its own, in rough order.

## Done since the last roadmap
- Save-time loss warning with part preservation: a save keeps the original parts it safely can (Excel Tables,
  pivot tables and caches, external links, data connections, query tables, threaded comments and persons,
  document glossary, ODF settings, print setup, properties) and reports what still drops before writing.
  SmartArt, slicers, charts in regenerated drawings, embedded OLE objects, the Excel data model and macros
  still drop, with a warning, because their references live inside regenerated XML.
- PDF redaction scrub: redaction removes document info, XMP, outlines, embedded files, name trees, actions,
  private app data, structure tree and the trailer file ID, not only the page text. Form values, shared pictures,
  page labels, layer names, article threads and named places go too.
- Editing layer over UniFFI: `WordEditHandle`, `SheetEditHandle`, `DeckEditHandle` and `PdfEditHandle` give
  Android the same selection, commands and undo Linux uses. This is the command surface, not a rendering model.
- Password-protected OpenDocument: per-file form (AES-256-CBC, PBKDF2) opens and saves; the wholesome form
  of LibreOffice 24.8 and later (AES-256-GCM, Argon2id) opens and saves; a file keeps the form that it
  had. The old Blowfish form (ODF 1.1) does not open yet.

## Platforms (after core/android are settled)
- voffice-mac: platform UI over `rust/` through the UniFFI Swift bindings, following the connection
  contract in ARCHITECTURE.md. Needs a desktop PDF renderer/exporter and printing in core first (below).
  The edit handles above are the editing surface; rendering snapshots per editor are still to design.
- iOS: Swift UI over the UniFFI bindings (`rust/ffi` already generates Swift); the edit handles remove the
  need for a Swift reimplementation of the editing models. Rendering models still need a decision.
- Android: move each editor from the shared Kotlin model to the edit handles, one editor at a time
  (Slides first), then delete the duplicated Kotlin undo and selection logic.

## Core capabilities
- PDF export and printing in the Rust core (today Android's PdfDocument/PdfRenderer and Linux's draw crate
  do this), so every platform exports identically. Needs a text layout and font engine in core first;
  until then pagination is platform-dependent.
- Full unknown-part preservation: SmartArt/diagrams, slicers/timelines, charts referenced from regenerated
  drawings, embedded OLE objects, the Excel data model and macros. These need references rebuilt inside
  regenerated document and sheet XML, which is why they still drop with a warning.
- ODF 1.1 Blowfish password files, and writing the wholesome encryption form.
- OCR engine in core (today: ML Kit on Android only, none on Linux). Options: Tesseract via FFI, or a small
  ONNX model; must keep the no-network, bundled-models property and cover Devanagari/Chinese/Japanese/Korean.
- Pivot model, Solver and Power Query for sheets; bibliography and index generation and equation
  round-trip for documents; PDF signature trust chain, PKCS#12 and PDF/A font embedding.
- XLSB, Apple formats (Pages/Numbers/Keynote) and Visio import.
- Macros and scripting, and a WASM build or C ABI for other consumers.
- Legacy binary writers (.doc, .xls, .ppt): today they open read-only and save as modern copies. Writing the old
  formats is large and low-value unless users ask; revisit with real demand.
- Optional user-controlled sync/backup: export/import of the Documents folder to a user-chosen location (SAF on
  Android). No accounts, no servers, no INTERNET permission — anything more breaks the privacy promise.

## Engineering
- Run on real devices regularly (CI emulator smoke test is a start; camera, PdfRenderer, file picker and ML Kit
  still need hardware).
- Split the remaining very large files as they are touched; keep new files under ~45 KB.
- Consider Git LFS only if fixtures/screenshots grow past the CI 2 MB-per-file guard.
