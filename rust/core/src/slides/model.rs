//! The deck model and the in-place editor contract, mirroring the Kotlin `Deck` / `SlideM` / `SShape` / `SLine` /
//! `SObject` model and the `DeckDoc` interface (`shared/.../office/Pptx.kt`, `PptxPart2.kt`). The `.pptx` editor is
//! [`super::pptx::PptxDoc`], the `.odp` one [`super::odp::OdpDoc`]; both edit the original package in place so
//! masters, layouts, themes, notes and untouched parts survive a save.
//!
//! Positions and sizes are fractions of the slide; colours are ARGB `i32` (the Kotlin `Int`); a line's `ref_id`
//! names its paragraph inside the editor (the Kotlin `SLine.ref` node) so text edits land in the right place.

use super::fx::{Anim, Transition};
use super::style::{Fill, Line as Edge, ShapeStyle};
use super::theme::Theme;
use std::collections::BTreeMap;
use std::io::{Cursor, Read, Write};
use std::sync::Arc;

/// Package entries in file order (the Kotlin `LinkedHashMap<String, ByteArray>`).
pub type Entries = Vec<(String, Vec<u8>)>;

/// An encoded picture (PNG/JPEG/GIF/BMP/WebP) and its pixel size, as the Kotlin `Picture`.
#[derive(Debug, Clone, PartialEq)]
pub struct Picture {
    pub bytes: Vec<u8>,
    pub width: i32,
    pub height: i32,
}

impl Picture {
    /// Null for pictures without a readable header (SVG, TIFF...), which are not drawn. An EMF or WMF picture gives
    /// the largest bitmap inside it (see [super::metafile]).
    pub fn of(bytes: Vec<u8>) -> Option<Picture> {
        let bytes = crate::metafile::portable(bytes);
        match crate::office_logic::picture_size(&bytes) {
            Some((width, height)) => Some(Picture { bytes, width, height }),
            None => {
                let inner = super::metafile::embedded_bitmap(&bytes)?;
                let (width, height) = crate::office_logic::picture_size(&inner)?;
                Some(Picture { bytes: inner, width, height })
            }
        }
    }
}

/// A picture handed in for insertion (the Kotlin `ImageBlock` fields the codecs use).
#[derive(Debug, Clone, PartialEq)]
pub struct ImageInput {
    pub bytes: Vec<u8>,
    pub ext: String,
    pub w_px: i32,
    pub h_px: i32,
}

/// A part of a line with its own look, when a line has more than one.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SRun {
    /// Where the part ends: a byte of [`SLine::words`]. It starts where the part before it ends.
    pub end: usize,
    pub size_pt: f32,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub color: Option<i32>,
    pub font: Option<String>,
    /// 0 as written, 1 small capitals, 2 capitals.
    pub caps: u8,
    /// How far the part is raised (above 0) or lowered (below 0), in percent of its size.
    pub rise: i8,
    pub strike: bool,
    /// More space between the letters, in points.
    pub letter_pt: f32,
    /// The colour behind the letters.
    pub back: Option<i32>,
    /// Where a click on the words goes (see [`super::click`]).
    pub link: Option<String>,
}

impl SRun {
    /// Whether the part has a look that the fields of an [`SLine`] cannot say.
    pub fn special(&self) -> bool {
        self.caps != 0 || self.rise != 0 || self.strike || self.letter_pt != 0.0 || self.back.is_some() || self.link.is_some()
    }
}

/// The marks and measures of a paragraph as its file says them.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SPara {
    /// Space at the start side of the text in points, and how much further in (above 0) or out the first line starts. A mark
    /// stands at the start of the first line.
    pub margin: f32,
    pub indent: f32,
    /// Space at the end side in points.
    pub end_margin: f32,
    /// The paragraph runs from right to left.
    pub rtl: bool,
    /// The height of each line in points; 0: from the font and [`SLine::spacing`].
    pub line_pt: f32,
    /// The lines are 1.2 times as high as their letters, whatever the font says, as PowerPoint has them.
    pub even: bool,
    /// Font and colour of the mark or number; None: as the text.
    pub mark_font: Option<String>,
    pub mark_color: Option<i32>,
    /// Size of the mark: above 0 a share of the text, below 0 points, 0 as the text.
    pub mark_size: f32,
    /// The picture that stands as the mark.
    pub mark_pic: Option<Arc<Picture>>,
    /// The words reach both sides of the column.
    pub justify: bool,
    /// Tab stops: place in points and kind (0 left, 1 centre, 2 right, 3 decimal).
    pub tabs: Vec<(f32, u8)>,
    /// The distance of the other tab stops in points; 0: not known.
    pub tab_step: f32,
}

impl SPara {
    /// Whether all measures are numbers that can be drawn.
    fn sane(&self) -> bool {
        [self.margin, self.indent, self.end_margin, self.line_pt, self.mark_size, self.tab_step].iter().chain(self.tabs.iter().map(|t| &t.0)).all(|v| v.is_finite())
    }
}

/// An object on the clipboard, with all that it needs from its package.
#[derive(Debug, Clone)]
pub struct ObjClip {
    pub(super) odp: bool,
    pub(super) node: crate::xml::Node,
    /// For .pptx: (id, type, target, external) of the relationships that the object names.
    pub(super) rels: Vec<(String, String, String, bool)>,
    /// (name, bytes, content type)
    pub(super) parts: Vec<(String, Vec<u8>, String)>,
    /// For .odp: the automatic styles that the object names.
    pub(super) styles: Vec<crate::xml::Node>,
}

/// A paragraph for [`DeckEditor::set_paras`].
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ParaEdit {
    /// The paragraph of the text as it was that gives the look (list, alignment, letters).
    pub from: usize,
    /// The words, without a list number; "\n" is a line break inside the paragraph.
    pub text: String,
}

/// A slide layout that a file has itself.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct OwnLayout {
    /// The part of the file, which names it.
    pub part: String,
    /// The name that a person sees, for example "Title and Content".
    pub name: String,
    /// Its places as shares of the slide (left, top, width, height), each with its type (see [`SShape::place`]), for a small
    /// picture of it.
    pub boxes: Vec<(String, [f32; 4])>,
}

/// One paragraph of slide text (the Kotlin `SLine`).
#[derive(Debug, Clone, PartialEq)]
pub struct SLine {
    pub text: String,
    pub size_pt: f32,
    pub bold: bool,
    pub bullet: bool,
    pub color: Option<i32>,
    /// The paragraph inside the editor this line edits; None for master/layout artwork.
    pub ref_id: Option<i64>,
    pub italic: bool,
    /// -1 follow the shape, 0 left, 1 centre, 2 right.
    pub align: i32,
    pub level: i32,
    pub bullet_char: String,
    pub underline: bool,
    /// A list number drawn before the text ("1. "): part of `text` for drawing, not of the editable words.
    pub prefix: String,
    pub font: Option<String>,
    pub spacing: f32,
    /// Space before and after the paragraph in points (a:spcBef / a:spcAft); -1: the file does not say.
    pub space_before: f32,
    pub space_after: f32,
    /// The parts of the line when it has more than one look; empty: all of it looks like the fields above.
    pub runs: Vec<SRun>,
    /// 0 no list, 1 bullets, 2 numbers. An empty list item has a kind here but shows no bullet or number.
    pub list: i32,
    /// The measures of the file. None: the app places the line by its level.
    pub para: Option<Box<SPara>>,
    /// Which paragraph of its text this is, in the file, with the empty ones counted: `Anim::paras` names it.
    pub at: u16,
}

impl Default for SLine {
    fn default() -> Self {
        SLine {
            text: String::new(),
            size_pt: 18.0,
            bold: false,
            bullet: false,
            color: None,
            ref_id: None,
            italic: false,
            align: -1,
            level: 0,
            bullet_char: "•".into(),
            underline: false,
            prefix: String::new(),
            font: None,
            spacing: 1.0,
            space_before: -1.0,
            space_after: -1.0,
            runs: Vec::new(),
            list: 0,
            para: None,
            at: 0,
        }
    }
}

impl SLine {
    pub fn new(text: impl Into<String>, size_pt: f32) -> SLine {
        SLine { text: text.into(), size_pt, ..Default::default() }
    }
    /// The words themselves, without a list number.
    pub fn words(&self) -> &str {
        self.text.strip_prefix(&self.prefix).unwrap_or(&self.text)
    }
    /// The words cut where the look changes, for a writer. A line break is a part of its own ("\n").
    pub fn parts(&self) -> Vec<(&str, SRun)> {
        let words = self.words();
        let whole = [SRun { end: words.len(), size_pt: self.size_pt, bold: self.bold, italic: self.italic, underline: self.underline, color: self.color, font: self.font.clone(), ..Default::default() }];
        let mut out = Vec::new();
        let mut at = 0;
        for r in if self.runs.is_empty() { &whole[..] } else { &self.runs[..] } {
            let Some(mut t) = words.get(at..r.end.min(words.len())) else { continue };
            at = r.end;
            while let Some(k) = t.find('\n') {
                out.extend((k > 0).then(|| (&t[..k], r.clone())));
                out.push((&t[k..=k], r.clone()));
                t = &t[k + 1..];
            }
            out.extend((!t.is_empty()).then(|| (t, r.clone())));
        }
        out
    }
    pub fn numbered(&self) -> bool {
        !self.prefix.is_empty()
    }
}

/// A chart drawn from the values cached in the file. `kind`: 0 column, 1 bar, 2 line, 3 pie.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SChart {
    pub kind: i32,
    pub categories: Vec<String>,
    pub series: Vec<(String, Vec<f64>)>,
    pub title: String,
    /// How the chart looks in the file. None: a chart of the app, with the usual look.
    pub look: Option<std::sync::Arc<crate::plot::Plot>>,
}

/// Embedded audio/video (the Kotlin `SMedia`; `kind` 0 audio, 1 video).
#[derive(Debug, Clone, PartialEq)]
pub struct SMedia {
    pub kind: i32,
    pub mime: String,
    pub bytes: Vec<u8>,
    pub poster: Option<Picture>,
    pub name: String,
}

/// Picture crop fractions per side.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct SCrop {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl SCrop {
    pub fn is_empty(&self) -> bool {
        self.left == 0.0 && self.top == 0.0 && self.right == 0.0 && self.bottom == 0.0
    }
}

/// What a connector is attached to (sides 0 top, 1 right, 2 bottom, 3 left).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SConnector {
    pub start_id: Option<i32>,
    pub start_side: i32,
    pub end_id: Option<i32>,
    pub end_side: i32,
}

impl Default for SConnector {
    fn default() -> Self {
        SConnector { start_id: None, start_side: 1, end_id: None, end_side: 3 }
    }
}

/// A shape on a slide, in fractions of the slide (the Kotlin `SShape`).
#[derive(Debug, Clone, PartialEq)]
pub struct SShape {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub lines: Vec<SLine>,
    pub fill: Option<i32>,
    pub image: Option<Picture>,
    pub center: bool,
    pub geom: String,
    /// -1 top (middle when `center`), 0 top, 1 middle, 2 bottom.
    pub anchor: i32,
    pub line: Option<i32>,
    pub table: Option<Vec<Vec<String>>>,
    pub chart: Option<SChart>,
    pub rotation: f32,
    pub table_fill: Option<Vec<Vec<Option<i32>>>>,
    pub look: Option<ShapeStyle>,
    /// Which shape of the slide this is, for builds/animations (None: master/layout artwork).
    pub key: Option<i32>,
    /// The click on which it appears when presenting; 0 = shown from the start.
    pub build: i32,
    /// How it comes in on its click (the Kotlin `Effects` ids).
    pub effect: i32,
    pub flip_h: bool,
    pub flip_v: bool,
    /// The preset's adjust values in file order (1/100000 units); empty: the defaults.
    pub adj: Vec<f32>,
    /// Line ends: 0 none, 1 triangle, 2 stealth, 3 diamond, 4 oval, 5 arrow.
    pub head: i32,
    pub tail: i32,
    /// Outline width in points (0: the default hairline).
    pub line_w: f32,
    pub name: Option<String>,
    /// Where a click goes (see [`super::click`]).
    pub link: Option<String>,
    pub media: Option<SMedia>,
    pub alt_text: Option<String>,
    pub crop: Option<SCrop>,
    pub connector: Option<SConnector>,
    /// How opaque the shape is drawn, 0 to 1 (a picture's a:alphaModFix; 1 for everything else).
    pub opacity: f32,
    /// How text that does not fit is handled: -1 not known (the app shrinks it to fit), 0 it runs over the box (PowerPoint's
    /// default and "do not autofit"), 1 the file shrinks it (normAutofit, already in the sizes), 2 the box grows (spAutoFit).
    pub text_fit: i32,
    /// Space between the box and its text in points, left, top, right, bottom (bodyPr lIns...); empty: the defaults.
    pub insets: Vec<f32>,
    /// Text wraps at the box's width (bodyPr wrap="square"); false: one line per paragraph (wrap="none").
    pub wrap: bool,
    /// How far the text is turned in its shape, clockwise in degrees (vertical text is 90 or 270).
    pub text_turn: f32,
    /// Columns of the text and the space between them in points; 0 or 1: one column.
    pub columns: (i32, f32),
    /// The place of the text as shares of the shape (left, top, width, height), when it is not the shape's own.
    pub text_box: Option<[f32; 4]>,
    /// The picture repeats over the shape.
    pub tile: Option<STile>,
    /// How the colours of the picture change.
    pub recolor: Vec<Recolor>,
    /// The table with its sizes, cells and lines, as it is drawn; `table` has the plain words.
    pub grid: Option<Arc<STable>>,
    /// The text as a block stands in the middle of the width (its lines keep their side).
    pub block_center: bool,
    /// An empty place of the layout that waits for something: the `type` of the placeholder as the file writes it ("title",
    /// "ctrTitle", "subTitle", "body", "obj", "pic", "tbl", "chart", "dgm", "media", "clipArt", "dt", "ftr", "sldNum"). None as
    /// soon as it holds words or a picture. Only an editor gets it (`DeckEditor::set_exact`), and it is never part of a show,
    /// a picture of the slide, a PDF or a print.
    pub place: Option<String>,
    /// The words that the layout shows in the empty place, when it has some of its own. None: the app shows its usual ones.
    pub prompt: Option<String>,
}

impl SShape {
    /// For an app that cannot repeat a picture: a pattern becomes the colour that it has from far away.
    pub fn plain_pattern(&mut self) {
        let small = |p: &Picture| p.width == 8 && p.height == 8 && p.bytes.len() == 54 + 192;
        let Some(p) = self.image.as_ref().filter(|p| self.tile.is_some() && small(p)) else { return };
        let mean = |i: usize| (p.bytes[54..].iter().skip(i).step_by(3).map(|v| u32::from(*v)).sum::<u32>() + 32) / 64;
        self.fill = Some((0xFF00_0000 | mean(2) << 16 | mean(1) << 8 | mean(0)) as i32);
        self.image = None;
        self.tile = None;
    }
}

/// A picture that repeats.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct STile {
    /// Size of one copy in points.
    pub w: f32,
    pub h: f32,
    /// Where the first copy starts, in points from the corner or the middle that `align` names (0 left or top, 1 middle,
    /// 2 right or bottom, for each direction).
    pub dx: f32,
    pub dy: f32,
    pub align: (u8, u8),
    /// Every second copy is mirrored, left to right and top to bottom.
    pub flip: (bool, bool),
}

/// A change of the colours of a picture, in the order of the file.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Recolor {
    Gray,
    /// Black and white, with the limit between them (0 to 1).
    BlackWhite(f32),
    /// More light and more contrast, -1 to 1 each.
    Light(f32, f32),
    /// Dark parts take the first colour and light ones the second.
    Duo(u32, u32),
    /// One colour becomes another.
    Swap(u32, u32),
}

impl Recolor {
    /// Changes one pixel: red, green, blue, alpha (not multiplied).
    pub fn on(&self, p: [u8; 4]) -> [u8; 4] {
        let f = p.map(|v| f32::from(v) / 255.0);
        let gray = 0.2126 * f[0] + 0.7152 * f[1] + 0.0722 * f[2];
        let put = |r: f32, g: f32, b: f32| [r, g, b, f[3]].map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8);
        let parts = |c: u32| [16, 8, 0].map(|s| ((c >> s) & 255) as f32 / 255.0);
        match *self {
            Recolor::Gray => put(gray, gray, gray),
            Recolor::BlackWhite(at) => {
                let v = f32::from(gray >= at);
                put(v, v, v)
            }
            Recolor::Light(bright, contrast) => {
                let k = if contrast >= 0.0 { 1.0 / (1.0 - contrast.min(0.99)) } else { 1.0 + contrast.max(-1.0) };
                let go = |v: f32| (v - 0.5) * k + 0.5 + bright;
                put(go(f[0]), go(f[1]), go(f[2]))
            }
            Recolor::Duo(dark, light) => {
                let (d, l) = (parts(dark), parts(light));
                let go = |i: usize| d[i] + (l[i] - d[i]) * gray;
                put(go(0), go(1), go(2))
            }
            Recolor::Swap(from, to) => {
                let c = parts(from);
                if (0..3).all(|i| (c[i] - f[i]).abs() < 0.03) {
                    let t = parts(to);
                    [t[0], t[1], t[2], ((to >> 24) & 255) as f32 / 255.0 * f[3]].map(|v| (v * 255.0).round() as u8)
                } else {
                    p
                }
            }
        }
    }
}

/// A table of a slide as its file says it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct STable {
    /// Widths of the columns and least heights of the rows, in points.
    pub cols: Vec<f32>,
    pub rows: Vec<f32>,
    /// The cells of each row, one for each column.
    pub cells: Vec<Vec<SCell>>,
    /// The columns run from right to left.
    pub rtl: bool,
    /// The fill behind all cells.
    pub back: Option<Fill>,
}

/// A cell of an [`STable`].
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SCell {
    pub lines: Vec<SLine>,
    pub fill: Option<Fill>,
    pub image: Option<Picture>,
    /// Lines at the left, right, top and bottom; None: no line.
    pub edges: [Option<Edge>; 4],
    /// Space between the lines and the text: left, top, right, bottom, in points.
    pub insets: [f32; 4],
    /// 0 top, 1 middle, 2 bottom.
    pub anchor: i32,
    pub text_turn: f32,
    /// Columns and rows that the cell covers. A covered cell has (0, 0).
    pub span: (usize, usize),
}

impl Default for SShape {
    fn default() -> Self {
        SShape {
            x: 0.0,
            y: 0.0,
            w: 0.0,
            h: 0.0,
            lines: Vec::new(),
            fill: None,
            image: None,
            center: false,
            geom: "rect".into(),
            anchor: -1,
            line: None,
            table: None,
            chart: None,
            rotation: 0.0,
            table_fill: None,
            look: None,
            key: None,
            build: 0,
            effect: 0,
            flip_h: false,
            flip_v: false,
            adj: Vec::new(),
            head: 0,
            tail: 0,
            line_w: 0.0,
            name: None,
            link: None,
            media: None,
            alt_text: None,
            crop: None,
            connector: None,
            opacity: 1.0,
            text_fit: -1,
            insets: Vec::new(),
            wrap: true,
            text_turn: 0.0,
            columns: (0, 0.0),
            text_box: None,
            tile: None,
            recolor: Vec::new(),
            grid: None,
            block_center: false,
            place: None,
            prompt: None,
        }
    }
}

/// A selectable object of a slide (the Kotlin `SObject`).
#[derive(Debug, Clone, PartialEq)]
pub struct SObject {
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
    pub media: Option<SMedia>,
    pub alt_text: Option<String>,
    pub crop: Option<SCrop>,
    pub connector: Option<SConnector>,
}

/// A slide as drawn (the Kotlin `SlideM`).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SlideM {
    pub shapes: Vec<SShape>,
    pub bg: Option<i32>,
    pub notes: String,
    /// The transition kind into this slide (the Kotlin `Transitions` ids).
    pub transition: i32,
    pub hidden: bool,
    /// The whole transition when the file's could be read.
    pub fx: Option<Transition>,
    /// Every animation of the slide, in sequence order; keys are `SShape.key`s.
    pub anims: Vec<Anim>,
}

/// A whole deck (the Kotlin `Deck`); slide size in points.
#[derive(Debug, Clone, PartialEq)]
pub struct Deck {
    pub slides: Vec<SlideM>,
    pub w_pt: f32,
    pub h_pt: f32,
}

impl Default for Deck {
    fn default() -> Self {
        Deck { slides: Vec::new(), w_pt: 960.0, h_pt: 540.0 }
    }
}

/// A change to a line of slide text: each `Some` field is set (the Kotlin `LineFmt`).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct LineFmt {
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    pub underline: Option<bool>,
    pub size_pt: Option<f32>,
    pub color: Option<i32>,
    pub align: Option<i32>,
    pub font: Option<String>,
    /// List kind: 0 none, 1 bullet, 2 number.
    pub list: Option<i32>,
    pub level: Option<i32>,
    pub spacing: Option<f32>,
}

/// What an editor can do (the `supports*` / `editsAllObjects` flags of the Kotlin `DeckDoc`).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Caps {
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

/// A package at one moment, for undo. Parts that did not change since another moment are shared with it.
pub struct Moment {
    light: Box<dyn DeckEditor + Send>,
    parts: Vec<(String, Arc<Vec<u8>>)>,
}

impl Moment {
    pub fn of(e: &mut dyn DeckEditor, last: Option<&Moment>) -> Moment {
        let all: Entries = std::mem::take(e.parts());
        let light = e.copy();
        let last = last.map(|m| &m.parts);
        let parts = all
            .iter()
            .enumerate()
            .map(|(i, (n, b))| {
                let same = last.and_then(|l| l.get(i).filter(|p| p.0 == *n).or_else(|| l.iter().find(|p| p.0 == *n))).filter(|p| *p.1 == *b);
                (n.clone(), same.map_or_else(|| Arc::new(b.clone()), |p| p.1.clone()))
            })
            .collect();
        *e.parts() = all;
        Moment { light, parts }
    }

    /// Whether the two hold a part of the file only once.
    pub fn shares(&self, other: &Moment) -> bool {
        self.parts.iter().any(|a| other.parts.iter().any(|b| Arc::ptr_eq(&a.1, &b.1)))
    }

    /// The editor as it was.
    pub fn editor(&self) -> Box<dyn DeckEditor + Send> {
        let mut e = self.light.copy();
        *e.parts() = self.parts.iter().map(|(n, b)| (n.clone(), b.as_ref().clone())).collect();
        e
    }
}

/// The in-place slide editor contract: the Kotlin `DeckDoc`, method for method. Defaults match the interface
/// defaults (unsupported operations do nothing / return false / None).
pub trait DeckEditor {
    fn version(&self) -> i32;
    fn changed(&self) -> bool;
    fn caps(&self) -> Caps {
        Caps::default()
    }
    fn deck(&mut self) -> Deck;
    fn set_text(&mut self, ref_id: i64, text: &str);
    fn move_slide(&mut self, i: i32, to: i32);
    fn delete(&mut self, i: i32);
    fn duplicate(&mut self, i: i32);
    fn write(&mut self) -> Vec<u8>;

    fn objects(&mut self, _slide: i32) -> Vec<SObject> {
        Vec::new()
    }
    fn add_picture(&mut self, _slide: i32, _img: &ImageInput) -> bool {
        false
    }
    fn add_shape(&mut self, _slide: i32, _kind: &str, _color: i32) -> bool {
        false
    }
    fn update_object(&mut self, _slide: i32, _id: i32, _x: f32, _y: f32, _w: f32, _h: f32, _color: Option<i32>) {}
    fn remove_object(&mut self, _slide: i32, _id: i32) {}
    fn add_slide(&mut self, _after: i32, _layout: i32, _texts: &[String]) -> bool {
        false
    }
    fn add_text_box(&mut self, _slide: i32, _text: &str) -> bool {
        false
    }
    fn format_line(&mut self, _ref_id: i64, _f: &LineFmt) {}
    fn set_background(&mut self, _slide: i32, _color: Option<i32>) {}
    fn set_notes(&mut self, _slide: i32, _text: &str) {}
    fn slide_count(&self) -> usize {
        0
    }
    /// The comments on a slide, each with its answers after it.
    fn comments(&self, _slide: i32) -> Vec<super::comments::SlideComment> {
        Vec::new()
    }
    /// Adds a comment (no `id`), or changes the text, the place and the state of one. Gives its id. None: it cannot be.
    fn put_comment(&mut self, _slide: i32, _c: &super::comments::SlideComment) -> Option<String> {
        None
    }
    /// Removes a comment with its answers.
    fn remove_comment(&mut self, _slide: i32, _id: &str) -> bool {
        false
    }
    /// Whether the file can say that a comment on this slide is done.
    fn comment_states(&self, _slide: i32) -> bool {
        false
    }
    fn reorder_object(&mut self, _slide: i32, _id: i32, _forward: bool) {}
    fn duplicate_object(&mut self, _slide: i32, _id: i32) -> Option<i32> {
        None
    }
    fn set_fill(&mut self, _slide: i32, _id: i32, _color: Option<i32>) {}
    fn set_outline(&mut self, _slide: i32, _id: i32, _color: Option<i32>, _width_pt: f32) {}
    fn set_rotation(&mut self, _slide: i32, _id: i32, _degrees: f32) {}
    fn set_transition(&mut self, _slide: i32, _kind: i32) {}
    fn set_builds(&mut self, _slide: i32, _keys: &[i32], _effects: &[i32]) {}
    fn set_transition_fx(&mut self, slide: i32, t: &Transition) {
        let kind = t.kind.id() as i32;
        self.set_transition(slide, if (0..=5).contains(&kind) { kind } else { 0 });
    }
    fn set_anims(&mut self, slide: i32, anims: &[Anim]) {
        let e: Vec<&Anim> = anims.iter().filter(|a| a.class == super::fx::EffectClass::Entrance).collect();
        let keys: Vec<i32> = e.iter().map(|a| a.key as i32).collect();
        let effects: Vec<i32> = e.iter().map(|a| a.effect as i32).collect();
        self.set_builds(slide, &keys, &effects);
    }
    fn set_hidden(&mut self, _slide: i32, _hidden: bool) {}
    fn set_slide_numbers(&mut self, _on: bool) {}
    fn add_table(&mut self, _slide: i32, _rows: i32, _cols: i32) -> Option<i32> {
        None
    }
    fn table_cells(&mut self, _slide: i32, _id: i32) -> Option<Vec<Vec<String>>> {
        None
    }
    fn set_table(&mut self, _slide: i32, _id: i32, _cells: &[Vec<String>]) -> bool {
        false
    }
    fn table_has_merged_cells(&mut self, _slide: i32, _id: i32) -> bool {
        false
    }
    fn link_of(&mut self, _slide: i32, _id: i32) -> Option<String> {
        None
    }
    fn set_link(&mut self, _slide: i32, _id: i32, _url: Option<&str>) {}
    fn add_chart(&mut self, _slide: i32, _kind: i32, _categories: &[String], _series: &[(String, Vec<f64>)], _title: &str) -> Option<i32> {
        None
    }
    fn add_line(&mut self, _slide: i32, _kind: &str, _color: i32, _head: i32, _tail: i32) -> Option<i32> {
        None
    }
    fn set_line_ends(&mut self, _slide: i32, _id: i32, _head: i32, _tail: i32) {}
    fn flip_object(&mut self, _slide: i32, _id: i32, _horizontal: bool) {}
    fn order_objects(&mut self, _slide: i32, _ids: &[i32], _how: i32) {}
    fn group_objects(&mut self, _slide: i32, _ids: &[i32]) -> Option<i32> {
        None
    }
    fn ungroup_object(&mut self, _slide: i32, _id: i32) -> Vec<i32> {
        Vec::new()
    }
    fn shape_style(&mut self, _slide: i32, _id: i32) -> Option<ShapeStyle> {
        None
    }
    fn set_shape_style(&mut self, _slide: i32, _id: i32, _style: &ShapeStyle) {}
    fn set_background_fill(&mut self, slide: i32, fill: Option<&Fill>) {
        self.set_background(slide, fill.and_then(fill_color));
    }
    fn set_background_picture(&mut self, _slide: i32, _img: &ImageInput) -> bool {
        false
    }
    fn apply_background_to_all(&mut self, from: i32) {
        let deck = self.deck();
        let bg = deck.slides.get(from as usize).and_then(|s| s.bg);
        for i in 0..deck.slides.len() {
            self.set_background(i as i32, bg);
        }
    }
    fn theme(&mut self) -> Option<Theme> {
        None
    }
    fn apply_theme(&mut self, _theme: &Theme) {}
    fn set_slide_size(&mut self, _w_pt: f32, _h_pt: f32, _fit: i32) {}
    fn add_media(&mut self, _slide: i32, _bytes: &[u8], _mime: &str, _kind: i32, _poster: Option<&ImageInput>, _name: &str) -> Option<i32> {
        None
    }
    fn media_of(&mut self, _slide: i32, _id: i32) -> Option<SMedia> {
        None
    }
    fn connect_shapes(&mut self, _slide: i32, _start_id: i32, _end_id: i32, _start_side: i32, _end_side: i32, _color: i32, _kind: &str) -> Option<i32> {
        None
    }
    fn connector_of(&mut self, _slide: i32, _id: i32) -> Option<SConnector> {
        None
    }
    fn set_connector_ends(&mut self, _slide: i32, _id: i32, _start_id: Option<i32>, _start_side: i32, _end_id: Option<i32>, _end_side: i32) -> bool {
        false
    }
    fn alt_text_of(&mut self, _slide: i32, _id: i32) -> Option<String> {
        None
    }
    fn set_alt_text(&mut self, _slide: i32, _id: i32, _text: Option<&str>) {}
    fn crop_of(&mut self, _slide: i32, _id: i32) -> Option<SCrop> {
        None
    }
    fn set_crop(&mut self, _slide: i32, _id: i32, _crop: Option<SCrop>) -> bool {
        false
    }
    fn replace_picture(&mut self, _slide: i32, _id: i32, _img: &ImageInput) -> bool {
        false
    }
    fn chart_of(&mut self, _slide: i32, _id: i32) -> Option<SChart> {
        None
    }
    fn update_chart(&mut self, _slide: i32, _id: i32, _categories: &[String], _series: &[(String, Vec<f64>)], _title: &str) -> bool {
        false
    }
    fn change_layout(&mut self, _slide: i32, _layout: i32) -> bool {
        false
    }
    fn merge_table_cells(&mut self, _slide: i32, _id: i32, _r1: i32, _c1: i32, _r2: i32, _c2: i32) -> bool {
        false
    }
    fn split_table_cell(&mut self, _slide: i32, _id: i32, _row: i32, _col: i32) -> bool {
        false
    }
    fn table_style_of(&mut self, _slide: i32, _id: i32) -> Option<String> {
        None
    }
    fn set_table_style(&mut self, _slide: i32, _id: i32, _style: &str) -> bool {
        false
    }

    // For an app that edits text on the slide itself.

    /// The `SShape::key` of the object with this id: which drawn shape it is.
    fn key_of(&mut self, _slide: i32, id: i32) -> Option<i32> {
        Some(id)
    }
    /// From now on `deck` gives every paragraph of a shape, also empty ones and with the spaces at its ends, so that a
    /// line of a shape is a paragraph of the file. Without this, empty paragraphs are left out.
    fn set_exact(&mut self, _on: bool) {}
    /// One slide of `deck`, without the work of reading the others.
    fn slide(&mut self, i: i32) -> Option<SlideM> {
        self.deck().slides.into_iter().nth(usize::try_from(i).ok()?)
    }
    /// Gives a shape these paragraphs. `ref_id` is that of any line of the shape. Words that stay keep their look.
    fn set_paras(&mut self, _ref_id: i64, _paras: &[ParaEdit]) -> bool {
        false
    }
    /// The look of a part of a paragraph (bytes of its words).
    fn format_text(&mut self, _ref_id: i64, _from: usize, _to: usize, _f: &LineFmt) {}
    /// Makes a place for text in a shape that has none, so that `set_paras` works on it.
    fn ensure_text(&mut self, _slide: i32, _id: i32) -> bool {
        false
    }
    /// Makes a place for text in a cell of a table, so that `set_paras` works on it: the lines of the cell have names
    /// (`SLine::ref_id`) then. False for a cell that another one covers, and for one that is not there.
    fn open_cell(&mut self, _slide: i32, _id: i32, _row: usize, _col: usize) -> bool {
        false
    }
    /// Says how high the rows of a table are with their text (points), so that the table and its frame have that size in the
    /// file. A row does not become lower. False when nothing changed.
    fn fit_rows(&mut self, _slide: i32, _id: i32, _heights: &[f32]) -> bool {
        false
    }
    /// Puts the object `new` into the empty place `id` of the layout: it takes the box, the drawing order and the role of the
    /// place, and the place is gone. A picture is cropped to fill the box, as PowerPoint does it, or it is as large as fits.
    /// Gives the id that the object has now, or None when `id` is no empty place or `new` cannot go there.
    fn take_place(&mut self, slide: i32, id: i32, new: i32) -> Option<i32> {
        let key = self.key_of(slide, id);
        let k = {
            let s = self.slide(slide)?;
            s.shapes.iter().any(|s| s.key.is_some() && s.key == key && s.place.is_some()).then_some(())?;
            let d = self.size();
            d.0 / d.1.max(1.0)
        };
        let l = self.objects(slide);
        let (b, o) = (l.iter().find(|o| o.id == id)?, l.iter().find(|o| o.id == new)?);
        let (w, h) = if matches!(o.kind.as_str(), "table" | "chart") { (b.w, if o.kind == "table" { o.h.min(b.h) } else { b.h }) } else { let w = b.w.min(b.h / k * o.aspect); (w, w * k / o.aspect.max(0.001)) };
        self.update_object(slide, new, b.x + (b.w - w) / 2.0, b.y + if o.kind == "table" { 0.0 } else { (b.h - h) / 2.0 }, w, h, None);
        // The words that wait in the place are gone with it.
        self.remove_object(slide, id);
        Some(new)
    }
    /// Width and height of a slide in points.
    fn size(&self) -> (f32, f32) {
        (960.0, 540.0)
    }
    /// The layouts of the file itself, in the order of its masters. Empty for a kind of file that has none to offer.
    fn own_layouts(&mut self) -> Vec<OwnLayout> {
        Vec::new()
    }
    /// Adds a slide with a layout of the file after slide `after`: its places are there and empty, and a footer goes on as on
    /// the slide before. `part` is that of an [`OwnLayout`].
    fn add_slide_of(&mut self, _after: i32, _part: &str) -> bool {
        false
    }
    /// The layout of the file for a new slide after slide `after` when nobody picks one: the layout of that slide, but after a
    /// cover the first one with a title and a text.
    fn layout_for_next(&mut self, _after: i32) -> Option<String> {
        None
    }
    /// Gives a slide another layout of the file. What a person put on the slide stays, and it moves to the places of the new
    /// layout that are for the same.
    fn set_layout_of(&mut self, _slide: i32, _part: &str) -> bool {
        false
    }
    /// An object with its pictures, charts and styles, for the clipboard.
    fn copy_object(&mut self, _slide: i32, _id: i32) -> Option<ObjClip> {
        None
    }
    /// Puts a copied object on a slide, also one from another presentation of the same kind. Gives its new id.
    fn paste_object(&mut self, _slide: i32, _clip: &ObjClip) -> Option<i32> {
        None
    }
    /// The parts of the package, for a history that shares the parts that did not change.
    fn parts(&mut self) -> &mut Entries;
    /// A copy of the editor. Undo keeps copies whose parts were taken out.
    fn copy(&self) -> Box<dyn DeckEditor + Send>;
}

/// The colour that stands for a fill where only one can be shown (the Kotlin `SlideLook.colorOf`).
pub fn fill_color(f: &Fill) -> Option<i32> {
    match f {
        Fill::Solid(c) => Some(*c as i32),
        Fill::Linear { stops, .. } | Fill::Radial { stops, .. } => stops.first().map(|s| s.1 as i32),
        _ => None,
    }
}

/// Entrance effect ids and their preset mappings (the Kotlin `Effects`).
pub mod effects {
    pub const FADE: i32 = 0;
    pub const APPEAR: i32 = 1;
    pub const FLY_IN: i32 = 2;
    pub const ZOOM: i32 = 3;
    pub const WIPE: i32 = 4;

    pub fn from_pptx(id: Option<i32>) -> i32 {
        match id {
            Some(1) => APPEAR,
            Some(2) | Some(42) | Some(47) => FLY_IN,
            Some(21) | Some(23) | Some(53) => ZOOM,
            Some(22) => WIPE,
            _ => FADE,
        }
    }
    pub fn from_odf(id: Option<&str>) -> i32 {
        match id.map(|s| s.strip_prefix("ooo-entrance-").unwrap_or(s)) {
            Some("appear") => APPEAR,
            Some("fly-in") | Some("fly-in-slow") | Some("ascend") | Some("rise-up") => FLY_IN,
            Some("zoom") | Some("grow-and-turn") | Some("fade-in-and-zoom") => ZOOM,
            Some("wipe") | Some("venetian-blinds") => WIPE,
            _ => FADE,
        }
    }
}

/// Embedded-media helpers (the Kotlin `SlideMedia`).
pub mod media {
    pub const AUDIO: i32 = 0;
    pub const VIDEO: i32 = 1;

    pub fn ext_of(mime: &str, name: &str) -> String {
        let from_name = name.rsplit('.').next().filter(|_| name.contains('.')).map(|s| s.to_lowercase())
            .filter(|s| (2..=5).contains(&s.len()) && s.chars().all(|c| c.is_alphanumeric()));
        match mime.to_lowercase().split(';').next().unwrap_or("").trim() {
            "video/mp4" => "mp4".into(),
            "video/quicktime" => "mov".into(),
            "video/x-msvideo" => "avi".into(),
            "video/x-ms-wmv" => "wmv".into(),
            "video/webm" => "webm".into(),
            "video/mpeg" => "mpg".into(),
            "video/3gpp" => "3gp".into(),
            "video/x-matroska" => "mkv".into(),
            "audio/mpeg" => "mp3".into(),
            "audio/mp4" | "audio/x-m4a" => "m4a".into(),
            "audio/wav" | "audio/x-wav" => "wav".into(),
            "audio/ogg" => "ogg".into(),
            "audio/aac" => "aac".into(),
            "audio/flac" => "flac".into(),
            "audio/x-ms-wma" => "wma".into(),
            _ => from_name.unwrap_or_else(|| {
                let s: String = mime.split('/').nth(1).unwrap_or("bin").to_lowercase().chars().filter(|c| c.is_alphanumeric()).take(5).collect();
                if s.is_empty() { "bin".into() } else { s }
            }),
        }
    }
    pub fn mime_of(ext: &str, kind: i32) -> String {
        match ext.to_lowercase().as_str() {
            "mp4" | "m4v" => "video/mp4",
            "mov" => "video/quicktime",
            "avi" => "video/x-msvideo",
            "wmv" => "video/x-ms-wmv",
            "webm" => "video/webm",
            "mpg" | "mpeg" => "video/mpeg",
            "3gp" => "video/3gpp",
            "mkv" => "video/x-matroska",
            "mp3" => "audio/mpeg",
            "m4a" => "audio/mp4",
            "wav" => "audio/wav",
            "ogg" | "oga" => "audio/ogg",
            "aac" => "audio/aac",
            "flac" => "audio/flac",
            "wma" => "audio/x-ms-wma",
            _ => if kind == AUDIO { "audio/mpeg" } else { "video/mp4" },
        }
        .into()
    }
    pub fn kind_of(mime: &str, ext: &str) -> i32 {
        if mime.starts_with("audio/") || ["mp3", "m4a", "wav", "ogg", "oga", "aac", "flac", "wma"].contains(&ext.to_lowercase().as_str()) {
            AUDIO
        } else {
            VIDEO
        }
    }
    /// A 1x1 dark PNG drawn for media inserted without a poster picture.
    pub fn placeholder_poster() -> Vec<u8> {
        // iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==
        vec![
            0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52, 0x00, 0x00, 0x00, 0x01,
            0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4, 0x89, 0x00, 0x00, 0x00, 0x0A, 0x49, 0x44,
            0x41, 0x54, 0x78, 0x9C, 0x63, 0x60, 0x60, 0x60, 0x00, 0x00, 0x00, 0x04, 0x00, 0x01, 0xF6, 0x17, 0x8F, 0x60, 0x00,
            0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
        ]
    }
}

/// Connector geometry (the Kotlin `SlideConnectors`); sides 0 top, 1 right, 2 bottom, 3 left.
pub mod connectors {
    use super::super::arrange::{connector_route, Point, Rect, Side};

    pub fn site_of(side: i32) -> i32 {
        match side {
            0 => 0,
            3 => 1,
            2 => 2,
            _ => 3,
        }
    }
    pub fn side_of(site: i32) -> i32 {
        match site {
            0 => 0,
            1 => 3,
            2 => 2,
            _ => 1,
        }
    }
    pub fn anchor(b: [f32; 4], side: i32) -> (f32, f32) {
        match side {
            0 => (b[0] + b[2] / 2.0, b[1]),
            2 => (b[0] + b[2] / 2.0, b[1] + b[3]),
            3 => (b[0], b[1] + b[3] / 2.0),
            _ => (b[0] + b[2], b[1] + b[3] / 2.0),
        }
    }
    pub fn route(from: [f32; 4], from_side: i32, to: [f32; 4], to_side: i32) -> Vec<(f32, f32)> {
        let pts: Vec<Point> = connector_route(
            Rect::new(from[0], from[1], from[2], from[3]),
            Side::from_id(from_side.clamp(0, 3) as u8),
            0.5,
            Rect::new(to[0], to[1], to[2], to[3]),
            Side::from_id(to_side.clamp(0, 3) as u8),
            0.5,
            0.03,
        );
        if pts.is_empty() {
            vec![anchor(from, from_side), anchor(to, to_side)]
        } else {
            pts.iter().map(|p| (p.x, p.y)).collect()
        }
    }
}

/// Reads a zip package into ordered entries, with the Kotlin `readZip` limits (a zip bomb fails the whole read).
pub fn read_entries(data: &[u8]) -> Result<Entries, String> {
    // A damaged list of parts: the parts are read from their own headers, as the old Kotlin reader did.
    let salvaged = |e: String| {
        let parts = crate::zip_salvage::salvage(data);
        if parts.is_empty() { Err(e) } else { Ok(parts) }
    };
    let mut zip = match zip::ZipArchive::new(Cursor::new(data)) {
        Ok(z) => z,
        Err(e) => return salvaged(e.to_string()),
    };
    if zip.len() > 20_000 {
        return Err("Too many files inside the package".into());
    }
    // The zip reader keeps only the last of two parts with the same name. When the list of parts holds more
    // records than names, the parts are read from their own headers, where [keep_later] chooses the copy.
    if central_records(data).is_some_and(|n| n > zip.len()) {
        let parts = crate::zip_salvage::salvage(data);
        if !parts.is_empty() {
            return Ok(parts);
        }
    }
    let mut out: Entries = Vec::new();
    let mut total: u64 = 0;
    for i in 0..zip.len() {
        let mut f = match zip.by_index(i) {
            Ok(f) => f,
            Err(e) => return salvaged(e.to_string()),
        };
        if f.is_dir() {
            continue;
        }
        if f.size() > 64_000_000 {
            return Err(format!("“{}” inside the package is too large to open", f.name().unwrap_or_default()));
        }
        total += f.size();
        if total > 256_000_000 {
            return Err("The package is too large to open".into());
        }
        let mut bytes = Vec::with_capacity(f.size() as usize);
        // Of a part with a bad checksum or damaged data stays what could be read, so that one picture does not cost the deck.
        if f.read_to_end(&mut bytes).is_err() && bytes.is_empty() {
            continue;
        }
        let name = f.name().map(|n| n.replace('\\', "/")).unwrap_or_default();
        if let Some(slot) = out.iter_mut().find(|(n, _)| *n == name) {
            // The same part twice (a damaged or hand-edited zip): the later copy wins, as before, unless it is XML
            // that cannot be read and the earlier copy can.
            if keep_later(&name, &slot.1, &bytes) {
                slot.1 = bytes;
            }
        } else {
            out.push((name, bytes));
        }
    }
    Ok(out)
}

/// The number of records in the zip's list of parts, from its end record (None when there is no such record or it
/// is a ZIP64 one).
fn central_records(data: &[u8]) -> Option<usize> {
    let from = data.len().saturating_sub(65_557);
    let at = data[from..].windows(4).rposition(|w| w == b"PK\x05\x06")? + from;
    let n = u16::from_le_bytes([*data.get(at + 10)?, *data.get(at + 11)?]);
    (n != 0xFFFF).then_some(n as usize)
}

/// For a part that a zip holds twice: true when the later copy is kept (the usual rule), false when the later copy
/// is XML that cannot be read and the earlier copy can.
pub fn keep_later(name: &str, earlier: &[u8], later: &[u8]) -> bool {
    let n = name.to_ascii_lowercase();
    let xml_part = n.ends_with(".xml") || n.ends_with(".rels");
    !xml_part || crate::xml::parse(later).is_ok() || crate::xml::parse(earlier).is_err()
}

/// Entries as a lookup map (later duplicates win, as in the Kotlin map).
pub fn entry_map(entries: &Entries) -> BTreeMap<&str, &[u8]> {
    entries.iter().map(|(n, b)| (n.as_str(), b.as_slice())).collect()
}

/// Writes entries as a zip, keeping order; `mimetype` (ODF) goes first and STORED when `odf` is set.
pub fn write_entries(entries: &Entries, odf: bool) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let stored = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    let deflated = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    let put = |zip: &mut zip::ZipWriter<Cursor<Vec<u8>>>, name: &str, bytes: &[u8], opts| {
        let _ = zip.start_file(name, opts);
        let _ = zip.write_all(bytes);
    };
    if odf {
        if let Some((_, b)) = entries.iter().find(|(n, _)| n == "mimetype") {
            put(&mut zip, "mimetype", b, stored);
        }
    }
    for (name, bytes) in entries {
        if odf && name == "mimetype" {
            continue;
        }
        put(&mut zip, name, bytes, deflated);
    }
    zip.finish().map(|c| c.into_inner()).unwrap_or_default()
}

/// Sets (or adds) an entry, keeping its place when it exists.
pub fn set_entry(entries: &mut Entries, name: &str, bytes: Vec<u8>) {
    if let Some(slot) = entries.iter_mut().find(|(n, _)| n == name) {
        slot.1 = bytes;
    } else {
        entries.push((name.into(), bytes));
    }
}

/// Makes a deck read from a file safe to draw, whatever the file said: every number finite and in a range the screens
/// can draw, every table rectangular, no crop that leaves nothing of a picture. A damaged or crafted file (a font size of
/// 0 or -12, a rotation of 10^12 degrees, a crop of more than the whole picture, NaN in a chart) otherwise gives infinite
/// sizes, empty bitmaps or exceptions in the drawing code. Values that are already sane are not changed.
pub fn sanitize(deck: &mut Deck) {
    let ok = |v: f32| v.is_finite();
    if !ok(deck.w_pt) || !ok(deck.h_pt) || deck.w_pt < 1.0 || deck.h_pt < 1.0 {
        let d = Deck::default();
        deck.w_pt = d.w_pt;
        deck.h_pt = d.h_pt;
    }
    for s in &mut deck.slides {
        for sh in &mut s.shapes {
            sanitize_shape(sh);
        }
    }
}

/// A position (fraction of the slide) that can be drawn: finite, and not more than ten slides away.
fn pos(v: f32) -> f32 {
    if v.is_finite() { v.clamp(-10.0, 10.0) } else { 0.0 }
}
/// A size (fraction of the slide): finite, not negative, at most ten slides.
fn extent(v: f32) -> f32 {
    if v.is_finite() { v.abs().min(10.0) } else { 0.0 }
}
fn angle(v: f32) -> f32 {
    if v.is_finite() { v.rem_euclid(360.0) } else { 0.0 }
}
pub(crate) fn clean_crop(c: Option<SCrop>) -> Option<SCrop> {
    let c = c?;
    let f = |v: f32| if v.is_finite() { v.clamp(-10.0, 0.99) } else { 0.0 };
    let c = SCrop { left: f(c.left), top: f(c.top), right: f(c.right), bottom: f(c.bottom) };
    // A crop that takes the whole picture (or more) is a damaged file: the whole picture is shown instead of nothing.
    if c.left + c.right >= 0.99 || c.top + c.bottom >= 0.99 {
        return None;
    }
    Some(c)
}

fn sanitize_line(l: &mut SLine) {
    // Font sizes PowerPoint allows: 1 to 4000 pt. No size or a nonsense one: the usual body size.
    l.size_pt = if !l.size_pt.is_finite() || l.size_pt <= 0.0 { 18.0 } else { l.size_pt.clamp(1.0, 4000.0) };
    l.spacing = if !l.spacing.is_finite() || l.spacing <= 0.0 { 1.0 } else { l.spacing.clamp(0.1, 10.0) };
    l.level = l.level.clamp(0, 8);
    for r in &mut l.runs {
        r.size_pt = if !r.size_pt.is_finite() || r.size_pt <= 0.0 { l.size_pt } else { r.size_pt.clamp(1.0, 4000.0) };
    }
    if let Some(p) = l.para.as_mut().filter(|p| !p.sane()) {
        **p = Default::default();
    }
}

fn sanitize_shape(sh: &mut SShape) {
    sh.opacity = if sh.opacity.is_finite() { sh.opacity.clamp(0.0, 1.0) } else { 1.0 };
    if sh.insets.len() != 4 || sh.insets.iter().any(|v| !v.is_finite()) {
        sh.insets.clear();
    } else {
        for v in &mut sh.insets {
            *v = v.clamp(0.0, 1000.0);
        }
    }
    sh.x = pos(sh.x);
    sh.y = pos(sh.y);
    sh.w = extent(sh.w);
    sh.h = extent(sh.h);
    sh.rotation = angle(sh.rotation);
    // PowerPoint's widest line is 1584 pt.
    sh.line_w = if sh.line_w.is_finite() { sh.line_w.clamp(0.0, 1584.0) } else { 0.0 };
    if sh.adj.iter().any(|a| !a.is_finite()) {
        sh.adj.clear();
    }
    sh.lines.iter_mut().for_each(sanitize_line);
    sh.text_turn = angle(sh.text_turn);
    sh.columns = (sh.columns.0.clamp(0, 16), if sh.columns.1.is_finite() { sh.columns.1.clamp(0.0, 1000.0) } else { 0.0 });
    sh.text_box = sh.text_box.filter(|b| b.iter().all(|v| v.is_finite() && v.abs() < 1000.0));
    sh.tile = sh.tile.filter(|t| [t.w, t.h, t.dx, t.dy].iter().all(|v| v.is_finite()) && t.w >= 0.5 && t.h >= 0.5);
    if let Some(g) = &mut sh.grid {
        let bad = |v: &f32| !v.is_finite() || *v < 0.0;
        let wrong = g.cols.iter().chain(&g.rows).any(bad) || g.cells.iter().flatten().any(|c| c.insets.iter().any(bad) || !c.text_turn.is_finite());
        // Tables are large, so only a damaged one is copied.
        if wrong {
            let g = Arc::make_mut(g);
            g.cols.iter_mut().chain(&mut g.rows).filter(|v| bad(v)).for_each(|v| *v = 0.0);
            for c in g.cells.iter_mut().flatten() {
                c.insets.iter_mut().filter(|v| bad(v)).for_each(|v| *v = 0.0);
                c.text_turn = angle(c.text_turn);
            }
        }
        if g.cells.iter().flatten().flat_map(|c| &c.lines).any(|l| !l.size_pt.is_finite() || l.size_pt <= 0.0 || !l.spacing.is_finite() || l.para.as_ref().is_some_and(|p| !p.sane())) {
            Arc::make_mut(g).cells.iter_mut().flatten().flat_map(|c| &mut c.lines).for_each(sanitize_line);
        }
    }
    if let Some(t) = &mut sh.table {
        if t.is_empty() || t.iter().all(|r| r.is_empty()) {
            sh.table = None;
            sh.table_fill = None;
        } else {
            let cols = t.iter().map(|r| r.len()).max().unwrap_or(0);
            for r in t.iter_mut() {
                r.resize(cols, String::new());
            }
            if let Some(f) = &mut sh.table_fill {
                f.resize(t.len(), Vec::new());
                for r in f.iter_mut() {
                    r.resize(cols, None);
                }
            }
        }
    }
    sh.crop = clean_crop(sh.crop);
    if sh.image.as_ref().is_some_and(|p| p.width <= 0 || p.height <= 0) {
        sh.image = None;
    }
    if let Some(c) = &mut sh.chart {
        for (_, vals) in &mut c.series {
            for v in vals.iter_mut() {
                if !v.is_finite() {
                    *v = 0.0;
                }
            }
        }
    }
}

/// The same for the objects of a slide (the selection boxes the editor draws and moves).
pub fn sanitize_objects(objs: &mut [SObject]) {
    for o in objs {
        o.x = pos(o.x);
        o.y = pos(o.y);
        o.w = extent(o.w);
        o.h = extent(o.h);
        o.rotation = angle(o.rotation);
        o.aspect = if o.aspect.is_finite() && o.aspect > 0.0 { o.aspect } else { 1.0 };
        o.crop = clean_crop(o.crop);
    }
}

#[cfg(test)]
mod sanitize_tests {
    use super::*;

    /// Values from damaged or crafted files: each becomes one that the screens can draw.
    #[test]
    fn nonsense_values_become_drawable() {
        let mut d = Deck { w_pt: f32::NAN, h_pt: 0.0, slides: vec![SlideM::default()] };
        let line = |sz: f32| SLine { size_pt: sz, spacing: f32::INFINITY, level: 99, ..Default::default() };
        d.slides[0].shapes.push(SShape {
            x: f32::NAN,
            y: 1e12,
            w: -0.5,
            h: f32::INFINITY,
            rotation: 1.6e12,
            line_w: -7.8e6,
            adj: vec![f32::NAN, 1.0],
            lines: vec![line(0.0), line(-12.0), line(1e6), line(24.0)],
            table: Some(vec![vec!["a".into(), "b".into()], vec!["c".into()]]),
            table_fill: Some(vec![vec![None]]),
            crop: Some(SCrop { left: 1.0, top: 1.0, right: 1.0, bottom: 1.0 }),
            chart: Some(SChart { series: vec![("s".into(), vec![1.0, f64::NAN, f64::INFINITY])], ..Default::default() }),
            ..Default::default()
        });
        sanitize(&mut d);
        assert_eq!((d.w_pt, d.h_pt), (960.0, 540.0));
        let s = &d.slides[0].shapes[0];
        assert_eq!((s.x, s.y, s.w, s.h), (0.0, 10.0, 0.5, 0.0));
        assert!((0.0..360.0).contains(&s.rotation));
        assert_eq!(s.line_w, 0.0);
        assert!(s.adj.is_empty());
        let sizes: Vec<f32> = s.lines.iter().map(|l| l.size_pt).collect();
        assert_eq!(sizes, vec![18.0, 18.0, 4000.0, 24.0]);
        assert!(s.lines.iter().all(|l| l.spacing == 1.0 && l.level == 8));
        assert_eq!(s.table.as_ref().unwrap()[1], vec!["c".to_string(), String::new()]);
        assert_eq!(s.table_fill.as_ref().unwrap().len(), 2);
        assert!(s.table_fill.as_ref().unwrap().iter().all(|r| r.len() == 2));
        assert_eq!(s.crop, None);
        assert_eq!(s.chart.as_ref().unwrap().series[0].1, vec![1.0, 0.0, 0.0]);
    }

    #[test]
    fn sane_values_stay() {
        let sh = SShape {
            x: 0.1,
            y: -0.2,
            w: 0.5,
            h: 0.25,
            rotation: 30.0,
            line_w: 2.0,
            lines: vec![SLine::new("x", 32.0)],
            crop: Some(SCrop { left: 0.1, top: -0.1, right: 0.2, bottom: 0.0 }),
            ..Default::default()
        };
        let mut d = Deck { w_pt: 720.0, h_pt: 540.0, slides: vec![SlideM { shapes: vec![sh.clone()], ..Default::default() }] };
        sanitize(&mut d);
        assert_eq!(d.slides[0].shapes[0], sh);
        assert_eq!((d.w_pt, d.h_pt), (720.0, 540.0));
    }
}

/// Groups inside groups that the readers follow. Real decks use a few levels; a crafted file with hundreds used up the
/// stack of the worker thread (about 1 MB on Android) in the recursive reading.
pub const MAX_GROUP_DEPTH: usize = 32;

/// The message for an old PowerPoint file (.ppt) with a password: Voffice cannot open that kind of protection.
pub const PASSWORD_MESSAGE: &str = "This presentation is protected with a password. Voffice cannot open password-protected presentations yet.";

/// The parts of a slide package for the app, when the platform's own zip reader failed (a truncated file, no list of
/// parts at the end, stored parts with data descriptors): [read_entries] with its salvage. A password-protected
/// PowerPoint file is an OLE container, not a zip; it gets [`crate::office_crypto::PASSWORD_NEEDED`].
pub fn package_entries(data: &[u8]) -> Result<Entries, String> {
    if data.starts_with(&[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1]) {
        let encrypted = crate::legacy::Cfb::new(data.to_vec())
            .ok()
            .is_some_and(|c| c.open("EncryptedPackage").is_some() || c.open("EncryptionInfo").is_some());
        // With its password, crate::office_crypto::decrypt gives the package back for this reader.
        return Err(if encrypted { crate::office_crypto::PASSWORD_NEEDED.into() } else { "Not a .pptx file".into() });
    }
    read_entries(data)
}
