# Voffice Core API

What a platform app consumes from this repository is the UniFFI surface in `rust/ffi` (crate `documents-ffi`):
records, objects (e.g. the sheet engine and deck handle) and functions over the pure-Rust engine in `rust/core`.
Generate bindings for your platform from a host build:

```
bash rust/build-host.sh                       # Kotlin bindings -> rust/build/bindings/kotlin
cd rust && cargo run -p uniffi-bindgen -- generate --library target/debug/libdocuments_ffi.so \
    --language swift --out-dir /tmp/swift-bindings --no-format
```

Ground rules: no platform types cross the bridge (pictures stay encoded bytes, colours are ARGB ints, sizes are
points/pixels as documented per record); office formats cross as bytes/records, PDF/scan operations take file
paths; errors are thrown exceptions of a kind (`CoreError`: `Invalid`, `PasswordRequired`, `WrongPassword`, `Corrupt`,
`Unsupported`, `TooLarge`, `WrongFormat`) with a user-readable English message, so the app can show a translated text per kind; legacy formats (.doc/.xls/.ppt) are read-only —
saving writes a modern copy.

The Kotlin model/glue API the Android screens code against (`Formats`, `DocModel`, `Sheet`, `Deck`, …) moved
with the `shared/` module to voffice-android on 2026-12-18; it is documented in that repository's
`docs/API.md`. How the repositories connect is in [ARCHITECTURE.md](ARCHITECTURE.md).

Saving over a file: after a writer made the new bytes, call `save_check(file_name, original, saved)`. It returns the
bytes to write (with the parts of the original that can go back unchanged) and the kinds of content that the save still
drops (`SaveLoss`: a stable id, the count before and after). See ROBUSTNESS.md. Preservation covers, where the saved
package has none of that kind and references can be rebuilt safely: Excel Tables, pivot tables and caches (with
`refreshOnLoad` set), external links, data connections, query tables, threaded comments and persons, document
glossary, ODF settings and macros, print setup and document properties. Sheet parts go back only into the
same-named sheet. SmartArt, slicers, charts in regenerated drawings, embedded OLE objects, the Excel data model
and OOXML macros still drop and are reported as losses, never silently.

Editing: `WordEditHandle`, `SheetEditHandle`, `DeckEditHandle` and `PdfEditHandle` expose the core editing layer
(`documents_core::edit`, the same code voffice-linux uses) over UniFFI. Open with `open(name, bytes, password)`
or `template(id)` (word, sheet, deck). Each handle has `version()` (changes after every edit, undo and redo;
publish it into observable UI state and re-read the model when it moves; selection moves do not change it),
`dirty()`, `canUndo/canRedo/undo/redo`, and `save(name)` returning `PreparedSave { bytes, losses, asCopy, format }`
through the same save path as the other apps, so the loss report and password behaviour match. Call
`markSaved()` only after the bytes are written. This is the command surface, not a rendering model: the app
still draws from its own snapshots and uses `save()` bytes to keep the two in step during migration. Do not run
a `DeckEditHandle` and the older `DeckHandle` against the same file at once; they hold separate package copies.
Not yet exposed: word image insert and paragraph snapshot records, sheet charts/pictures/pivot and
conditional-format rules, deck chart/picture insert and object geometry records, PDF annotation/form records.

Apps with a model of their own (Android copies the cells, the formats and the paragraphs into Compose state): a file has more
than such a model holds, so the core gives it a part to carry along.

- Sheets: `SheetEngine.base()` is the sheet without its cells and formats. For a save or a calculation, make a new engine,
  call `load`, `setName` and `startFrom(base)`, then the other setters, and `setCharts` in place of `addChart`. Print setup, Excel
  Tables, pivot tables, links, shapes, array formulas, the zoom and the settings of the calculation then stay, and move with
  rows and columns. `baseOfCopy`, `baseAfterRename`, `baseAfterRows` and `joinBook` follow what the app does by itself.
  `bands()` gives the formats of whole rows and columns, `CellFormat.look` the whole look of a cell: copy it with the format.
- Documents: `DocData.kept` holds the document as it was read and `DocPara.kept` the number of each paragraph in it. Give both
  back at a save, with the numbers of the paragraphs that the app could not show in `leftOut`. A paragraph without a change
  goes back whole; one that the user edited gets its fields, controls, tab stops and the rest back around the edit.
- `modernPackage(data)` gives the package to open for .sxw, .sxc, .sxi, .xlsb and .ppt files. `readCsvFile` and `writeCsvFile`
  keep the delimiter, the quotes, the decimal sign, the letters and the line ends of a CSV file.

Password-protected Office files (.docx, .xlsx, .pptx, Office 2010 and later Agile Encryption): `office_is_encrypted(data)`
tells the app to ask for the password; `office_decrypt(data, password)` returns the plain package that the readers
open. Office 2007 Standard Encryption opens too. A wrong password gives `CoreError.WrongPassword`. The RC4 protection of
the old binary files (.doc, .xls, .ppt) gives `CoreError.Unsupported`. To save with a password, write the package as usual and call
`office_encrypt(package, password)`: Word, Excel, PowerPoint and LibreOffice open the result with that password.

Password-protected OpenDocument files (.odt, .ods, .odp and template kinds) open and save through the same file
path as everything else (`file::open_bytes` / `file::prepare`, and so through the edit handles): pass the
password at open, and a save of a file opened with a password stays encrypted. An app that opens and saves with its
own code uses three functions for the Office and the OpenDocument kind: `file_protection(data)` (how the file is
protected, or none), `file_unprotect(data, password)` (the plain package) and `file_protect(package, password,
protection)` (a save in the kind that the file had). The per-file form (ODF 1.2,
AES-256-CBC with PBKDF2, written by LibreOffice up to 24.2) opens and is what a save writes, so every
LibreOffice reads the result. The wholesome form of LibreOffice 24.8 and later (one `encrypted-package` entry,
AES-256-GCM with Argon2id) opens too, and a save keeps it in that form. A wrong password gives
`CoreError.WrongPassword`; no password gives `CoreError.PasswordRequired`. The older Blowfish form (ODF 1.1)
is not opened yet and gives `CoreError.Unsupported`. Hostile files are capped: PBKDF2 rounds and package size
have hard limits so a crafted file cannot hang the app.

PDF redaction (`pdf_redact`) removes more than the text of the page. Everything that only the redacted pages used goes out of the
file, also pictures that a list of all pages names. The form becomes fixed text on the other pages, because a field of one page
holds the fields of all others. These parts go for the whole document, so say it to the user before the redaction: bookmarks,
attached files, scripts, the title, author and other document information, XMP metadata, page labels, layer names, article
threads, private application data, the text for screen readers and the file ID. Links between pages stay; a link by name
becomes a link to its page.

Format detection from bytes: `detect_format_bytes(name, data)` runs every content probe (zip entries, OLE2 streams,
flat ODF, HTML, binary) in the core and gives the same answer as `detect_format` with the probes that Android's
`Formats.detect` gathers. The macOS app uses it, because Swift has no zip or OLE2 reader of its own.
`flat_odf_zip(bytes)` turns a flat OpenDocument file (.fodt/.fods/.fodp) into the zipped package the ODF readers take.

Text and Markdown files as whole documents: `text_file_to_doc(bytes, markdown)` reads a .txt or .md file (any encoding the
core detects) into `DocData` with the default looks, and `doc_to_text_file(doc, markdown, form)` writes it back in the
text form that `text_form` gave for the opened file (0 for a new file).

Asking for a rating: `reviewAskOpened`, `reviewAskDue`, `reviewAskShown` and `reviewAskAnswered` hold the rule (some days of use
and some files first, a long rest after "Not now", three times at most, never again after "Rate" or "Don't show again"). The app
keeps one text and gives the local day as a number.
