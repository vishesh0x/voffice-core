# Voffice Core API

What a platform app (voffice-android today; desktop later) consumes from this repository. Everything below is in the
`shared/` Gradle module, packages `in.visheshraghuvanshi.voffice.office` (documents, sheets, slides) and
`in.visheshraghuvanshi.voffice.core` (PDF, scanner, shared tools). How the repositories connect — module inclusion,
native libraries, corpus, versioning — is in [ARCHITECTURE.md](ARCHITECTURE.md).

Ground rules that apply to the whole API:

- **No platform types.** Models hold encoded pictures (`Picture.bytes`), colours as ARGB `Int`s, sizes in points or
  pixels as noted. The app decodes/renders; core never touches a bitmap, a URI, or a file picker.
- **Streams in, streams out** for office formats; **file paths** for PDF/scan operations (the Rust core works on
  files). Core does not own the user's files: the app copies to/from wherever the platform keeps them.
- **Models are Compose snapshot state.** `DocModel.paras`, `Para.runs`, `Sheet.cells` and friends are
  `mutableStateListOf` / `mutableStateMapOf` / `mutableStateOf`, so a Compose UI observing them recomposes on edit
  with no extra plumbing. A non-Compose UI can read them as plain collections. Mutate models on one thread (the UI
  thread in the Android app); do file reading/writing and Rust calls off it (`Dispatchers.IO` in the app).
- **Errors are exceptions**, mostly `java.io.IOException` with a user-readable message for damaged/unsupported files
  (see `Formats.legacy`). There are no result types; wrap opens in `runCatching` at the UI boundary, as the app does.
- **Legacy formats are read-only.** `.doc`, `.xls`, `.ppt` open; saving writes a modern copy. `Formats.opensAsCopy`
  tells the app when Save must create a new file instead of writing back.

## Start-up: platform hooks

Set these once, early (Android: `VofficeApp.onCreate`):

```kotlin
Pictures.codec = AndroidPictures   // voffice-android: BitmapFactory-backed PictureCodec
```

- `Pictures.codec: PictureCodec?` — `fun shrink(raw: ByteArray, maxSide: Int): Encoded?` decodes any picture the
  platform reads and re-encodes it as PNG (with transparency) or JPEG, at most `maxSide` pixels. Without a codec,
  only PNG/JPEG pictures are accepted, as they are.
- **JNA + XmlPull**: `shared` declares both `compileOnly`. Android supplies its JNA AAR and XmlPull parser; a desktop
  app must add `net.java.dev.jna:jna` and `net.sf.kxml:kxml2` (the shared tests do exactly this).
- **Native library**: the UniFFI bindings call the Rust core through JNA. The app build produces the libraries
  (`:shared:buildRustCore`); on a desktop JVM, `jna.library.path` must point at the host build
  (`rust/target/debug`), as the shared tests set it.

`PdfBackend` and `ScanBackend` (below) are interfaces so tests and platforms can substitute them, but core already
ships the Rust implementations (`RustPdf`, `RustScan`) — an app normally uses those directly and implements neither.

## Format detection, open, save — `Formats`

One object knows every extension. Detection is by content, with the name only as a hint, because attachments arrive
with missing or wrong extensions.

```kotlin
val format = Formats.detect(name) { openInputStream() }   // "docx" "pptx" "xlsx" "odt" "odp" "ods"
                                                          // "doc" "ppt" "xls" "rtf" "pdf" "csv" "md" "txt" "image"
if (Formats.opensAsCopy(name, format)) { /* Save writes a new modern file, not this one */ }
```

| Function | Notes |
|---|---|
| `Formats.ext(name): String` | Lowercase extension, `""` if none. |
| `Formats.detect(name, open: () -> InputStream?): String` | `open` may be called several times; return a fresh stream each time. |
| `Formats.opensAsCopy(name, format): Boolean` | Legacy binaries, macro/template/show variants (`.docm`, `.ppsx`, …), flat ODF, content/name mismatch. |
| `Formats.readDoc(input, format, rejectChanges = false, keepChanges = false): DocModel` | docx, odt, rtf, doc, md, txt. Closes `input`. |
| `Formats.writeDoc(doc, name, os)` | Format chosen by `name`'s extension: docx (default), odt, rtf, md, txt. Only docx keeps tracked changes; others get them accepted. |
| `Formats.readSheet(input, format): Workbook` | xlsx/ods/csv decoded by the Rust core; xls by the Kotlin reader. Closes `input`. |
| `Formats.writeSheet(wb, name, os)` | xlsx (default), ods, csv (first sheet only). |
| `Formats.decodeText(bytes): String` | UTF-8/UTF-16 BOM aware, Windows-1252 fallback. |
| `Formats.legacy { … }` | Wraps a legacy-binary read, turning corrupt-input crashes into one readable `IOException`. |

There is deliberately no `readDeck` in `Formats`: a deck keeps its original package entries so unedited parts survive
a save byte-for-byte, so the app constructs the deck type directly (next section).

## Documents — `DocModel`

```kotlin
val doc = Formats.readDoc(input, format)
doc.paras[0].text                       // plain text of a paragraph (Para.runs: List<Run>)
doc.paras.add(Para(PStyle.BODY, "New paragraph"))
Formats.writeDoc(doc, "letter.docx", output)
```

- `DocModel(paras: List<Para>, looks: DocLooks)` — `paras` is a snapshot list; `header`/`footer`, `watermark`,
  `comments`, `trackChanges` are snapshot state. `doc.accepted()` returns the model with tracked changes accepted.
- `Para(style: PStyle, runs: List<Run>)`, convenience `Para(style, text)`; `para.text`, `para.align`
  (0 left, 1 centre, 2 right, 3 justify), `para.table: TableData?`, `para.image: ImageBlock?`.
- `Run(text, b, i, u, …)` — one formatted span; bold/italic/underline and the rest of the character formatting.
- New documents: `Templates.doc(id)` with `Templates.docIds` = blank, letter, resume, meeting, report, proposal.

## Sheets — `Workbook` / `Sheet`

```kotlin
val wb = Formats.readSheet(input, format)
val sheet = wb.sheets[0]
sheet.set(0, 0, "Total")                // row, column, raw text; "=SUM(B4:B5)" is a formula
sheet.shown(0, 1)                       // formatted display value
sheet.value(0, 1)                       // computed value (Double, String, Boolean, SheetErr, …)
Formats.writeSheet(wb, "budget.xlsx", output)
```

- `Workbook(sheets: MutableList<Sheet>)`, `Sheet(name)` with snapshot `cells`/`fmts` maps keyed by packed row/column,
  `colWidths`, `freezeRows`/`freezeCols`, `filter`, `cond` (conditional formats), `validations`, `charts`.
- Formulas are evaluated by the Rust engine (`RustCore.engineFor(sheet)`); `value`/`shown` reflect edits immediately.
- New sheets: `Templates.sheet(id)`, `Templates.sheetIds` = blank, budget, invoice, tasks, grades, expenses.

## Slides — `DeckDoc` / `Deck`

```kotlin
val doc: DeckDoc = when (format) {
    "odp" -> OdpDoc(readZip(input))     // readZip: Map<String, ByteArray> of the package entries
    else  -> PptxDoc(readZip(input))    // pptx; legacy .ppt goes through PptRead / Legacy.readPpt
}
val deck = doc.deck()                   // Deck(slides: List<SlideM>, wPt, hPt) — the renderable model
doc.write(output)                       // same format it was opened as, unedited parts preserved
```

- `DeckDoc` is the editable package (`PptxDoc`, `OdpDoc`); `deck()` projects it to `Deck`/`SlideM`/`SShape` for
  rendering. Edits go through `DeckDoc`'s methods, then `deck()` again — the Android deck screen does exactly this,
  snapshotting with `write` to a byte array for undo.
- New decks: `Templates.deck(id): Pair<List<BSlide>, Int>` (slides + theme index),
  `Templates.deckIds` = blank, pitch, update, lesson, event.

## PDF — `PdfBackend` / `RustPdf`

All operations take and return **file paths**; the app copies user files to real files first (Android: `PdfOps`).
`RustPdf` is the shipped implementation.

```kotlin
RustPdf.merge(listOf(a, b), out)
RustPdf.search(input, "invoice")        // Map<page, List<NRect>> in normalised page coordinates
RustPdf.text(input, password)           // "" password if none
val sink = RustPdf.scanSink()           // ScanSink: addJpegPage(...) per page, finish(output)
```

Surface: `merge`, `organize` (reorder/rotate/delete via `PageEdit`), `rotateAll`, `crop`, `watermark`,
`pageNumbers`, `annotate` (`Stroke`, `RawStamp`), `redact`, `protect`/`unlock`, `outline`/`setOutline`,
`metadata`/`setMetadata`, `search`, `text`/`pageTexts`/`pageRows`, `pageChars`, `formFields`/`fillForm`
(`FormField`, `FType`, `FieldPicture`), `comments`/`addNote`/`editComment`, `textMarkup`/`markups`,
`openImages` (`ImageEditor`), `scanSink` (`ScanSink`, `OcrLine`, `ScanSheet`). Types are in `core/PdfTypes.kt` and
`core/PdfBackend.kt`; coordinates are normalised (0..1 of the page) unless a name says otherwise (`widthPt`).

## Scanner — `ScanBackend` / `RustScan`

Pixel work on raw RGBA `ByteArray`s; the app converts its bitmaps/frames (Android: `Detector`).

```kotlin
val corners = RustScan.detect(rgba, w, h)            // FloatArray? of corner points, null if no page found
val cleaned = RustScan.cleanPaper(rgba, w, h, blackAndWhite = false)
```

Surface: `detect`, `detectFrame` (camera Y plane + rotation → `FrameResult`), `enhanceColor`, `cleanPaper`,
`whiteboard`, `pageKind` (0 original, 1 enhance, 2 white paper). Around it: `ScanTools` (page geometry/cleanup
helpers), `ScanNames` (scan file naming), `ScanQuality`, `OcrScript` (which recognition script a language uses —
the OCR engine itself is platform: ML Kit on Android), `BusinessCard` (card text → contact fields), `BookSplit`,
`BatchGate`, `Reflow`.

## Rust glue — `RustCore`, `RustDoc`

Most apps never call these directly (`Formats` and `RustPdf`/`RustScan` sit on top), but they are public:

- `RustCore.version(): String`, `readXlsx/writeXlsx`, `readOds/writeOds`, `readCsv/writeCsv` (bytes ↔ `Workbook`),
  `engineFor(sheet): SheetEngine` for formula evaluation.
- `RustDoc.readRtf(bytes): DocModel`, `writeRtf(doc): ByteArray`, and the other Rust document codecs `Formats` uses.
- The generated UniFFI bindings live in package `documents.core` (generated at build time into
  `shared/src/rust/kotlin`, never committed). Treat them as internal: call the Kotlin glue, not the bindings.

## Templates and mail merge

```kotlin
val doc = Templates.doc("letter")
val (names, records) = MailMerge.records(Formats.readSheet(input, format).sheets.first())
val merged = MailMerge.merge(doc, records)      // «Field» marks filled per record; fillDoc for one record
MailMerge.fields(doc)                           // field names the document asks for
```

## What core does not do

Rendering (documents, sheets, slides, PDF pages), file picking/sharing, printing, OCR recognition, camera, and
anything with a screen. Those are the app's job, on top of the models above — voffice-android's `office/` package
(`DocRender`, `SheetRender`, `SlideRender`, `AndroidPictures`, `FormatsAndroid`) is the reference implementation.
