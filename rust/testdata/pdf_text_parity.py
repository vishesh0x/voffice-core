#!/usr/bin/env python3
"""Compares the Rust text search with PyMuPDF on generated PDFs (Helvetica, Times, Courier, embedded TrueType, spacing, rotated text and pages).
Needs: pip install reportlab pikepdf pymupdf; and `cargo build --release --example search_tool` in rust/.  Run from rust/:  python3 testdata/pdf_text_parity.py"""
import collections, os, subprocess, sys, tempfile
import pikepdf, pymupdf, reportlab
from reportlab.lib.pagesizes import A4
from reportlab.lib.styles import getSampleStyleSheet
from reportlab.pdfbase import pdfmetrics
from reportlab.pdfbase.ttfonts import TTFont
from reportlab.pdfgen import canvas
from reportlab.platypus import Paragraph, SimpleDocTemplate, Spacer

TOOL = "target/release/examples/search_tool"
T = tempfile.mkdtemp()
P = lambda n: os.path.join(T, n)

pdfmetrics.registerFont(TTFont("Vera", os.path.join(os.path.dirname(reportlab.__file__), "fonts", "Vera.ttf")))
st = getSampleStyleSheet()
lorem = ("The quick brown fox jumps over the lazy dog. Pack my box with five dozen liquor jugs. Sphinx of black quartz, judge my vow. How vexingly quick daft zebras jump! ") * 6
SimpleDocTemplate(P("para.pdf"), pagesize=A4).build([
    Paragraph("Heading <b>Bold</b> and <i>Italic</i> text", st["Heading1"]), Paragraph(lorem, st["Normal"]), Spacer(1, 20),
    Paragraph("Second paragraph with numbers 12345 and symbols &amp; (parentheses) - dash.", st["BodyText"]), Paragraph(lorem[:300], st["Code"])])
c = canvas.Canvas(P("fonts.pdf"), pagesize=A4)
y = 780
for font, size in (("Helvetica", 12), ("Times-Roman", 14), ("Courier", 10), ("Helvetica-Bold", 20), ("Vera", 11)):
    c.setFont(font, size); c.drawString(60, y, f"{font} sample line with Cafe and naive text {size}"); y -= 40
c.setFont("Helvetica", 12); t = c.beginText(60, y); t.setCharSpace(3); t.textLine("spaced characters here"); t.setCharSpace(0); t.setWordSpace(10); t.textLine("word spaced out text"); c.drawText(t)
c.saveState(); c.translate(300, 300); c.rotate(30); c.drawString(0, 0, "rotated thirty degrees"); c.restoreState()
c.showPage(); c.save()
p = pikepdf.open(P("para.pdf")); p.pages[0].Rotate = 90; p.save(P("para_rot90.pdf"), object_stream_mode=pikepdf.ObjectStreamMode.generate)
p = pikepdf.open(P("fonts.pdf")); p.pages[0].Rotate = 270; p.save(P("fonts_rot270.pdf"))

def iou(a, b):
    l, t, r, bt = max(a[0], b[0]), max(a[1], b[1]), min(a[2], b[2]), min(a[3], b[3])
    inter = max(0, r - l) * max(0, bt - t); u = (a[2]-a[0])*(a[3]-a[1]) + (b[2]-b[0])*(b[3]-b[1]) - inter
    return inter / u if u > 0 else 0

bad = 0
for name in ("para", "fonts", "para_rot90", "fonts_rot270"):
    doc = pymupdf.open(P(name + ".pdf")); words = collections.OrderedDict()
    for pi, pg in enumerate(doc):
        R = pg.rect
        for w in pg.get_text("words"):
            r = pymupdf.Rect(w[:4]) * pg.rotation_matrix   # PyMuPDF reports unrotated space; the app works in the displayed page
            words.setdefault(w[4], []).append((pi, ((r.x0-R.x0)/R.width, (r.y0-R.y0)/R.height, (r.x1-R.x0)/R.width, (r.y1-R.y0)/R.height)))
    qs = [w for w in words if len(w) >= 3][:80]
    open(P("q.txt"), "w").write("\n".join(qs))
    out = subprocess.run([TOOL, P(name + ".pdf"), P("q.txt")], capture_output=True, text=True, check=True).stdout
    hits = collections.defaultdict(list)
    for line in out.splitlines():
        q, pg_, l, t_, r, b = line.split("\t"); hits[q].append((int(pg_), (float(l), float(t_), float(r), float(b))))
    never = [q for q in qs if not hits[q]]
    found = total = 0; ious = []
    for q in qs:
        for pi, rect in words[q]:
            total += 1; best = max((iou(rect, h[1]) for h in hits[q] if h[0] == pi), default=0)
            if best > 0.3: found += 1; ious.append(best)
    ok = not never and found >= 0.85 * total
    bad += 0 if ok else 1
    print(f"{'PASS' if ok else 'FAIL'} {name:13} words {total:3d} | words never found {len(never)} | boxes matching PyMuPDF {found}/{total} | mean IoU {sum(ious)/max(len(ious),1):.2f}")
print("\nALL PASS" if not bad else f"\n{bad} FAILED"); sys.exit(1 if bad else 0)
