#!/usr/bin/env python3
"""Generate the deliberately complicated test fixtures in shared/src/test/resources/complex/.

Every fixture is valid but hostile: nested tables, tracked changes, comments, footnotes, equations,
many sheets/slides/pages, formulas of many kinds, conditional formatting, validation, charts, notes,
animations, unicode (Hindi/Devanagari, emoji, RTL), very long words, deep nesting and large row counts.
ComplexFilesTest.kt opens each one through the app's public APIs and edits/round-trips it.

Reproducible: fixed content, no randomness, no timestamps in the text (zip metadata aside).
Legacy .doc/.ppt and flat-ODF (.fodt/.fods/.fodp) are derived with LibreOffice when `soffice` is on
PATH; without it those five are skipped with a warning and the rest still generate.

Usage:  python3 generate.py [output-dir]     (default: ../../shared/src/test/resources/complex)
Deps:   pip install python-docx python-pptx openpyxl odfpy reportlab xlwt pillow
"""
import io
import os
import shutil
import subprocess
import sys
import zipfile

HINDI = "नमस्ते दुनिया — यह एक जटिल परीक्षण दस्तावेज़ है।"
RTL = "مرحبا بالعالم — نص من اليمين إلى اليسار"
EMOJI = "🚀📊🧪👩‍💻🇮🇳"
LONG_WORD = "Pneumonoultramicroscopicsilicovolcanoconiosis" * 4
OUT = sys.argv[1] if len(sys.argv) > 1 else os.path.join(
    os.path.dirname(os.path.abspath(__file__)), "..", "..", "shared", "src", "test", "resources", "complex")


def png_bytes(w=320, h=200, label="COMPLEX"):
    from PIL import Image, ImageDraw
    img = Image.new("RGB", (w, h), (32, 64, 128))
    d = ImageDraw.Draw(img)
    for i in range(0, w, 32):
        d.line([(i, 0), (w - i, h)], fill=(240, 180, 40), width=3)
    d.rectangle([10, 10, w - 10, 44], fill=(255, 255, 255))
    d.text((18, 20), label, fill=(0, 0, 0))
    buf = io.BytesIO()
    img.save(buf, "PNG")
    return buf.getvalue()


def write(name, data):
    path = os.path.join(OUT, name)
    with open(path, "wb") as fh:
        fh.write(data)
    print(f"{name:18s} {len(data):>9,} bytes")
    return path


# --------------------------------------------------------------------------- docx
def make_docx():
    from docx import Document
    from docx.enum.section import WD_ORIENT, WD_SECTION
    from docx.enum.table import WD_CELL_VERTICAL_ALIGNMENT
    from docx.enum.text import WD_ALIGN_PARAGRAPH, WD_BREAK
    from docx.oxml import OxmlElement
    from docx.oxml.ns import qn
    from docx.shared import Inches, Pt, RGBColor

    doc = Document()
    core = doc.core_properties
    core.title, core.author, core.keywords = "COMPLEX-DOCX", "Voffice Tests", "complex,fixture"

    def el(tag, **attrs):
        e = OxmlElement(tag)
        for k, v in attrs.items():
            e.set(qn(k), v)
        return e

    def add_hyperlink(paragraph, url, text):
        part = paragraph.part
        r_id = part.relate_to(url, "http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink", is_external=True)
        link = el("w:hyperlink", **{"r:id": r_id})
        run = OxmlElement("w:r")
        rpr = OxmlElement("w:rPr")
        style = el("w:rStyle", **{"w:val": "Hyperlink"})
        rpr.append(style)
        run.append(rpr)
        t = OxmlElement("w:t")
        t.text = text
        run.append(t)
        link.append(run)
        paragraph._p.append(link)

    title = doc.add_heading("COMPLEX-DOCX-TITLE", level=0)
    title.alignment = WD_ALIGN_PARAGRAPH.CENTER
    doc.add_paragraph("COMPLEX-DOCX-SUBTITLE", style="Subtitle")
    for lvl in (1, 2, 3, 4):
        doc.add_heading(f"Heading level {lvl} COMPLEX-H{lvl}", level=lvl)
        doc.add_paragraph(f"Body under heading {lvl}. {HINDI} {RTL} {EMOJI}")

    p = doc.add_paragraph()
    runs = [("bold-run ", dict(bold=True)), ("italic-run ", dict(italic=True)),
            ("underline-run ", dict(underline=True)), ("strike-run ", dict(strike=True)),
            ("red-run ", dict(color=RGBColor(0xC0, 0x00, 0x00))), ("big-run ", dict(size=Pt(22))),
            ("small-run ", dict(size=Pt(7))), ("mono-run ", dict(name="Courier New")),
            ("super", dict(superscript=True)), ("-sub", dict(subscript=True))]
    for text, fmt in runs:
        r = p.add_run(text)
        for k, v in fmt.items():
            if k == "color":
                r.font.color.rgb = v
            elif k == "size":
                r.font.size = v
            elif k == "name":
                r.font.name = v
            else:
                setattr(r.font, k, v)
    hl = p.add_run(" highlighted-run")
    hl.font.highlight_color = 7  # yellow
    add_hyperlink(p, "https://example.org/complex", " COMPLEX-LINK")

    doc.add_paragraph("Dear «First Name», your order «Order Id» ships to «City».", style="Normal")
    doc.add_paragraph("A very long word follows: " + LONG_WORD + " end.", style="Normal")
    doc.add_paragraph("Quote COMPLEX-QUOTE: simplicity is complicated.", style="Quote")
    doc.add_paragraph("code_complex(x) { return x * 42; }  // COMPLEX-CODE", style="Intense Quote")

    for i in range(6):
        doc.add_paragraph(f"Bullet item {i} COMPLEX-BULLET-{i}", style="List Bullet")
        doc.add_paragraph(f"Nested bullet {i}.1", style="List Bullet 2")
        doc.add_paragraph(f"Deep bullet {i}.1.1", style="List Bullet 3")
    for i in range(8):
        doc.add_paragraph(f"Numbered item {i} COMPLEX-NUM-{i}", style="List Number")
        doc.add_paragraph(f"Nested number {i}.1", style="List Number 2")

    # Table with merged cells, shading, vertical alignment and a nested table.
    table = doc.add_table(rows=1, cols=4)
    table.style = "Table Grid"
    hdr = table.rows[0].cells
    for i, text in enumerate(["COMPLEX-TABLE-H0", "Q1", "Q2", "Total"]):
        hdr[i].text = text
        for par in hdr[i].paragraphs:
            for r in par.runs:
                r.bold = True
    for row in range(12):
        cells = table.add_row().cells
        cells[0].text = f"Row {row} {HINDI if row % 3 == 0 else ''}"
        cells[1].text = str(row * 137)
        cells[2].text = str(row * 251)
        cells[3].text = str(row * 388)
    merged = table.add_row().cells
    merged[0].merge(merged[2])
    merged[0].text = "COMPLEX-MERGED-CELL spanning three columns"
    merged[3].text = "999"
    nested_host = table.add_row().cells
    nested_host[0].text = "Nested table host COMPLEX-NESTED-HOST"
    nested = nested_host[1].add_table(rows=3, cols=3)
    for r in range(3):
        for c in range(3):
            nested.cell(r, c).text = f"N{r}{c}"
    for row in table.rows:
        for cell in row.cells:
            cell.vertical_alignment = WD_CELL_VERTICAL_ALIGNMENT.CENTER

    doc.add_picture(io.BytesIO(png_bytes(label="COMPLEX-DOCX-IMAGE")), width=Inches(3))
    doc.paragraphs[-1].alignment = WD_ALIGN_PARAGRAPH.CENTER
    doc.add_paragraph("Figure 1: COMPLEX-FIGURE-CAPTION", style="Caption")

    # Equation (OMML), footnote, comment and tracked changes as raw XML.
    p = doc.add_paragraph("Equation: ")
    omath = OxmlElement("m:oMath")
    for tag, text in [("m:r", None)]:
        pass
    mr = OxmlElement("m:r")
    mt = OxmlElement("m:t")
    mt.text = "E = mc² + COMPLEX-EQUATION"
    mr.append(mt)
    omath.append(mr)
    p._p.append(omath)

    p = doc.add_paragraph("Text with a footnote COMPLEX-FOOTNOTE-ANCHOR")
    run = p.add_run()
    fld = el("w:footnoteReference", **{"w:id": "1"})
    run._r.append(fld)
    p = doc.add_paragraph("Text with a comment COMPLEX-COMMENT-ANCHOR")
    start = el("w:commentRangeStart", **{"w:id": "0"})
    end = el("w:commentRangeEnd", **{"w:id": "0"})
    p._p.append(start)
    p.add_run(" commented words")
    p._p.append(end)
    cref_run = p.add_run()
    cref_run._r.append(el("w:commentReference", **{"w:id": "0"}))

    p = doc.add_paragraph("Tracked: ")
    ins = el("w:ins", **{"w:id": "10", "w:author": "Complex Tester", "w:date": "2026-12-17T00:00:00Z"})
    r = OxmlElement("w:r"); t = OxmlElement("w:t"); t.text = "COMPLEX-INSERTED-TEXT"; r.append(t); ins.append(r)
    p._p.append(ins)
    dele = el("w:del", **{"w:id": "11", "w:author": "Complex Tester", "w:date": "2026-12-17T00:00:00Z"})
    r = OxmlElement("w:r"); t = OxmlElement("w:delText"); t.text = "COMPLEX-DELETED-TEXT"; r.append(t); dele.append(r)
    p._p.append(dele)
    p.add_run(" end of tracked paragraph.")

    for i in range(120):
        doc.add_paragraph(f"Filler paragraph {i}: " + ("lorem ipsum dolor sit amet " * 6) + f"COMPLEX-FILLER-{i}")
    doc.add_paragraph().add_run().add_break(WD_BREAK.PAGE)
    doc.add_heading("After page break COMPLEX-PAGE2", level=1)

    section = doc.sections[0]
    section.header.paragraphs[0].text = "COMPLEX-HEADER {PAGE}"
    section.footer.paragraphs[0].text = "COMPLEX-FOOTER page {PAGE} of {PAGES}"
    section.different_first_page_header_footer = True
    section.first_page_header.paragraphs[0].text = "COMPLEX-FIRST-HEADER"
    section.first_page_footer.paragraphs[0].text = "COMPLEX-FIRST-FOOTER"

    land = doc.add_section(WD_SECTION.NEW_PAGE)
    land.orientation = WD_ORIENT.LANDSCAPE
    land.page_width, land.page_height = Inches(11.69), Inches(8.27)
    doc.add_heading("Landscape section COMPLEX-LANDSCAPE", level=1)
    doc.add_paragraph("Wide content " + "wide " * 60)

    buf = io.BytesIO()
    doc.save(buf)
    data = buf.getvalue()

    # Inject footnotes.xml + comments.xml parts and their relationships/content-types.
    zin = zipfile.ZipFile(io.BytesIO(data))
    parts = {n: zin.read(n) for n in zin.namelist()}
    ns = ('xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" '
          'xmlns:w14="http://schemas.microsoft.com/office/word/2010/wordml"')
    parts["word/footnotes.xml"] = (
        f'<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:footnotes {ns}>'
        '<w:footnote w:type="separator" w:id="0"><w:p><w:r><w:separator/></w:r></w:p></w:footnote>'
        '<w:footnote w:id="1"><w:p><w:r><w:t>COMPLEX-FOOTNOTE-TEXT with detail.</w:t></w:r></w:p></w:footnote>'
        '</w:footnotes>').encode()
    parts["word/comments.xml"] = (
        f'<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:comments {ns}>'
        '<w:comment w:id="0" w:author="Complex Tester" w:date="2026-12-17T00:00:00Z">'
        '<w:p><w:r><w:t>COMPLEX-COMMENT-TEXT please review.</w:t></w:r></w:p></w:comment></w:comments>').encode()
    rels = parts["word/_rels/document.xml.rels"].decode()
    add = ('<Relationship Id="rIdComplexFoot" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/footnotes" Target="footnotes.xml"/>'
           '<Relationship Id="rIdComplexComment" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/comments" Target="comments.xml"/>')
    parts["word/_rels/document.xml.rels"] = rels.replace("</Relationships>", add + "</Relationships>").encode()
    ct = parts["[Content_Types].xml"].decode()
    add = ('<Override PartName="/word/footnotes.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.footnotes+xml"/>'
           '<Override PartName="/word/comments.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.comments+xml"/>')
    parts["[Content_Types].xml"] = ct.replace("</Types>", add + "</Types>").encode()
    out = io.BytesIO()
    with zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED) as z:
        for name, blob in parts.items():
            z.writestr(name, blob)
    return write("complex.docx", out.getvalue())


# --------------------------------------------------------------------------- xlsx
def make_xlsx():
    from openpyxl import Workbook
    from openpyxl.chart import BarChart, LineChart, PieChart, Reference
    from openpyxl.comments import Comment
    from openpyxl.formatting.rule import CellIsRule, ColorScaleRule, FormulaRule
    from openpyxl.styles import Alignment, Border, Font, PatternFill, Side
    from openpyxl.worksheet.datavalidation import DataValidation
    from openpyxl.workbook.defined_name import DefinedName

    wb = Workbook()
    ws = wb.active
    ws.title = "Data"
    ws.sheet_properties.tabColor = "C00000"
    headers = ["Id", "Name", "City", "Qty", "Price", "Amount", "Date", "Paid", "Note"]
    for c, h in enumerate(headers, 1):
        cell = ws.cell(row=1, column=c, value=h)
        cell.font = Font(bold=True, color="FFFFFF")
        cell.fill = PatternFill("solid", fgColor="203040")
        cell.alignment = Alignment(horizontal="center", wrap_text=True)
    cities = ["Pune", "Delhi", "Mumbai", "Jaipur", "Kochi"]
    for i in range(2, 502):
        ws.cell(row=i, column=1, value=i - 1)
        ws.cell(row=i, column=2, value=f"Person {i} {HINDI if i % 50 == 0 else ''} {EMOJI if i % 77 == 0 else ''}")
        ws.cell(row=i, column=3, value=cities[i % len(cities)])
        ws.cell(row=i, column=4, value=(i * 7) % 97)
        ws.cell(row=i, column=5, value=round((i * 13.37) % 1000, 2))
        ws.cell(row=i, column=6, value=f"=D{i}*E{i}")
        ws.cell(row=i, column=7, value=f"=DATE(2026,{(i % 12) + 1},{(i % 28) + 1})")
        ws.cell(row=i, column=8, value=(i % 3 == 0))
        ws.cell(row=i, column=9, value=("quoted, note \"x\"" if i % 10 == 0 else LONG_WORD if i == 42 else ""))
        ws.cell(row=i, column=6).number_format = '#,##0.00'
        ws.cell(row=i, column=7).number_format = 'yyyy-mm-dd'
    ws.freeze_panes = "A2"
    ws.auto_filter.ref = "A1:I501"
    ws.sheet_properties.pageSetUpPr.fitToPage = True
    ws.print_title_rows = "1:1"
    for col, w in zip("ABCDEFGHI", [8, 34, 14, 10, 12, 16, 14, 10, 30]):
        ws.column_dimensions[col].width = w
    ws["A503"] = "COMPLEX-XLSX-TOTAL"
    ws["F503"] = "=SUM(F2:F501)"
    ws["A504"] = "Average qty"
    ws["D504"] = "=AVERAGE(D2:D501)"
    ws.merge_cells("A506:I506")
    ws["A506"] = "COMPLEX-XLSX-MERGED banner " + HINDI
    ws["A506"].alignment = Alignment(horizontal="center")
    ws["A506"].font = Font(bold=True, size=16, color="C00000")
    ws["B2"].comment = Comment("COMPLEX-XLSX-COMMENT check this name", "Complex Tester")
    ws["B3"].hyperlink = "https://example.org/complex"
    thin = Side(style="thin", color="808080")
    for row in ws["A1:I10"]:
        for cell in row:
            cell.border = Border(left=thin, right=thin, top=thin, bottom=thin)
    ws.conditional_formatting.add("F2:F501", CellIsRule(operator="greaterThan", formula=["50000"],
        fill=PatternFill("solid", fgColor="FFC7CE"), font=Font(color="9C0006", bold=True)))
    ws.conditional_formatting.add("D2:D501", ColorScaleRule(start_type="min", start_color="63BE7B",
        mid_type="percentile", mid_value=50, mid_color="FFEB84", end_type="max", end_color="F8696B"))
    ws.conditional_formatting.add("C2:C501", FormulaRule(formula=['$C2="Pune"'],
        fill=PatternFill("solid", fgColor="DDEBF7")))
    dv_list = DataValidation(type="list", formula1='"Pune,Delhi,Mumbai,Jaipur,Kochi"', allow_blank=True,
                             showErrorMessage=True, errorTitle="City", error="Pick a city")
    dv_list.add("C2:C501")
    ws.add_data_validation(dv_list)
    dv_whole = DataValidation(type="whole", operator="between", formula1="0", formula2="1000")
    dv_whole.add("D2:D501")
    ws.add_data_validation(dv_whole)
    dv_dec = DataValidation(type="decimal", operator="greaterThan", formula1="0")
    dv_dec.add("E2:E501")
    ws.add_data_validation(dv_dec)
    dv_len = DataValidation(type="textLength", operator="lessThanOrEqual", formula1="60")
    dv_len.add("B2:B501")
    ws.add_data_validation(dv_len)

    calc = wb.create_sheet("Calc")
    formulas = [
        ("COMPLEX-CALC", None), ("sum", "=SUM(Data!D2:D101)"), ("average", "=AVERAGE(Data!E2:E101)"),
        ("max", "=MAX(Data!F2:F501)"), ("min", "=MIN(Data!F2:F501)"), ("count", "=COUNT(Data!F2:F501)"),
        ("counta", "=COUNTA(Data!B2:B501)"), ("countif", '=COUNTIF(Data!C2:C501,"Pune")'),
        ("sumif", '=SUMIF(Data!C2:C501,"Delhi",Data!F2:F501)'), ("if", '=IF(B2>1000,"big","small")'),
        ("nested-if", '=IF(B2>10000,"huge",IF(B2>1000,"big","small"))'), ("vlookup", '=VLOOKUP(10,Data!A2:F501,6,FALSE)'),
        ("index-match", '=INDEX(Data!B2:B501,MATCH("Pune",Data!C2:C501,0))'), ("concat", '="Total: "&TEXT(B2,"#,##0")'),
        ("upper", '=UPPER("complex")'), ("len", '=LEN("नमस्ते")'), ("round", "=ROUND(PI()*100,2)"),
        ("sqrt", "=SQRT(144)"), ("power", "=2^16"), ("mod", "=MOD(100,7)"), ("abs", "=ABS(-42)"),
        ("today-ish", "=DATE(2026,12,17)"), ("year", "=YEAR(DATE(2026,12,17))"), ("month", "=MONTH(DATE(2026,12,17))"),
        ("eomonth", "=EOMONTH(DATE(2026,2,1),0)"), ("datedif-days", "=DATE(2027,1,1)-DATE(2026,1,1)"),
        ("and", "=AND(1<2,2<3)"), ("or", "=OR(1>2,2<3)"), ("not", "=NOT(FALSE)"),
        ("iferror", '=IFERROR(1/0,"caught")'), ("div0", "=1/0"), ("na", "=NA()"), ("value-err", '="x"+1'),
        ("median", "=MEDIAN(Data!D2:D501)"), ("stdev", "=STDEV(Data!D2:D501)"), ("large", "=LARGE(Data!F2:F501,3)"),
        ("small", "=SMALL(Data!F2:F501,3)"), ("rank", "=RANK(B5,Data!F2:F501)"), ("percent", "=0.1234"),
        ("currency", "=1234567.89"), ("huge", "=9.99E307/10"), ("tiny", "=1E-300"),
        ("named", "=ComplexTotal"), ("cross-sheet", "=Data!F503+Calc!B2"), ("array-sumproduct", "=SUMPRODUCT(Data!D2:D101,Data!E2:E101)"),
    ]
    for i, (label, formula) in enumerate(formulas, 1):
        calc.cell(row=i, column=1, value=label).font = Font(bold=True)
        if formula:
            calc.cell(row=i, column=2, value=formula)
    calc["B39"].number_format = '0.00%'
    calc["B40"].number_format = '"₹"#,##0.00'
    calc.column_dimensions["A"].width = 22
    calc.column_dimensions["B"].width = 30
    wb.defined_names["ComplexTotal"] = DefinedName(name="ComplexTotal", attr_text="Data!$F$503")
    wb.defined_names["ComplexRange"] = DefinedName(name="ComplexRange", attr_text="Data!$D$2:$D$501")

    charts = wb.create_sheet("Charts")
    charts.append(["Month", "Sales", "Costs", "Profit"])
    months = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"]
    for i, m in enumerate(months):
        charts.append([m, 100 + i * 37, 60 + i * 19, f"=B{i+2}-C{i+2}"])
    bar = BarChart(); bar.title = "COMPLEX-XLSX-CHART sales"; bar.style = 10
    bar.add_data(Reference(charts, min_col=2, min_row=1, max_row=13), titles_from_data=True)
    bar.set_categories(Reference(charts, min_col=1, min_row=2, max_row=13))
    charts.add_chart(bar, "F2")
    line = LineChart(); line.title = "Costs trend"
    line.add_data(Reference(charts, min_col=3, min_row=1, max_row=13), titles_from_data=True)
    charts.add_chart(line, "F18")
    pie = PieChart(); pie.title = "Share"
    pie.add_data(Reference(charts, min_col=2, min_row=1, max_row=6), titles_from_data=True)
    pie.set_categories(Reference(charts, min_col=1, min_row=2, max_row=6))
    charts.add_chart(pie, "F34")

    lists = wb.create_sheet("Lists")
    lists.append(["City", "Code"])
    for c in cities:
        lists.append([c, c[:3].upper()])
    hindi = wb.create_sheet("हिंदी-शीट")
    hindi["A1"] = "COMPLEX-HINDI-SHEET " + HINDI
    hindi["A2"] = "=SUM(1,2,3)"
    wb.create_sheet("Empty")
    wb.active = wb["Data"]
    buf = io.BytesIO()
    wb.save(buf)
    return write("complex.xlsx", buf.getvalue())


# --------------------------------------------------------------------------- pptx
def make_pptx():
    from pptx import Presentation
    from pptx.chart.data import CategoryChartData
    from pptx.dml.color import RGBColor
    from pptx.enum.chart import XL_CHART_TYPE
    from pptx.enum.shapes import MSO_SHAPE
    from pptx.enum.text import PP_ALIGN
    from pptx.oxml.ns import qn
    from pptx.util import Inches, Pt
    from lxml import etree

    prs = Presentation()
    prs.slide_width, prs.slide_height = Inches(13.333), Inches(7.5)
    blank = prs.slide_layouts[6]

    def textbox(slide, x, y, w, h, text, size=24, bold=False, color=None, align=None):
        box = slide.shapes.add_textbox(Inches(x), Inches(y), Inches(w), Inches(h))
        tf = box.text_frame
        tf.word_wrap = True
        lines = text.split("\n")
        tf.text = lines[0]
        for line in lines[1:]:
            tf.add_paragraph().text = line
        for para in tf.paragraphs:
            if align is not None:
                para.alignment = align
            for run in para.runs:
                run.font.size = Pt(size)
                run.font.bold = bold
                if color:
                    run.font.color.rgb = RGBColor(*color)
        return box

    def notes(slide, text):
        slide.notes_slide.notes_text_frame.text = text

    # 1 title
    s = prs.slides.add_slide(prs.slide_layouts[0])
    s.shapes.title.text = "COMPLEX-PPTX-TITLE"
    s.placeholders[1].text = f"Subtitle {HINDI} {EMOJI}"
    notes(s, "COMPLEX-NOTES-1 opening remarks, speak slowly.")
    # 2 bullets with levels
    s = prs.slides.add_slide(prs.slide_layouts[1])
    s.shapes.title.text = "COMPLEX-BULLETS"
    tf = s.placeholders[1].text_frame
    tf.text = "Level zero COMPLEX-L0"
    for lvl in range(1, 5):
        p = tf.add_paragraph()
        p.text = f"Level {lvl} COMPLEX-L{lvl}"
        p.level = lvl
    for i in range(10):
        tf.add_paragraph().text = f"Point {i} with {LONG_WORD if i == 3 else 'detail'}"
    notes(s, "COMPLEX-NOTES-2 bullet notes.")
    # 3 table
    s = prs.slides.add_slide(blank)
    textbox(s, 0.5, 0.3, 12, 0.8, "COMPLEX-PPTX-TABLE", 36, True)
    shape = s.shapes.add_table(8, 5, Inches(0.5), Inches(1.4), Inches(12), Inches(4.5))
    table = shape.table
    for r in range(8):
        for c in range(5):
            cell = table.cell(r, c)
            cell.text = f"R{r}C{c}" + (" COMPLEX-CELL" if (r, c) == (2, 2) else "")
            for para in cell.text_frame.paragraphs:
                for run in para.runs:
                    run.font.size = Pt(16)
                    run.font.bold = r == 0
    table.cell(0, 0).merge(table.cell(0, 1))
    # 4 chart
    s = prs.slides.add_slide(blank)
    textbox(s, 0.5, 0.3, 12, 0.8, "COMPLEX-PPTX-CHART", 36, True)
    chart_data = CategoryChartData()
    chart_data.categories = ["Q1", "Q2", "Q3", "Q4"]
    chart_data.add_series("Sales", (120, 240, 180, 390))
    chart_data.add_series("Costs", (80, 110, 95, 160))
    s.shapes.add_chart(XL_CHART_TYPE.COLUMN_CLUSTERED, Inches(0.5), Inches(1.4), Inches(8), Inches(5), chart_data)
    # 5 shapes zoo
    s = prs.slides.add_slide(blank)
    textbox(s, 0.5, 0.2, 12, 0.7, "COMPLEX-SHAPES", 32, True)
    kinds = [MSO_SHAPE.RECTANGLE, MSO_SHAPE.ROUNDED_RECTANGLE, MSO_SHAPE.OVAL, MSO_SHAPE.ISOSCELES_TRIANGLE,
             MSO_SHAPE.DIAMOND, MSO_SHAPE.PENTAGON, MSO_SHAPE.HEXAGON, MSO_SHAPE.OCTAGON,
             MSO_SHAPE.RIGHT_ARROW, MSO_SHAPE.LEFT_ARROW, MSO_SHAPE.UP_ARROW, MSO_SHAPE.CHEVRON,
             MSO_SHAPE.STAR_5_POINT, MSO_SHAPE.HEART, MSO_SHAPE.CROSS, MSO_SHAPE.PARALLELOGRAM]
    for i, kind in enumerate(kinds):
        shp = s.shapes.add_shape(kind, Inches(0.5 + (i % 8) * 1.55), Inches(1.2 + (i // 8) * 2.4), Inches(1.3), Inches(1.6))
        shp.text_frame.text = f"S{i}"
        shp.fill.solid()
        shp.fill.fore_color.rgb = RGBColor(40 + i * 10, 90, 200 - i * 8)
        shp.rotation = i * 7 % 45
    # 6 image + hyperlink
    s = prs.slides.add_slide(blank)
    textbox(s, 0.5, 0.3, 12, 0.8, "COMPLEX-PPTX-IMAGE", 36, True)
    s.shapes.add_picture(io.BytesIO(png_bytes(640, 400, "COMPLEX-PPTX-IMAGE")), Inches(1), Inches(1.4), Inches(6), Inches(3.75))
    box = textbox(s, 8, 2, 4, 1, "COMPLEX-PPTX-LINK", 24)
    box.text_frame.paragraphs[0].runs[0].hyperlink.address = "https://example.org/complex"
    # 7 hidden
    s = prs.slides.add_slide(blank)
    textbox(s, 0.5, 0.5, 12, 1, "COMPLEX-HIDDEN-SLIDE", 36, True)
    s._element.set("show", "0")
    # 8..25 many content slides
    for i in range(8, 26):
        s = prs.slides.add_slide(prs.slide_layouts[1])
        s.shapes.title.text = f"Slide {i} COMPLEX-SLIDE-{i}"
        tf = s.placeholders[1].text_frame
        tf.text = f"Body {i}: {HINDI if i % 4 == 0 else ''} {RTL if i % 5 == 0 else ''} {EMOJI if i % 3 == 0 else ''}"
        for j in range(5):
            tf.add_paragraph().text = f"Detail {i}.{j} " + ("word " * (j + 2))
        if i % 2 == 0:
            notes(s, f"COMPLEX-NOTES-{i} presenter note.")
        if i % 6 == 0:
            shp = s.shapes.add_shape(MSO_SHAPE.OVAL, Inches(10.5), Inches(5.5), Inches(1.6), Inches(1.2))
            shp.text_frame.text = f"Badge {i}"

    # Transition on slide 2 and an entrance animation (timing) on slide 3, as raw XML.
    ns = {"p": "http://schemas.openxmlformats.org/presentationml/2006/main"}
    slide2 = prs.slides[1]._element
    transition = etree.fromstring(
        '<p:transition xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" spd="med" dur="800">'
        '<p:fade thruBlk="1"/></p:transition>')
    slide2.insert(list(slide2).index(slide2.find(qn("p:cSld"))) + 1, transition)
    slide3 = prs.slides[2]._element
    timing = etree.fromstring(
        '<p:timing xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main"><p:tnLst>'
        '<p:par><p:cTn id="1" dur="indefinite" restart="never" nodeType="tmRoot"><p:childTnLst>'
        '<p:seq concurrent="1" nextAc="seek"><p:cTn id="2" dur="indefinite" nodeType="mainSeq"><p:childTnLst>'
        '<p:par><p:cTn id="3" fill="hold"><p:stCondLst><p:cond delay="indefinite" evt="onClick"><p:tgtEl><p:sldTgt/></p:tgtEl></p:cond></p:stCondLst>'
        '<p:childTnLst><p:par><p:cTn id="4" fill="hold"><p:stCondLst><p:cond delay="0"/></p:stCondLst><p:childTnLst>'
        '<p:par><p:cTn id="5" presetID="10" presetClass="entr" presetSubtype="0" fill="hold" nodeType="clickEffect">'
        '<p:stCondLst><p:cond delay="0"/></p:stCondLst><p:childTnLst>'
        '<p:set><p:cBhvr><p:cTn id="6" dur="1" fill="hold"><p:stCondLst><p:cond delay="0"/></p:stCondLst></p:cTn>'
        '<p:tgtEl><p:spTgt spid="2"/></p:tgtEl><p:attrNameLst><p:attrName>style.visibility</p:attrName></p:attrNameLst></p:cBhvr>'
        '<p:to><p:strVal val="visible"/></p:to></p:set>'
        '<p:animEffect transition="in" filter="fade"><p:cBhvr><p:cTn id="7" dur="700"/>'
        '<p:tgtEl><p:spTgt spid="2"/></p:tgtEl></p:cBhvr></p:animEffect>'
        '</p:childTnLst></p:cTn></p:par></p:childTnLst></p:cTn></p:par></p:childTnLst></p:cTn></p:par>'
        '</p:childTnLst></p:cTn><p:prevCondLst><p:cond delay="indefinite" evt="onPrev"><p:tgtEl><p:sldTgt/></p:tgtEl></p:cond></p:prevCondLst>'
        '<p:nextCondLst><p:cond delay="indefinite" evt="onNext"><p:tgtEl><p:sldTgt/></p:tgtEl></p:cond></p:nextCondLst></p:seq>'
        '</p:childTnLst></p:cTn></p:par></p:tnLst></p:timing>')
    slide3.append(timing)

    buf = io.BytesIO()
    prs.save(buf)
    return write("complex.pptx", buf.getvalue())


# --------------------------------------------------------------------------- ODF (odt/ods/odp)
def _odf_styles(doc):
    from odf.style import (MasterPage, PageLayout, PageLayoutProperties, ParagraphProperties,
                           Style, TableCellProperties, TextProperties)
    layout = PageLayout(name="ComplexLayout")
    layout.addElement(PageLayoutProperties(pagewidth="21cm", pageheight="29.7cm",
                                           margin="2cm", printorientation="portrait"))
    doc.automaticstyles.addElement(layout)
    master = MasterPage(name="Default", pagelayoutname=layout)
    doc.masterstyles.addElement(master)
    for name, size, bold, color in [("ComplexTitle", "28pt", True, "#C00000"), ("ComplexH1", "20pt", True, "#203040"),
                                    ("ComplexBody", "12pt", False, "#111111"), ("ComplexMono", "10pt", False, "#006000")]:
        st = Style(name=name, family="paragraph")
        st.addElement(TextProperties(fontsize=size, fontweight="bold" if bold else "normal", color=color,
                                     fontfamily="Courier New" if "Mono" in name else "Liberation Serif"))
        st.addElement(ParagraphProperties(marginbottom="0.3cm", lineheight="130%"))
        doc.styles.addElement(st)
    cell = Style(name="ComplexCell", family="table-cell")
    cell.addElement(TableCellProperties(backgroundcolor="#DDEBF7", padding="0.1cm",
                                        border="0.5pt solid #808080"))
    doc.automaticstyles.addElement(cell)
    return master


def make_odt():
    from odf import text as odftext
    from odf.draw import Frame, Image
    from odf.opendocument import OpenDocumentText
    from odf.table import Table, TableCell, TableColumn, TableRow
    from odf.text import A, H, List, ListItem, Note, NoteBody, NoteCitation, P, Span

    doc = OpenDocumentText()
    _odf_styles(doc)

    def para(text, style="ComplexBody"):
        p = P(stylename=style)
        p.addText(text)
        doc.text.addElement(p)
        return p

    para("COMPLEX-ODT-TITLE", "ComplexTitle")
    for lvl in (1, 2, 3):
        h = H(outlinelevel=lvl, stylename="ComplexH1")
        h.addText(f"ODT heading {lvl} COMPLEX-ODT-H{lvl}")
        doc.text.addElement(h)
        para(f"Body {lvl}. {HINDI} {RTL} {EMOJI} {LONG_WORD}")
    p = P(stylename="ComplexBody")
    p.addText("Link: ")
    a = A(href="https://example.org/complex")
    a.addText("COMPLEX-ODT-LINK")
    p.addElement(a)
    p.addText(" and merge field «First Name»")
    doc.text.addElement(p)
    # Footnote
    p = P(stylename="ComplexBody")
    p.addText("Anchored note COMPLEX-ODT-FOOTNOTE-ANCHOR")
    note = Note(noteclass="footnote", id="ftn1")
    note.addElement(NoteCitation(text="1"))
    body = NoteBody()
    body.addElement(P(text="COMPLEX-ODT-FOOTNOTE-TEXT"))
    note.addElement(body)
    p.addElement(note)
    doc.text.addElement(p)
    # Nested lists
    def make_list(depth, prefix):
        lst = List()
        for i in range(3):
            item = ListItem()
            item.addElement(P(text=f"{prefix} item {i} COMPLEX-ODT-LIST-{depth}-{i}"))
            if depth < 3:
                item.addElement(make_list(depth + 1, prefix + f".{i}"))
            lst.addElement(item)
        return lst
    doc.text.addElement(make_list(0, "L"))
    # Table with span
    table = Table(name="ComplexTable")
    for _ in range(4):
        table.addElement(TableColumn())
    for r in range(10):
        row = TableRow()
        for c in range(4):
            cell = TableCell(stylename="ComplexCell")
            cell.addElement(P(text=f"ODT R{r}C{c}" + (" COMPLEX-ODT-CELL" if (r, c) == (3, 2) else "")))
            row.addElement(cell)
        table.addElement(row)
    row = TableRow()
    spanned = TableCell(numbercolumnsspanned="3", stylename="ComplexCell")
    spanned.addElement(P(text="COMPLEX-ODT-SPAN"))
    row.addElement(spanned)
    row.addElement(TableCell())
    last = TableCell(stylename="ComplexCell")
    last.addElement(P(text="end"))
    row.addElement(last)
    table.addElement(row)
    doc.text.addElement(table)
    # Image
    href = doc.addPicture("complex-odt.png", "image/png", png_bytes(label="COMPLEX-ODT-IMAGE"))
    frame = Frame(width="8cm", height="5cm", anchortype="paragraph")
    frame.addElement(Image(href=href))
    p = P()
    p.addElement(frame)
    doc.text.addElement(p)
    para("COMPLEX-ODT-CAPTION figure", "ComplexMono")
    for i in range(80):
        para(f"ODT filler {i} " + "word " * 20 + f"COMPLEX-ODT-FILLER-{i}")
    buf = io.BytesIO()
    doc.save(buf)
    return write("complex.odt", buf.getvalue())


def make_ods():
    from odf.number import CurrencyStyle, CurrencySymbol, Number, NumberStyle, PercentageStyle, Text as NumText
    from odf.opendocument import OpenDocumentSpreadsheet
    from odf.style import Style, TableCellProperties, TextProperties
    from odf.table import (Table, TableCell, TableColumn, TableRow)
    from odf.text import P

    doc = OpenDocumentSpreadsheet()
    bold = Style(name="ComplexBold", family="table-cell")
    bold.addElement(TextProperties(fontweight="bold", color="#C00000"))
    bold.addElement(TableCellProperties(backgroundcolor="#FFF2CC"))
    doc.styles.addElement(bold)
    pct = PercentageStyle(name="ComplexPct")
    pct.addElement(Number(decimalplaces="2"))
    pct.addElement(NumText(text="%"))
    doc.styles.addElement(pct)
    cur = CurrencyStyle(name="ComplexCur")
    cur.addElement(CurrencySymbol(language="en", country="IN", text="₹"))
    cur.addElement(Number(decimalplaces="2", grouping="true"))
    doc.styles.addElement(cur)

    def cell(value=None, formula=None, style=None, valuetype=None):
        c = TableCell()
        if style:
            c.setAttribute("stylename", style)
        if formula:
            c.setAttribute("formula", formula)
        if value is not None:
            if isinstance(value, (int, float)) and not isinstance(value, bool):
                c.setAttribute("valuetype", valuetype or "float")
                c.setAttribute("value", str(value))
            elif isinstance(value, bool):
                c.setAttribute("valuetype", "boolean")
                c.setAttribute("booleanvalue", "true" if value else "false")
            else:
                c.setAttribute("valuetype", valuetype or "string")
            c.addElement(P(text=str(value)))
        return c

    table = Table(name="Data")
    for _ in range(6):
        table.addElement(TableColumn())
    header = TableRow()
    for h in ["Id", "Name", "Qty", "Price", "Amount", "Note"]:
        header.addElement(cell(h, style="ComplexBold"))
    table.addElement(header)
    for i in range(2, 302):
        row = TableRow()
        row.addElement(cell(i - 1))
        row.addElement(cell(f"ODS Person {i} {HINDI if i % 50 == 0 else ''}"))
        row.addElement(cell((i * 7) % 97))
        row.addElement(cell(round((i * 13.37) % 1000, 2)))
        row.addElement(cell(formula=f"of:=C{i}*D{i}"))
        row.addElement(cell("COMPLEX-ODS-NOTE" if i == 10 else ""))
        table.addElement(row)
    row = TableRow()
    row.addElement(cell("COMPLEX-ODS-TOTAL", style="ComplexBold"))
    row.addElement(cell())
    row.addElement(cell(formula="of:=SUM(C2:C301)"))
    row.addElement(cell())
    row.addElement(cell(formula="of:=SUM(E2:E301)"))
    row.addElement(cell())
    table.addElement(row)
    doc.spreadsheet.addElement(table)

    calc = Table(name="Calc")
    rows = [("COMPLEX-ODS-CALC", None), ("sum", "of:=SUM(Data.C2:C101)"), ("avg", "of:=AVERAGE(Data.D2:D101)"),
            ("max", "of:=MAX(Data.E2:E301)"), ("countif", 'of:=COUNTIF(Data.C2:C301;">50")'),
            ("if", 'of:=IF(B2>100;"big";"small")'), ("concat", 'of:="x"&"y"'), ("round", "of:=ROUND(PI()*100;2)"),
            ("div0", "of:=1/0"), ("pct", None), ("cur", None)]
    for label, formula in rows:
        row = TableRow()
        row.addElement(cell(label, style="ComplexBold"))
        if label == "pct":
            row.addElement(cell(0.1234, style="ComplexPct"))
        elif label == "cur":
            row.addElement(cell(123456.78, style="ComplexCur"))
        elif formula:
            row.addElement(cell(formula=formula))
        else:
            row.addElement(cell())
        calc.addElement(row)
    doc.spreadsheet.addElement(calc)
    hindi = Table(name="हिंदी")
    row = TableRow()
    row.addElement(cell("COMPLEX-ODS-HINDI " + HINDI))
    row.addElement(cell(formula="of:=SUM(1;2;3)"))
    hindi.addElement(row)
    doc.spreadsheet.addElement(hindi)
    buf = io.BytesIO()
    doc.save(buf)
    return write("complex.ods", buf.getvalue())


def make_odp():
    from odf.draw import Frame, Image, Page, Rect, TextBox
    from odf.opendocument import OpenDocumentPresentation
    from odf.presentation import Notes
    from odf.style import GraphicProperties, MasterPage, PageLayout, PageLayoutProperties, Style, TextProperties
    from odf.text import List, ListItem, P

    doc = OpenDocumentPresentation()
    layout = PageLayout(name="ComplexSlideLayout")
    layout.addElement(PageLayoutProperties(pagewidth="28cm", pageheight="15.87cm", printorientation="landscape"))
    doc.automaticstyles.addElement(layout)
    master = MasterPage(name="Default", pagelayoutname=layout)
    doc.masterstyles.addElement(master)
    title_style = Style(name="ComplexSlideTitle", family="paragraph")
    title_style.addElement(TextProperties(fontsize="36pt", fontweight="bold", color="#C00000"))
    doc.styles.addElement(title_style)
    body_style = Style(name="ComplexSlideBody", family="paragraph")
    body_style.addElement(TextProperties(fontsize="20pt"))
    doc.styles.addElement(body_style)
    shape_style = Style(name="ComplexShape", family="graphic")
    shape_style.addElement(GraphicProperties(fill="solid", fillcolor="#203040", stroke="solid", strokecolor="#C00000"))
    doc.automaticstyles.addElement(shape_style)

    def page(name, title, body_lines, notes_text=None):
        pg = Page(name=name, masterpagename=master)
        frame = Frame(width="24cm", height="2.5cm", x="2cm", y="1cm")
        box = TextBox()
        box.addElement(P(stylename="ComplexSlideTitle", text=title))
        frame.addElement(box)
        pg.addElement(frame)
        frame = Frame(width="24cm", height="9cm", x="2cm", y="4cm")
        box = TextBox()
        lst = List()
        for line in body_lines:
            item = ListItem()
            item.addElement(P(stylename="ComplexSlideBody", text=line))
            lst.addElement(item)
        box.addElement(lst)
        frame.addElement(box)
        pg.addElement(frame)
        if notes_text:
            notes = Notes()
            nframe = Frame(width="20cm", height="8cm", x="2cm", y="2cm")
            nbox = TextBox()
            nbox.addElement(P(text=notes_text))
            nframe.addElement(nbox)
            notes.addElement(nframe)
            pg.addElement(notes)
        doc.presentation.addElement(pg)
        return pg

    page("Title", "COMPLEX-ODP-TITLE", [f"Subtitle {HINDI}", EMOJI], "COMPLEX-ODP-NOTES-1")
    page("Bullets", "COMPLEX-ODP-BULLETS", [f"Point {i} COMPLEX-ODP-P{i}" for i in range(10)], "COMPLEX-ODP-NOTES-2")
    pg = page("Shapes", "COMPLEX-ODP-SHAPES", ["Shapes below"])
    for i in range(8):
        rect = Rect(stylename=shape_style, width="2.5cm", height="1.8cm",
                    x=f"{2 + i * 3}cm", y="11cm")
        pg.addElement(rect)
    pg = page("Image", "COMPLEX-ODP-IMAGE", ["Picture slide"])
    href = doc.addPicture("complex-odp.png", "image/png", png_bytes(640, 400, "COMPLEX-ODP-IMAGE"))
    frame = Frame(width="12cm", height="7.5cm", x="2cm", y="6cm")
    frame.addElement(Image(href=href))
    pg.addElement(frame)
    for i in range(5, 21):
        page(f"Slide{i}", f"ODP slide {i} COMPLEX-ODP-SLIDE-{i}",
             [f"Body {i} {HINDI if i % 4 == 0 else ''}", "Detail " + "word " * i],
             f"COMPLEX-ODP-NOTES-{i}" if i % 2 == 0 else None)
    buf = io.BytesIO()
    doc.save(buf)
    return write("complex.odp", buf.getvalue())


# --------------------------------------------------------------------------- pdf
def make_pdf():
    from reportlab.lib import colors
    from reportlab.lib.pagesizes import A4
    from reportlab.lib.styles import ParagraphStyle, getSampleStyleSheet
    from reportlab.lib.units import cm
    from reportlab.platypus import (BaseDocTemplate, Frame, Image as RLImage, ListFlowable, ListItem,
                                    PageBreak, PageTemplate, Paragraph, Spacer, Table, TableStyle)

    buf = io.BytesIO()
    styles = getSampleStyleSheet()
    title = ParagraphStyle("ComplexTitle", parent=styles["Title"], textColor=colors.HexColor("#C00000"))
    h1 = ParagraphStyle("ComplexH1", parent=styles["Heading1"], textColor=colors.HexColor("#203040"))

    def footer(canvas, doc):
        canvas.saveState()
        canvas.setFont("Helvetica", 9)
        canvas.drawString(2 * cm, 1.2 * cm, "COMPLEX-PDF-FOOTER")
        canvas.drawRightString(A4[0] - 2 * cm, 1.2 * cm, f"Page {doc.page}")
        canvas.restoreState()

    doc = BaseDocTemplate(buf, pagesize=A4, title="COMPLEX-PDF", author="Voffice Tests",
                          subject="Complicated fixture", keywords="complex,pdf")
    frame = Frame(2 * cm, 2 * cm, A4[0] - 4 * cm, A4[1] - 4 * cm, id="main")
    doc.addPageTemplates([PageTemplate(id="page", frames=[frame], onPage=footer)])

    story = [Paragraph("COMPLEX-PDF-TITLE", title),
             Paragraph("A complicated PDF: outlines, links, annotations, form fields, tables, images, many pages.", styles["Normal"]),
             Spacer(1, 12)]
    story.append(ListFlowable([ListItem(Paragraph(f"Bullet {i} COMPLEX-PDF-B{i}", styles["Normal"])) for i in range(10)],
                              bulletType="bullet"))
    data = [["COMPLEX-PDF-TABLE", "Q1", "Q2", "Total"]] + \
           [[f"Row {r}", str(r * 137), str(r * 251), str(r * 388)] for r in range(20)]
    table = Table(data, repeatRows=1)
    table.setStyle(TableStyle([
        ("BACKGROUND", (0, 0), (-1, 0), colors.HexColor("#203040")),
        ("TEXTCOLOR", (0, 0), (-1, 0), colors.white),
        ("GRID", (0, 0), (-1, -1), 0.5, colors.grey),
        ("ROWBACKGROUNDS", (0, 1), (-1, -1), [colors.white, colors.HexColor("#DDEBF7")]),
        ("SPAN", (0, 5), (2, 5)),
    ]))
    story.append(table)
    story.append(Spacer(1, 12))
    story.append(RLImage(io.BytesIO(png_bytes(640, 400, "COMPLEX-PDF-IMAGE")), width=12 * cm, height=7.5 * cm))
    story.append(Paragraph('Link: <link href="https://example.org/complex" color="blue">COMPLEX-PDF-LINK</link>', styles["Normal"]))
    story.append(Paragraph("Long word: " + LONG_WORD, styles["Normal"]))

    chapters = 10
    for ch in range(1, chapters + 1):
        story.append(PageBreak())
        story.append(Paragraph(f"Chapter {ch} COMPLEX-PDF-CH{ch}", h1))
        for i in range(14):
            story.append(Paragraph(
                f"Chapter {ch} paragraph {i}. " + ("Lorem ipsum dolor sit amet, consectetur adipiscing elit. " * 4)
                + f"COMPLEX-PDF-P{ch}-{i}", styles["Normal"]))
            story.append(Spacer(1, 6))
        sub = [[f"C{ch}R{r}", str(r * ch), str(r + ch)] for r in range(8)]
        t = Table(sub)
        t.setStyle(TableStyle([("GRID", (0, 0), (-1, -1), 0.4, colors.grey)]))
        story.append(t)
    doc.build(story)
    data = buf.getvalue()

    # Second pass with pypdf if present: outline, annotations, AcroForm fields.
    try:
        from pypdf import PdfReader, PdfWriter
        from pypdf.annotations import Highlight, Text
        from pypdf.generic import (ArrayObject, BooleanObject, DictionaryObject, FloatObject,
                                   NameObject, NumberObject, TextStringObject)
        reader = PdfReader(io.BytesIO(data))
        writer = PdfWriter()
        for page in reader.pages:
            writer.add_page(page)
        writer.add_outline_item(title="COMPLEX-PDF-OUTLINE-ROOT", page_number=0)
        for ch in range(1, chapters + 1):
            writer.add_outline_item(title=f"Chapter {ch}", page_number=ch)  # chapter ch starts after title page
        writer.add_annotation(0, Text(rect=(70, 700, 90, 720), text="COMPLEX-PDF-ANNOTATION sticky note", open=True))
        writer.add_annotation(1, Highlight(rect=(70, 600, 400, 620), quad_points=ArrayObject([FloatObject(x) for x in (70, 620, 400, 620, 70, 600, 400, 600)])))
        # AcroForm text + checkbox fields on page 1.
        fields = ArrayObject()
        for name, rect, value in [("complex_name", (70, 500, 300, 522), "COMPLEX-PDF-FIELD"),
                                  ("complex_city", (70, 465, 300, 487), "Pune")]:
            field = DictionaryObject()
            field.update({NameObject("/Type"): NameObject("/Annot"), NameObject("/Subtype"): NameObject("/Widget"),
                          NameObject("/FT"): NameObject("/Tx"), NameObject("/T"): TextStringObject(name),
                          NameObject("/V"): TextStringObject(value), NameObject("/DA"): TextStringObject("/Helv 11 Tf 0 g"),
                          NameObject("/Rect"): ArrayObject([FloatObject(x) for x in rect]),
                          NameObject("/F"): NumberObject(4)})
            ref = writer._add_object(field)
            fields.append(ref)
            page = writer.pages[0]
            annots = ArrayObject(page.get("/Annots") or [])
            annots.append(ref)
            page[NameObject("/Annots")] = annots
        check = DictionaryObject()
        check.update({NameObject("/Type"): NameObject("/Annot"), NameObject("/Subtype"): NameObject("/Widget"),
                      NameObject("/FT"): NameObject("/Btn"), NameObject("/T"): TextStringObject("complex_paid"),
                      NameObject("/V"): NameObject("/Yes"), NameObject("/AS"): NameObject("/Yes"),
                      NameObject("/Rect"): ArrayObject([FloatObject(x) for x in (70, 430, 88, 448)]),
                      NameObject("/F"): NumberObject(4)})
        ref = writer._add_object(check)
        fields.append(ref)
        annots = ArrayObject(writer.pages[0].get("/Annots") or [])
        annots.append(ref)
        writer.pages[0][NameObject("/Annots")] = annots
        acro = DictionaryObject()
        acro.update({NameObject("/Fields"): fields, NameObject("/NeedAppearances"): BooleanObject(True)})
        writer._root_object[NameObject("/AcroForm")] = writer._add_object(acro)
        # The fresh PdfWriter drops reportlab's DocInfo; put the metadata back.
        writer.add_metadata({"/Title": "COMPLEX-PDF", "/Author": "Voffice Tests",
                             "/Subject": "Complicated fixture", "/Keywords": "complex,pdf"})
        out = io.BytesIO()
        writer.write(out)
        data = out.getvalue()
    except ImportError:
        print("  (pypdf not installed: PDF without outline/annotations/form fields)")
    return write("complex.pdf", data)


# --------------------------------------------------------------------------- rtf / text formats
def make_rtf():
    def u(text):
        out = ""
        for ch in text:
            if ord(ch) < 128 and ch not in "{}\\":
                out += ch
            elif ord(ch) < 128:
                out += "\\" + ch
            else:
                code = ord(ch)
                if code > 0xFFFF:  # surrogate pair
                    code -= 0x10000
                    hi, lo = 0xD800 + (code >> 10), 0xDC00 + (code & 0x3FF)
                    out += f"\\u{hi - 65536}?\\u{lo - 65536}?"
                else:
                    out += f"\\u{code if code < 32768 else code - 65536}?"
        return out

    png = png_bytes(160, 100, "RTF")
    pict = "{\\pict\\pngblip\\picwgoal3200\\pichgoal2000 " + png.hex() + "}"
    rows = ""
    for r in range(8):
        rows += ("\\trowd\\trgaph108\\cellx2000\\cellx4000\\cellx6000"
                 f"\\intbl RTF R{r}C0\\cell\\intbl {r * 137}\\cell\\intbl "
                 + ("COMPLEX-RTF-CELL" if r == 3 else str(r * 251)) + "\\cell\\row\n")
    rtf = r"""{\rtf1\ansi\ansicpg1252\deff0
{\fonttbl{\f0\froman Times New Roman;}{\f1\fswiss Arial;}{\f2\fmodern Courier New;}}
{\colortbl;\red192\green0\blue0;\red32\green48\blue64;\red0\green128\blue0;}
{\stylesheet{\s1 heading 1;}{\s2 heading 2;}{\s3 Quote;}}
{\info{\title COMPLEX-RTF}{\author Voffice Tests}}
{\header\pard COMPLEX-RTF-HEADER\par}
{\footer\pard COMPLEX-RTF-FOOTER page {\field{\*\fldinst PAGE}}\par}
\paperw11906\paperh16838\margl1440\margr1440
\pard\s1\b\fs56\cf1 COMPLEX-RTF-TITLE\b0\par
\pard\s2\b\fs36 Heading COMPLEX-RTF-H1\b0\par
\pard\fs24 Normal \b bold-run\b0 \i italic-run\i0 \ul underline-run\ulnone \strike strike-run\strike0 \cf1 red-run\cf0 \highlight7 highlighted\highlight0 \super super\nosupersub \sub sub\nosupersub \f2 mono-run\f0\par
"""
    rtf += "\\pard\\fs24 " + u(f"Hindi: {HINDI} RTL: {RTL} Emoji: {EMOJI}") + "\\par\n"
    rtf += "\\pard\\fs24 Long word: " + LONG_WORD + "\\par\n"
    rtf += r"""\pard\fs24 Link: {\field{\*\fldinst HYPERLINK "https://example.org/complex"}{\fldrslt COMPLEX-RTF-LINK}}\par
\pard\fs24 Merge: Dear \'abFirst Name\'bb, order \'abOrder Id\'bb to \'abCity\'bb.\par
\pard\fi-360\li720\bullet\tab Bullet one COMPLEX-RTF-BULLET\par
\pard\fi-360\li720\bullet\tab Bullet two\par
\pard\fi-360\li1440\bullet\tab Nested bullet\par
\pard\fi-360\li720 1.\tab Numbered one COMPLEX-RTF-NUM\par
\pard\fi-360\li720 2.\tab Numbered two\par
\pard\s3\i Quote COMPLEX-RTF-QUOTE\i0\par
"""
    rtf += rows
    rtf += "\\pard\\fs24 Image below COMPLEX-RTF-IMAGE\\par\n\\pard " + pict + "\\par\n"
    rtf += r"\pard\fs24 Footnote anchor{\super 1}{\footnote\pard\fs20 COMPLEX-RTF-FOOTNOTE\par}\par" + "\n"
    for i in range(60):
        rtf += f"\\pard\\fs24 RTF filler {i} " + "word " * 20 + f"COMPLEX-RTF-FILLER-{i}\\par\n"
    rtf += "\\page\\pard\\s2\\b After page break COMPLEX-RTF-PAGE2\\b0\\par\n}\n"
    return write("complex.rtf", rtf.encode("ascii"))


def make_text_formats():
    md_lines = ["# COMPLEX-MD-TITLE", "", f"Intro {HINDI} {RTL} {EMOJI} with **bold**, *italic*, `code`, "
                "[COMPLEX-MD-LINK](https://example.org/complex) and ~~strike~~.", ""]
    for lvl in range(2, 7):
        md_lines += ["#" * lvl + f" Heading {lvl} COMPLEX-MD-H{lvl}", "", f"Text under heading {lvl}.", ""]
    md_lines += ["- bullet zero COMPLEX-MD-B0", "  - bullet one", "    - bullet two", "      - bullet three deep",
                 "- bullet with **bold**", "", "1. numbered one", "2. numbered two", "   1. nested number", "",
                 "> Quote COMPLEX-MD-QUOTE", "> second quoted line", "",
                 "```kotlin", "fun complex(x: Int) = x * 42 // COMPLEX-MD-CODE", "```", "",
                 "| Name | Qty | Price |", "|:-----|----:|------:|",
                 "| COMPLEX-MD-CELL | 10 | 99.50 |", "| " + HINDI + " | 3 | 1,250.00 |", "| empty |  |  |", "",
                 "---", "", "- [ ] unchecked task COMPLEX-MD-TASK", "- [x] checked task", "",
                 "Long word: " + LONG_WORD, "", "Merge: Dear «First Name», order «Order Id».", ""]
    for i in range(100):
        md_lines.append(f"Paragraph {i}: " + "lorem ipsum " * 8 + f"COMPLEX-MD-FILLER-{i}")
        md_lines.append("")
    write("complex.md", "\n".join(md_lines).encode("utf-8"))

    txt = [f"COMPLEX-TXT-TITLE", "", f"Hindi: {HINDI}", f"RTL: {RTL}", f"Emoji: {EMOJI}",
           "Tabs\there\tand  spaces", "Long word: " + LONG_WORD, "Merge: Dear «First Name».", ""]
    txt += [f"Line {i}: " + "word " * 15 + f"COMPLEX-TXT-{i}" for i in range(300)]
    txt += ["", "Trailing spaces line   ", "CR-only next line\rCOMPLEX-TXT-CR", "Final line without newline COMPLEX-TXT-END"]
    write("complex.txt", "\n".join(txt).encode("utf-8"))

    import csv as csvmod
    buf = io.StringIO()
    w = csvmod.writer(buf, quoting=csvmod.QUOTE_MINIMAL)
    w.writerow(["Id", "Name", "City", "Qty", "Price", "Note", "Empty"])
    cities = ["Pune", "Delhi", "Mumbai", "Jaipur", "Kochi"]
    for i in range(1, 501):
        w.writerow([i, f"Person {i} {HINDI if i % 50 == 0 else ''}", cities[i % 5], (i * 7) % 97,
                    f"{(i * 13.37) % 1000:.2f}",
                    'quoted, "note"\nsecond line' if i % 25 == 0 else ("=SUM(A1:A2)" if i == 7 else LONG_WORD if i == 42 else ""),
                    ""])
    w.writerow(["COMPLEX-CSV-LAST", EMOJI, RTL, 999999999, "123456789.123456789", "huge numbers", ""])
    write("complex.csv", buf.getvalue().encode("utf-8"))

    html = ["<!DOCTYPE html><html lang=\"en\"><head><meta charset=\"utf-8\"><title>COMPLEX-HTML</title>",
            "<style>body{font-family:sans-serif}.red{color:#c00000}</style></head><body>",
            "<h1>COMPLEX-HTML-TITLE</h1>", f"<p>Intro <b>bold</b> <i>italic</i> {HINDI} {EMOJI} "
            "<a href=\"https://example.org/complex\">COMPLEX-HTML-LINK</a></p>",
            "<h2>List</h2><ul><li>one COMPLEX-HTML-LI<ul><li>nested</li><li>nested two</li></ul></li><li>two</li></ul>",
            "<ol><li>first</li><li>second</li></ol>",
            "<table><tr><th>Name</th><th>Qty</th></tr><tr><td>COMPLEX-HTML-CELL</td><td>42</td></tr>"
            "<tr><td colspan=\"2\">spanned</td></tr></table>",
            "<blockquote>COMPLEX-HTML-QUOTE</blockquote><pre>code &lt;x&gt; COMPLEX-HTML-CODE</pre>",
            "<p class=\"red\">Red paragraph &amp; entities &lt;tag&gt; &#8377;100</p>"]
    html += [f"<p>Paragraph {i} " + "word " * 12 + f"COMPLEX-HTML-{i}</p>" for i in range(60)]
    html.append("</body></html>")
    write("complex.html", "\n".join(html).encode("utf-8"))


# --------------------------------------------------------------------------- xls
def make_xls():
    import xlwt
    wb = xlwt.Workbook(encoding="utf-8")
    ws = wb.add_sheet("Data")
    header = xlwt.easyxf("font: bold on, color white; pattern: pattern solid, fore_colour dark_blue; alignment: horizontal center")
    money = xlwt.easyxf(num_format_str='#,##0.00')
    datefmt = xlwt.easyxf(num_format_str='yyyy-mm-dd')
    for c, h in enumerate(["Id", "Name", "Qty", "Price", "Amount", "When"]):
        ws.write(0, c, h, header)
    for i in range(1, 301):
        ws.write(i, 0, i)
        ws.write(i, 1, f"XLS Person {i} {HINDI if i % 50 == 0 else ''}")
        ws.write(i, 2, (i * 7) % 97)
        ws.write(i, 3, round((i * 13.37) % 1000, 2))
        ws.write(i, 4, xlwt.Formula(f"C{i+1}*D{i+1}"), money)
        ws.write(i, 5, xlwt.Formula(f"DATE(2026,{(i % 12) + 1},{(i % 28) + 1})"), datefmt)
    ws.write(302, 0, "COMPLEX-XLS-TOTAL", header)
    ws.write(302, 4, xlwt.Formula("SUM(E2:E301)"), money)
    ws.write_merge(304, 304, 0, 5, "COMPLEX-XLS-MERGED " + HINDI, header)
    ws.set_panes_frozen(True)
    ws.set_horz_split_pos(1)
    calc = wb.add_sheet("Calc")
    for i, (label, formula) in enumerate([("COMPLEX-XLS-CALC", None), ("sum", "SUM(Data!C2:C101)"),
                                          ("avg", "AVERAGE(Data!D2:D101)"), ("if", 'IF(B2>100,"big","small")'),
                                          ("div0", "1/0"), ("concat", '"x"&"y"')]):
        calc.write(i, 0, label, header)
        if formula:
            calc.write(i, 1, xlwt.Formula(formula))
    hindi = wb.add_sheet("हिंदी")
    hindi.write(0, 0, "COMPLEX-XLS-HINDI " + HINDI)
    buf = io.BytesIO()
    wb.save(buf)
    return write("complex.xls", buf.getvalue())


# --------------------------------------------------------------------------- derived (LibreOffice)
def derive_with_libreoffice():
    soffice = shutil.which("soffice") or shutil.which("libreoffice")
    jobs = [("complex.docx", "doc"), ("complex.pptx", "ppt"),
            ("complex.odt", "fodt"), ("complex.ods", "fods"), ("complex.odp", "fodp")]
    if not soffice:
        print("WARNING: soffice not found; skipping complex.doc/.ppt/.fodt/.fods/.fodp")
        return
    for src, fmt in jobs:
        src_path = os.path.join(OUT, src)
        if not os.path.exists(src_path):
            continue
        subprocess.run([soffice, "--headless", "--norestore", "--convert-to", fmt,
                        "--outdir", OUT, src_path],
                       check=True, capture_output=True, timeout=300)
        made = os.path.join(OUT, "complex." + fmt)
        print(f"{'complex.' + fmt:18s} {os.path.getsize(made):>9,} bytes (via LibreOffice from {src})")


def main():
    os.makedirs(OUT, exist_ok=True)
    make_docx()
    make_xlsx()
    make_pptx()
    make_odt()
    make_ods()
    make_odp()
    make_pdf()
    make_rtf()
    make_text_formats()
    make_xls()
    derive_with_libreoffice()
    print("done ->", os.path.abspath(OUT))


if __name__ == "__main__":
    main()
