//! A plain document model for the word processor (no Compose state, no file format). The Kotlin editor copies its `DocModel` into
//! this model (and back) for the features that run in Rust: statistics, EPUB and HTML, comparison, grammar, fields and equations.
//! A desktop app (SwiftUI on macOS, GTK on Linux) can use it as its own model. Every field has a neutral default, so readers and
//! writers fill only what they know.

use std::sync::Arc;

/// Paragraph style. `Custom` carries a style id from a file or one the user made ([`Document::styles`]).
#[derive(Debug, Clone, PartialEq, Default)]
pub enum ParaStyle {
    #[default]
    Body,
    Title,
    Subtitle,
    /// Heading 1 to 6.
    Heading(u8),
    Bullet,
    Number,
    Quote,
    Code,
    Custom(String),
}

impl ParaStyle {
    /// Outline level 1–6 of a heading, 0 for other paragraphs.
    pub fn outline(&self) -> u8 {
        match self { ParaStyle::Heading(l) => (*l).clamp(1, 6), _ => 0 }
    }
}

/// Underline kinds Word offers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Underline {
    #[default]
    None,
    Single,
    Double,
    Dotted,
    Dashed,
    Wavy,
    Thick,
    /// Words only (spaces are not underlined).
    Words,
}

/// A run of text with one format. Sizes in points (0 = the style's), colours ARGB (0 = the style's / none).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Run {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    pub underline: Underline,
    pub strike: bool,
    pub double_strike: bool,
    pub size: f32,
    pub color: u32,
    pub font: Option<String>,
    pub highlight: u32,
    /// 0 normal, 1 superscript, 2 subscript.
    pub vert: u8,
    /// Extra space between letters in points (negative = condensed).
    pub spacing: f32,
    pub small_caps: bool,
    pub all_caps: bool,
    pub hidden: bool,
    /// A URL, or "#name" for a bookmark in the document.
    pub link: Option<String>,
    /// Tracked change: 0 none, 1 inserted, 2 deleted.
    pub rev: u8,
    /// Who made the change, and when.
    pub by: Option<Arc<crate::doc::RevBy>>,
}

impl Run {
    pub fn new(text: impl Into<String>) -> Self { Run { text: text.into(), ..Default::default() } }
    /// True when both runs look the same (text aside).
    pub fn same_format(&self, o: &Run) -> bool {
        let a = Run { text: String::new(), ..self.clone() };
        let b = Run { text: String::new(), ..o.clone() };
        a == b
    }
}

/// One side of a border. `width` in points (0 = no line), `style` 0 single, 1 double, 2 dotted, 3 dashed, 4 thick.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct BorderLine {
    pub width: f32,
    pub color: u32,
    pub style: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Borders {
    pub top: BorderLine,
    pub bottom: BorderLine,
    pub left: BorderLine,
    pub right: BorderLine,
}

impl Borders {
    pub fn all(line: BorderLine) -> Self { Borders { top: line, bottom: line, left: line, right: line } }
    pub fn is_empty(&self) -> bool { [self.top, self.bottom, self.left, self.right].iter().all(|l| l.width <= 0.0) }
}

/// A paragraph. Spacing and indents in points (None = the style's).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Paragraph {
    pub style: ParaStyle,
    pub runs: Vec<Run>,
    /// 0 left, 1 centre, 2 right, 3 justify.
    pub align: u8,
    /// List level 0–8.
    pub level: u8,
    pub before: Option<f32>,
    pub after: Option<f32>,
    /// Line spacing as a multiple (1.0 single).
    pub line: Option<f32>,
    pub indent: f32,
    pub right_indent: f32,
    /// First-line indent; negative for a hanging indent.
    pub first_line: f32,
    pub page_break_before: bool,
    pub borders: Borders,
    /// Background colour ARGB (0 = none).
    pub shading: u32,
    /// Bookmarks that start in this paragraph (names).
    pub bookmarks: Vec<String>,
    /// The file's own style id for this paragraph (kept so a save writes it back), if any.
    pub style_id: Option<String>,
    /// What else a file says of its place: tab stops, lines and a colour around it, its list.
    pub geo: Option<Arc<crate::doc::geo::Geo>>,
    /// The number of a numbered item, as `doc::Para::start` has it.
    pub start: i32,
}

impl Paragraph {
    pub fn new(style: ParaStyle, text: &str) -> Self {
        Paragraph { style, runs: if text.is_empty() { vec![] } else { vec![Run::new(text)] }, ..Default::default() }
    }
    pub fn text(&self) -> String { self.runs.iter().map(|r| r.text.as_str()).collect() }
}

/// A table cell. A cell covered by a merge has `covered = true` (its text is kept empty); the cell at the top left of the merge
/// carries `row_span` / `col_span`.
#[derive(Debug, Clone, PartialEq)]
pub struct Cell {
    pub paras: Vec<Paragraph>,
    pub row_span: u32,
    pub col_span: u32,
    pub covered: bool,
    pub shading: u32,
    /// 0 top, 1 centre, 2 bottom.
    pub v_align: u8,
    /// 0 left to right, 1 top to bottom (rotated 90°), 2 bottom to top.
    pub direction: u8,
    /// Borders of this cell; empty = the table's.
    pub borders: Borders,
}

impl Default for Cell {
    fn default() -> Self {
        Cell { paras: vec![], row_span: 1, col_span: 1, covered: false, shading: 0, v_align: 0, direction: 0, borders: Borders::default() }
    }
}

impl Cell {
    pub fn text(&self) -> String { self.paras.iter().map(|p| p.text()).collect::<Vec<_>>().join("\n") }
    pub fn with_text(t: &str) -> Self {
        Cell { paras: t.split('\n').map(|l| Paragraph::new(ParaStyle::Body, l)).collect(), ..Default::default() }
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct TableRow {
    pub cells: Vec<Cell>,
    /// Repeated at the top of every page the table runs onto.
    pub header: bool,
    /// Row height in points (0 = automatic).
    pub height: f32,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Table {
    pub rows: Vec<TableRow>,
    /// Relative column widths (empty = equal).
    pub widths: Vec<f32>,
    pub borders: Borders,
    /// Inner lines between cells.
    pub inner: BorderLine,
    /// Cell padding in points.
    pub padding: f32,
    /// 0 fixed widths, 1 fit to contents, 2 fit to window.
    pub autofit: u8,
}

impl Table {
    pub fn cols(&self) -> usize { self.rows.iter().map(|r| r.cells.len()).max().unwrap_or(0) }
}

/// How text flows around a picture, shape or text box.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Wrap {
    #[default]
    Inline,
    Square,
    Tight,
    TopBottom,
    Behind,
    InFront,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Image {
    pub bytes: Vec<u8>,
    /// "png", "jpeg"...
    pub ext: String,
    pub width_px: u32,
    pub height_px: u32,
    /// Width as a fraction of the text width.
    pub frac: f32,
    /// Crop as fractions of the picture cut from each side (left, top, right, bottom).
    pub crop: [f32; 4],
    /// Clockwise rotation in degrees.
    pub rotation: f32,
    pub wrap: Wrap,
    pub alt: String,
}

/// A drawn shape or a text box (a text box is a rectangle with paragraphs).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Shape {
    /// "rect", "rounded", "ellipse", "line", "arrow", "triangle", "star", "textbox".
    pub kind: String,
    /// Size in points.
    pub width: f32,
    pub height: f32,
    pub fill: u32,
    pub stroke: u32,
    pub stroke_width: f32,
    pub paras: Vec<Paragraph>,
    pub wrap: Wrap,
    pub rotation: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Block {
    Para(Paragraph),
    Table(Table),
    Image(Image),
    Shape(Shape),
    /// A display equation in linear form (see [`crate::docs::math`]).
    Equation(String),
    /// A section break: the next block starts a new section with this page setup.
    Section(PageSetup),
}

/// Page size and margins in points; `columns` text columns with `column_gap` between them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PageSetup {
    pub width: f32,
    pub height: f32,
    pub left: f32,
    pub right: f32,
    pub top: f32,
    pub bottom: f32,
    pub columns: u8,
    pub column_gap: f32,
    /// Line numbers in the margin: 0 none, else every n-th line is numbered.
    pub line_numbers: u32,
    /// 0 continuous, 1 restart each page, 2 restart each section.
    pub line_numbers_restart: u8,
}

impl Default for PageSetup {
    fn default() -> Self {
        PageSetup { width: 595.3, height: 841.9, left: 72.0, right: 72.0, top: 72.0, bottom: 72.0, columns: 1, column_gap: 36.0,
            line_numbers: 0, line_numbers_restart: 0 }
    }
}

impl PageSetup {
    pub fn landscape(&self) -> bool { self.width > self.height }
}

/// Headers and footers: the default one, and optional first-page and even-page ones. Text may hold fields such as {PAGE}.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct HeaderFooter {
    pub default: String,
    pub first: Option<String>,
    pub even: Option<String>,
}

impl HeaderFooter {
    /// The text on page `page` (1-based).
    pub fn on_page(&self, page: u32) -> &str {
        if page == 1 { if let Some(f) = &self.first { return f; } }
        if page % 2 == 0 { if let Some(e) = &self.even { return e; } }
        &self.default
    }
}

/// A comment and its replies. `anchor` is the index of the block it is on; `parent` the index of the comment it answers.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Comment {
    pub author: String,
    pub date: String,
    pub text: String,
    pub anchor: u32,
    pub quote: String,
    pub parent: Option<u32>,
    pub resolved: bool,
}

/// A user-defined paragraph style (or a file's own style): its id, name and look.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct StyleDef {
    pub id: String,
    pub name: String,
    /// The style it is based on.
    pub based_on: ParaStyle,
    pub font: Option<String>,
    pub size: f32,
    pub bold: bool,
    pub italic: bool,
    pub color: u32,
    /// Below 0: not known.
    pub before: f32,
    pub after: f32,
    /// Line spacing as a multiple (0: not known).
    pub line: f32,
    pub align: u8,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Document {
    pub blocks: Vec<Block>,
    /// The looks that the file gives the styles of the app; `based_on` names the style.
    pub looks: Vec<StyleDef>,
    pub page: PageSetup,
    pub header: HeaderFooter,
    pub footer: HeaderFooter,
    pub footnotes: Vec<String>,
    pub endnotes: Vec<String>,
    pub comments: Vec<Comment>,
    pub styles: Vec<StyleDef>,
    pub watermark: String,
    pub title: String,
    pub author: String,
    pub language: String,
}

impl Document {
    /// The paragraphs of the body in order (paragraphs inside tables and text boxes included).
    pub fn all_paragraphs(&self) -> Vec<&Paragraph> {
        let mut out = Vec::new();
        for b in &self.blocks {
            match b {
                Block::Para(p) => out.push(p),
                Block::Table(t) => for r in &t.rows { for c in &r.cells { out.extend(c.paras.iter()); } },
                Block::Shape(s) => out.extend(s.paras.iter()),
                _ => {}
            }
        }
        out
    }
}
