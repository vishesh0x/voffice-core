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
drops (`SaveLoss`: a stable id, the count before and after). See ROBUSTNESS.md.

Password-protected Office files (.docx, .xlsx, .pptx, Office 2010 and later Agile Encryption): `office_is_encrypted(data)`
tells the app to ask for the password; `office_decrypt(data, password)` returns the plain package that the readers
open. Office 2007 Standard Encryption opens too. A wrong password gives `CoreError.WrongPassword`. The RC4 protection of
the old binary files (.doc, .xls, .ppt) gives `CoreError.Unsupported`. To save with a password, write the package as usual and call
`office_encrypt(package, password)`: Word, Excel, PowerPoint and LibreOffice open the result with that password.


Format detection from bytes: `detect_format_bytes(name, data)` runs every content probe (zip entries, OLE2 streams,
flat ODF, HTML, binary) in the core and gives the same answer as `detect_format` with the probes that Android's
`Formats.detect` gathers. The macOS app uses it, because Swift has no zip or OLE2 reader of its own.
`flat_odf_zip(bytes)` turns a flat OpenDocument file (.fodt/.fods/.fodp) into the zipped package the ODF readers take.

Text and Markdown files as whole documents: `text_file_to_doc(bytes, markdown)` reads a .txt or .md file (any encoding the
core detects) into `DocData` with the default looks, and `doc_to_text_file(doc, markdown, form)` writes it back in the
text form that `text_form` gave for the opened file (0 for a new file).
