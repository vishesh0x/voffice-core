//! Text around objects on the page, for the apps (`documents_core::doc::around`).

use documents_core::doc::around::{self, Block, Extent, Side};
use documents_core::doc::art::Spot;
use documents_core::doc::font_facts;

/// The place of an object on the page in one direction: from the sheet (0), the text on it (1), its column or paragraph (2) or the
/// margin after the text (3), `by` points from there, or at its start (`align` 1), in its middle (2) or at its end (3).
#[derive(uniffi::Record, Debug, Clone, Copy, PartialEq)]
pub struct DocSpot {
    pub from: u8,
    pub by: f32,
    pub align: u8,
}

impl From<Spot> for DocSpot {
    fn from(s: Spot) -> DocSpot {
        DocSpot { from: s.from, by: s.by, align: s.align }
    }
}

/// The place of an object that the text goes around. `room`: between it and the text, left, top, right, bottom. `side`, where the
/// text stands: 0 both, 1 left, 2 right, 3 the larger one, 4 none.
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct DocAround {
    pub x: DocSpot,
    pub y: DocSpot,
    pub room: Vec<f32>,
    pub side: u8,
}

/// An object with its room on the sheet.
#[derive(uniffi::Record, Debug, Clone, Copy, PartialEq)]
pub struct DocBlock {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
    pub side: u8,
}

/// The free parts of a line: the start and the end of each. None: the line goes to `next`. `whole`: nothing is beside it.
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct DocFree {
    pub parts: Vec<f32>,
    pub next: f32,
    pub whole: bool,
}

/// Where a line of text between `left` and `right` has room, when it is `height` high and starts at `y`.
#[uniffi::export]
pub fn doc_free(blocks: Vec<DocBlock>, left: f32, right: f32, y: f32, height: f32) -> DocFree {
    let list: Vec<Block> = blocks.iter().map(|b| Block { left: b.left, top: b.top, right: b.right, bottom: b.bottom, side: Side::of(b.side) }).collect();
    let f = around::free(&list, left, right, y, height);
    DocFree { parts: f.parts.iter().flat_map(|p| [p.0, p.1]).collect(), next: f.next, whole: f.whole }
}

/// The start of an object of this size on a sheet that is `sheet` long, with the text from `near` to `far` and its column or
/// paragraph from `own` to `own_end`.
#[uniffi::export]
pub fn doc_spot_at(spot: DocSpot, size: f32, sheet: f32, near: f32, far: f32, own: f32, own_end: f32) -> f32 {
    around::start(&Spot { from: spot.from, by: spot.by, align: spot.align }, size, &Extent { sheet, text: (near, far), own: (own, own_end) })
}

/// How high the lines of a font are and how wide its letters, as parts of its size (`documents_core::doc::font_facts`).
/// `widths`: the mean letter of `doc_font_sample`, normal, bold, italic and both.
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct DocFontFacts {
    pub ascent: f32,
    pub descent: f32,
    pub widths: Vec<f32>,
}

/// The numbers of a usual office font, for a device that does not have it. None: not known.
#[uniffi::export]
pub fn doc_font_facts(name: String) -> Option<DocFontFacts> {
    font_facts::facts(&name).map(|f| DocFontFacts { ascent: f.ascent, descent: f.descent, widths: f.widths.to_vec() })
}

/// The text whose mean letter `DocFontFacts::widths` has.
#[uniffi::export]
pub fn doc_font_sample() -> String {
    font_facts::SAMPLE.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What a Word file says of objects beside the text comes to the apps.
    #[test]
    fn objects_and_tables_say_how_the_text_goes_around() {
        let drawing = |wrap: &str, h: &str| format!("<w:r><w:drawing><wp:anchor distL=\"114300\" distR=\"114300\" distT=\"12700\" distB=\"25400\"><wp:positionH relativeFrom=\"{h}\"><wp:posOffset>127000</wp:posOffset></wp:positionH><wp:positionV relativeFrom=\"paragraph\"><wp:posOffset>254000</wp:posOffset></wp:positionV><wp:extent cx=\"508000\" cy=\"254000\"/>{wrap}<wp:docPr id=\"1\" name=\"s\"/><a:graphic><a:graphicData uri=\"http://schemas.microsoft.com/office/word/2010/wordprocessingShape\"><wps:wsp><wps:cNvSpPr/><wps:spPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"508000\" cy=\"254000\"/></a:xfrm><a:prstGeom prst=\"rect\"/><a:solidFill><a:srgbClr val=\"FF0000\"/></a:solidFill></wps:spPr><wps:bodyPr/></wps:wsp></a:graphicData></a:graphic></wp:anchor></w:drawing></w:r>");
        let p = |x: &str| format!("<w:p>{x}<w:r><w:t>Text</w:t></w:r></w:p>");
        let body = [
            p(&drawing("<wp:wrapTight wrapText=\"left\"/>", "column")),
            p(&drawing("<wp:wrapTopAndBottom/>", "page")),
            p(&drawing("<wp:wrapNone/>", "rightMargin")),
            format!("<w:tbl><w:tblPr><w:tblpPr w:leftFromText=\"100\" w:rightFromText=\"200\" w:horzAnchor=\"page\" w:tblpX=\"600\" w:vertAnchor=\"text\" w:tblpY=\"40\"/></w:tblPr><w:tblGrid><w:gridCol w:w=\"1000\"/></w:tblGrid><w:tr><w:tc><w:tcPr/>{}</w:tc></w:tr></w:tbl>", p("")),
            p(""),
            "<w:sectPr><w:pgSz w:w=\"12000\" w:h=\"16000\"/><w:pgMar w:left=\"1000\" w:right=\"1000\" w:top=\"1000\" w:bottom=\"1000\"/></w:sectPr>".to_string(),
        ].concat();
        let d = crate::doc_heads::tests::docx(&body, &[]);
        let spot = |from, by| DocSpot { from, by, align: 0 };
        let of = |i: usize| &d.paras[i].drawings[0];
        assert_eq!(of(0).around, Some(DocAround { x: spot(2, 10.0), y: spot(2, 20.0), room: vec![9.0, 1.0, 9.0, 2.0], side: 1 }));
        assert_eq!(of(1).around.as_ref().map(|a| (a.x, a.side)), Some((spot(0, 10.0), 4)));
        assert_eq!((of(2).around.clone(), of(2).place.as_ref().map(|p| p.x)), (None, Some(560.0)));
        let t = d.paras.iter().find(|p| p.table.is_some()).unwrap();
        // The file is of Word 2007: the text of its first cell stands at 30, and the edge 5.4 before it.
        assert_eq!(d.kept.as_ref().unwrap().table_place(t.kept).unwrap().around, Some(DocAround { x: spot(0, 24.6), y: spot(2, 2.0), room: vec![5.0, 0.0, 10.0, 0.0], side: 0 }));
    }

    /// The text of a shape with a picture and a table in it.
    #[test]
    fn the_text_in_a_shape_comes_as_the_file_has_it() {
        let p = |x: &str| format!("<w:p>{x}</w:p>");
        let t = |x: &str| format!("<w:r><w:t>{x}</w:t></w:r>");
        let inner = "<w:r><w:drawing><wp:inline><wp:extent cx=\"508000\" cy=\"254000\"/><wp:docPr id=\"2\" name=\"i\"/><a:graphic><a:graphicData uri=\"http://schemas.microsoft.com/office/word/2010/wordprocessingShape\"><wps:wsp><wps:cNvSpPr/><wps:spPr><a:prstGeom prst=\"rect\"/><a:solidFill><a:srgbClr val=\"FF0000\"/></a:solidFill></wps:spPr><wps:bodyPr/></wps:wsp></a:graphicData></a:graphic></wp:inline></w:drawing></w:r>";
        let table = format!("<w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w=\"1000\"/></w:tblGrid><w:tr><w:tc><w:tcPr/>{}</w:tc></w:tr></w:tbl>", p(&t("Cell")));
        let text = p(inner) + &p(&t("Figure 1")) + &table + &p("");
        let shape = format!("<w:r><w:drawing><wp:inline><wp:extent cx=\"2540000\" cy=\"1270000\"/><wp:docPr id=\"1\" name=\"s\"/><a:graphic><a:graphicData uri=\"http://schemas.microsoft.com/office/word/2010/wordprocessingShape\"><wps:wsp><wps:cNvSpPr/><wps:spPr><a:prstGeom prst=\"rect\"/></wps:spPr><wps:txbx><w:txbxContent>{text}</w:txbxContent></wps:txbx><wps:bodyPr/></wps:wsp></a:graphicData></a:graphic></wp:inline></w:drawing></w:r>");
        let d = crate::doc_heads::tests::docx(&p(&(shape + &t("x"))), &[]);
        let a = d.paras.iter().find_map(|p| p.drawings.first().or(p.piece.as_ref().and_then(|p| p.look.as_ref()))).unwrap();
        assert_eq!(a.texts, [0]);
        let words = a.words.as_ref().unwrap();
        let b = words.head_body(0, 0).unwrap();
        println!("{:#?}", words.doc.hf_bodies[0].paras[0]);
        assert_eq!(b.cell.art[0].drawings[0].w, 40.0);
        assert!(b.table.rich[0].paras.iter().any(|p| p.runs.iter().any(|r| r.text == "Figure 1")));
        assert_eq!(words.head_tables(0, Vec::new())[0].table.rows, [["Cell"]]);
    }
}
