# Testing

Voffice: everything below runs on a computer (no device or emulator): Android code under Robolectric, the Rust core natively, and the
files the app writes are opened by other software (LibreOffice, pikepdf, pypdf).

```
./gradlew :shared:test                     # 222 tests of the shared module on a plain JVM (no Android): engines, codecs, every corpus format
cd rust && cargo test --workspace          # 125 Rust tests
# The Android tests (278 under Robolectric, lint, PDF/interop checks) live in voffice-android; see its docs/TESTING.md.
```

## What is covered

| Layer | Test | What it checks |
|---|---|---|
| Formats | `corpus/CorpusTest` | 19 real files (python-docx/pptx/openpyxl, reportlab, LibreOffice) open with the right structure and looks; content-based format detection (no / wrong extension); saving to docx / odt keeps looks, runs, page breaks, tables, pictures |
| PDF tools | `features/PdfFeaturesTest` | merge, split / extract / delete (page ranges), rotate, organise, protect / unlock / wrong password, text, images to PDF, scan PDF with Latin + Hindi text layer, compress, watermark, page numbers, form fill + flatten, redact, annotate (strokes, stamps), bookmarks, search boxes |
| Editing | `features/EditingFeaturesTest` | slide edits (text, pictures, shapes, move, duplicate, delete) on pptx and odp, decks from outlines and .ppt; sheet formulas, row / column edits, sort, formats, charts, undo; document runs and styles; every writer; LibreOffice interop |
| Scanner | `features/ScannerFeaturesTest` | auto-crop on a synthetic photo, live camera-frame detection (rotation, row stride), perspective crop, every filter, searchable scan PDF |
| Shared on a desktop JVM | `shared: PlainJvmTest` | format detection, every document / deck / sheet of the corpus opens and round-trips with no Android classes (kxml2 parser, Rust core through JNA) |
| Engines | `shared: office/*` (incl. SheetRefsTest), `rust/core/tests` (engine_cases.tsv: 77 cases run by both engines) | formula engine (shared cases run by both engines), memoised evaluation and cycles, Kotlin and Rust engines identical after edits and sorts, XLSX / ODS / CSV codecs, hostile files (zip bombs, cyclic OLE2) |
| Screens | `shots/ScreenFlowsTest`, `EditorBehaviourTest` | Home search / filters / star / remove, tabs, tools, create sheet, document edit + save + reopen, legacy files, sheet formula + save, slide text edit + save, settings, onboarding, toolbar only while typing |
| Templates, notes, layout | `shared: TemplatesTest`, `NotesTest`, `HeaderFooterNotesTest`, `CommentsTest`, `SheetFeaturesTest` | every template builds without formula errors and saves to every format; speaker notes from python-pptx / LibreOffice and through saving; headers, footers, page fields and footnotes through docx / odt / md and from LibreOffice files; column widths and frozen panes through xlsx / ods; comments from python-docx / LibreOffice and through saving; tracked changes shown accepted |
| Keyboard and mouse | `shots/KeyboardMouseTest`, `shared: DesktopEditingTest` | spreadsheet: Shift+arrows ranges, Ctrl+C / V (tab-separated text for other apps, formulas move with the paste), typing starts editing, Ctrl+Z / Y; documents: Ctrl+Z / Y across paragraphs |
| Journeys | `shots/JourneysTest` | open from another app -> edit -> save -> find on Home -> reopen; attachment without extension; present a deck; rotate a PDF and open the result |
| Looks | `shots/ScreenShots`, `TabletShots`, `SlideRenders`, `DocPdfRenders` | every screen composes (phone / tablet, light / dark); slides, document pages and sheet print pages drawn by the real renderers |
| 2.1 / 2.2 features | `features/Release22FeaturesTest`, `shared: Release22BreakTest` | file tags (blank, long, emoji, remove), signature pad and the 8-signature store, ID card copies of every card shape stay on the A4 page, every licence has its text, PDF highlight / strike-out round trip and refused bad input (page out of range, unknown kind, NaN boxes), widget and tile declared and the widget builds; business-card fields, scan names, book split, smart batch, reading view and text selection with worst-case input |

| 2.3 features | `shots/PageCounterTest`, `PageBarTest`, `PdfPanTest`, `LargeFilesTest`, `SmallFixesTest`, `ZoomShotsTest`, `BackMotionTest`, `LiveSamplesTest`, `ui/ZoomStateTest`, `core/AppLanguageTest`, `shared: XlsFormatsTest`, `LargeFilesTest`, `PptReadTest`, `PptxTableStyleTest`, `DetectDamagedTest`, `rust/core/tests/pdf.rs` | the PDF page count follows the page in scroll, single-page and book view; the page bar gets small, hides and comes back; zoom limits and double tap; a zoomed page pans at the top of the first page and the end of the last, and a push past its edge turns it; large .txt files open with little memory, keep long lines exactly and stay quick to type in, PDF page bitmaps stay under the pixel limit, large photos in documents are decoded smaller, find stops at 10,000 matches and sheet undo keeps fewer steps for large sheets; exports, tools and PDF tools report failures in plain words and keep the work, a slow pinch zooms, a zoomed photo stays on screen, a slide object resize is kept and unsaved PDF tool work asks before Back; Back from a tab and from a document shows no shrinking screen; real sample files from the web open; the app language follows Settings; .xls number formats and error cells, old .ppt text, .pptx table styles, the damaged-file message; marks on turned PDF pages and page numbers |
## Not covered here (needs a device or emulator)

- Android's `PdfRenderer` and `PdfDocument` (PDF viewer, thumbnails, PDF to images, compress with flatten, the PDF file of
  "export to PDF"): Robolectric has no implementation. The layout behind export is tested by drawing its pages to bitmaps.
- The camera itself (CameraX), text recognition (ML Kit: it has no native models under Robolectric, so the tests check only that a failure never stops a save), the system file picker, sharing, MediaStore on a real device.
- Compose dialogs that contain a text field (find and replace, save-as name): under Robolectric they never go idle (checked with a
  bare AlertDialog); their logic is tested without the dialog (`DocModel.replaceAll`).
- Performance and memory on real phones.
- The print dialog (PrintManager), new windows on a Googlebook / Chromebook, right-click and Ctrl + wheel with a real mouse, the
  system keyboard-shortcut list (Meta + /).
