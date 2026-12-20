# Rust migration: 100% logic in Rust

> Note (2026-12-18): the Kotlin `shared/` module moved to voffice-android and this repository became pure Rust. References below to `shared/` in core are historical.


Goal: every platform build (Android today; Linux/Mac/iOS/Web later) shares **one** implementation of all logic.
Kotlin/Compose stays as the Android UI shell; platform APIs (camera, files, printing, ML Kit, PdfRenderer) stay
behind interfaces. Everything else moves to `rust/core`, exposed through `rust/ffi` (UniFFI: Kotlin + Swift today,
WASM possible later).

## Where we are (LOC, counted 2026-12-17 after the core_more pass; parallel passes were still landing)

| Area | LOC | Class |
|---|---:|---|
| `rust/core/src` | 83,773 | logic (incl. in-file unit tests) |
| `rust/ffi/src` | 7,218 | glue (thin wrappers only) |
| `shared/` Kotlin (`shared/src/main`, excl. generated bindings) | 4,232 | model/state + FFI glue, see classification below |
| `shared/` generated UniFFI bindings | 26,784 | generated, not counted as Kotlin logic |
| `app/` Kotlin non-UI (`core/` 2,546 + `office/` 956) | 3,502 | mostly platform + rendering |
| `app/` Kotlin UI (`ui/` 17,881 + `MainActivity`/`VofficeApp` 234) | 18,115 | UI (stays) |

Logic share in Rust, counting `rust/core/src` vs shared Kotlin + app non-UI:
83,773 / (83,773 + 4,232 + 3,502) = **~92% raw**. The raw share understates the logic share:
most of the remaining shared Kotlin is observable model/state and record-copying glue (below),
and `rust/core/src` carries its unit tests. Earlier milestones: ~81% before round 1, ~82% after;
round 2 ported the next small-logic tranche (~190 Kotlin LOC deleted, ~870 Rust LOC incl. tests).

**core_more pass (this audit):** the remaining pure logic in `shared/core/*.kt` and in the model
files `office/{Docx,DocxPart2,Xlsx,Pptx,PptxPart2,RustCore,RustDoc,RustDeck}.kt` moved to
`rust/core/src/core_more.rs` (2,689 LOC incl. tests) behind `rust/ffi/src/core_more.rs`
(~770 LOC of wrappers/records). Kotlin API identical; owned Kotlin files 3,642→3,276 LOC net
(delegation glue and comments added back) (Docx 691→606, DocxPart2 179→62, Xlsx 796→639, Pptx 250→244, PptxPart2 find/replace
delegated, PlatformLogic 170→164, PageChars 57→54, RustDoc stand-in decision delegated).
What remains in those files is classified per file below.

**office_more pass:** the remaining logic in `office/{Templates,Html,DocLook,PdfConvert,SheetCalc,Xml,MailMerge,PlainText,Formats}.kt`
moved to `rust/core/src/office_more.rs` (2,481 LOC incl. 14 unit tests) behind `rust/ffi/src/office_more.rs`
(346 LOC). Kotlin API identical; owned Kotlin files 1,199→678 LOC net. `Html.write` was ported
byte-identically rather than switched to the richer `docs::html` writer (different markup/title/stylesheet,
so saved .html files do not change). What remains in those files is classified per file below.

## Inventory of Kotlin logic, classified

### Pure logic — portable to Rust as-is
| Module | LOC | State |
|---|---:|---|
| `shared/core/BatchGate, BookSplit, BusinessCard, ScanNames, Reflow, PageChars, OcrScript, ScanQuality` | ~310 | **Ported this pass** to `rust/core/src/logic.rs`; Kotlin API unchanged, delegates via UniFFI. Rust unit tests mirror the Kotlin tests, which now act as parity tests. |
| `shared/office/Formats` (detection), `PlainText`, `MailMerge`, `Picture` (header parsing), `Xml` helpers (`esc`, `FlatOdf.kind`), `shared/core/PlatformLogic` (sort/search/zip/font) | ~800 | **Ported round 2** to `rust/core/src/office_logic.rs` + `platform_logic.rs`; Kotlin API unchanged, delegates via UniFFI. `Formats.detect` keeps its stream opener in Kotlin (gathers zip/ole/flat/html/binary probes); every decision rule is Rust. `UndoStack<T>` stays (state container). Remnants of all of these (plus `Templates`, `Html.write`, `PdfConvert`) were ported in the office_more pass, below. |
| `shared/office/DocLook` (look resolution) | 71 | **Ported (office_more)**: font family/light resolution and `PageSetup.sane` are Rust; `Look`/`PageSetup`/`DocLooks` model types and the `Default` content table stay (creating a document must not need the native library; Rust carries the same table as `Looks::default_looks`). `SlideLook`/`SlideFx` are editor value constructors over `slides/style.rs`. |
| `shared/core/PlatformLogic` (`ZipFiles.dedupeName`), `PageChars.text`; `office/Docx` (`Runs` edit/tracked/resolve/toggle, `TextCase`, find/replace/count, `DocLists`, `Notes`, `TableData` sort/transpose/merge-plan/fractions/auto-fit/shift-keys, bookmark cleaning, caption numbering, custom-style names, word count); `office/DocxPart2` (text/Markdown read, `mdInline`, `toMarkdown`, `toPlain`, long-line cutting); `office/Xlsx` (refs, Name Box, `fmtNum`/`dateText`/`fmt`/`parseNumber` via numfmt/value, `CondRule.meets`, validation compare/refusal/choices-range, row-visible and chart-data decisions, find/replace cells, remove-duplicates and multi-key sort orders, `splitDelimited`, text-to-columns, `fillSeries`/fill plans, `SheetClip` text/parse/paste plans, sheet-name rules, undo-trim count, hidden-list update); `office/Pptx` (`Effects` mapping, `SlideLayouts.textFor`, `outlineToDeck` layout); `office/PptxPart2` (`DeckDoc` find/replace); `office/RustDoc` (stand-in/page-break/trim decision) | 366 net deleted | **Ported (core_more pass)** to `rust/core/src/core_more.rs`; Kotlin API unchanged, delegates via UniFFI. Decision/transformation parts only: observable state application stays in Kotlin. Offsets stay UTF-16 units; regex case folding stays ASCII-only, as Java's. |
| `app/core/PdfAnnotOps` geometry, `ImageProc` layout maths (ID-card sheet, warp corners), `ContentIndex` ranking, `Files` kind/extension tables | ~600 | Portable once extracted from Android types (Bitmap/Uri). Do with the scanner/PDF passes. |

### Codecs — the big block (docs/slides agents own this pass)
| Module | LOC | Notes |
|---|---:|---|
| `shared/office/Docx + DocxPart2` | ~1,170 | **Ported (codec #1)**: `rust/core/src/doc/docx.rs` (~3,320 LOC incl. tests); Kotlin `Docx.read/write` delegate via FFI, codec + `DocxLooks` deleted. `Docx.kt` model + text/markdown remain. |
| `shared/office/Odf` | ~520 | **Ported (codec #1)**: `rust/core/src/doc/odt.rs` (~3,070 LOC incl. tests, ODT+FODT); Kotlin `Odf.readOdt/writeOdt` delegate, doc codec + `OdtLooks` deleted. ODP helpers ported in codec #2. |
| `shared/office/Pptx + Part2 + Part3, PptxRead` | ~2,740 | **Ported (codec #2)**: `rust/core/src/slides/pptx/` (~6,800 LOC incl. tests, in eight files since 2026-12-20) + `slides/model.rs` deck model/editor contract; Kotlin `Pptx.read/write` and `PptxDoc` delegate via the FFI `DeckHandle`, reader/editor/writer deleted. Model + `DeckDoc` interface remain. |
| `shared/office/Odp, OdpRead` | ~1,980 | **Ported (codec #2)**: `rust/core/src/slides/odp/` (~6,100 LOC incl. tests, ODP+FODP, in nine files since 2026-12-20); Kotlin `Odp.write`, `Odf.readOdp` and `OdpDoc` delegate via `DeckHandle`, reader/editor/writer deleted. `SlideFx`/`SlideLook` shrank to editor value constructors. |
| `shared/office/PptRead, Legacy` | ~870 | **Ported (codec #3)**: `rust/core/src/legacy.rs` (~2,480 LOC incl. tests) — OLE2/CFB, .doc/.wps, .xls BIFF+formula tokens, .ppt outline+full deck; Kotlin 868→116 thin delegates. |
| `shared/office/Xlsx` | 639 | Sheet model/state + glue after core_more; engine + XLSX/ODS/CSV codecs and sheet ops already Rust. |
| `shared/office/PdfConvert, SheetCalc, RustCore, RustDoc` | ~510 | **PdfConvert ported (office_more)** (toDoc/toWorkbook/toDeck/compare/Myers/report/heading/cleanCell). `SheetCalc` is engine-lifetime/change-tracking state + FFI seam; its packed formula-value decoder is Rust since office_more. `RustDoc.model`'s stand-in decision is Rust since core_more; record copying stays. |

### Per-file classification after core_more (owned files audited)

- `core/BatchGate, BookSplit, BusinessCard, OcrScript, Reflow, ScanNames, ScanQuality` — glue to
  `logic.rs` + model records/constants. `BatchGate` holds shot state only.
- `core/PageChars` — page data + glue; selection geometry and text extraction are Rust.
- `core/PdfBackend, ScanBackend` — interfaces (the FFI seam). `core/PdfTypes` — model records;
  trivial derived predicates (`isDate`, `valid`) stay with the record.
- `core/PlatformLogic` — glue to `platform_logic.rs`/`core_more.rs`; `UndoStack<T>` is a generic
  state container (stays), `ZipFiles.zipStreaming` is stream IO glue over Rust naming/safety
  rules, `ArchiveEntry` is a model record.
- `core/RustPdf, RustScan, ScanTools` — FFI glue (record conversion, enum mapping, dispatch);
  no decision logic. Coercions (`coerceAtLeast(0)`, masking rgb) are boundary adaptation.
- `office/Docx` — observable model (`Para`, `DocModel`, `TableData`, `ImageBlock`, snapshots,
  `DocHistory` state container) + predicates on model values (`PStyle.outline/heading`,
  `Run.sameFmt/formatted/has/with`, `ImageBlock.aspect`, selection clamping in `Para`) +
  `Runs.apply` (Kotlin lambda over Rust slice/norm) + `Find.regex` (builds the platform
  `Regex` for highlight callers; matching itself is Rust) + `ImageBlock.from` (platform picture
  codec seam). All operations delegate to Rust.
- `office/DocxPart2` — glue: stream bounds, record→model copying; text/Markdown logic is Rust.
- `office/Xlsx` — observable model (`Sheet`, `Workbook`, snapshots, value cache) + state
  application of Rust plans (`rewriteRows`, paste/fill writes, merge/hidden list application) +
  model predicates (`covers`, `overlaps`, `cellKey` key encoding, `lookOf` copy, `shown`/`value`
  dispatch to Rust formatting/engine). All rules/decisions delegate to Rust.
- `office/Pptx` — model records + content data (`BThemes`, `SlideFonts`, layout/shape fallback
  tables used only when the native library cannot load; geometry itself is Rust) + `SlideM`
  build-step caching (identity-sensitive state) + predicates (`isLine`, `clicks`, `effectAt`).
- `office/PptxPart2` — `DeckDoc` interface with no-op/default fallbacks for formats that cannot
  edit in place; find/replace matching is Rust, applying `setText` stays.
- `office/RustCore, RustDeck` — record-copying glue to the Rust engines/codecs; no logic.
  `office/RustDoc` — same, plus the stand-in decision now delegated (above).

### Per-file classification after office_more (owned files audited)

- `office/Templates` — id lists (content data, so the picker needs no native library) + record→model
  copying. All template content generation (docs, sheets incl. formulas/formats/chart, decks) is Rust.
- `office/Html` — one delegating call; the writer is Rust, byte-identical to the old Kotlin output.
- `office/DocLook` — model types + `Default` content table + map lookups over the observable model
  (`of`/`body`, same rule as Rust `Looks::of`) + `textWidth` derived accessor (render-loop read;
  same formula in Rust). Family/light/sane resolution is Rust.
- `office/PdfConvert` — delegating calls + enum/record mapping; `outlineToDeck` model construction
  stays with the deck model. All conversion/comparison logic is Rust.
- `office/SheetCalc` — state (engine lifetime, weak maps, change tracking, lock) + FFI seam
  (cell-key packing, `SheetErr` wrapping). Calculation and value decoding are Rust.
- `office/Xml` — platform seam: XmlPullParser setup, the `Node` DOM its remaining readers walk
  (legacy .ppt, slide glue), bounded stream/zip-container reading (`readZip`/`readUpTo`/`readBounded`,
  zip writing in `FlatOdf.toZip`). Flat-ODF conversion, `esc`, `FlatOdf.kind`/`mimeOf` and the
  flat-vs-zip head classification are Rust.
- `office/MailMerge` — `FIELD` regex (public placeholder definition) + gathering shown cell values
  (may calculate). Field names, records, fill, run-level fill and the whole merge are Rust.
- `office/PlainText` — gathering shown cell values / shape texts + reader dispatch execution.
  Assembly and the format→reader decision are Rust.
- `office/Formats` — stream probing (reopening the file per probe, bounded entry reads, OLE stream
  probes in the old short-circuit order) + reader/writer execution + `legacy` exception wrapping.
  Every decision (probes needed, zip/OLE naming, read/write dispatch, titles) is Rust.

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
All of `app/ui` (17,881 LOC Compose), `MainActivity`, `VofficeApp`.

## Sequenced plan

1. **Done this pass** — small pure-logic modules (`logic.rs`): batch gate, book split, business card, scan
   names, reflow, page chars, OCR script, scan quality. Effort was S; pattern for everything below:
   Rust implementation + unit tests mirroring Kotlin tests → UniFFI wrapper → Kotlin class delegates, API
   identical → Kotlin tests become parity tests.
2. **Office codecs**: DOCX/ODT **done** (codec #1), PPTX/ODP **done** (codec #2, parity via corpus/complex + shared tests + LibreOffice conversion); next legacy readers. Each codec:
   port reader, then writer, run corpus + complex-file tests against both, delete Kotlin. Effort: L per codec
   family. This is ~4,900 LOC and moves the Rust share to ~93%.
3. **Small shared logic** — round 2 done for `Formats`, `MailMerge`, `PlainText` snippet, `Picture`,
   `Xml` helpers, `PlatformLogic`; core_more done for the model-file logic; office_more done for
   `Templates`, `Html.write` (byte-identical port, not the output-changing `docToHtml` switch),
   `DocLook` resolution, `PdfConvert`, and the `SheetCalc`/`Xml`/`MailMerge`/`PlainText`/`Formats`
   remnants (above).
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
