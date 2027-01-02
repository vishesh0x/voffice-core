//! Slide decks across the boundary: the deck model as plain records and the in-place `.pptx` / `.odp` editors as one
//! object (the Kotlin `DeckDoc`). The Kotlin `PptxDoc` / `OdpDoc` wrappers delegate every call here; a line's
//! `ref_id` names its paragraph inside the editor so text edits land in the right place.

use crate::slides::{
    anim_in, anim_out, fill_in, style_in, style_out, theme_in, theme_out, transition_in, transition_out, SlideAnim,
    SlideFill, SlideLine, SlideShapeStyle, SlideTheme, SlideTransition,
};
use crate::CoreError;
use documents_core::slides::comments::SlideComment;
use documents_core::slides::model as m;
use documents_core::edit::text::{bytes, units};
use documents_core::slides::{odp, places, pptx, textbox};
use std::sync::{Arc, Mutex};

/// A comment on a slide, or an answer to one (`slides::comments::SlideComment`).
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct DeckComment {
    /// Empty: a new one.
    pub id: String,
    /// The comment that this one answers. Empty: none.
    pub parent: String,
    pub author: String,
    pub initials: String,
    /// "2027-01-02T08:00:00": the time of the clock on the wall where it was written. With "Z" or "+05:30" at its end the zone is known.
    pub date: String,
    pub text: String,
    /// The place of its mark, as parts of the slide.
    pub x: Option<f32>,
    pub y: Option<f32>,
    pub done: bool,
}

fn comment_out(c: SlideComment) -> DeckComment {
    DeckComment { id: c.id, parent: c.parent, author: c.author, initials: c.initials, date: c.date, text: c.text, x: c.x, y: c.y, done: c.done }
}

fn comment_in(c: DeckComment) -> SlideComment {
    SlideComment { id: c.id, parent: c.parent, author: c.author, initials: c.initials, date: c.date, text: c.text, x: c.x, y: c.y, done: c.done }
}

#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct DeckEntry {
    pub name: String,
    pub bytes: Vec<u8>,
}

#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct DeckPicture {
    pub bytes: Vec<u8>,
    pub width: i32,
    pub height: i32,
}

#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct DeckImage {
    pub bytes: Vec<u8>,
    pub ext: String,
    pub w_px: i32,
    pub h_px: i32,
}

#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct DeckLine {
    pub text: String,
    pub size_pt: f32,
    pub bold: bool,
    pub bullet: bool,
    pub color: Option<i32>,
    pub ref_id: Option<i64>,
    pub italic: bool,
    pub align: i32,
    pub level: i32,
    pub bullet_char: String,
    pub underline: bool,
    pub prefix: String,
    pub font: Option<String>,
    pub spacing: f32,
    /// Space before / after the paragraph in points; -1: not given.
    pub space_before: f32,
    pub space_after: f32,
    /// The parts of the words with their own look, when there is more than one look. Empty: all as the fields above say.
    #[uniffi(default = [])]
    pub runs: Vec<DeckRun>,
    /// 0 no list, 1 bullets, 2 numbers; an empty list item shows no bullet but has a kind here.
    #[uniffi(default = 0)]
    pub list: i32,
    /// Which paragraph of its text this is, with the empty ones counted: the animations of paragraphs name it.
    #[uniffi(default = 0)]
    pub at: i32,
    /// The measures of the paragraph as the file has them. None: the app places the line by its level.
    #[uniffi(default = None)]
    pub para: Option<DeckPara>,
}

/// A part of the words of a line with its own look.
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct DeckRun {
    /// Where the part ends in the words (without a list number), in UTF-16 units. It starts where the one before it ends.
    pub end: i32,
    pub size_pt: f32,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub color: Option<i32>,
    pub font: Option<String>,
    /// 0 as written, 1 small capitals, 2 capitals.
    pub caps: i32,
    /// How far the part is raised (above 0) or lowered (below 0), in percent of its size.
    pub rise: i32,
    pub strike: bool,
    /// More space between the letters, in points.
    pub letter_pt: f32,
    /// The colour behind the letters.
    pub back: Option<i32>,
    /// Where a tap on the words goes (see `deck_jump`).
    #[uniffi(default = None)]
    pub link: Option<String>,
}

/// The measures of a paragraph, in points.
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct DeckPara {
    /// Space at the start side, and how much further in (above 0) or out (below 0) the first line starts. A bullet or a number
    /// stands at the start of the first line.
    pub margin: f32,
    pub indent: f32,
    pub end_margin: f32,
    pub rtl: bool,
    /// The height of each line; 0: from the font and the spacing of the line.
    pub line_pt: f32,
    /// The lines are 1.2 times as high as their letters, whatever the font says.
    pub even: bool,
    pub justify: bool,
    /// The colour of the bullet or number (None: as the text), and its size: above 0 a share of the text, below 0 points.
    pub mark_color: Option<i32>,
    pub mark_size: f32,
}

/// The text of a shape as one text: "\n" is between two paragraphs, and also a line break inside one.
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct DeckText {
    pub text: String,
    /// Where each paragraph starts, in UTF-16 units.
    pub starts: Vec<i32>,
}

/// A place of a layout for a small picture of it, as shares of the slide.
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct DeckLayoutBox {
    /// The type of the place: "title", "body", "pic", ...
    pub kind: String,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// What a typed letter made (see `DeckHandle.type_text`).
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct DeckTyped {
    pub shape: DeckShape,
    pub look: Option<DeckLine>,
}

/// The lines of a shape, or of a cell of its table.
fn lines_at(e: &mut (dyn m::DeckEditor + Send), slide: i32, shape: i32, cell: Option<DeckCellAt>) -> Vec<m::SLine> {
    e.slide(slide).and_then(|s| s.shapes.into_iter().nth(shape.max(0) as usize)).map_or(Vec::new(), |s| textbox::lines_of(&s, at_in(cell)).to_vec())
}

fn set_text_of(e: &mut (dyn m::DeckEditor + Send), slide: i32, shape: i32, text: &str, caret: i32, was: Option<i32>, cell: Option<DeckCellAt>) -> bool {
    let lines = lines_at(e, slide, shape, cell);
    let (old, _) = textbox::flat(&lines);
    let was = was.map(|w| bytes(&old, w.max(0) as usize));
    textbox::set_lines(e, &lines, text, bytes(text, caret.max(0) as usize), was)
}

/// A match of the Find bar: the shape of a slide, and the letters in the text of that shape (UTF-16 units).
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct DeckHit {
    pub slide: i32,
    pub shape: i32,
    pub from: i32,
    pub to: i32,
}

/// The match that an arrow of the Find bar goes to (`textbox::next_hit`), as an index in `hits`, or -1.
#[uniffi::export]
pub fn deck_next_hit(hits: Vec<DeckHit>, slide: i32, shape: i32, from: i32, step: i32) -> i32 {
    let l: Vec<(i32, i32, i32)> = hits.iter().map(|h| (h.slide, h.shape, h.from)).collect();
    textbox::next_hit(&l, (slide, shape, from), step).map_or(-1, |i| i as i32)
}

/// A slide layout that the file has itself. `part` names it for the editor, `name` is for the user.
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct DeckLayout {
    pub part: String,
    pub name: String,
    pub boxes: Vec<DeckLayoutBox>,
}

#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct DeckSeries {
    pub name: String,
    pub values: Vec<f64>,
}

#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct DeckChart {
    pub kind: i32,
    pub categories: Vec<String>,
    pub series: Vec<DeckSeries>,
    pub title: String,
    /// How the file shows it.
    #[uniffi(default = None)]
    pub art: Option<Arc<crate::chart_art::ChartArt>>,
}

#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct DeckMedia {
    pub kind: i32,
    pub mime: String,
    pub bytes: Vec<u8>,
    pub poster: Option<DeckPicture>,
    pub name: String,
}

#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct DeckCrop {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct DeckConnector {
    pub start_id: Option<i32>,
    pub start_side: i32,
    pub end_id: Option<i32>,
    pub end_side: i32,
}

#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct DeckTable {
    pub rows: Vec<Vec<String>>,
    /// Each cell's own fill, row by row; empty when the file gives none.
    pub fills: Vec<Vec<Option<i32>>>,
    /// The table as it is drawn. None for a table that an app made and no file has yet.
    pub grid: Option<DeckGrid>,
}

/// A table with its sizes, cells and lines.
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct DeckGrid {
    /// Widths of the columns and least heights of the rows, in points.
    pub cols: Vec<f32>,
    pub rows: Vec<f32>,
    /// The cells of each row, one for each column.
    pub cells: Vec<Vec<DeckCell>>,
    /// The columns run from right to left.
    pub rtl: bool,
    /// The fill behind all cells.
    pub back: Option<SlideFill>,
}

#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct DeckCell {
    pub lines: Vec<DeckLine>,
    pub fill: Option<SlideFill>,
    pub image: Option<DeckPicture>,
    /// The lines at the left, right, top and bottom; None: no line.
    pub edges: Vec<Option<SlideLine>>,
    /// Space between the lines and the text: left, top, right, bottom, in points.
    pub insets: Vec<f32>,
    /// 0 top, 1 middle, 2 bottom.
    pub anchor: i32,
    pub text_turn: f32,
    /// Columns and rows that the cell covers. A covered cell has 0.
    pub cols: i32,
    pub rows: i32,
}

/// The row and the column of a cell.
#[derive(uniffi::Record, Debug, Clone, Copy, PartialEq)]
pub struct DeckCellAt {
    pub row: i32,
    pub col: i32,
}
type At = Option<(usize, usize)>;
fn at_in(c: Option<DeckCellAt>) -> At {
    c.map(|c| (c.row.max(0) as usize, c.col.max(0) as usize))
}
fn at_out(c: At) -> Option<DeckCellAt> {
    c.map(|(r, c)| DeckCellAt { row: r as i32, col: c as i32 })
}

fn grid_out(t: &m::STable) -> DeckGrid {
    DeckGrid {
        cols: t.cols.clone(),
        rows: t.rows.clone(),
        cells: t
            .cells
            .iter()
            .map(|r| {
                r.iter()
                    .map(|c| DeckCell {
                        lines: c.lines.iter().cloned().map(line_out).collect(),
                        fill: c.fill.clone().map(crate::slides::fill_out),
                        image: c.image.clone().map(picture_out),
                        edges: c.edges.iter().map(|e| e.clone().map(crate::slides::line_out)).collect(),
                        insets: c.insets.to_vec(),
                        anchor: c.anchor,
                        text_turn: c.text_turn,
                        cols: c.span.0 as i32,
                        rows: c.span.1 as i32,
                    })
                    .collect()
            })
            .collect(),
        rtl: t.rtl,
        back: t.back.clone().map(crate::slides::fill_out),
    }
}

/// The heights of the rows of a table with their text: `need` has the height of each cell with its text and edges, in points.
#[uniffi::export]
pub fn slide_table_heights(rows: Vec<f32>, spans: Vec<Vec<i32>>, need: Vec<Vec<f32>>) -> Vec<f32> {
    let cells = spans.iter().map(|r| r.iter().map(|n| m::SCell { span: (1, (*n).max(0) as usize), ..Default::default() }).collect()).collect();
    m::STable { rows, cells, ..Default::default() }.heights(|r, c| need.get(r).and_then(|l| l.get(c)).copied().unwrap_or(0.0))
}

#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct DeckShape {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub lines: Vec<DeckLine>,
    pub fill: Option<i32>,
    pub image: Option<DeckPicture>,
    pub center: bool,
    pub geom: String,
    pub anchor: i32,
    pub line: Option<i32>,
    pub table: Option<DeckTable>,
    pub chart: Option<DeckChart>,
    pub rotation: f32,
    pub look: Option<SlideShapeStyle>,
    pub key: Option<i32>,
    pub build: i32,
    pub effect: i32,
    pub flip_h: bool,
    pub flip_v: bool,
    pub adj: Vec<f32>,
    pub head: i32,
    pub tail: i32,
    pub line_w: f32,
    pub name: Option<String>,
    pub link: Option<String>,
    pub media: Option<DeckMedia>,
    pub alt_text: Option<String>,
    pub crop: Option<DeckCrop>,
    pub connector: Option<DeckConnector>,
    /// 0 to 1: how opaque the shape is drawn (a picture's transparency).
    pub opacity: f32,
    /// -1 not known (shrink to fit), 0 text runs over the box, 1 the file shrinks it (already in the sizes), 2 the box grows.
    pub text_fit: i32,
    /// Text insets in points: left, top, right, bottom; empty: the defaults.
    pub insets: Vec<f32>,
    /// Text wraps at the box's width; false: one line per paragraph.
    pub wrap: bool,
    /// How far the text is turned in its shape, clockwise in degrees.
    #[uniffi(default = 0.0)]
    pub text_turn: f32,
    /// The text as a block stands in the middle of the width (its lines keep their side).
    #[uniffi(default = false)]
    pub block_center: bool,
    /// An empty place of the layout, with the type of what it waits for ("title", "body", "pic", "tbl", ...). Only an editor
    /// shows it (see `DeckHandle.set_exact`).
    #[uniffi(default = None)]
    pub place: Option<String>,
    /// The words of the layout for the empty place; None: the usual ones of the app.
    #[uniffi(default = None)]
    pub prompt: Option<String>,
    /// The picture repeats over the shape.
    #[uniffi(default = None)]
    pub tile: Option<DeckTile>,
    /// How the colours of the picture change, one after the other (see `picture_recolor`).
    #[uniffi(default = [])]
    pub recolor: Vec<DeckRecolor>,
    /// The place of the text as shares of the shape (left, top, width, height), when it is not the shape's own; empty: its own.
    #[uniffi(default = [])]
    pub text_box: Vec<f32>,
}

/// One copy of a picture that repeats, in points: its size, and where the first copy starts from the corner or the middle that
/// `align` names (0 left or top, 1 middle, 2 right or bottom). Every second copy can be mirrored.
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct DeckTile {
    pub w: f32,
    pub h: f32,
    pub dx: f32,
    pub dy: f32,
    pub align_x: u8,
    pub align_y: u8,
    pub flip_x: bool,
    pub flip_y: bool,
}

#[derive(uniffi::Enum, Debug, Clone, PartialEq)]
pub enum DeckRecolor {
    Gray,
    /// Black and white, with the limit between them (0 to 1).
    BlackWhite { limit: f32 },
    /// More light and more contrast, -1 to 1 each.
    Light { bright: f32, contrast: f32 },
    /// Dark parts take the first colour and light ones the second.
    Duo { dark: i32, light: i32 },
    /// One colour becomes another.
    Swap { from: i32, to: i32 },
}

fn recolor_out(r: &m::Recolor) -> DeckRecolor {
    match *r {
        m::Recolor::Gray => DeckRecolor::Gray,
        m::Recolor::BlackWhite(limit) => DeckRecolor::BlackWhite { limit },
        m::Recolor::Light(bright, contrast) => DeckRecolor::Light { bright, contrast },
        m::Recolor::Duo(a, b) => DeckRecolor::Duo { dark: a as i32, light: b as i32 },
        m::Recolor::Swap(a, b) => DeckRecolor::Swap { from: a as i32, to: b as i32 },
    }
}
fn recolor_in(r: &DeckRecolor) -> m::Recolor {
    match *r {
        DeckRecolor::Gray => m::Recolor::Gray,
        DeckRecolor::BlackWhite { limit } => m::Recolor::BlackWhite(limit),
        DeckRecolor::Light { bright, contrast } => m::Recolor::Light(bright, contrast),
        DeckRecolor::Duo { dark, light } => m::Recolor::Duo(dark as u32, light as u32),
        DeckRecolor::Swap { from, to } => m::Recolor::Swap(from as u32, to as u32),
    }
}
fn tile_out(t: m::STile) -> DeckTile {
    DeckTile { w: t.w, h: t.h, dx: t.dx, dy: t.dy, align_x: t.align.0, align_y: t.align.1, flip_x: t.flip.0, flip_y: t.flip.1 }
}
fn tile_in(t: &DeckTile) -> m::STile {
    m::STile { w: t.w, h: t.h, dx: t.dx, dy: t.dy, align: (t.align_x, t.align_y), flip: (t.flip_x, t.flip_y) }
}

/// Changes the colours of the pixels of a picture (red, green, blue and alpha, one byte each, not multiplied).
#[uniffi::export]
pub fn picture_recolor(mut rgba: Vec<u8>, changes: Vec<DeckRecolor>) -> Vec<u8> {
    let changes: Vec<m::Recolor> = changes.iter().map(recolor_in).collect();
    for p in rgba.chunks_exact_mut(4) {
        let now = changes.iter().fold([p[0], p[1], p[2], p[3]], |v, c| c.on(v));
        p.copy_from_slice(&now);
    }
    rgba
}

#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct DeckObject {
    pub id: i32,
    pub kind: String,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub color: Option<i32>,
    pub aspect: f32,
    pub outline: Option<i32>,
    pub rotation: f32,
    pub from_file: bool,
    pub label: String,
    pub flip_h: bool,
    pub flip_v: bool,
    pub head: i32,
    pub tail: i32,
    pub link: Option<String>,
    pub media: Option<DeckMedia>,
    pub alt_text: Option<String>,
    pub crop: Option<DeckCrop>,
    pub connector: Option<DeckConnector>,
    /// The `DeckShape.key` of the shapes that this object is drawn as.
    #[uniffi(default = None)]
    pub key: Option<i32>,
}

#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct DeckSlide {
    pub shapes: Vec<DeckShape>,
    pub bg: Option<i32>,
    pub notes: String,
    pub transition: i32,
    pub hidden: bool,
    pub fx: Option<SlideTransition>,
    pub anims: Vec<SlideAnim>,
}

#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct SlideDeck {
    pub slides: Vec<DeckSlide>,
    pub w_pt: f32,
    pub h_pt: f32,
}

#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct DeckLineFmt {
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    pub underline: Option<bool>,
    pub size_pt: Option<f32>,
    pub color: Option<i32>,
    pub align: Option<i32>,
    pub font: Option<String>,
    pub list: Option<i32>,
    pub level: Option<i32>,
    pub spacing: Option<f32>,
}

/// What an editor can do (the `supports*` flags of the Kotlin `DeckDoc`).
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct DeckCaps {
    pub supports_objects: bool,
    pub edits_all_objects: bool,
    pub supports_rotation: bool,
    pub supports_builds: bool,
    pub has_slide_numbers: bool,
    pub supports_tables: bool,
    pub supports_links: bool,
    pub supports_charts: bool,
    pub supports_flip: bool,
    pub supports_groups: bool,
    pub supports_styles: bool,
    pub supports_media: bool,
    pub supports_connectors: bool,
    pub supports_chart_edit: bool,
    pub supports_layout_change: bool,
}

// ---------------------------------------------------------------------------------------------------------------- conversions

fn picture_out(p: m::Picture) -> DeckPicture {
    DeckPicture { bytes: p.bytes, width: p.width, height: p.height }
}
fn picture_in(p: &DeckPicture) -> m::Picture {
    m::Picture { bytes: p.bytes.clone(), width: p.width, height: p.height }
}
fn image_in(i: &DeckImage) -> m::ImageInput {
    m::ImageInput { bytes: i.bytes.clone(), ext: i.ext.clone(), w_px: i.w_px, h_px: i.h_px }
}
fn line_out(l: m::SLine) -> DeckLine {
    let runs = l
        .runs
        .iter()
        .map(|r| DeckRun {
            end: units(l.words(), r.end) as i32,
            size_pt: r.size_pt,
            bold: r.bold,
            italic: r.italic,
            underline: r.underline,
            color: r.color,
            font: r.font.clone(),
            caps: i32::from(r.caps),
            rise: i32::from(r.rise),
            strike: r.strike,
            letter_pt: r.letter_pt,
            back: r.back,
            link: r.link.clone(),
        })
        .collect();
    let para = l.para.as_deref().map(|p| DeckPara {
        margin: p.margin,
        indent: p.indent,
        end_margin: p.end_margin,
        rtl: p.rtl,
        line_pt: p.line_pt,
        even: p.even,
        justify: p.justify,
        mark_color: p.mark_color,
        mark_size: p.mark_size,
    });
    DeckLine {
        runs,
        para,
        list: l.list,
        at: i32::from(l.at),
        text: l.text,
        size_pt: l.size_pt,
        bold: l.bold,
        bullet: l.bullet,
        color: l.color,
        ref_id: l.ref_id,
        italic: l.italic,
        align: l.align,
        level: l.level,
        bullet_char: l.bullet_char,
        underline: l.underline,
        prefix: l.prefix,
        font: l.font,
        spacing: l.spacing,
        space_before: l.space_before,
        space_after: l.space_after,
    }
}
fn line_in(l: &DeckLine) -> m::SLine {
    let words = l.text.strip_prefix(&l.prefix).unwrap_or(&l.text);
    let runs = l
        .runs
        .iter()
        .map(|r| m::SRun {
            end: bytes(words, r.end.max(0) as usize),
            size_pt: r.size_pt,
            bold: r.bold,
            italic: r.italic,
            underline: r.underline,
            color: r.color,
            font: r.font.clone(),
            caps: r.caps.clamp(0, 2) as u8,
            rise: r.rise.clamp(-100, 100) as i8,
            strike: r.strike,
            letter_pt: r.letter_pt,
            back: r.back,
            link: r.link.clone(),
        })
        .collect();
    let para = l.para.as_ref().map(|p| {
        Box::new(m::SPara {
            margin: p.margin,
            indent: p.indent,
            end_margin: p.end_margin,
            rtl: p.rtl,
            line_pt: p.line_pt,
            even: p.even,
            justify: p.justify,
            mark_color: p.mark_color,
            mark_size: p.mark_size,
            ..Default::default()
        })
    });
    m::SLine {
        runs,
        para,
        list: l.list,
        at: l.at.clamp(0, i32::from(u16::MAX)) as u16,
        text: l.text.clone(),
        size_pt: l.size_pt,
        bold: l.bold,
        bullet: l.bullet,
        color: l.color,
        ref_id: l.ref_id,
        italic: l.italic,
        align: l.align,
        level: l.level,
        bullet_char: l.bullet_char.clone(),
        underline: l.underline,
        prefix: l.prefix.clone(),
        font: l.font.clone(),
        spacing: l.spacing,
        space_before: l.space_before,
        space_after: l.space_after,
        ..m::SLine::default()
    }
}
fn chart_out(c: m::SChart) -> DeckChart {
    DeckChart {
        art: Some(crate::chart_art::ChartArt::of(&c)),
        kind: c.kind,
        categories: c.categories,
        series: c.series.into_iter().map(|(name, values)| DeckSeries { name, values }).collect(),
        title: c.title,
    }
}
fn chart_in(c: &DeckChart) -> m::SChart {
    m::SChart {
        kind: c.kind,
        categories: c.categories.clone(),
        series: c.series.iter().map(|s| (s.name.clone(), s.values.clone())).collect(),
        title: c.title.clone(),
        look: None,
    }
}
fn media_out(v: m::SMedia) -> DeckMedia {
    DeckMedia { kind: v.kind, mime: v.mime, bytes: v.bytes, poster: v.poster.map(picture_out), name: v.name }
}
fn media_in(v: &DeckMedia) -> m::SMedia {
    m::SMedia {
        kind: v.kind,
        mime: v.mime.clone(),
        bytes: v.bytes.clone(),
        poster: v.poster.as_ref().map(picture_in),
        name: v.name.clone(),
    }
}
fn crop_out(c: m::SCrop) -> DeckCrop {
    DeckCrop { left: c.left, top: c.top, right: c.right, bottom: c.bottom }
}
fn crop_in(c: &DeckCrop) -> m::SCrop {
    m::SCrop { left: c.left, top: c.top, right: c.right, bottom: c.bottom }
}
fn connector_out(c: m::SConnector) -> DeckConnector {
    DeckConnector { start_id: c.start_id, start_side: c.start_side, end_id: c.end_id, end_side: c.end_side }
}
fn connector_in(c: &DeckConnector) -> m::SConnector {
    m::SConnector { start_id: c.start_id, start_side: c.start_side, end_id: c.end_id, end_side: c.end_side }
}

pub(crate) fn shape_out(s: m::SShape) -> DeckShape {
    DeckShape {
        x: s.x,
        y: s.y,
        w: s.w,
        h: s.h,
        lines: s.lines.into_iter().map(line_out).collect(),
        fill: s.fill,
        image: s.image.map(picture_out),
        center: s.center,
        geom: s.geom,
        anchor: s.anchor,
        line: s.line,
        table: s.table.map(|rows| DeckTable { rows, fills: s.table_fill.unwrap_or_default(), grid: s.grid.as_deref().map(grid_out) }),
        chart: s.chart.map(chart_out),
        rotation: s.rotation,
        look: s.look.map(style_out),
        key: s.key,
        build: s.build,
        effect: s.effect,
        flip_h: s.flip_h,
        flip_v: s.flip_v,
        adj: s.adj,
        head: s.head,
        tail: s.tail,
        line_w: s.line_w,
        name: s.name,
        link: s.link,
        media: s.media.map(media_out),
        alt_text: s.alt_text,
        crop: s.crop.map(crop_out),
        connector: s.connector.map(connector_out),
        opacity: s.opacity,
        text_fit: s.text_fit,
        insets: s.insets,
        wrap: s.wrap,
        text_turn: s.text_turn,
        block_center: s.block_center,
        place: s.place,
        prompt: s.prompt,
        tile: s.tile.map(tile_out),
        recolor: s.recolor.iter().map(recolor_out).collect(),
        text_box: s.text_box.map_or_else(Vec::new, |b| b.to_vec()),
    }
}
fn shape_in(s: &DeckShape) -> m::SShape {
    m::SShape {
        x: s.x,
        y: s.y,
        w: s.w,
        h: s.h,
        lines: s.lines.iter().map(line_in).collect(),
        fill: s.fill,
        image: s.image.as_ref().map(picture_in),
        center: s.center,
        geom: s.geom.clone(),
        anchor: s.anchor,
        line: s.line,
        table: s.table.as_ref().map(|t| t.rows.clone()),
        chart: s.chart.as_ref().map(chart_in),
        rotation: s.rotation,
        table_fill: s.table.as_ref().and_then(|t| if t.fills.is_empty() { None } else { Some(t.fills.clone()) }),
        look: s.look.as_ref().map(style_in),
        key: s.key,
        build: s.build,
        effect: s.effect,
        flip_h: s.flip_h,
        flip_v: s.flip_v,
        adj: s.adj.clone(),
        head: s.head,
        tail: s.tail,
        line_w: s.line_w,
        name: s.name.clone(),
        link: s.link.clone(),
        media: s.media.as_ref().map(media_in),
        alt_text: s.alt_text.clone(),
        crop: s.crop.as_ref().map(crop_in),
        connector: s.connector.as_ref().map(connector_in),
        opacity: s.opacity,
        text_fit: s.text_fit,
        insets: s.insets.clone(),
        wrap: s.wrap,
        text_turn: s.text_turn,
        block_center: s.block_center,
        place: s.place.clone(),
        prompt: s.prompt.clone(),
        tile: s.tile.as_ref().map(tile_in),
        recolor: s.recolor.iter().map(recolor_in).collect(),
        text_box: s.text_box.as_slice().try_into().ok(),
        ..Default::default()
    }
}

fn object_out(o: m::SObject) -> DeckObject {
    DeckObject {
        id: o.id,
        kind: o.kind,
        x: o.x,
        y: o.y,
        w: o.w,
        h: o.h,
        color: o.color,
        aspect: o.aspect,
        outline: o.outline,
        rotation: o.rotation,
        from_file: o.from_file,
        label: o.label,
        flip_h: o.flip_h,
        flip_v: o.flip_v,
        head: o.head,
        tail: o.tail,
        link: o.link,
        media: o.media.map(media_out),
        alt_text: o.alt_text,
        crop: o.crop.map(crop_out),
        connector: o.connector.map(connector_out),
        key: None,
    }
}

fn slide_out(s: m::SlideM) -> DeckSlide {
    DeckSlide {
        shapes: s.shapes.into_iter().map(shape_out).collect(),
        bg: s.bg,
        notes: s.notes,
        transition: s.transition,
        hidden: s.hidden,
        fx: s.fx.map(transition_out),
        anims: s.anims.into_iter().map(anim_out).collect(),
    }
}
fn fmt_in(f: DeckLineFmt) -> m::LineFmt {
    m::LineFmt {
        bold: f.bold,
        italic: f.italic,
        underline: f.underline,
        size_pt: f.size_pt,
        color: f.color,
        align: f.align,
        font: f.font,
        list: f.list,
        level: f.level,
        spacing: f.spacing,
    }
}
pub(crate) fn layouts_out(l: Vec<m::OwnLayout>) -> Vec<DeckLayout> {
    let place = |(kind, b): (String, [f32; 4])| DeckLayoutBox { kind, x: b[0], y: b[1], w: b[2], h: b[3] };
    l.into_iter().map(|l| DeckLayout { part: l.part, name: l.name, boxes: l.boxes.into_iter().map(place).collect() }).collect()
}

fn deck_out(d: m::Deck) -> SlideDeck {
    SlideDeck {
        slides: d.slides.into_iter().map(slide_out).collect(),
        w_pt: d.w_pt,
        h_pt: d.h_pt,
    }
}
fn deck_in(d: &SlideDeck) -> m::Deck {
    m::Deck {
        slides: d
            .slides
            .iter()
            .map(|s| m::SlideM {
                shapes: s.shapes.iter().map(shape_in).collect(),
                bg: s.bg,
                notes: s.notes.clone(),
                transition: s.transition,
                hidden: s.hidden,
                fx: s.fx.as_ref().map(transition_in),
                anims: s.anims.iter().map(anim_in).collect(),
            })
            .collect(),
        w_pt: d.w_pt,
        h_pt: d.h_pt,
    }
}

fn entries_in(entries: Vec<DeckEntry>) -> m::Entries {
    entries.into_iter().map(|e| (e.name, e.bytes)).collect()
}

// ---------------------------------------------------------------------------------------------------------------- whole decks

/// The parts of a slide package, read by the core when the app's own zip reader failed: a truncated file, no list of
/// parts at the end, stored parts with data descriptors. A password-protected file gets a message that says so.
#[uniffi::export]
pub fn deck_package_entries(data: Vec<u8>) -> Result<Vec<DeckEntry>, CoreError> {
    m::package_entries(&data)
        .map(|e| e.into_iter().map(|(name, bytes)| DeckEntry { name, bytes }).collect())
        .map_err(CoreError::new)
}

/// Reads a `.pptx` (or variant) package into a deck.
#[uniffi::export]
pub fn pptx_read(data: Vec<u8>) -> Result<SlideDeck, CoreError> {
    pptx::read(&data).map(deck_out).map_err(CoreError::new)
}

/// Writes a deck as a new `.pptx` package from scratch.
#[uniffi::export]
pub fn pptx_write_deck(deck: SlideDeck) -> Vec<u8> {
    pptx::write_deck(&places::without(deck_in(&deck)))
}

/// Reads an `.odp` package into a deck (flat `.fodp` is converted by the caller, as before).
#[uniffi::export]
pub fn odp_read(data: Vec<u8>) -> Result<SlideDeck, CoreError> {
    odp::read(&data).map(deck_out).map_err(CoreError::new)
}

/// Writes a deck as a new `.odp` package from scratch.
#[uniffi::export]
pub fn odp_write_deck(deck: SlideDeck) -> Vec<u8> {
    odp::write_deck(&places::without(deck_in(&deck)))
}

// ---------------------------------------------------------------------------------------------------------------- the editor

/// A deck at one moment, for undo (see `DeckHandle.keep`).
#[derive(uniffi::Object)]
pub struct DeckMoment(Mutex<m::Moment>);

impl DeckMoment {
    fn get(&self) -> std::sync::MutexGuard<'_, m::Moment> {
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

/// An opened slide package edited in place (`.pptx` or `.odp`): the Kotlin `DeckDoc`.
#[derive(uniffi::Object)]
pub struct DeckHandle {
    inner: Mutex<Box<dyn m::DeckEditor + Send>>,
}

impl DeckHandle {
    /// The editor behind the lock. A panic in an earlier call poisons the lock; UniFFI has already turned that panic
    /// into an exception for that one call, and the deck stays open: later calls go on with the same data instead of
    /// panicking again on the poisoned lock, so one bad action cannot wedge the whole deck.
    fn editor(&self) -> std::sync::MutexGuard<'_, Box<dyn m::DeckEditor + Send>> {
        self.inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

#[uniffi::export]
impl DeckHandle {
    /// Opens a `.pptx` package from its entries, in file order.
    #[uniffi::constructor]
    pub fn pptx(entries: Vec<DeckEntry>) -> Result<Arc<Self>, CoreError> {
        let doc = pptx::PptxDoc::try_new(entries_in(entries)).map_err(CoreError::new)?;
        Ok(Arc::new(DeckHandle { inner: Mutex::new(Box::new(doc)) }))
    }

    /// Opens an `.odp` package from its entries, in file order.
    #[uniffi::constructor]
    pub fn odp(entries: Vec<DeckEntry>) -> Result<Arc<Self>, CoreError> {
        let doc = odp::OdpDoc::try_new(entries_in(entries)).map_err(CoreError::new)?;
        Ok(Arc::new(DeckHandle { inner: Mutex::new(Box::new(doc)) }))
    }

    pub fn version(&self) -> i32 {
        self.editor().version()
    }
    pub fn changed(&self) -> bool {
        self.editor().changed()
    }
    pub fn caps(&self) -> DeckCaps {
        let c = self.editor().caps();
        DeckCaps {
            supports_objects: c.supports_objects,
            edits_all_objects: c.edits_all_objects,
            supports_rotation: c.supports_rotation,
            supports_builds: c.supports_builds,
            has_slide_numbers: c.has_slide_numbers,
            supports_tables: c.supports_tables,
            supports_links: c.supports_links,
            supports_charts: c.supports_charts,
            supports_flip: c.supports_flip,
            supports_groups: c.supports_groups,
            supports_styles: c.supports_styles,
            supports_media: c.supports_media,
            supports_connectors: c.supports_connectors,
            supports_chart_edit: c.supports_chart_edit,
            supports_layout_change: c.supports_layout_change,
        }
    }
    pub fn deck(&self) -> SlideDeck {
        deck_out(self.editor().deck())
    }
    pub fn set_text(&self, ref_id: i64, text: String) {
        self.editor().set_text(ref_id, &text)
    }
    pub fn move_slide(&self, i: i32, to: i32) {
        self.editor().move_slide(i, to)
    }
    pub fn delete(&self, i: i32) {
        self.editor().delete(i)
    }
    pub fn duplicate(&self, i: i32) {
        self.editor().duplicate(i)
    }
    pub fn write(&self) -> Vec<u8> {
        self.editor().write()
    }
    pub fn objects(&self, slide: i32) -> Vec<DeckObject> {
        let mut e = self.editor();
        let l = e.objects(slide);
        l.into_iter().map(|o| DeckObject { key: e.key_of(slide, o.id), ..object_out(o) }).collect()
    }
    pub fn add_picture(&self, slide: i32, img: DeckImage) -> bool {
        self.editor().add_picture(slide, &image_in(&img))
    }
    pub fn add_shape(&self, slide: i32, kind: String, color: i32) -> bool {
        self.editor().add_shape(slide, &kind, color)
    }
    pub fn update_object(&self, slide: i32, id: i32, x: f32, y: f32, w: f32, h: f32, color: Option<i32>) {
        self.editor().update_object(slide, id, x, y, w, h, color)
    }
    pub fn remove_object(&self, slide: i32, id: i32) {
        self.editor().remove_object(slide, id)
    }
    pub fn add_slide(&self, after: i32, layout: i32, texts: Vec<String>) -> bool {
        self.editor().add_slide(after, layout, &texts)
    }
    pub fn add_text_box(&self, slide: i32, text: String) -> bool {
        self.editor().add_text_box(slide, &text)
    }
    pub fn format_line(&self, ref_id: i64, f: DeckLineFmt) {
        self.editor().format_line(ref_id, &fmt_in(f))
    }
    /// For an editor: from now on `deck` and `slide` give each paragraph of a shape, also an empty one, and the empty places of
    /// the layout (`DeckShape.place`).
    pub fn set_exact(&self, on: bool) {
        self.editor().set_exact(on)
    }
    /// One slide of `deck`, without the work of reading the others.
    pub fn slide(&self, index: i32) -> Option<DeckSlide> {
        self.editor().slide(index).map(slide_out)
    }
    /// Opens the text of an object for typing: the place of its shape in the shapes of the slide. `x` and `y` are where the
    /// tap was (shares of the slide): a group has more than one text. None for an object that takes no text.
    pub fn open_text(&self, slide: i32, id: i32, x: Option<f32>, y: Option<f32>) -> Option<i32> {
        textbox::open(self.editor().as_mut(), slide, id, x.zip(y)).map(|k| k as i32)
    }
    /// One shape of `slide` with its lines, and without its picture and media: an app reads it after each letter.
    pub fn shape(&self, slide: i32, shape: i32) -> Option<DeckShape> {
        let s = self.editor().slide(slide)?.shapes.into_iter().nth(usize::try_from(shape).ok()?)?;
        Some(shape_out(m::SShape { image: None, media: None, ..s }))
    }
    /// The text of a shape as one text.
    pub fn shape_text(&self, slide: i32, shape: i32) -> DeckText {
        let (text, starts) = textbox::flat(&textbox::lines(self.editor().as_mut(), slide, shape.max(0) as usize));
        DeckText { starts: starts.iter().map(|s| units(&text, *s) as i32).collect(), text }
    }
    /// Gives a shape this text. `caret` is where the user is in it, and `was` where the user was before the change, in UTF-16
    /// units. Words that stay keep their look, and a new line is a new paragraph that looks like the one before. Enter in an
    /// empty list item ends the list, so read the text again after this.
    pub fn set_shape_text(&self, slide: i32, shape: i32, text: String, caret: i32, was: Option<i32>) -> bool {
        set_text_of(self.editor().as_mut(), slide, shape, &text, caret, was, None)
    }
    /// `set_shape_text`, and what an app shows after a letter: the shape without its picture, and the look at the caret. With a
    /// `cell` it is the text of that cell of the table.
    pub fn type_text(&self, slide: i32, shape: i32, text: String, caret: i32, was: Option<i32>, cell: Option<DeckCellAt>) -> Option<DeckTyped> {
        let mut e = self.editor();
        set_text_of(e.as_mut(), slide, shape, &text, caret, was, cell);
        let s = e.slide(slide)?.shapes.into_iter().nth(usize::try_from(shape).ok()?)?;
        let lines = textbox::lines_of(&s, at_in(cell));
        let (now, _) = textbox::flat(lines);
        let at = bytes(&now, caret.max(0) as usize);
        let look = textbox::look(lines, at, at).map(line_out);
        Some(DeckTyped { shape: shape_out(m::SShape { image: None, media: None, ..s }), look })
    }
    /// Puts `with` in the place of parts of the text of a shape: `from` and `to` are places in UTF-16 units, in order. The new
    /// words look as the words that go. Says how many parts it replaced.
    pub fn replace_text(&self, slide: i32, shape: i32, from: Vec<i32>, to: Vec<i32>, with: String) -> i32 {
        let Ok(shape) = usize::try_from(shape) else { return 0 };
        let mut e = self.editor();
        let (text, _) = textbox::flat(&textbox::lines(e.as_mut(), slide, shape));
        let at = |u: &i32| bytes(&text, (*u).max(0) as usize);
        let hits: Vec<(usize, usize)> = from.iter().map(at).zip(to.iter().map(at)).collect();
        textbox::replace(e.as_mut(), slide, shape, &hits, &with) as i32
    }
    /// Gives a part of the text of a shape a look, from one place to another in UTF-16 units. Alignment, lists, levels and line
    /// spacing are for whole paragraphs. With both places the same it is the word there.
    pub fn format_shape_text(&self, slide: i32, shape: i32, from: i32, to: i32, f: DeckLineFmt, cell: Option<DeckCellAt>) {
        let mut e = self.editor();
        let lines = lines_at(e.as_mut(), slide, shape, cell);
        let (text, _) = textbox::flat(&lines);
        let at = |u: i32| bytes(&text, u.max(0) as usize);
        textbox::format_lines(e.as_mut(), &lines, at(from), at(to), &fmt_in(f))
    }
    /// Opens a cell of the table that is a drawn shape, for typing. False when another cell covers it.
    pub fn open_cell(&self, slide: i32, shape: i32, cell: DeckCellAt) -> bool {
        textbox::open_cell(self.editor().as_mut(), slide, shape.max(0) as usize, cell.row.max(0) as usize, cell.col.max(0) as usize)
    }
    /// The cell of a table at a point, in points from its corner. `heights` are those of `slide_table_heights`.
    pub fn cell_at(&self, slide: i32, shape: i32, heights: Vec<f32>, x: f32, y: f32) -> Option<DeckCellAt> {
        let s = self.editor().slide(slide)?.shapes.into_iter().nth(usize::try_from(shape).ok()?)?;
        at_out(s.grid?.cell_at(&heights, x, y))
    }
    /// The next cell of a table that has a text of its own, or the one before. None at the ends.
    pub fn next_cell(&self, slide: i32, shape: i32, cell: DeckCellAt, forward: bool) -> Option<DeckCellAt> {
        let s = self.editor().slide(slide)?.shapes.into_iter().nth(usize::try_from(shape).ok()?)?;
        at_out(s.grid?.beside(cell.row.max(0) as usize, cell.col.max(0) as usize, forward))
    }
    /// The text of a shape went from one size to another (points, with the space around it): a box that grows with its text does
    /// so. False when nothing changed.
    pub fn fit_text(&self, slide: i32, shape: i32, was_w: f32, was_h: f32, w: f32, h: f32) -> bool {
        textbox::fit_box(self.editor().as_mut(), slide, shape.max(0) as usize, (was_w, was_h), (w, h))
    }
    /// Gives a table and its frame the heights that its rows have with their text, in points. False when nothing changed.
    pub fn fit_rows(&self, slide: i32, shape: i32, heights: Vec<f32>) -> bool {
        textbox::fit_rows(self.editor().as_mut(), slide, shape.max(0) as usize, &heights)
    }
    /// The look at a place of the text of a shape, or of a cell of its table, for the buttons of the app.
    pub fn look_at(&self, slide: i32, shape: i32, from: i32, to: i32, cell: Option<DeckCellAt>) -> Option<DeckLine> {
        let lines = lines_at(self.editor().as_mut(), slide, shape, cell);
        let (text, _) = textbox::flat(&lines);
        let at = |u: i32| bytes(&text, u.max(0) as usize);
        textbox::look(&lines, at(from), at(to)).map(line_out)
    }
    /// Puts the object `new` into the empty place `id` of the layout. Gives the id that the object has now, or None when it
    /// cannot go there.
    pub fn take_place(&self, slide: i32, id: i32, new: i32) -> Option<i32> {
        self.editor().take_place(slide, id, new)
    }
    /// The empty place of the layout that a new object goes into: `selected`, or with none the first one of the slide. `kind`
    /// is "pic", "tbl", "chart" or "media".
    pub fn place_for(&self, slide: i32, kind: String, selected: Option<i32>) -> Option<i32> {
        places::place_for(self.editor().as_mut(), slide, &kind, selected.as_slice())
    }
    /// Adds a picture into the place for it, else in the middle of the slide. Gives the id of the picture.
    pub fn put_picture(&self, slide: i32, img: DeckImage, selected: Option<i32>) -> Option<i32> {
        places::add(self.editor().as_mut(), slide, "pic", selected.as_slice(), |e| _ = e.add_picture(slide, &image_in(&img)))
    }
    /// Adds a table into the place for it, else in the middle of the slide. Gives the id of the table.
    pub fn put_table(&self, slide: i32, rows: i32, cols: i32, selected: Option<i32>) -> Option<i32> {
        places::add(self.editor().as_mut(), slide, "tbl", selected.as_slice(), |e| _ = e.add_table(slide, rows, cols))
    }
    /// Adds a chart into the place for it, else in the middle of the slide. Gives the id of the chart.
    pub fn put_chart(&self, slide: i32, kind: i32, categories: Vec<String>, series: Vec<DeckSeries>, title: String, selected: Option<i32>) -> Option<i32> {
        let series: Vec<(String, Vec<f64>)> = series.into_iter().map(|s| (s.name, s.values)).collect();
        places::add(self.editor().as_mut(), slide, "chart", selected.as_slice(), |e| _ = e.add_chart(slide, kind, &categories, &series, &title))
    }
    /// The deck as it is now, for undo. Parts that did not change since `last` are shared with it.
    pub fn keep(&self, last: Option<Arc<DeckMoment>>) -> Arc<DeckMoment> {
        let last = last.as_ref().map(|l| l.get());
        Arc::new(DeckMoment(Mutex::new(m::Moment::of(self.editor().as_mut(), last.as_deref()))))
    }
    /// Makes the deck what it was at that moment.
    pub fn go_back(&self, to: Arc<DeckMoment>) {
        let e = to.get().editor();
        *self.editor() = e;
    }
    /// The slide layouts of the file itself.
    pub fn own_layouts(&self) -> Vec<DeckLayout> {
        layouts_out(self.editor().own_layouts())
    }
    /// Adds a slide with a layout of the file after slide `after`.
    pub fn add_slide_of(&self, after: i32, part: String) -> bool {
        self.editor().add_slide_of(after, &part)
    }
    /// The layout of the file for a new slide after slide `after` when nobody picks one; None: use one of Voffice.
    pub fn layout_for_next(&self, after: i32) -> Option<String> {
        self.editor().layout_for_next(after)
    }
    /// Gives a slide another layout of the file.
    pub fn set_layout_of(&self, slide: i32, part: String) -> bool {
        self.editor().set_layout_of(slide, &part)
    }
    pub fn set_background(&self, slide: i32, color: Option<i32>) {
        self.editor().set_background(slide, color)
    }
    pub fn set_notes(&self, slide: i32, text: String) {
        self.editor().set_notes(slide, &text)
    }
    /// The comments on a slide, each with its answers after it.
    pub fn comments(&self, slide: i32) -> Vec<DeckComment> {
        self.editor().comments(slide).into_iter().map(comment_out).collect()
    }
    /// Adds a comment (empty `id`) or changes the text, the place and the state of one. Gives its id; None: nothing is changed.
    pub fn put_comment(&self, slide: i32, comment: DeckComment) -> Option<String> {
        self.editor().put_comment(slide, &comment_in(comment))
    }
    /// Removes a comment with its answers.
    pub fn remove_comment(&self, slide: i32, id: String) -> bool {
        self.editor().remove_comment(slide, &id)
    }
    /// `package`, the same deck in the other format (`odp`: an .odp file), with the comments of this one.
    pub fn with_comments(&self, package: Vec<u8>, odp: bool) -> Vec<u8> {
        documents_core::slides::comments::carry(self.editor().as_ref(), package, odp)
    }
    /// Whether the file can say that a comment on this slide is done.
    pub fn comment_states(&self, slide: i32) -> bool {
        self.editor().comment_states(slide)
    }
    pub fn reorder_object(&self, slide: i32, id: i32, forward: bool) {
        self.editor().reorder_object(slide, id, forward)
    }
    pub fn duplicate_object(&self, slide: i32, id: i32) -> Option<i32> {
        self.editor().duplicate_object(slide, id)
    }
    pub fn set_fill(&self, slide: i32, id: i32, color: Option<i32>) {
        self.editor().set_fill(slide, id, color)
    }
    pub fn set_outline(&self, slide: i32, id: i32, color: Option<i32>, width_pt: f32) {
        self.editor().set_outline(slide, id, color, width_pt)
    }
    pub fn set_rotation(&self, slide: i32, id: i32, degrees: f32) {
        self.editor().set_rotation(slide, id, degrees)
    }
    pub fn set_transition(&self, slide: i32, kind: i32) {
        self.editor().set_transition(slide, kind)
    }
    pub fn set_builds(&self, slide: i32, keys: Vec<i32>, effects: Vec<i32>) {
        self.editor().set_builds(slide, &keys, &effects)
    }
    pub fn set_transition_fx(&self, slide: i32, t: SlideTransition) {
        self.editor().set_transition_fx(slide, &transition_in(&t))
    }
    pub fn set_anims(&self, slide: i32, anims: Vec<SlideAnim>) {
        let anims: Vec<_> = anims.iter().map(anim_in).collect();
        self.editor().set_anims(slide, &anims)
    }
    pub fn set_hidden(&self, slide: i32, hidden: bool) {
        self.editor().set_hidden(slide, hidden)
    }
    pub fn set_slide_numbers(&self, on: bool) {
        self.editor().set_slide_numbers(on)
    }
    pub fn add_table(&self, slide: i32, rows: i32, cols: i32) -> Option<i32> {
        self.editor().add_table(slide, rows, cols)
    }
    pub fn table_cells(&self, slide: i32, id: i32) -> Option<Vec<Vec<String>>> {
        self.editor().table_cells(slide, id)
    }
    pub fn set_table(&self, slide: i32, id: i32, cells: Vec<Vec<String>>) -> bool {
        self.editor().set_table(slide, id, &cells)
    }
    pub fn table_has_merged_cells(&self, slide: i32, id: i32) -> bool {
        self.editor().table_has_merged_cells(slide, id)
    }
    pub fn link_of(&self, slide: i32, id: i32) -> Option<String> {
        self.editor().link_of(slide, id)
    }
    pub fn set_link(&self, slide: i32, id: i32, url: Option<String>) {
        self.editor().set_link(slide, id, url.as_deref())
    }
    pub fn add_chart(&self, slide: i32, kind: i32, categories: Vec<String>, series: Vec<DeckSeries>, title: String) -> Option<i32> {
        let series: Vec<(String, Vec<f64>)> = series.into_iter().map(|s| (s.name, s.values)).collect();
        self.editor().add_chart(slide, kind, &categories, &series, &title)
    }
    pub fn add_line(&self, slide: i32, kind: String, color: i32, head: i32, tail: i32) -> Option<i32> {
        self.editor().add_line(slide, &kind, color, head, tail)
    }
    pub fn set_line_ends(&self, slide: i32, id: i32, head: i32, tail: i32) {
        self.editor().set_line_ends(slide, id, head, tail)
    }
    pub fn flip_object(&self, slide: i32, id: i32, horizontal: bool) {
        self.editor().flip_object(slide, id, horizontal)
    }
    pub fn order_objects(&self, slide: i32, ids: Vec<i32>, how: i32) {
        self.editor().order_objects(slide, &ids, how)
    }
    pub fn group_objects(&self, slide: i32, ids: Vec<i32>) -> Option<i32> {
        self.editor().group_objects(slide, &ids)
    }
    pub fn ungroup_object(&self, slide: i32, id: i32) -> Vec<i32> {
        self.editor().ungroup_object(slide, id)
    }
    pub fn shape_style(&self, slide: i32, id: i32) -> Option<SlideShapeStyle> {
        self.editor().shape_style(slide, id).map(style_out)
    }
    pub fn set_shape_style(&self, slide: i32, id: i32, style: SlideShapeStyle) {
        self.editor().set_shape_style(slide, id, &style_in(&style))
    }
    pub fn set_background_fill(&self, slide: i32, fill: Option<SlideFill>) {
        let fill = fill.as_ref().map(fill_in);
        self.editor().set_background_fill(slide, fill.as_ref())
    }
    pub fn set_background_picture(&self, slide: i32, img: DeckImage) -> bool {
        self.editor().set_background_picture(slide, &image_in(&img))
    }
    pub fn apply_background_to_all(&self, from: i32) {
        self.editor().apply_background_to_all(from)
    }
    pub fn theme(&self) -> Option<SlideTheme> {
        self.editor().theme().map(theme_out)
    }
    pub fn apply_theme(&self, theme: SlideTheme) {
        self.editor().apply_theme(&theme_in(&theme))
    }
    pub fn set_slide_size(&self, w_pt: f32, h_pt: f32, fit: i32) {
        self.editor().set_slide_size(w_pt, h_pt, fit)
    }
    pub fn add_media(&self, slide: i32, bytes: Vec<u8>, mime: String, kind: i32, poster: Option<DeckImage>, name: String) -> Option<i32> {
        let poster = poster.as_ref().map(image_in);
        self.editor().add_media(slide, &bytes, &mime, kind, poster.as_ref(), &name)
    }
    pub fn media_of(&self, slide: i32, id: i32) -> Option<DeckMedia> {
        self.editor().media_of(slide, id).map(media_out)
    }
    pub fn connect_shapes(&self, slide: i32, start_id: i32, end_id: i32, start_side: i32, end_side: i32, color: i32, kind: String) -> Option<i32> {
        self.editor().connect_shapes(slide, start_id, end_id, start_side, end_side, color, &kind)
    }
    pub fn connector_of(&self, slide: i32, id: i32) -> Option<DeckConnector> {
        self.editor().connector_of(slide, id).map(connector_out)
    }
    pub fn set_connector_ends(&self, slide: i32, id: i32, start_id: Option<i32>, start_side: i32, end_id: Option<i32>, end_side: i32) -> bool {
        self.editor().set_connector_ends(slide, id, start_id, start_side, end_id, end_side)
    }
    pub fn alt_text_of(&self, slide: i32, id: i32) -> Option<String> {
        self.editor().alt_text_of(slide, id)
    }
    pub fn set_alt_text(&self, slide: i32, id: i32, text: Option<String>) {
        self.editor().set_alt_text(slide, id, text.as_deref())
    }
    pub fn crop_of(&self, slide: i32, id: i32) -> Option<DeckCrop> {
        self.editor().crop_of(slide, id).map(crop_out)
    }
    pub fn set_crop(&self, slide: i32, id: i32, crop: Option<DeckCrop>) -> bool {
        self.editor().set_crop(slide, id, crop.as_ref().map(crop_in))
    }
    pub fn replace_picture(&self, slide: i32, id: i32, img: DeckImage) -> bool {
        self.editor().replace_picture(slide, id, &image_in(&img))
    }
    pub fn chart_of(&self, slide: i32, id: i32) -> Option<DeckChart> {
        self.editor().chart_of(slide, id).map(chart_out)
    }
    pub fn update_chart(&self, slide: i32, id: i32, categories: Vec<String>, series: Vec<DeckSeries>, title: String) -> bool {
        let series: Vec<(String, Vec<f64>)> = series.into_iter().map(|s| (s.name, s.values)).collect();
        self.editor().update_chart(slide, id, &categories, &series, &title)
    }
    pub fn change_layout(&self, slide: i32, layout: i32) -> bool {
        self.editor().change_layout(slide, layout)
    }
    pub fn merge_table_cells(&self, slide: i32, id: i32, r1: i32, c1: i32, r2: i32, c2: i32) -> bool {
        self.editor().merge_table_cells(slide, id, r1, c1, r2, c2)
    }
    pub fn split_table_cell(&self, slide: i32, id: i32, row: i32, col: i32) -> bool {
        self.editor().split_table_cell(slide, id, row, col)
    }
    pub fn table_style_of(&self, slide: i32, id: i32) -> Option<String> {
        self.editor().table_style_of(slide, id)
    }
    pub fn set_table_style(&self, slide: i32, id: i32, style: String) -> bool {
        self.editor().set_table_style(slide, id, &style)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_that_repeats_goes_out_and_comes_back() {
        let s = m::SShape {
            tile: Some(m::STile { w: 6.0, h: 7.0, dx: 1.0, dy: 2.0, align: (1, 2), flip: (true, false) }),
            recolor: vec![m::Recolor::Gray, m::Recolor::Duo(0xFF00_0001, 0xFFFF_FFFE), m::Recolor::Light(0.1, -0.2), m::Recolor::BlackWhite(0.5), m::Recolor::Swap(0xFF01_0203, 0)],
            text_box: Some([0.1, 0.2, 0.3, 0.4]),
            ..Default::default()
        };
        assert_eq!(shape_in(&shape_out(s.clone())), s);
        // Red becomes black for the limit, and a colour that goes away takes its alpha with it.
        assert_eq!(picture_recolor(vec![255, 0, 0, 200, 9, 9], vec![DeckRecolor::BlackWhite { limit: 0.5 }]), [0, 0, 0, 200, 9, 9]);
        assert_eq!(picture_recolor(vec![1, 2, 3, 255], vec![DeckRecolor::Swap { from: 0xFF01_0203_u32 as i32, to: 0x00FF_FFFF }]), [255, 255, 255, 0]);
    }

    #[test]
    fn a_cell_opens_and_its_table_comes_with_sizes_and_lines() {
        let deck = m::Deck { slides: vec![m::SlideM::default()], ..Default::default() };
        let h = DeckHandle::pptx(m::read_entries(&pptx::write_deck(&deck)).unwrap().into_iter().map(|(name, bytes)| DeckEntry { name, bytes }).collect()).unwrap();
        h.set_exact(true);
        h.put_table(0, 2, 2, None).unwrap();
        let find = || h.deck().slides[0].shapes.iter().position(|s| s.table.is_some()).unwrap() as i32;
        let k = find();
        let c = DeckCellAt { row: 1, col: 0 };
        assert!(h.open_cell(0, k, c));
        let t = h.type_text(0, k, "Ab\nc".into(), 4, Some(3), Some(c)).unwrap();
        let g = t.shape.table.unwrap().grid.unwrap();
        assert_eq!((g.cols.len(), g.rows.len(), g.cells[1][0].lines.len()), (2, 2, 2));
        assert!(g.cells[0][0].fill.is_some() && g.cells[0][0].edges.len() == 4);
        h.format_shape_text(0, k, 0, 2, DeckLineFmt { bold: Some(true), italic: None, underline: None, size_pt: None, color: None, align: None, font: None, list: None, level: None, spacing: None }, Some(c));
        assert!(h.look_at(0, k, 1, 1, Some(c)).unwrap().bold && !h.look_at(0, k, 4, 4, Some(c)).unwrap().bold);
        assert_eq!(h.next_cell(0, k, c, true), Some(DeckCellAt { row: 1, col: 1 }));
        assert_eq!(h.cell_at(0, k, g.rows.clone(), 1.0, g.rows[0] + 1.0), Some(c));
        assert_eq!(slide_table_heights(vec![10.0, 10.0], vec![vec![1, 2], vec![1, 0]], vec![vec![5.0, 50.0], vec![12.0, 0.0]]), [10.0, 40.0]);
        assert!(h.fit_rows(0, k, vec![g.rows[0], g.rows[1] + 20.0]));
    }

    #[test]
    fn a_kept_deck_comes_back_and_an_object_knows_its_shape() {
        let line = m::SLine::new("Before", 18.0);
        let shape = m::SShape { x: 0.1, y: 0.1, w: 0.5, h: 0.2, lines: vec![line], ..Default::default() };
        let deck = m::Deck { slides: vec![m::SlideM { shapes: vec![shape], ..Default::default() }], ..Default::default() };
        let open = |odf: bool| {
            let e = m::read_entries(&if odf { odp::write_deck(&deck) } else { pptx::write_deck(&deck) }).unwrap();
            let e = e.into_iter().map(|(name, bytes)| DeckEntry { name, bytes }).collect();
            if odf { DeckHandle::odp(e) } else { DeckHandle::pptx(e) }.unwrap()
        };
        for odf in [false, true] {
            let h = open(odf);
            h.set_exact(true);
            let o = h.objects(0).into_iter().next().unwrap();
            let k = h.slide(0).unwrap().shapes.iter().position(|s| s.key == o.key).unwrap() as i32;
            assert_eq!(h.open_text(0, o.id, None, None), Some(k));
            let first = h.keep(None);
            assert!(h.set_shape_text(0, k, "Before\nand after".into(), 16, Some(6)));
            let then = h.keep(Some(first.clone()));
            assert!(first.get().shares(&then.get()), "parts are kept twice");
            h.go_back(first);
            assert_eq!(h.shape_text(0, k).text, "Before");
            h.go_back(then);
            assert_eq!(h.shape_text(0, k).starts, [0, 7]);
            let t = h.type_text(0, k, "Before\nand after!".into(), 17, Some(16), None).unwrap();
            assert_eq!(t.shape.lines.last().unwrap().text, "and after!");
            let look = |l: Option<DeckLine>| l.map(|l| DeckLine { ref_id: None, ..l });
            assert_eq!(look(t.look), look(h.look_at(0, k, 17, 17, None)));
        }
    }

    /// An editor whose `set_text` panics, the way a codec fault would.
    struct Faulty(i32, Vec<(String, Vec<u8>)>);
    impl m::DeckEditor for Faulty {
        fn version(&self) -> i32 {
            self.0
        }
        fn changed(&self) -> bool {
            false
        }
        fn deck(&mut self) -> m::Deck {
            m::Deck::default()
        }
        fn set_text(&mut self, _ref_id: i64, _text: &str) {
            self.0 += 1;
            panic!("fault in an edit");
        }
        fn move_slide(&mut self, _i: i32, _to: i32) {}
        fn delete(&mut self, _i: i32) {}
        fn duplicate(&mut self, _i: i32) {}
        fn write(&mut self) -> Vec<u8> {
            vec![1, 2, 3]
        }
        fn parts(&mut self) -> &mut Vec<(String, Vec<u8>)> {
            &mut self.1
        }
        fn copy(&self) -> Box<dyn m::DeckEditor + Send> {
            Box::new(Faulty(self.0, self.1.clone()))
        }
    }

    #[test]
    fn one_panic_does_not_wedge_the_deck() {
        let h = DeckHandle { inner: Mutex::new(Box::new(Faulty(1, Vec::new()))) };
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| h.set_text(1, "x".into())));
        assert!(r.is_err(), "the fault reaches the caller (UniFFI makes it an exception)");
        assert!(h.inner.is_poisoned());
        // Later calls still work on the same deck.
        assert_eq!(h.version(), 2);
        assert_eq!(h.write(), vec![1, 2, 3]);
    }
}

/// Where a tap on a linked shape or on linked words goes in a show.
#[derive(uniffi::Enum, Debug, Clone, PartialEq)]
pub enum DeckGo {
    Slide { index: i32 },
    /// The show ends.
    End,
    /// Out of the file: to a page of the web or a mail address.
    Outside,
    /// The file has no such place.
    Nowhere,
}

/// `link`: that of a shape or of a part of a line. `at`: the slide that shows, `before`: the one before it, `hidden`: for each slide
/// whether the show leaves it out.
#[uniffi::export]
pub fn deck_go(link: String, at: i32, before: Option<i32>, hidden: Vec<bool>) -> DeckGo {
    use documents_core::slides::click::Jump;
    let Some(j) = Jump::of(&link) else { return if link.trim().is_empty() || link.trim().starts_with('#') { DeckGo::Nowhere } else { DeckGo::Outside } };
    match j.to(at.max(0) as usize, before.and_then(|b| b.try_into().ok()), &hidden) {
        Some(i) => DeckGo::Slide { index: i as i32 },
        None => DeckGo::End,
    }
}

#[cfg(test)]
mod go_tests {
    use super::*;

    #[test]
    fn a_link_goes_to_a_slide_or_out_of_the_file() {
        let go = |l: &str, at, before| deck_go(l.into(), at, before, vec![false, true, false]);
        assert_eq!((go("#next", 0, None), go("#2", 0, None), go("#back", 2, Some(0))), (DeckGo::Slide { index: 2 }, DeckGo::Slide { index: 1 }, DeckGo::Slide { index: 0 }));
        assert_eq!((go("#next", 2, None), go("https://example.org", 0, None), go("#Somewhere", 0, None), go(" ", 0, None)), (DeckGo::End, DeckGo::Outside, DeckGo::Nowhere, DeckGo::Nowhere));
    }

    #[test]
    fn comments_go_over_and_come_back() {
        let deck = m::Deck { slides: vec![m::SlideM::default(); 2], ..Default::default() };
        let h = DeckHandle::pptx(m::read_entries(&pptx::write_deck(&deck)).unwrap().into_iter().map(|(name, bytes)| DeckEntry { name, bytes }).collect()).unwrap();
        let c = DeckComment { id: String::new(), parent: String::new(), author: "Asha".into(), initials: String::new(), date: "2027-01-02T08:00:00".into(), text: "Hi".into(), x: None, y: None, done: false };
        let id = h.put_comment(1, c.clone()).unwrap();
        h.put_comment(1, DeckComment { parent: id.clone(), text: "Yes".into(), ..c }).unwrap();
        let odp = h.with_comments(odp::write_deck(&deck), true);
        let b = odp::OdpDoc::new(m::read_entries(&odp).unwrap());
        let of = |all: Vec<SlideComment>| all.into_iter().map(|c| (c.text, c.parent.is_empty())).collect::<Vec<_>>();
        assert_eq!(of(m::DeckEditor::comments(&b, 1)), [("Hi".to_string(), true), ("Yes".to_string(), false)]);
        assert!(h.remove_comment(1, id) && h.comments(1).is_empty() && !h.comment_states(1));
    }
}
