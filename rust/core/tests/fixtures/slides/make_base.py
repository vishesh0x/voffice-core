# Builds a rich base deck with python-pptx: every kind of object the reader handles.
import io, sys
from pptx import Presentation
from pptx.util import Inches, Pt, Emu
from pptx.chart.data import CategoryChartData
from pptx.enum.chart import XL_CHART_TYPE
from pptx.enum.shapes import MSO_SHAPE, MSO_CONNECTOR
from pptx.dml.color import RGBColor
from PIL import Image

def png(w=40, h=30, color=(200, 30, 30)):
    b = io.BytesIO(); Image.new("RGB", (w, h), color).save(b, "PNG"); return b.getvalue()

def build(path):
    p = Presentation()
    p.slide_width, p.slide_height = Inches(13.333), Inches(7.5)
    s = p.slides.add_slide(p.slide_layouts[0])
    s.shapes.title.text = "Title ONE"
    s.placeholders[1].text = "Subtitle text"
    s.notes_slide.notes_text_frame.text = "Notes for slide one"
    s = p.slides.add_slide(p.slide_layouts[1])
    s.shapes.title.text = "Bullets"
    tf = s.placeholders[1].text_frame
    tf.text = "Level zero"
    for lvl, t in [(1, "Level one"), (2, "Level two"), (0, "Back to zero")]:
        para = tf.add_paragraph(); para.text = t; para.level = lvl
    s = p.slides.add_slide(p.slide_layouts[6])
    sh = s.shapes.add_shape(MSO_SHAPE.ROUNDED_RECTANGLE, Inches(1), Inches(1), Inches(3), Inches(2))
    sh.text = "Rounded"; sh.rotation = 30; sh.fill.solid(); sh.fill.fore_color.rgb = RGBColor(0x11, 0x88, 0x33)
    sh.adjustments[0] = 0.3
    arrow = s.shapes.add_shape(MSO_SHAPE.RIGHT_ARROW, Inches(5), Inches(1), Inches(3), Inches(1.5)); arrow.text = "Arrow"
    grp = s.shapes.add_group_shape()
    grp.shapes.add_shape(MSO_SHAPE.OVAL, Inches(1), Inches(4), Inches(1), Inches(1)).text = "G1"
    grp.shapes.add_shape(MSO_SHAPE.RECTANGLE, Inches(2.5), Inches(4), Inches(1), Inches(1)).text = "G2"
    c = s.shapes.add_connector(MSO_CONNECTOR.STRAIGHT, Inches(1), Inches(6), Inches(6), Inches(6.5))
    tb = s.shapes.add_textbox(Inches(8), Inches(3), Inches(4), Inches(1)); tb.text = "Link here"
    tb.text_frame.paragraphs[0].runs[0].hyperlink.address = "https://example.com/a"
    s = p.slides.add_slide(p.slide_layouts[6])
    open("/tmp/base.png", "wb").write(png())
    s.shapes.add_picture("/tmp/base.png", Inches(1), Inches(1), Inches(4), Inches(3))
    tbl = s.shapes.add_table(3, 3, Inches(6), Inches(1), Inches(6), Inches(2)).table
    for r in range(3):
        for col in range(3):
            tbl.cell(r, col).text = f"R{r}C{col}"
    cd = CategoryChartData(); cd.categories = ["A", "B", "C"]; cd.add_series("S1", (1, 2, 3)); cd.add_series("S2", (3, 1, 2))
    s.shapes.add_chart(XL_CHART_TYPE.COLUMN_CLUSTERED, Inches(1), Inches(4.5), Inches(5), Inches(2.8), cd)
    cd2 = CategoryChartData(); cd2.categories = ["X", "Y"]; cd2.add_series("P", (60, 40))
    s.shapes.add_chart(XL_CHART_TYPE.PIE, Inches(7), Inches(4.5), Inches(4), Inches(2.8), cd2)
    s = p.slides.add_slide(p.slide_layouts[5])
    s.shapes.title.text = "Last slide"
    p.save(path)

if __name__ == "__main__":
    build(sys.argv[1])
