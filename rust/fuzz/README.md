# Fuzzing the file readers

Coverage-guided fuzz targets ([cargo-fuzz](https://github.com/rust-fuzz/cargo-fuzz), libFuzzer with
AddressSanitizer) for every reader that takes a file from outside. Each target reads the input, and when the read
works, writes the result again, so the writers get the odd models that odd files make.

| Target | What it runs |
|---|---|
| `docx` | `doc::docx::read` (both change modes), then `docx::write` |
| `odt` | `doc::odt::read` (zip and flat .fodt), then `odt::write` |
| `rtf` | `doc::rtf::read`, then `rtf::write` |
| `pptx` | `slides::pptx::read` + `write_deck`, and the in-place editor `PptxDoc` (open, slides, objects, write) |
| `odp` | `slides::odp::read` + `write_deck`, and the in-place editor `OdpDoc` |
| `xlsx` | `xlsx::read`, then `xlsx::write` |
| `ods` | `ods::read` (zip and flat .fods), then `ods::write` |
| `ole2` | the OLE2 compound-file formats: `legacy::read_doc` (.doc, .wps), `read_xls` (BIFF8 and BIFF5), `read_ppt` |
| `text` | CSV, Markdown and text documents, SpreadsheetML |
| `pdf` | page count, text, form fields, signatures, repair |
| `epub` | `docs::epub_read::read_epub` |

## Run

```sh
rustup toolchain install nightly
cargo install cargo-fuzz
cd rust/fuzz
bash seed.sh                       # the test fixtures as the first corpus (with stored copies of the zip files)
cargo +nightly fuzz run -O docx corpus/docx -- -max_total_time=300 -rss_limit_mb=2048 -timeout=10
```

A crash, a time-out or a memory blow-up stops the run and writes the input to `artifacts/<target>/`. Run that file
again with `cargo +nightly fuzz run <target> artifacts/<target>/<file>`. When you fix it, add the file as a test in
`core/tests/` so that it stays fixed.

The crate is its own workspace (it needs nightly) and is not part of `cargo test --workspace`.

CI (`.github/workflows/fuzz.yml`) runs each target for 60 s on every push and pull request, and for 20 min every
night. The nightly corpus is kept in the Actions cache.
