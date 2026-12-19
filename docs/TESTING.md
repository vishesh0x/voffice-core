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

## Robustness tests (2.4.0)

Each file family has a test file with damaged, strange and very large files (see `docs/ROBUSTNESS.md`):
`word_robust.rs`, `sheet_robustness.rs`, `slides_robust.rs`, `pdf_robust.rs` and `other_files.rs`. Their
fixtures are in `rust/core/tests/fixtures` (`text/` and `epub/` have a `make.py` that makes the files again;
`text/` keeps its bytes exactly with `.gitattributes`). `other_files.rs` also has fuzz tests for the text,
Markdown, HTML and EPUB readers and for the text round trip.
