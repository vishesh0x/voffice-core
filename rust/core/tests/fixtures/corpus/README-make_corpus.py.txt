import io, os, sys
from PIL import Image, ImageDraw
out = sys.argv[1]; os.makedirs(out, exist_ok=True)
def png(color, w=480, h=320, label="IMG"):
    im = Image.new("RGB", (w, h), color); d = ImageDraw.Draw(im)
    d.rectangle([20, 20, w-20, h-20], outline="white", width=8); d.ellipse([w//3, h//4, 2*w//3, 3*h//4], fill="white")
    b = io.BytesIO(); im.save(b, "PNG"); b.seek(0); return b

# ---- DOCX (Word-like)
from docx import Document
from docx.shared import Inches, Pt, RGBColor
d = Document()
d.add_heading("Quarterly report", 0)
d.add_heading("Summary", level=1)
p = d.add_paragraph("This paragraph has "); p.add_run("bold").bold = True; p.add_run(", "); p.add_run("italic").italic = True
p.add_run(" and "); r = p.add_run("underlined"); r.underline = True; p.add_run(" text, plus हिंदी पाठ and emoji ✓.")
d.add_paragraph("First bullet", style="List Bullet"); d.add_paragraph("Second bullet", style="List Bullet")
d.add_paragraph("Step one", style="List Number"); d.add_paragraph("Step two", style="List Number")
d.add_heading("Numbers", level=2)
t = d.add_table(rows=3, cols=3); t.style = "Table Grid"
for i, row in enumerate([["Item", "Q1", "Q2"], ["Pens", "12", "15"], ["Ink", "8", "9"]]):
    for j, v in enumerate(row): t.cell(i, j).text = v
d.add_paragraph("A picture follows:")
d.add_picture(png("#3D5FA8"), width=Inches(3))
d.add_page_break(); d.add_heading("Second page", level=1); d.add_paragraph("Text on page two. " * 30)
d.save(f"{out}/report.docx")

# ---- PPTX (PowerPoint template from python-pptx)
from pptx import Presentation
from pptx.util import Inches as PI, Pt as PPt
from pptx.enum.shapes import MSO_SHAPE
from pptx.chart.data import CategoryChartData
from pptx.enum.chart import XL_CHART_TYPE
from pptx.dml.color import RGBColor as PRGB
prs = Presentation(); prs.slide_width = PI(13.333); prs.slide_height = PI(7.5)
s = prs.slides.add_slide(prs.slide_layouts[0]); s.shapes.title.text = "Product launch"; s.placeholders[1].text = "Team update · December"
s = prs.slides.add_slide(prs.slide_layouts[1]); s.shapes.title.text = "Agenda"
tf = s.placeholders[1].text_frame; tf.text = "Where we are"
for txt, lvl in [("What changed", 0), ("Details for the second level", 1), ("Next steps", 0)]:
    para = tf.add_paragraph(); para.text = txt; para.level = lvl
s = prs.slides.add_slide(prs.slide_layouts[5]); s.shapes.title.text = "Picture and shapes"
s.shapes.add_picture(png("#2F5D3D"), PI(0.8), PI(1.8), width=PI(5))
sh = s.shapes.add_shape(MSO_SHAPE.ROUNDED_RECTANGLE, PI(7), PI(2), PI(4.5), PI(2)); sh.text = "Rounded box"; sh.fill.solid(); sh.fill.fore_color.rgb = PRGB(0xFD, 0xE9, 0x9B)
s.shapes.add_shape(MSO_SHAPE.OVAL, PI(8), PI(4.6), PI(2), PI(2))
s = prs.slides.add_slide(prs.slide_layouts[5]); s.shapes.title.text = "Chart and table"
cd = CategoryChartData(); cd.categories = ["Q1", "Q2", "Q3"]; cd.add_series("Sales", (4, 7, 9))
s.shapes.add_chart(XL_CHART_TYPE.COLUMN_CLUSTERED, PI(0.5), PI(1.6), PI(6), PI(4.5), cd)
tb = s.shapes.add_table(3, 2, PI(7), PI(1.8), PI(5), PI(1.5)).table
for i, row in enumerate([["Region", "Units"], ["North", "120"], ["South", "95"]]):
    for j, v in enumerate(row): tb.cell(i, j).text = v
s = prs.slides.add_slide(prs.slide_layouts[6])  # blank slide with a free text box
bx = s.shapes.add_textbox(PI(1), PI(1), PI(10), PI(2)); bx.text_frame.text = "Thank you — धन्यवाद"; bx.text_frame.paragraphs[0].runs[0].font.size = PPt(48)
prs.save(f"{out}/launch.pptx")
# a 4:3 deck with notes, the classic PowerPoint default size
p2 = Presentation(); s = p2.slides.add_slide(p2.slide_layouts[1]); s.shapes.title.text = "Old 4:3 deck"; s.placeholders[1].text = "Body text"
s.notes_slide.notes_text_frame.text = "Speaker notes"; p2.save(f"{out}/classic-4x3.pptx")

# ---- XLSX
from openpyxl import Workbook
from openpyxl.styles import Font, PatternFill
from openpyxl.chart import BarChart, Reference
wb = Workbook(); ws = wb.active; ws.title = "Sales"
ws.append(["Item", "Q1", "Q2", "Total"])
for i, (n, a, b) in enumerate([("Pens", 12, 15), ("Ink, blue", 8, 9), ("Paper", 30, 28), ("हिंदी", 1, 2)], start=2):
    ws.append([n, a, b, f"=B{i}+C{i}"])
ws.append(["Sum", "=SUM(B2:B5)", "=SUM(C2:C5)", "=SUM(D2:D5)"])
ws["A1"].font = Font(bold=True); ws["A1"].fill = PatternFill("solid", fgColor="FDE99B")
ch = BarChart(); ch.add_data(Reference(ws, min_col=2, min_row=1, max_row=5), titles_from_data=True); ch.set_categories(Reference(ws, min_col=1, min_row=2, max_row=5)); ws.add_chart(ch, "F2")
ws2 = wb.create_sheet("Running total")
for r in range(1, 61): ws2.cell(r, 1, r); ws2.cell(r, 2, "=A1" if r == 1 else f"=B{r-1}+A{r}")
wb.save(f"{out}/sales.xlsx")

# ---- PDF (text + vector + image) via reportlab
from reportlab.lib.pagesizes import A4
from reportlab.pdfgen import canvas
c = canvas.Canvas(f"{out}/letter.pdf", pagesize=A4)
for pg in range(3):
    c.setFont("Helvetica-Bold", 22); c.drawString(72, 780, f"Letter page {pg+1}")
    c.setFont("Helvetica", 12)
    for k in range(30): c.drawString(72, 740 - k * 18, f"Line {k+1}: The quick brown fox jumps over the lazy dog.")
    c.setFillColorRGB(0.24, 0.37, 0.66); c.rect(380, 60, 140, 80, fill=1); c.setFillColorRGB(0, 0, 0)
    c.showPage()
c.save()

# ---- plain formats
open(f"{out}/notes.md", "w").write("# Notes\n\nSome **bold** and *italic* text.\n\n- one\n- two\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n## Hindi\nनमस्ते दुनिया\n")
open(f"{out}/plain.txt", "w").write("Plain text file\nSecond line with unicode ✓ नमस्ते\n\n" + "Long line " * 80 + "\n")
open(f"{out}/table.csv", "w").write("name,amount,note\nPens,12,\"has, comma\"\nInk,8,\"say \"\"hi\"\"\"\n")
print("ok")
