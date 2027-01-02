//! The headers and footers of a document as its file has them, with their pictures, tables and tab stops, and the pages of its sections.

use crate::doc::{table_out, DocKept, DocPage, DocSection, DocTable};
use crate::doc_place::{DocCellPlace, DocInnerTable, DocRule};
use documents_core::doc::{self as d, hf};

/// The headers and footers of the document as the app has them now.
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct DocHeads {
    pub header: String,
    pub footer: String,
    pub first_page: bool,
    pub first_header: String,
    pub first_footer: String,
    pub even_odd: bool,
    pub even_header: String,
    pub even_footer: String,
    pub sections: Vec<DocSection>,
}

/// What a page shows over or under its text.
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct DocHeadShown {
    pub text: String,
    /// The header as the file has it: see `DocKept::head_body`. None: only the text, which the user changed or which is all there is.
    pub body: Option<u32>,
}

/// A header or a footer of the file: one cell with its paragraphs. Objects at a place have it from the edges of the sheet.
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct DocHeadBody {
    pub table: DocTable,
    pub cell: DocCellPlace,
}

/// The page of a section.
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct DocSheet {
    pub page: DocPage,
    /// From the edge of the paper to the header and to the footer.
    pub head_at: f32,
    pub foot_at: f32,
    /// The space between the text and a header or a footer that is higher than the margin.
    pub head_gap: f32,
    pub foot_gap: f32,
    /// Where the section starts: 0 on a new page, 1 where the one before it ends, 2 on an even page, 3 on an odd one.
    pub starts: u8,
    /// The width of each column of text, from the left, and the gap after it. There can be more of them than `page.cols`.
    pub columns: Vec<DocColumn>,
    /// A line stands between the columns.
    pub column_line: bool,
    /// The lines around the page.
    pub borders: Option<DocPageBorders>,
    /// The number of its first page (None: it counts on).
    pub first: Option<i32>,
    /// Where the text stands on a page that it does not fill: 0 at the top, 1 in the middle, 2 from the top to the bottom, 3 at the bottom.
    pub stands: u8,
}

/// The lines around the pages of a section.
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct DocPageBorders {
    /// The outer corners: left, top, right, bottom, from the top left corner of the sheet.
    pub corners: Vec<f32>,
    /// Top, left, bottom, right. A width of 0: no line.
    pub rules: Vec<DocRule>,
    /// 0 on all pages, 1 on the first page of the section, 2 on all but that one.
    pub pages: u8,
    /// Under the text and its objects.
    pub behind: bool,
}

#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct DocColumn {
    pub w: f32,
    pub gap: f32,
}

fn sheet_out(p: &d::PageSetup) -> DocSheet {
    DocSheet {
        page: DocPage { w: p.w, h: p.h, left: p.left, right: p.right, top: p.top, bottom: p.bottom, cols: p.cols, col_gap: p.col_gap, line_numbers: p.line_numbers, color: p.color },
        head_at: p.head_at,
        foot_at: p.foot_at,
        head_gap: p.head_gap,
        foot_gap: p.foot_gap,
        starts: p.starts(),
        columns: p.columns().into_iter().map(|[w, gap]| DocColumn { w, gap }).collect(),
        column_line: p.column_line(),
        first: p.first_number(),
        stands: p.stands(),
        borders: p.border_box().zip(p.borders.as_deref()).map(|(c, b)| DocPageBorders { corners: c.to_vec(), rules: b.sides.iter().map(|r| DocRule { width: r.width, color: r.color, space: r.space, kind: r.kind }).collect(), pages: b.pages, behind: b.behind }),
    }
}

impl DocKept {
    /// A document with the headers alone, and the bodies of the file without their paragraphs, at the same numbers.
    fn heads_only(&self, h: DocHeads) -> d::Doc {
        let mut doc = d::Doc::new(Vec::new(), d::Looks::default());
        (doc.header, doc.footer, doc.first_page, doc.first_header, doc.first_footer) = (h.header, h.footer, h.first_page, h.first_header, h.first_footer);
        (doc.even_odd, doc.even_header, doc.even_footer) = (h.even_odd, h.even_header, h.even_footer);
        let own = |i: usize| self.doc.sections.get(i).and_then(|s| s.heads.clone());
        doc.sections = h.sections.into_iter().enumerate().map(|(i, s)| d::SectionProps { header: s.header, footer: s.footer, heads: own(i) }).collect();
        doc.hf_bodies = self.doc.hf_bodies.iter().map(|b| d::geo::HfBody { footer: b.footer, kind: b.kind, section: b.section, text: b.text.clone(), paras: Vec::new() }).collect();
        doc
    }

    fn head_cell(&self, body: u32) -> Option<d::Table> {
        let ps: Vec<d::Para> = self.doc.hf_bodies.get(body as usize)?.paras.clone();
        Some(d::Table { rows: vec![vec![d::rich_text(&ps)]], rich: vec![((0, 0), ps)], ..Default::default() })
    }

    fn setup(&self, section: u32) -> d::PageSetup {
        let all = self.doc.section_pages();
        all.get(section as usize).or(all.last()).cloned().unwrap_or_default()
    }
}

#[uniffi::export]
impl DocKept {
    /// The header or the footer on the page with the number `page`, which is in section `section` (from 0). `opens`: the section begins on it.
    pub fn head(&self, heads: DocHeads, footer: bool, page: u32, section: u32, opens: bool) -> DocHeadShown {
        let doc = self.heads_only(heads);
        let kind = hf::kind_at(&doc, page, section as usize, opens);
        let body = hf::body_of(&doc, footer, kind, section as usize).and_then(|b| doc.hf_bodies.iter().position(|o| std::ptr::eq(o, b)));
        DocHeadShown { text: hf::text_of(&doc, footer, kind, section as usize).to_string(), body: body.map(|i| i as u32) }
    }

    /// A header or a footer as the file has it, on the page of a section.
    pub fn head_body(&self, body: u32, section: u32) -> Option<DocHeadBody> {
        let mut t = self.head_cell(body)?;
        t.flatten_cells();
        let ps = t.rich.first().map(|c| c.1.clone()).unwrap_or_default();
        // The pictures of a header stand at their places, and the text does not go around them.
        let loose: Vec<d::Para> = ps
            .iter()
            .map(|p| {
                let mut p = p.clone();
                if p.floats().iter().any(|f| f.wrap == d::art::Wrap::Square) {
                    let list = p.floats().iter().map(|f| d::art::Float { wrap: if f.wrap == d::art::Wrap::Square { d::art::Wrap::None } else { f.wrap }, ..f.clone() }).collect();
                    p.set_floats(list);
                }
                p
            })
            .collect();
        let cell = DocCellPlace { art: self.art_of(&loose, self.setup(section)), ..self.cell_of(0, 0, &ps) };
        Some(DocHeadBody { table: table_out(t), cell })
    }

    /// The tables in a header or a footer; see `inner_tables`.
    pub fn head_tables(&self, body: u32, path: Vec<u32>) -> Vec<DocInnerTable> {
        self.head_cell(body).map_or(Vec::new(), |t| self.inner_of(&t, &path))
    }

    /// The page of the section that ends with a paragraph of the file (`DocPara::kept`). None: that of the document.
    pub fn section_sheet(&self, kept: u32) -> Option<DocSheet> {
        let p = self.doc.paras.get((kept as usize).wrapping_sub(1)).filter(|p| p.section_break)?;
        p.section_page.as_deref().map(sheet_out)
    }

    /// The page of the document, which is that of its last section.
    pub fn last_sheet(&self) -> DocSheet {
        sheet_out(&self.doc.looks.page)
    }

    /// The numbers that pages show, each in one of these sections (from 0).
    pub fn page_numbers(&self, sections: Vec<u32>) -> Vec<String> {
        hf::page_numbers(&self.doc, sections.into_iter().map(|s| s as usize))
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::doc::{read_docx, DocData};
    use documents_core::slides::model::write_entries;

    const NS: &str = "xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" xmlns:wp=\"http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing\" xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" xmlns:wps=\"http://schemas.microsoft.com/office/word/2010/wordprocessingShape\"";

    pub(crate) fn docx(body: &str, heads: &[(&str, &str)]) -> DocData {
        let rel = |id: &str, ty: &str, to: &str| format!("<Relationship Id=\"{id}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/{ty}\" Target=\"{to}\"/>");
        let rels = |r: String| format!("<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">{r}</Relationships>");
        let mut parts = vec![
            ("[Content_Types].xml".to_string(), "<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"xml\" ContentType=\"application/xml\"/></Types>".to_string()),
            ("_rels/.rels".to_string(), rels(rel("a", "officeDocument", "word/document.xml"))),
            ("word/_rels/document.xml.rels".to_string(), rels(heads.iter().map(|(n, _)| rel(n, if n.starts_with('f') { "footer" } else { "header" }, &format!("{n}.xml"))).collect())),
            ("word/document.xml".to_string(), format!("<w:document {NS}><w:body>{body}</w:body></w:document>")),
        ];
        for (n, x) in heads {
            let tag = if n.starts_with('f') { "ftr" } else { "hdr" };
            parts.push((format!("word/{n}.xml"), format!("<w:{tag} {NS}>{x}</w:{tag}>")));
        }
        read_docx(write_entries(&parts.into_iter().map(|(n, x)| (n, x.into_bytes())).collect::<Vec<_>>(), false), false, false).unwrap()
    }

    fn p(pr: &str, inner: &str) -> String {
        format!("<w:p><w:pPr>{pr}</w:pPr>{inner}</w:p>")
    }
    fn t(s: &str) -> String {
        format!("<w:r><w:t>{s}</w:t></w:r>")
    }

    fn heads(d: &DocData) -> DocHeads {
        DocHeads { header: d.header.clone(), footer: d.footer.clone(), first_page: d.first_page, first_header: d.first_header.clone(), first_footer: d.first_footer.clone(), even_odd: d.even_odd, even_header: d.even_header.clone(), even_footer: d.even_footer.clone(), sections: d.sections.clone() }
    }

    #[test]
    fn the_number_of_a_page_looks_as_the_one_in_the_file() {
        let red = "<w:rPr><w:color w:val=\"FF0000\"/></w:rPr>";
        let mark = |k: &str| format!("<w:r><w:fldChar w:fldCharType=\"{k}\"/></w:r>");
        let long = mark("begin") + "<w:r><w:instrText> PAGE </w:instrText></w:r>" + &mark("separate") + &format!("<w:r>{red}<w:t>1</w:t></w:r>") + &mark("end");
        let bare = mark("begin") + &format!("<w:r>{red}<w:instrText>NUMPAGES</w:instrText></w:r>") + &mark("end");
        let body = p("", &t("x")) + "<w:sectPr><w:headerReference w:type=\"default\" r:id=\"h1\"/></w:sectPr>";
        let d = docx(&body, &[("h1", &p("", &(long + &t(" of ") + &bare)))]);
        let k = d.kept.as_ref().unwrap();
        let b = k.head_body(k.head(heads(&d), false, 1, 0, true).body.unwrap(), 0).unwrap();
        let runs: Vec<(String, i32)> = b.table.rich[0].paras[0].runs.iter().map(|r| (r.text.clone(), r.color)).collect();
        assert_eq!(runs, [("{PAGE}".to_string(), -65536), (" of ".to_string(), 0), ("{PAGES}".to_string(), -65536)]);
    }

    #[test]
    fn a_header_has_its_paragraphs_tables_and_shapes() {
        let shape = "<w:r><w:drawing><wp:anchor behindDoc=\"0\"><wp:simplePos x=\"0\" y=\"0\"/><wp:positionH relativeFrom=\"page\"><wp:posOffset>127000</wp:posOffset></wp:positionH><wp:positionV relativeFrom=\"page\"><wp:posOffset>254000</wp:posOffset></wp:positionV><wp:extent cx=\"508000\" cy=\"254000\"/><wp:wrapSquare wrapText=\"bothSides\"/><wp:docPr id=\"1\" name=\"s\"/><a:graphic><a:graphicData uri=\"http://schemas.microsoft.com/office/word/2010/wordprocessingShape\"><wps:wsp><wps:cNvSpPr/><wps:spPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"508000\" cy=\"254000\"/></a:xfrm><a:prstGeom prst=\"rect\"/><a:solidFill><a:srgbClr val=\"FF0000\"/></a:solidFill></wps:spPr><wps:bodyPr/></wps:wsp></a:graphicData></a:graphic></wp:anchor></w:drawing></w:r>";
        let table = format!("<w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w=\"1000\"/><w:gridCol w:w=\"1000\"/></w:tblGrid><w:tr><w:tc><w:tcPr/>{}</w:tc><w:tc><w:tcPr/>{}</w:tc></w:tr></w:tbl>", p("", &t("L")), p("", &t("R")));
        let d = docx(
            &(p("", &t("x")) + "<w:sectPr><w:headerReference w:type=\"default\" r:id=\"h1\"/><w:footerReference w:type=\"default\" r:id=\"f1\"/><w:pgSz w:w=\"12000\" w:h=\"16000\"/><w:pgMar w:left=\"1000\" w:right=\"1000\" w:top=\"1000\" w:bottom=\"1000\" w:header=\"400\" w:footer=\"300\"/></w:sectPr>"),
            &[("h1", &(p("<w:ind w:left=\"200\"/>", &(t("Title") + shape)) + &table + &p("", ""))), ("f1", &p("<w:jc w:val=\"right\"/>", &(t("Page ") + "<w:fldSimple w:instr=\" PAGE \"><w:r><w:t>1</w:t></w:r></w:fldSimple>")))],
        );
        let k = d.kept.as_ref().unwrap();
        let h = k.head(heads(&d), false, 1, 0, true);
        let b = k.head_body(h.body.unwrap(), 0).unwrap();
        let ps = &b.table.rich[0].paras;
        assert_eq!(ps.len(), b.cell.paras.len());
        assert_eq!((ps[0].runs[0].text.as_str(), b.cell.paras[0].left), ("Title", 10.0));
        let at = b.cell.art[0].drawings[0].place.clone().unwrap();
        assert_eq!((at.x, at.y, at.of_sheet), (10.0, 20.0, true));
        let inner = k.head_tables(h.body.unwrap(), Vec::new());
        assert_eq!((inner.len(), inner[0].at, inner[0].count, inner[0].table.rows.clone()), (1, 1, 2, vec![vec!["L".to_string(), "R".to_string()]]));
        let f = k.head(heads(&d), true, 2, 0, false);
        let b = k.head_body(f.body.unwrap(), 0).unwrap();
        assert_eq!(b.table.rich[0].paras[0].runs.iter().map(|r| r.text.as_str()).collect::<String>(), "Page {PAGE}");
        assert_eq!(b.table.rich[0].paras[0].align, 2);
        let s = k.last_sheet();
        assert_eq!((s.head_at, s.foot_at, s.page.w), (20.0, 15.0, 600.0));
        // A header that the user wrote is only its text.
        let own = k.head(DocHeads { header: "New".into(), ..heads(&d) }, false, 1, 0, true);
        assert_eq!((own.text.as_str(), own.body), ("New", None));
        assert!(k.head_body(99, 0).is_none() && k.head_tables(99, Vec::new()).is_empty());
    }

    #[test]
    fn each_section_has_its_page_its_headers_and_its_numbers() {
        let sect = |h: &str, w: u32, more: &str| format!("<w:sectPr><w:headerReference w:type=\"default\" r:id=\"{h}\"/><w:pgSz w:w=\"{w}\" w:h=\"16000\"/><w:pgMar w:left=\"1000\" w:right=\"1000\" w:top=\"1000\" w:bottom=\"1000\" w:header=\"400\" w:footer=\"300\"/>{more}</w:sectPr>");
        let d = docx(
            &(p(&sect("h1", 20000, "<w:pgNumType w:fmt=\"lowerRoman\"/><w:cols w:num=\"2\" w:space=\"400\"/>"), &t("one")) + &p("", &t("two")) + &sect("h2", 12000, "<w:pgNumType w:start=\"1\"/><w:vAlign w:val=\"center\"/>").replace("<w:pgSz", "<w:type w:val=\"continuous\"/><w:pgSz")),
            &[("h1", &p("", &t("First"))), ("h2", &p("", &t("Second")))],
        );
        let k = d.kept.as_ref().unwrap();
        let end = d.paras.iter().find(|p| p.section_break).unwrap().kept;
        let s = k.section_sheet(end).unwrap();
        assert_eq!((s.page.w, s.page.cols, s.page.col_gap, k.last_sheet().page.w), (1000.0, 2, 20.0, 600.0));
        assert_eq!((s.starts, k.last_sheet().starts), (0, 1));
        assert_eq!((s.columns.iter().map(|c| (c.w, c.gap)).collect::<Vec<_>>(), s.column_line, k.last_sheet().columns.len()), (vec![(440.0, 20.0), (440.0, 0.0)], false, 1));
        assert!(k.section_sheet(0).is_none() && k.section_sheet(d.paras.last().unwrap().kept).is_none());
        assert_eq!([(s.first, s.stands), (k.last_sheet().first, k.last_sheet().stands)], [(None, 0), (Some(1), 1)]);
        assert_eq!(k.page_numbers(vec![0, 0, 1, 1]), ["i", "ii", "1", "2"]);
        let text = |page, section| k.head(heads(&d), false, page, section, false).text;
        assert_eq!((text(1, 0), text(3, 1)), ("First".to_string(), "Second".to_string()));
    }
}
