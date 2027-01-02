//! Word-processor documents across the boundary: plain records that the app copies into its own model.

use crate::doc_around::DocAround;
use crate::CoreError;
use documents_core::doc as d;

/// A run of text with one format (see `documents_core::doc::Run`). `u_style`: 0 single, 1 double, 2 dotted, 3 wavy,
/// 4 dashed (when `u`); `spacing`: extra character spacing in points.
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct DocRun {
    pub text: String,
    pub b: bool,
    pub i: bool,
    pub u: bool,
    pub size: f32,
    pub color: i32,
    pub font: Option<String>,
    pub strike: bool,
    pub hl: i32,
    pub va: i32,
    pub link: Option<String>,
    pub rev: i32,
    pub u_style: i32,
    pub spacing: f32,
    pub small_caps: bool,
    /// Two lines through the text, and the text shown in capitals (it stays as typed).
    #[uniffi(default = false)]
    pub double_strike: bool,
    #[uniffi(default = false)]
    pub caps: bool,
    /// Hidden text: it stays in the file, does not show and does not print.
    #[uniffi(default = false)]
    pub hidden: bool,
    /// What the style of the paragraph gives and this text does not take: 1 bold, 2 italic, 4 the colour.
    #[uniffi(default = 0)]
    pub off: u8,
    /// Small letters over the text, two lines in one, and other looks of Japanese and Chinese text.
    #[uniffi(default = None)]
    pub asian: Option<crate::doc_asian::DocAsian>,
}

/// A picture as the file holds it; `ext` is "png", "jpeg", "gif", "bmp" or "webp".
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct DocImage {
    pub bytes: Vec<u8>,
    pub ext: String,
    pub w: i32,
    pub h: i32,
    pub frac: f32,
    pub crop_l: f32,
    pub crop_t: f32,
    pub crop_r: f32,
    pub crop_b: f32,
    pub rotation: i32,
    pub wrap: i32,
    /// The app made the picture smaller, or changed its type, to show it. A save of a document with `kept` writes the picture of
    /// the file, with the crop and the size of this record.
    #[uniffi(default = false)]
    pub smaller: bool,
}

/// A paragraph inside a table cell (a cell holds no nested tables).
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct DocCellPara {
    pub style: u8,
    pub style_id: Option<String>,
    pub runs: Vec<DocRun>,
    pub align: i32,
    pub image: Option<DocImage>,
    pub before: Option<f32>,
    pub after: Option<f32>,
    pub line: Option<f32>,
    pub indent: f32,
    pub first_line: f32,
    pub page_break: bool,
    pub level: i32,
    /// As `DocPara::stand_in`: it only shows where the app cannot show the picture before it.
    #[uniffi(default = false)]
    pub stand_in: bool,
    /// As `DocPara::drop_cap`.
    #[uniffi(default = false)]
    pub drop_cap: bool,
    /// As `DocPara::tight`.
    #[uniffi(default = None)]
    pub tight: Option<bool>,
}

#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct DocRichCell {
    pub row: u32,
    pub col: u32,
    pub paras: Vec<DocCellPara>,
}

#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct DocTable {
    pub rows: Vec<Vec<String>>,
    pub borders: bool,
    /// Relative column widths; empty for equal columns.
    pub widths: Vec<f32>,
    pub rich: Vec<DocRichCell>,
    pub spans: Vec<DocCellSpan>,
    pub shading: Vec<DocCellValue>,
    pub text_dir: Vec<DocCellValue>,
    pub cell_pad: f32,
    pub border_style: i32,
    pub repeat_header: bool,
    /// The file's own lines: top, left, bottom, right, inside horizontal, inside vertical; empty = `borders` / `border_style`.
    pub lines: Vec<DocEdge>,
    /// Where a cell's text sits from top to bottom: 1 centre, 2 bottom (cells not listed: top).
    #[uniffi(default = [])]
    pub v_align: Vec<DocCellValue>,
}

/// One table line: `width` in points (0 = no line), `color` ARGB (0 = the text colour).
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct DocEdge { pub width: f32, pub color: i32 }

#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct DocCellSpan { pub row: u32, pub col: u32, pub row_span: u32, pub col_span: u32 }

#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct DocCellValue { pub row: u32, pub col: u32, pub value: i32 }

#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct DocTextBox { pub text: String, pub shape: i32, pub fill: i32 }

/// One paragraph. `style`: 0 body, 1 title, 2 subtitle, 3-6 headings 1-4, 7 bulleted, 8 numbered, 9 quote, 10 code,
/// 11-12 headings 5-6.
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct DocPara {
    pub style: u8,
    pub style_id: Option<String>,
    pub runs: Vec<DocRun>,
    pub align: i32,
    pub image: Option<DocImage>,
    pub table: Option<DocTable>,
    pub before: Option<f32>,
    pub after: Option<f32>,
    pub line: Option<f32>,
    pub indent: f32,
    pub first_line: f32,
    pub page_break: bool,
    pub level: i32,
    pub joined: bool,
    /// An empty paragraph for the pictures after it: keep it only when none of them can be shown.
    pub stand_in: bool,
    pub drop_cap: bool,
    pub section_break: bool,
    pub text_box: Option<DocTextBox>,
    /// A small picture in front of the text, on the same line (a mark before a label).
    pub mark: Option<DocImage>,
    /// The number of a numbered item that does not count on from the item before (0: it counts on).
    #[uniffi(default = 0)]
    pub start: i32,
    /// Pagination set on the paragraph (None: as its style): keep with next, keep lines together, widow control.
    #[uniffi(default = None)]
    pub keep_next: Option<bool>,
    #[uniffi(default = None)]
    pub keep_lines: Option<bool>,
    #[uniffi(default = None)]
    pub widow: Option<bool>,
    /// The end of the paragraph is hidden text too: with only hidden text it takes no place.
    #[uniffi(default = false)]
    pub hidden: bool,
    /// The paragraph of `DocData::kept` that this one is, counted from 1 (0: a new one). It stays with the paragraph.
    #[uniffi(default = 0)]
    pub kept: u32,
    /// The charts, shapes and groups of the paragraph that nothing else here shows. The app draws them with the paragraph. They
    /// only come from a file: a save takes them from `DocData::kept`.
    #[uniffi(default = [])]
    pub drawings: Vec<DocDrawing>,
    /// The object of the file that the picture or the text box of this paragraph is a piece of. It only comes from a file.
    #[uniffi(default = None)]
    pub piece: Option<DocPiece>,
    /// With `page_break`: it starts at the top of the next column (a new page only where no column is left).
    #[uniffi(default = false)]
    pub col_break: bool,
    /// Whether it leaves out the space between two paragraphs of its style (None: as its style). It only comes from a file.
    #[uniffi(default = None)]
    pub tight: Option<bool>,
}

/// An object of the file whose pictures and texts are paragraphs of the app.
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct DocPiece {
    /// The number of the object in the document: the same for all its pieces.
    pub object: u32,
    /// How many paragraphs are pieces of it. As long as all of them are there and as they were, the app draws the object in their place.
    pub pieces: u32,
    /// How it looks: the first piece has it.
    pub look: Option<DocDrawing>,
    /// In the file it is an object of the paragraph before this one, and its place counts from the start of that.
    #[uniffi(default = false)]
    pub of_last: bool,
}

/// A box of a drawing whose text goes on in the box with the name `next`, where the document has one.
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct DocBoxLink {
    /// The number of its shape in the drawing.
    pub shape: u32,
    pub name: String,
    pub next: Option<String>,
}

/// An object of a document as a small slide, `w` by `h` points.
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct DocDrawing {
    pub shapes: Vec<crate::slides_deck::DeckShape>,
    pub w: f32,
    pub h: f32,
    /// Where it stands between the margins: 0 left, 1 in the middle, 2 right.
    pub align: i32,
    /// The words for a screen reader.
    pub alt: String,
    /// It stands in the text as a letter does: a paragraph with nothing else has no line of text.
    #[uniffi(default = false)]
    pub in_text: bool,
    /// For an object that the text does not see: where it is. All others take room in the text.
    #[uniffi(default = None)]
    pub place: Option<DocPlace>,
    /// For an object on the page that takes room: how far its left edge is from that of the sheet.
    #[uniffi(default = None)]
    pub x: Option<f32>,
    /// For an object on the page that takes room: where the text goes around it.
    #[uniffi(default = None)]
    pub around: Option<DocAround>,
    /// For one in the text: how many letters of its paragraph stand before it.
    #[uniffi(default = None)]
    pub at: Option<u32>,
    /// The text in its shapes as the file has it: `head_body` and `head_tables` of `words` give that of shape `texts[i]` as body `i`.
    #[uniffi(default = None)]
    pub words: Option<std::sync::Arc<DocKept>>,
    /// The boxes whose text can go on in another one.
    pub links: Vec<DocBoxLink>,
    #[uniffi(default = [])]
    pub texts: Vec<u32>,
    /// The macro that a press on it starts, after a yes for the file.
    #[uniffi(default = None)]
    pub press: Option<crate::macros::MacroPress>,
}

/// Where an object lies on the sheet, in points: from the left edge of the sheet, and from its top edge or the top of the paragraph.
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct DocPlace {
    pub x: f32,
    pub y: f32,
    pub of_sheet: bool,
    pub behind: bool,
}

pub(crate) fn drawings_out(p: &d::Para, looks: &d::Looks) -> Vec<DocDrawing> {
    d::show::scenes(p, looks).into_iter().map(|s| drawing_out(s, looks)).collect()
}

/// The pieces of the objects of the paragraphs.
pub(crate) fn pieces_out(ps: &[d::Para], looks: &d::Looks) -> Vec<Option<DocPiece>> {
    let mut keys: std::collections::HashMap<usize, u32> = std::collections::HashMap::new();
    ps.iter()
        .map(|p| {
            let w = d::show::whole(p, looks)?;
            let n = keys.len() as u32;
            let (object, first) = match keys.entry(w.key) {
                std::collections::hash_map::Entry::Occupied(e) => (*e.get(), false),
                std::collections::hash_map::Entry::Vacant(e) => (*e.insert(n), true),
            };
            Some(DocPiece { object, pieces: w.pieces as u32, look: first.then(|| drawing_out(w.scene, looks)), of_last: p.of_last })
        })
        .collect()
}

fn drawing_out(mut s: d::show::Scene, looks: &d::Looks) -> DocDrawing {
    let words = std::mem::take(&mut s.words);
    let texts = words.iter().map(|w| w.0 as u32).collect();
    let words = (!words.is_empty()).then(|| {
        let mut doc = d::Doc::new(Vec::new(), looks.clone());
        doc.hf_bodies = words.into_iter().map(|(_, paras)| d::geo::HfBody { footer: false, kind: 0, section: 0, text: String::new(), paras }).collect();
        std::sync::Arc::new(DocKept { doc, grids: Default::default() })
    });
    let links = s.links.iter().map(|(i, l)| DocBoxLink { shape: *i as u32, name: l.name.clone(), next: l.next.clone() }).collect();
    let press = s.press.as_ref().map(|p| {
        let name = if let documents_core::macros::press::Press::Control(n) = p { n.as_str() } else { "" };
        let on_it: Vec<&str> = s.shapes.iter().flat_map(|s| s.lines.iter().map(|l| l.text.trim())).filter(|t| !t.is_empty()).collect();
        crate::macros::press_out(p, "", name, on_it.join("\n"))
    });
    DocDrawing { press, links, at: s.at.map(|n| n as u32), words, texts, shapes: s.shapes.into_iter().map(crate::slides_deck::shape_out).collect(), w: s.w, h: s.h, align: s.align, alt: s.alt, in_text: s.in_text, x: s.x, around: s.around.map(|a| DocAround { x: a.x.into(), y: a.y.into(), room: a.room.to_vec(), side: a.side.code() }), place: s.place.map(|p| DocPlace { x: p.x, y: p.y, of_sheet: p.of_sheet, behind: p.behind }) }
}

#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct DocLook {
    pub font: String,
    pub size_pt: f32,
    pub color: i32,
    pub bold: bool,
    pub italic: bool,
    pub before: f32,
    pub after: f32,
    pub line: f32,
    pub align: i32,
    pub rule_below: i32,
    pub contextual: bool,
    /// Pagination of the style: keep with next, keep lines together, widow and orphan control.
    #[uniffi(default = false)]
    pub keep_next: bool,
    #[uniffi(default = false)]
    pub keep_lines: bool,
    #[uniffi(default = false)]
    pub widow: bool,
}

#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct DocStyleLook {
    pub style: u8,
    pub look: DocLook,
}

#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct DocIdLook {
    pub id: String,
    pub look: DocLook,
}

#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct DocPage {
    pub w: f32,
    pub h: f32,
    pub left: f32,
    pub right: f32,
    pub top: f32,
    pub bottom: f32,
    pub cols: i32,
    pub col_gap: f32,
    pub line_numbers: bool,
    /// The colour of the pages, ARGB (0: white paper).
    #[uniffi(default = 0)]
    pub color: i32,
}

#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct DocComment {
    pub author: String,
    pub date: String,
    pub text: String,
    /// Index of the paragraph it is on.
    pub para: Option<u32>,
    pub quote: String,
    /// The comment this one answers (index into the document's comments), or none.
    pub parent: Option<u32>,
    /// The comment is resolved.
    pub done: bool,
}

/// A whole document.
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct DocData {
    pub paras: Vec<DocPara>,
    pub by_style: Vec<DocStyleLook>,
    pub by_id: Vec<DocIdLook>,
    pub page: DocPage,
    pub header: String,
    pub footer: String,
    pub first_page: bool,
    pub first_header: String,
    pub first_footer: String,
    pub watermark: String,
    pub comments: Vec<DocComment>,
    pub tracked_changes: i32,
    pub rev_author: String,
    pub footnotes: Vec<String>,
    pub bookmarks: Vec<DocBookmark>,
    pub sections: Vec<DocSection>,
    /// The file's own bullet mark for each list level ("" where it gives none); empty for the app's marks.
    pub bullets: Vec<String>,
    /// The picture and line of the header and of the footer.
    pub header_art: DocHfArt,
    pub footer_art: DocHfArt,
    /// The fonts that the file carries inside it (plain TrueType or OpenType bytes).
    pub fonts: Vec<DocFontData>,
    /// The file was damaged: this is what could be read. The app opens it as a copy and says so.
    pub damaged: bool,
    /// Endnote texts; endnote k is marked in the text with superscript Roman numerals (ⁱ, ⁱⁱ...).
    pub endnotes: Vec<String>,
    /// Different odd and even pages: even pages show `even_header` and `even_footer`.
    pub even_odd: bool,
    pub even_header: String,
    pub even_footer: String,
    /// The document as the file has it. Give it back with a save: what these records cannot say goes back into the file.
    #[uniffi(default = None)]
    pub kept: Option<std::sync::Arc<DocKept>>,
    /// Paragraphs of the file, counted from 0, that the app left out because it cannot show them.
    #[uniffi(default = [])]
    pub left_out: Vec<u32>,
}

/// A document as its file has it, with all that the records above cannot say (fields, content controls, tab stops, nested
/// tables, charts, shapes, headers with pictures). The app holds it and gives it back with a save.
#[derive(uniffi::Object)]
pub struct DocKept {
    pub(crate) doc: d::Doc,
    /// The last paragraph of each section and the height of the lines of its pages, where a page has such.
    pub(crate) grids: std::sync::OnceLock<Vec<(usize, f32)>>,
}

impl std::fmt::Debug for DocKept {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "DocKept({} paragraphs)", self.doc.paras.len())
    }
}

impl PartialEq for DocKept {
    fn eq(&self, o: &DocKept) -> bool {
        std::ptr::eq(self, o)
    }
}

#[uniffi::export]
impl DocKept {
    /// How many paragraphs the file has.
    pub fn para_count(&self) -> u32 {
        self.doc.paras.len() as u32
    }
}

/// A font that a document carries inside it.
#[derive(uniffi::Record, Clone, Debug, PartialEq)]
pub struct DocFontData { pub family: String, pub bold: bool, pub italic: bool, pub data: Vec<u8> }

/// A header or footer picture (with its tab place: 0 left, 1 centre, 2 right) and line colour ("" for no line).
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct DocHfArt { pub pic: Option<DocImage>, pub slot: i32, pub rule: String, pub font: String, pub color: String, pub size: f32 }

fn art_out(a: d::HfArt) -> DocHfArt { DocHfArt { pic: a.pic.map(image_out), slot: a.slot, rule: a.rule, font: a.font, color: a.color, size: a.size } }
fn art_in(a: DocHfArt) -> d::HfArt { d::HfArt { pic: a.pic.map(image_in), slot: a.slot, rule: a.rule, font: a.font, color: a.color, size: a.size } }

#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct DocBookmark { pub name: String, pub para: Option<u32> }

#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct DocSection { pub header: String, pub footer: String }

fn run_out(r: d::Run) -> DocRun {
    DocRun {
        text: r.text, b: r.b, i: r.i, u: r.u, size: r.size, color: r.color, font: r.font, strike: r.strike, hl: r.hl, va: r.va,
        link: r.link, rev: r.rev, u_style: r.u_style, spacing: r.spacing, small_caps: r.small_caps,
        double_strike: r.double_strike, caps: r.caps, hidden: r.hidden, off: r.off, asian: None,
    }
}

/// The runs that an app without objects in its text can show.
fn runs_out(l: Vec<d::Run>) -> Vec<DocRun> {
    let looks = crate::doc_asian::of(&l);
    l.into_iter().zip(looks).filter(|(r, _)| !r.is_object()).map(|(r, asian)| DocRun { asian, ..run_out(r) }).collect()
}

fn run_in(r: DocRun) -> d::Run {
    d::Run {
        text: r.text, b: r.b, i: r.i, u: r.u, size: r.size, color: r.color, font: r.font, strike: r.strike, hl: r.hl, va: r.va,
        link: r.link, rev: r.rev, u_style: r.u_style, spacing: r.spacing, small_caps: r.small_caps,
        double_strike: r.double_strike, caps: r.caps, hidden: r.hidden, off: r.off, ..Default::default()
    }
}

/// The runs of a paragraph, with the looks of Japanese and Chinese text that the app has for them.
fn runs_in(l: Vec<DocRun>) -> Vec<d::Run> {
    let mut last: Option<(crate::doc_asian::DocAsian, d::Run)> = None;
    l.into_iter()
        .map(|mut r| {
            let Some(x) = r.asian.take() else { return run_in(r) };
            let like = match last.take().filter(|l| l.0 == x) {
                Some(l) => l.1,
                None => crate::doc_asian::like(&x),
            };
            let out = d::Run { code: like.code.clone(), more: like.more.clone(), ..run_in(r) };
            last = Some((x, like));
            out
        })
        .collect()
}

fn image_out(i: d::Image) -> DocImage {
    DocImage { bytes: i.bytes, ext: i.ext, w: i.w, h: i.h, frac: i.frac, crop_l: i.crop_l, crop_t: i.crop_t, crop_r: i.crop_r, crop_b: i.crop_b, rotation: i.rotation, wrap: i.wrap, smaller: false }
}

fn image_in(i: DocImage) -> d::Image {
    d::Image { bytes: i.bytes, ext: i.ext, w: i.w, h: i.h, frac: i.frac, crop_l: i.crop_l, crop_t: i.crop_t, crop_r: i.crop_r, crop_b: i.crop_b, rotation: i.rotation, wrap: i.wrap }
}

fn cell_para_out(p: d::Para) -> DocCellPara {
    let tight = p.geo.as_ref().and_then(|g| g.tight);
    DocCellPara {
        tight,
        style: p.style.index(),
        style_id: p.style_id,
        runs: runs_out(p.runs),
        align: p.align,
        image: p.image.map(image_out),
        before: p.before,
        after: p.after,
        line: p.line,
        indent: p.indent,
        first_line: p.first_line,
        page_break: p.page_break,
        level: p.level,
        stand_in: p.stand_in,
        drop_cap: p.drop_cap,
    }
}

/// The app gives the whole indent of a list item, as the file has it. The core counts that of its own lists from the place of
/// the level.
fn own_indent(q: &d::Para, indent: f32, level: i32) -> f32 {
    if indent != 0.0 && d::lists::is_list(q) {
        indent - 36.0 - 18.0 * level.clamp(0, d::lists::MAX) as f32
    } else {
        indent
    }
}

fn cell_para_in(p: DocCellPara) -> d::Para {
    let mut q = d::Para::new(d::PStyle::from_index(p.style), runs_in(p.runs));
    q.style_id = p.style_id;
    q.align = p.align;
    q.image = p.image.map(image_in);
    q.before = p.before;
    q.after = p.after;
    q.line = p.line;
    q.indent = own_indent(&q, p.indent, p.level);
    q.first_line = p.first_line;
    q.page_break = p.page_break;
    q.level = p.level;
    q.stand_in = p.stand_in;
    q.drop_cap = p.drop_cap;
    q
}

pub(crate) fn table_out(mut t: d::Table) -> DocTable {
    // The records of cells have no tables in them.
    t.flatten_cells();
    DocTable {
        rows: t.rows,
        borders: t.borders,
        widths: t.widths,
        rich: t.rich.into_iter().map(|((row, col), ps)| DocRichCell { row, col, paras: ps.into_iter().map(cell_para_out).collect() }).collect(),
        spans: t.spans.into_iter().map(|((row, col), (row_span, col_span))| DocCellSpan { row, col, row_span, col_span }).collect(),
        shading: t.shading.into_iter().map(|((row, col), value)| DocCellValue { row, col, value }).collect(),
        text_dir: t.text_dir.into_iter().map(|((row, col), value)| DocCellValue { row, col, value }).collect(),
        cell_pad: t.cell_pad,
        border_style: t.border_style,
        repeat_header: t.repeat_header,
        lines: t.lines.into_iter().map(|e| DocEdge { width: e.width, color: e.color }).collect(),
        v_align: t.v_align.into_iter().map(|((row, col), value)| DocCellValue { row, col, value }).collect(),
    }
}

fn table_in(t: DocTable) -> d::Table {
    d::Table {
        rows: t.rows,
        borders: t.borders,
        widths: t.widths,
        rich: {
            let mut rich: Vec<((u32, u32), Vec<d::Para>)> = t.rich.into_iter().map(|c| ((c.row, c.col), c.paras.into_iter().map(cell_para_in).collect())).collect();
            // In row order, which Table::rich_at searches.
            rich.sort_by_key(|(k, _)| *k);
            rich
        },
        spans: t.spans.into_iter().map(|c| ((c.row, c.col), (c.row_span, c.col_span))).collect(),
        shading: t.shading.into_iter().map(|c| ((c.row, c.col), c.value)).collect(),
        text_dir: t.text_dir.into_iter().map(|c| ((c.row, c.col), c.value)).collect(),
        cell_pad: t.cell_pad,
        border_style: t.border_style,
        repeat_header: t.repeat_header,
        lines: t.lines.into_iter().map(|e| d::Edge { width: e.width, color: e.color }).collect(),
        v_align: t.v_align.into_iter().map(|c| ((c.row, c.col), c.value)).collect(),
        place: None,
    }
}

fn para_out(p: d::Para) -> DocPara {
    let tight = p.geo.as_ref().and_then(|g| g.tight);
    DocPara {
        tight,
        style: p.style.index(),
        style_id: p.style_id,
        runs: runs_out(p.runs),
        align: p.align,
        image: p.image.map(image_out),
        table: p.table.map(table_out),
        before: p.before,
        after: p.after,
        line: p.line,
        indent: p.indent,
        first_line: p.first_line,
        page_break: p.page_break,
        level: p.level,
        joined: p.joined,
        stand_in: p.stand_in,
        drop_cap: p.drop_cap,
        section_break: p.section_break,
        text_box: p.text_box.map(|t| DocTextBox { text: t.text, shape: t.shape, fill: t.fill }),
        mark: p.mark.map(image_out),
        start: p.start,
        keep_next: p.keep_next,
        keep_lines: p.keep_lines,
        widow: p.widow,
        hidden: p.hidden,
        kept: 0,
        drawings: Vec::new(),
        piece: None,
        col_break: p.col_break,
    }
}

fn para_in(p: DocPara) -> d::Para {
    let mut q = d::Para::new(d::PStyle::from_index(p.style), runs_in(p.runs));
    q.style_id = p.style_id;
    q.align = p.align;
    q.image = p.image.map(image_in);
    q.table = p.table.map(table_in);
    q.before = p.before;
    q.after = p.after;
    q.line = p.line;
    q.indent = own_indent(&q, p.indent, p.level);
    q.first_line = p.first_line;
    q.page_break = p.page_break;
    q.col_break = p.page_break && p.col_break;
    q.level = p.level;
    q.joined = p.joined;
    q.stand_in = p.stand_in;
    q.drop_cap = p.drop_cap;
    q.section_break = p.section_break;
    q.text_box = p.text_box.map(|t| d::TextBox { text: t.text, shape: t.shape, fill: t.fill });
    q.mark = p.mark.map(image_in);
    q.start = p.start;
    q.keep_next = p.keep_next;
    q.keep_lines = p.keep_lines;
    q.widow = p.widow;
    q.hidden = p.hidden;
    q
}

fn look_out(l: d::Look) -> DocLook {
    DocLook {
        font: l.font,
        size_pt: l.size_pt,
        color: l.color,
        bold: l.bold,
        italic: l.italic,
        before: l.before,
        after: l.after,
        line: l.line,
        align: l.align,
        rule_below: l.rule_below,
        contextual: l.contextual,
        keep_next: l.keep_next,
        keep_lines: l.keep_lines,
        widow: l.widow,
    }
}

fn look_in(l: DocLook) -> d::Look {
    d::Look {
        font: l.font,
        size_pt: l.size_pt,
        color: l.color,
        bold: l.bold,
        italic: l.italic,
        before: l.before,
        after: l.after,
        line: l.line,
        align: l.align,
        rule_below: l.rule_below,
        contextual: l.contextual,
        keep_next: l.keep_next,
        keep_lines: l.keep_lines,
        widow: l.widow,
        ..Default::default()
    }
}

pub(crate) fn doc_out(m: d::Doc) -> DocData {
    let drawings: Vec<Vec<DocDrawing>> = m.paras.iter().map(|p| drawings_out(p, &m.looks)).collect();
    let pieces = pieces_out(&m.paras, &m.looks);
    let bullets = m.looks.bullets;
    let p = m.looks.page;
    DocData {
        paras: m.paras.into_iter().zip(drawings).zip(pieces).map(|((p, drawings), piece)| DocPara { drawings, piece, ..para_out(p) }).collect(),
        by_style: m.looks.by_style.into_iter().map(|(s, l)| DocStyleLook { style: s.index(), look: look_out(l) }).collect(),
        by_id: m.looks.by_id.into_iter().map(|(id, l)| DocIdLook { id, look: look_out(l) }).collect(),
        page: DocPage { w: p.w, h: p.h, left: p.left, right: p.right, top: p.top, bottom: p.bottom, cols: p.cols, col_gap: p.col_gap, line_numbers: p.line_numbers, color: p.color },
        header: m.header,
        footer: m.footer,
        first_page: m.first_page,
        first_header: m.first_header,
        first_footer: m.first_footer,
        watermark: m.watermark,
        comments: m
            .comments
            .into_iter()
            .map(|c| DocComment { author: c.author, date: c.date, text: c.text, para: c.para.map(|i| i as u32), quote: c.quote, parent: c.parent.map(|i| i as u32), done: c.done })
            .collect(),
        tracked_changes: m.tracked_changes,
        rev_author: m.rev_author,
        footnotes: m.footnotes,
        bookmarks: m.bookmarks.into_iter().map(|b| DocBookmark { name: b.name, para: b.para.map(|i| i as u32) }).collect(),
        sections: m.sections.into_iter().map(|s| DocSection { header: s.header, footer: s.footer }).collect(),
        bullets,
        header_art: art_out(m.header_art),
        footer_art: art_out(m.footer_art),
        fonts: m.fonts.into_iter().map(|f| DocFontData { family: f.family, bold: f.bold, italic: f.italic, data: f.data }).collect(),
        damaged: m.damaged,
        endnotes: m.endnotes,
        even_odd: m.even_odd,
        even_header: m.even_header,
        even_footer: m.even_footer,
        kept: None,
        left_out: Vec::new(),
    }
}

pub(crate) fn doc_in(m: DocData) -> d::Doc {
    let p = m.page;
    let looks = d::Looks {
        by_style: m.by_style.into_iter().map(|s| (d::PStyle::from_index(s.style), look_in(s.look))).collect(),
        by_id: m.by_id.into_iter().map(|s| (s.id, look_in(s.look))).collect(),
        page: d::PageSetup { w: p.w, h: p.h, left: p.left, right: p.right, top: p.top, bottom: p.bottom, cols: p.cols, col_gap: p.col_gap, line_numbers: p.line_numbers, color: p.color, ..Default::default() },
        bullets: m.bullets,
        ..Default::default()
    };
    let mut doc = d::Doc::new(m.paras.into_iter().map(para_in).collect(), looks);
    doc.header = m.header;
    doc.footer = m.footer;
    doc.first_page = m.first_page;
    doc.first_header = m.first_header;
    doc.first_footer = m.first_footer;
    doc.watermark = m.watermark;
    doc.comments = m
        .comments
        .into_iter()
        .map(|c| d::Comment { author: c.author, date: c.date, text: c.text, para: c.para.map(|i| i as usize), quote: c.quote, parent: c.parent.map(|i| i as usize), done: c.done, ..Default::default() })
        .collect();
    doc.tracked_changes = m.tracked_changes;
    doc.rev_author = m.rev_author;
    doc.footnotes = m.footnotes;
    doc.bookmarks = m.bookmarks.into_iter().map(|b| d::Bookmark { name: b.name, para: b.para.map(|i| i as usize) }).collect();
    doc.sections = m.sections.into_iter().map(|s| d::SectionProps { header: s.header, footer: s.footer, heads: None }).collect();
    doc.header_art = art_in(m.header_art);
    doc.footer_art = art_in(m.footer_art);
    doc.fonts = m.fonts.into_iter().map(|f| d::DocFont { family: f.family, bold: f.bold, italic: f.italic, data: f.data }).collect();
    doc.damaged = m.damaged;
    doc.endnotes = m.endnotes;
    doc.even_odd = m.even_odd;
    doc.even_header = m.even_header;
    doc.even_footer = m.even_footer;
    doc
}

/// As `doc_out`, with the document itself for a later save.
pub(crate) fn doc_out_kept(m: d::Doc) -> DocData {
    let mut data = doc_out(m.clone());
    for (i, p) in data.paras.iter_mut().enumerate() {
        p.kept = i as u32 + 1;
    }
    data.kept = Some(std::sync::Arc::new(DocKept { doc: m, grids: Default::default() }));
    data
}

/// The document of the app for a save in a format of word processors, with what its file says besides.
pub(crate) fn doc_whole(m: DocData) -> d::Doc {
    let Some(kept) = m.kept.clone() else { return doc_in(m) };
    let old = &kept.doc;
    let from: Vec<u32> = m.paras.iter().map(|p| p.kept).collect();
    let left_out = m.left_out.clone();
    let small = |i: &Option<DocImage>| i.as_ref().is_some_and(|i| i.smaller);
    // Where the app has a smaller picture: the paragraph, and in a table the cell and the paragraph in it.
    let mut pics: Vec<(usize, bool, Option<((u32, u32), usize)>)> = Vec::new();
    for (i, p) in m.paras.iter().enumerate().filter(|(_, p)| p.kept > 0) {
        if small(&p.image) {
            pics.push((i, false, None));
        }
        if small(&p.mark) {
            pics.push((i, true, None));
        }
        for c in p.table.iter().flat_map(|t| &t.rich) {
            pics.extend(c.paras.iter().enumerate().filter(|(_, q)| small(&q.image)).map(|(k, _)| (i, false, Some(((c.row, c.col), k)))));
        }
    }
    let arts = (small(&m.header_art.pic), small(&m.footer_art.pic));
    let indents: Vec<f32> = m.paras.iter().map(|p| p.indent).collect();
    let mut new = doc_in(m);
    // An item of a list of the file has its whole indent: there is no place of a list of the app to count it from.
    let whole_indent = |o: &d::Para| o.geo.as_ref().is_some_and(|g| g.list.is_some());
    for (i, p) in new.paras.iter_mut().enumerate().filter(|(i, _)| from[*i] > 0) {
        if old.paras.get(from[i] as usize - 1).is_some_and(whole_indent) {
            p.indent = indents[i];
        }
    }
    fn whole(of: &mut Option<d::Image>, file: Option<&d::Image>) {
        if let (Some(n), Some(o)) = (of, file) {
            (n.bytes, n.ext, n.w, n.h) = (o.bytes.clone(), o.ext.clone(), o.w, o.h);
        }
    }
    for (i, mark, cell) in pics {
        let (Some(n), Some(o)) = (new.paras.get_mut(i), old.paras.get(from[i] as usize - 1)) else { continue };
        match cell {
            None if mark => whole(&mut n.mark, o.mark.as_ref()),
            None => whole(&mut n.image, o.image.as_ref()),
            Some((at, k)) => {
                fn find(t: Option<&d::Table>, at: (u32, u32)) -> Option<&Vec<d::Para>> {
                    t?.rich.iter().find(|c| c.0 == at).map(|c| &c.1)
                }
                let mut plain = o.table.clone();
                plain.iter_mut().for_each(|t| t.flatten_cells());
                let file = find(plain.as_ref(), at).and_then(|ps| ps.get(k)).and_then(|p| p.image.as_ref());
                if let Some(q) = n.table.as_mut().and_then(|t| t.rich.iter_mut().find(|c| c.0 == at)).and_then(|c| c.1.get_mut(k)) {
                    whole(&mut q.image, file);
                }
            }
        }
    }
    if arts.0 {
        whole(&mut new.header_art.pic, old.header_art.pic.as_ref());
    }
    if arts.1 {
        whole(&mut new.footer_art.pic, old.footer_art.pic.as_ref());
    }
    let as_seen = |p: &d::Para| {
        let mut q = para_in(para_out(p.clone()));
        if whole_indent(p) {
            q.indent = p.indent;
        }
        q
    };
    let seen = d::keep::Seen { para: &as_seen, look: &|l| look_in(look_out(l.clone())) };
    d::keep::put_back(old, new, &from, &left_out, &seen)
}

fn err(e: d::DocError) -> CoreError {
    CoreError::new(e.0)
}

/// Reads an RTF file, with its recorded changes accepted.
#[uniffi::export]
pub fn read_rtf(data: Vec<u8>) -> Result<DocData, CoreError> {
    let mut doc = d::rtf::read(&data).map_err(err)?;
    doc.settle_changes(true);
    Ok(doc_out_kept(doc))
}

/// Reads an RTF file with its recorded changes marked in the runs; those in tables are accepted.
#[uniffi::export]
pub fn read_rtf_changes(data: Vec<u8>) -> Result<DocData, CoreError> {
    d::rtf::read(&data).map(|d| doc_out_kept(settle_tables(d, true))).map_err(err)
}

/// The app shows no recorded changes in tables.
fn settle_tables(mut doc: d::Doc, accept: bool) -> d::Doc {
    for p in doc.paras.iter_mut().filter(|p| p.table.is_some()) {
        *p = d::changes::settle(vec![std::mem::take(p)], accept).0.remove(0);
    }
    doc
}

/// Writes an RTF file.
#[uniffi::export]
pub fn write_rtf(doc: DocData) -> Vec<u8> {
    d::rtf::write(&doc_whole(doc).together(false).without_objects(true))
}

/// Reads a .docx/.docm/.dotx file. `reject_changes`: drop tracked insertions; `keep_changes`: keep revisions in runs.
#[uniffi::export]
pub fn read_docx(data: Vec<u8>, reject_changes: bool, keep_changes: bool) -> Result<DocData, CoreError> {
    let doc = d::docx::read(&data, reject_changes, keep_changes).map_err(err)?;
    Ok(doc_out_kept(settle_tables(doc, !reject_changes)))
}

/// Writes a .docx file.
#[uniffi::export]
pub fn write_docx(doc: DocData) -> Vec<u8> {
    d::docx::write(&doc_whole(doc).together(false))
}

/// Reads an .odt/.fodt file (flat XML or zip package).
#[uniffi::export]
pub fn read_odt(data: Vec<u8>, reject_changes: bool) -> Result<DocData, CoreError> {
    d::odt::read_settled(&data, reject_changes).map(|d| doc_out_kept(d.apart())).map_err(err)
}

/// Reads an .odt/.fodt file with its recorded changes marked in the runs; those in tables are accepted.
#[uniffi::export]
pub fn read_odt_changes(data: Vec<u8>) -> Result<DocData, CoreError> {
    d::odt::read_whole(&data).map(|d| doc_out_kept(settle_tables(d, true).apart())).map_err(err)
}

/// Writes an .odt file.
#[uniffi::export]
pub fn write_odt(doc: DocData) -> Vec<u8> {
    d::odt::write(&doc_whole(doc).together(true))
}

// ---------------------------------------------------------------- pagination (`documents_core::doc::paging`)

/// How many lines of a paragraph go into each column or page, in order (a first 0: the paragraph starts on the next one).
/// `heights`: the line heights; `room`: what is left of the current frame; `frame`: the height of an empty one.
#[uniffi::export]
pub fn doc_split_lines(heights: Vec<f32>, room: f32, frame: f32, at_top: bool, keep_together: bool, widow_control: bool) -> Vec<u32> {
    d::paging::split_lines(&heights, room, frame, at_top, keep_together, widow_control)
}

/// The height of the lines of a paragraph that must stay with a paragraph before it that keeps with next.
#[uniffi::export]
pub fn doc_kept_height(heights: Vec<f32>, keep_together: bool, widow_control: bool) -> f32 {
    d::paging::kept_height(&heights, keep_together, widow_control)
}

/// Whether paragraphs that keep with next (`need` high with what stays with them) start on the next column or page.
#[uniffi::export]
pub fn doc_keep_break_before(need: f32, room: f32, frame: f32, at_top: bool) -> bool {
    d::paging::break_before(need, room, frame, at_top)
}
