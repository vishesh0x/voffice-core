# PDF test files

Damaged, unusual and hostile PDF files for `core/tests/pdf_robust.rs`. One file for each way a PDF can go wrong:
broken xref tables and trailers, loops and junk in the page tree, odd page boxes and rotations, deep nesting, damaged
filters and zip bombs, every encryption method, odd fonts and text, odd pictures, annotations, links, bookmarks, forms,
signatures and layers. `INDEX.tsv` says what each file tests.

All the files are made by `make_pdfs.py` and `make_encrypted.py` in this folder (Python 3; the second one needs
`pypdf`). They hold no third-party content, so they have the licence of this repository (Apache-2.0).

    python3 make_pdfs.py OUT && python3 make_encrypted.py OUT

`files/` keeps the files under 150 KB. The larger ones (a 16 MB content stream, 5,000 pages, a page tree 20,000
levels deep, a 512 MB zip bomb, ...) are made by the scripts only; run the test on them with
`PDF_TORTURE_DIR=OUT cargo test --release --test pdf_robust`.

The probe runs every PDF function of the core on one file and prints one line per call:

    cargo run --release --example pdf_probe -- FILE [PASSWORD]
