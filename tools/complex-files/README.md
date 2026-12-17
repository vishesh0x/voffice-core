# Complex test files

`generate.py` reproducibly creates the deliberately complicated fixtures in
`shared/src/test/resources/complex/` that `ComplexFilesTest` exercises: nested tables, tracked
changes, comments, footnotes, an equation, headers/footers, sections (docx); 500-row sheets with
formulas of many kinds, conditional formatting, data validation, charts, named ranges, merges,
filters (xlsx/ods/xls); 25 slides with tables, charts, shapes, notes, a hidden slide, a transition
and an entrance animation (pptx/odp); a 22-page PDF with outline, annotations and AcroForm fields;
RTF with tables, image, footnote and fields; and md/txt/csv/html edge cases (Hindi/Devanagari,
emoji, RTL, very long words, quoting, huge numbers). Content is fixed — no randomness — so
regenerating only changes zip metadata, not the documents.

## Regenerate

```
pip install python-docx python-pptx openpyxl odfpy reportlab xlwt pillow pypdf
python3 tools/complex-files/generate.py
```

Legacy `complex.doc` / `complex.ppt` and flat-ODF `complex.fodt` / `.fods` / `.fodp` are derived
from the docx/pptx/odt/ods/odp fixtures with LibreOffice when `soffice` is on PATH; without it
those five are skipped with a warning (the committed copies remain usable).

When you add a feature to a fixture, add the matching assertion to `ComplexFilesTest.kt` in the
same change, using a unique `COMPLEX-…` marker string so failures point at the exact feature.
