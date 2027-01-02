# Robustness (core 2.4.0)

In December 2026 five helpers tested each file family with damaged, strange and very large files
("everything that can go wrong will go wrong"). This page gives a short list of what changed in the core.
Each fix has a test. The full lists (with each case, its status and its commit) are kept with the project
notes, not in this repository.

## Word files (.docx, .doc, .odt, .fodt, .rtf)
- A damaged file opens with the text that can be read, is marked damaged and opens as a copy. Of 1,410
  damaged test copies, 1,209 open (945 before), and none stops the app.
- Files cut short, bad checksums, other letter case or slashes in part names, a main part in another
  place, and a missing content.xml or mimetype are read or give a plain message.
- Password-protected .docx, .odt and .doc files give a password message.
- .doc files of Word 1, 2, 6 and 95, Word 2003 XML and Word 2007 flat XML are read.
- RTF reads the one-byte code pages (1250 to 1258, 874, Mac Roman, DOS 437, 850, 866) and Japanese,
  Chinese and Korean code pages (932, 936, 949, 950).
- Limits: very deep nesting is kept at 256 levels, very large spans and counts are capped, a 200 MB cap.
- Saves: control characters are left out, so the saved XML is valid. A read, save and read again keeps the
  same text in .docx, .odt and .rtf. A 50,000-row table saves in 0.18 s (.docx) and 0.3 s (.odt).
- Tests: `tests/word_robust.rs`.

## Spreadsheets (.xlsx, .xls, .ods, .csv, .tsv)
- Text cells that look like numbers ("00123", "TRUE", "=x", "NaN") stay text.
- The 1904 date system, East Asian date formats, currency formats, elapsed time, formats with conditions
  and "General" inside a custom format show as in Excel.
- .xlsx: cells and rows without `r`, namespace prefixes (`<x:c>`), phonetic guides and password-protected
  files (password message) are read correctly.
- .xls: Excel 5.0 / 95 (BIFF5) files, password-protected files (password message), hidden sheets, chart
  and macro sheets, merged cells and column widths. "Excel" files that are really tab-separated text or
  XML Spreadsheet 2003 open as sheets.
- .ods: very large spans and repeated rows are capped, line breaks in cells are kept.
- .csv: quotes in fields, CR-only line ends, `sep=` lines, pipe delimiters, the delimiter chosen from
  many lines, very long lines, and a CR in a value on save.
- Tests: `tests/sheet_robustness.rs`.

## Presentations (.pptx, .ppt, .odp)
- Damaged packages, duplicate zip parts (the readable copy is kept), odd part names and missing slide lists
  are read. A save adds `[Content_Types].xml` and `_rels/.rels` when they were missing.
- Slide sizes, Strict measures ("1in", "62.5%"), other namespace prefixes and a bad autofit scale are read
  correctly.
- EMF and WMF pictures show the largest bitmap that they hold.
- Password-protected .pptx, .odp and .ppt files give a password message.
- Tests: `tests/slides_robust.rs`.

## PDF
- `repair` makes a clean copy with the page tree built again from the real pages. The app uses it when the
  platform viewer refuses a file or its first page.
- Numbers with exponents, two signs or too many digits are read, so no page is lost.
- Every tool checks the file that it writes and does not save a file that lost pages.
- Decompressed content is limited to 64 MB in text, search, PDF/A and pictures.
- A broken /Encrypt entry is ignored. AES-128 and RC4 passwords also try the UTF-8 bytes. Protection that
  Voffice cannot open gives a clear message.
- Text in hidden layers is not found or copied. Split every N pages reads the file once.
- Tests: `tests/pdf_robust.rs`.

## Text, web, EPUB and pictures (.txt, .md, .html, .epub, image detection)
- Text encoding: UTF-8, UTF-16 with and without a BOM, and 22 old code pages (for example Windows-1251,
  Shift_JIS, GBK, Big5, EUC-KR, KOI8-R) are found and kept on save. HTML `<meta charset>` is used.
  Line ends (LF, CRLF, CR) are kept on save.
- Markdown: front matter, indented code, thematic breaks, link definitions, wrapped paragraphs, quote
  continuation, setext headings, task boxes, list start numbers and table alignment are kept. Inline code,
  links and emphasis save back the same.
- EPUB books open as documents (spine order, pictures, title, author). Books with DRM give a plain message.
- File type detection: pictures (JPEG, PNG, GIF, WebP, HEIC, AVIF, BMP) and other binary files are not
  opened as text. An unknown binary file gives "unsupported".
- Tests: `tests/other_files.rs` (with fuzz tests for the readers and the text round trip).

## Saving over a file (save_loss.rs)

The DOCX, XLSX, ODT and ODS writers make a new package from the model. After the writer, `save_loss::report` (FFI
`save_check`) compares the new package with the file as it is:

- It puts back what can go back unchanged: custom XML data and custom document properties (DOCX, XLSX), the print setup
  of each sheet (XLSX), and macros and document properties (ODT, ODS).
- It counts each kind of content that the model does not hold (pivot tables, Excel Tables, macros, comment replies,
  external links, slicers, data connections, charts, SmartArt, embedded objects, equations, content controls, fields,
  headers and footers, forms, shapes, sections, indexes ...) in both packages. A kind with fewer items after the save is a
  loss; the app shows the losses before it writes over the file, and offers a copy instead. Auto-save never writes a save
  with a loss.

## Errors

Each error has a kind (`documents_core::error::ErrorKind`, FFI `CoreError`): password required, wrong password, damaged,
unsupported, too large, wrong type, or other. The app shows a translated message for each kind.

