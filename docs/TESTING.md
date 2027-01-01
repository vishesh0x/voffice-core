# Testing

This repository is pure Rust; everything below runs on a computer with only a Rust toolchain (1.89+).

```
cd rust && cargo test --workspace   # engine, codecs, PDF, imaging, legacy readers
bash rust/build-host.sh             # host library + Kotlin bindings generation check
```

CI additionally generates the Swift bindings from the host library, so the macOS/iOS surface cannot silently
break. Fixtures for the Rust tests live in `rust/core/tests/fixtures` (including `corpus/` + `complex/` copies of the
voffice-android test corpus, duplicated on 2026-12-18 so this repository tests standalone — keep them in sync
when the corpus changes) and `rust/testdata`
(`engine_cases.tsv` is shared with the Kotlin tests in voffice-android, so behavioural drift fails a test).

The Kotlin model/glue tests (the former `shared` suite: corpus/complex format tests, editing, templates),
the Android Robolectric/emulator tests and the screenshot tests live in voffice-android; see its
`docs/TESTING.md`. Its CI runs `:shared:test -PhostOnly=true` against the pinned core submodule, which is
where the corpus files (`shared/src/test/resources/corpus`, `complex/`) now live.

## Fuzzing

`rust/fuzz` has coverage-guided fuzz targets (cargo-fuzz, libFuzzer with AddressSanitizer) for every reader that takes a
file from outside: DOCX, ODT, RTF, PPTX, ODP, XLSX, ODS, the OLE2 formats (.doc, .wps, BIFF .xls, .ppt), text formats, PDF,
EPUB, and the DER/CMS/X.509 readers of the signature code. Each target reads the input and writes it again. See
`rust/fuzz/README.md` to run them. CI (`.github/workflows/fuzz.yml`) runs each target for 60 s on every push and for 20 min
every night, with a kept corpus; a failing input is uploaded as an artifact. Add each input that failed as a test.

## Speed gate

`core/tests/perf_gate.rs` runs each reader and writer at a size n and at 4n; the time must grow less than 9 times. Linear
work gives about 4, quadratic work 16, so the gate finds a quadratic step on any machine. It is `#[ignore]` in a debug run;
CI runs it in release mode: `cargo test --release -p documents-core --test perf_gate -- --ignored`.

## CI gates

- `cargo test --workspace` on the pinned Rust of `rust/rust-toolchain.toml`.
- clippy: correctness, suspicious and performance lints fail the build, and so does `unwrap()` or `expect()` in library code.
- `cargo audit` on both lock files, on every push and every week.
- The speed gate, and the bindings for Kotlin and Swift.

## Robustness tests (2.4.0)

Each file family has a test file with damaged, strange and very large files (see `docs/ROBUSTNESS.md`):
`word_robust.rs`, `sheet_robustness.rs`, `slides_robust.rs`, `pdf_robust.rs` and `other_files.rs`. Their
fixtures are in `rust/core/tests/fixtures` (`text/` and `epub/` have a `make.py` that makes the files again;
`text/` keeps its bytes exactly with `.gitattributes`). `other_files.rs` also has fuzz tests for the text,
Markdown, HTML and EPUB readers and for the text round trip.

## Slide tables and growing text boxes

`core/tests/slide_tables.rs`, for .pptx and .odp: a cell opens and takes text and looks, a cell that only opens changes
nothing, repeated rows and cells of .odp get their own place, rows are as high as their text, a merged cell makes its last
row higher, and a text box grows and becomes smaller while the side where its text starts stays.
