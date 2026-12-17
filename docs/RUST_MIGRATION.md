# Rust migration: 100% logic in Rust

Goal: every platform build (Android today; Linux/Mac/iOS/Web later) shares **one** implementation of all logic.
Kotlin/Compose stays as the Android UI shell; platform APIs (camera, files, printing, ML Kit, PdfRenderer) stay
behind interfaces. Everything else moves to `rust/core`, exposed through `rust/ffi` (UniFFI: Kotlin + Swift today,
WASM possible later).

## Where we are (LOC, 2026-12-17)

| Area | LOC | Class |
|---|---:|---|
| `rust/core/src` | ~44,800 | logic (done) |
| `rust/ffi/src` | ~4,000 | glue (thin wrappers only) |
| `shared/` Kotlin | ~8,400 | mixed, see below |
| `app/` Kotlin non-UI (`core/` + `office/`) | ~2,800 | mostly platform + rendering |
| `app/` Kotlin UI | ~13,700 | UI (stays) |

Logic share in Rust, counting Rust vs shared Kotlin + app non-UI: **~81% before round 1, ~82% after**.
Round 2 ported the next small-logic tranche (~190 Kotlin LOC deleted, ~870 Rust LOC incl. tests added).
A raw recount during round 2 reads lower (~79%) only because parallel feature work grew the Kotlin
codecs/UI faster than the ports shrank them; the percentage that matters moves with the codec ports.
The remaining Kotlin logic is concentrated in the office codecs/models.

## Inventory of Kotlin logic, classified

### Pure logic — portable to Rust as-is
| Module | LOC | State |
|---|---:|---|
| `shared/core/BatchGate, BookSplit, BusinessCard, ScanNames, Reflow, PageChars, OcrScript, ScanQuality` | ~310 | **Ported this pass** to `rust/core/src/logic.rs`; Kotlin API unchanged, delegates via UniFFI. Rust unit tests mirror the Kotlin tests, which now act as parity tests. |
| `shared/office/Formats` (detection), `PlainText`, `MailMerge`, `Picture` (header parsing), `Xml` helpers (`esc`, `FlatOdf.kind`), `shared/core/PlatformLogic` (sort/search/zip/font) | ~800 | **Ported round 2** to `rust/core/src/office_logic.rs` + `platform_logic.rs`; Kotlin API unchanged, delegates via UniFFI. `Formats.detect` keeps its stream opener in Kotlin (gathers zip/ole/flat/html/binary probes); every decision rule is Rust. `Html.write` still Kotlin (Rust `docToHtml` exists via RustDoc; switching changes output, docs-owned), `Templates` is content data over Kotlin models, `UndoStack<T>` stays (state container). |
| `shared/office/DocLook, SlideLook, SlideFx` (look/style resolution) | ~540 | Portable; slides style partly in Rust already (`slides/style.rs`). |
| `app/core/PdfAnnotOps` geometry, `ImageProc` layout maths (ID-card sheet, warp corners), `ContentIndex` ranking, `Files` kind/extension tables | ~600 | Portable once extracted from Android types (Bitmap/Uri). Do with the scanner/PDF passes. |

### Codecs — the big block (docs/slides agents own this pass)
| Module | LOC | Notes |
|---|---:|---|
| `shared/office/Docx + DocxPart2` | ~1,170 | **Ported (codec #1)**: `rust/core/src/doc/docx.rs` (~3,320 LOC incl. tests); Kotlin `Docx.read/write` delegate via FFI, codec + `DocxLooks` deleted. `Docx.kt` model + text/markdown remain. |
| `shared/office/Odf` | ~520 | **Ported (codec #1)**: `rust/core/src/doc/odt.rs` (~3,070 LOC incl. tests, ODT+FODT); Kotlin `Odf.readOdt/writeOdt` delegate, doc codec + `OdtLooks` deleted. ODP helpers ported in codec #2. |
| `shared/office/Pptx + Part2 + Part3, PptxRead` | ~2,740 | **Ported (codec #2)**: `rust/core/src/slides/pptx.rs` (~6,330 LOC incl. tests) + `slides/model.rs` deck model/editor contract; Kotlin `Pptx.read/write` and `PptxDoc` delegate via the FFI `DeckHandle`, reader/editor/writer deleted. Model + `DeckDoc` interface remain. |
| `shared/office/Odp, OdpRead` | ~1,980 | **Ported (codec #2)**: `rust/core/src/slides/odp.rs` (~6,080 LOC incl. tests, ODP+FODP); Kotlin `Odp.write`, `Odf.readOdp` and `OdpDoc` delegate via `DeckHandle`, reader/editor/writer deleted. `SlideFx`/`SlideLook` shrank to editor value constructors. |
| `shared/office/PptRead, Legacy` | ~870 | Legacy .ppt/.doc/.xls OLE2 readers. |
| `shared/office/Xlsx` | ~450 | Sheet model glue; engine + XLSX/ODS/CSV codecs already Rust. |
| `shared/office/PdfConvert, SheetCalc, RustCore, RustDoc` | ~510 | Mostly glue to Rust already; shrinks as codecs move. |

### Model/state — needs a design decision, not a mechanical port
Document/sheet/deck models (`DocModel`, `Sheet`, `DeckDoc`, …) are Compose snapshot state so screens observe
edits. Options, in order of preference:
1. **Logic in Rust, state in Kotlin** (current direction): models stay as observable view-state; every
   operation (edit, format, calculate, read, write) is a Rust call. Reaches ~100% of *logic* without
   rewriting the UI's state handling. Desktop/iOS reimplement only the thin observable layer.
2. **State in Rust behind UniFFI objects** with change callbacks: one model for all platforms, but snapshot
   granularity (per-paragraph/cell recomposition) is hard to preserve across FFI; high risk, high effort.
3. Kotlin Multiplatform for shared: keeps models, but then logic is Kotlin, not Rust — contradicts the goal.

Recommendation: option 1, and define "100% logic in Rust" as: no file-format, calculation, geometry, parsing or
business rule exists only in Kotlin. Observable containers and UI state are presentation, not logic.

### Platform API — stays Kotlin (per platform)
`app/core`: `Files` (SAF/MediaStore), `Prefs` (DataStore), `AppLock` (BiometricPrompt), `AppShortcuts`,
`QuickActions` (tile/widget), `Handoff`, `Printing`, `PdfSource` (PdfRenderer), `Detector` (Bitmap↔RGBA),
`Drafts`, `CrashLog`, `Device`, `AppLanguage`. `app/office`: `AndroidPictures` (BitmapFactory),
`DocRender/SheetRender/SlideRender` (Android Canvas/PdfDocument drawing — the *layout* maths inside them is
portable and should move to Rust with the PDF-export-in-core work), `FormatsAndroid`.
`shared/core`: `PdfBackend/ScanBackend` interfaces + `RustPdf/RustScan` glue, `PdfTypes`, `ScanTools` glue —
these are the FFI seam, they stay thin.

### UI — stays
All of `app/ui` (~13,700 LOC Compose), `MainActivity`, `VofficeApp`.

## Sequenced plan

1. **Done this pass** — small pure-logic modules (`logic.rs`): batch gate, book split, business card, scan
   names, reflow, page chars, OCR script, scan quality. Effort was S; pattern for everything below:
   Rust implementation + unit tests mirroring Kotlin tests → UniFFI wrapper → Kotlin class delegates, API
   identical → Kotlin tests become parity tests.
2. **Office codecs**: DOCX/ODT **done** (codec #1), PPTX/ODP **done** (codec #2, parity via corpus/complex + shared tests + LibreOffice conversion); next legacy readers. Each codec:
   port reader, then writer, run corpus + complex-file tests against both, delete Kotlin. Effort: L per codec
   family. This is ~4,900 LOC and moves the Rust share to ~93%.
3. **Small shared logic** — round 2 done for `Formats`, `MailMerge`, `PlainText` snippet, `Picture`,
   `Xml` helpers, `PlatformLogic`. Remaining: `Templates` (content), `Html.write` (output-changing
   switch to Rust), look resolution (`DocLook`/`SlideLook`/`SlideFx`, codec-adjacent).
4. **App-core pure parts** (annotation geometry, image layout maths, content ranking, kind tables): extract
   from Android types, port. S–M. → ~98%.
5. **Render layout maths** (DocRender/SheetRender pagination) into Rust with PDF export in core: M–L, also
   unblocks desktop. Remaining Kotlin is UI + platform + observable state + FFI glue: the 100%-logic goal.

## Rules for porting (learned from this pass)
- No new Rust dependencies for small logic: hand-written matchers beat pulling `regex` into the APK.
  (BusinessCard/ScanNames matchers in `logic.rs` are hand-rolled; parity tests cover the Kotlin cases.)
- Unicode categories are the main parity risk (Kotlin `Character` vs Rust `char`): `logic.rs` carries a
  combining-mark range table for word selection; extend it when a script misbehaves, and add a test.
- Keep the Kotlin API surface byte-identical so app code and tests don't change; delete Kotlin logic only
  after Rust tests + Kotlin parity tests pass.
- Stateful classes (BatchGate, PageChars) keep state in Kotlin and delegate decisions/geometry to Rust
  stateless functions — no FFI object lifetime issues.
