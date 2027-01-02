//! Where the text of a paragraph, a list, a table and a header stands, as the file itself says it.
//!
//! The first model of a document had one indent, one first line and a line spacing for each paragraph, and the rest followed
//! from fixed rules. Real files say more: indents of the style and of the list level, tab stops, exact line heights, lines and
//! colours around a paragraph, space inside a cell. All of it is optional here: a paragraph without it keeps the old rules.

pub use super::art::{text_flow, Art, Drawing, Float, Inline, Part, Spot, TextFlow, TextLink, Wrap, PIC};
use super::{lists, numerals, Look, Para, PStyle};
use std::hash::{Hash, Hasher};
use std::sync::Arc;

/// The place that a tab goes to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum StopKind {
    #[default]
    Left,
    Centre,
    Right,
    Decimal,
    /// A stop of the style that this paragraph takes away.
    Clear,
}

/// A tab stop, in points from the left edge of the text column.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Stop {
    pub at: f32,
    pub kind: StopKind,
    /// What fills the space of the tab: '.', '-', '_' or '·'. None: nothing.
    pub lead: Option<char>,
}

/// A line height that does not follow the font.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LineRule {
    Exact(f32),
    AtLeast(f32),
}

/// A line at one side of a paragraph. A width of 0 is no line (it takes away the line of the style).
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Rule {
    pub width: f32,
    /// ARGB, 0 for the colour of the text.
    pub color: i32,
    /// From the line to the text, in points.
    pub space: f32,
    /// 0 one line, 1 double, 2 dashed, 3 dotted. `width` is that of both lines of a double one and of the gap between them.
    pub kind: u8,
}

impl Rule {
    /// The width of one line of it, as the files of Word have it.
    pub(crate) fn each(&self) -> f32 {
        if self.kind == 1 { self.width / 3.0 } else { self.width }
    }
}

/// The sides of [`Geo::rules`] and of cell margins.
pub const TOP: usize = 0;
pub const LEFT: usize = 1;
pub const BOTTOM: usize = 2;
pub const RIGHT: usize = 3;

/// One level of a list, as the file defines it.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct ListLevel {
    /// The place of the text and, from there, of the number (below 0: to the left of the text).
    pub left: f32,
    pub first: f32,
    /// The stop after the number, where the level has one of its own.
    pub stop: Option<f32>,
    /// Word's name of the number format: decimal, lowerLetter, upperRoman, bullet, none...
    pub format: String,
    /// The least room between the mark and the text.
    pub gap: f32,
    /// The mark: "%1.%2" with the numbers of the levels, or the bullet.
    pub text: String,
    pub start: i32,
    /// What comes after the number: 0 a tab, 1 a space, 2 nothing.
    pub after: u8,
    /// The number stands with its end (2) or its middle (1) on its place.
    pub align: i32,
    /// The look of the number where it is not that of the text ("" and 0: that of the text).
    pub font: String,
    pub size: f32,
    pub color: i32,
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    /// The numbers of the levels over this one show as 1, 2, 3 in its label.
    pub legal: bool,
}

/// The levels of one list. Paragraphs of the same list share it.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct ListShape {
    pub levels: Vec<ListLevel>,
}

/// What a file says about the place of a paragraph, or of every paragraph of a style.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Geo {
    /// In a paragraph only whether the file gives a value counts: the value is in `Para::indent` and `Para::first_line`.
    pub left: Option<f32>,
    pub first: Option<f32>,
    pub right: Option<f32>,
    pub stops: Vec<Stop>,
    pub line: Option<LineRule>,
    /// Whether pairs of letters move closer together (Word does this only where the file asks for it).
    pub kern: Option<bool>,
    /// Lines around the paragraph: top, left, bottom, right.
    pub rules: [Option<Rule>; 4],
    /// The colour behind the paragraph, ARGB (Some(0): none, though the style has one).
    pub shade: Option<i32>,
    /// The definition of the list that the paragraph is in.
    pub list: Option<Arc<ListShape>>,
    /// A heading or another paragraph that is no list item can have a number too: its level + 1 (0: no number).
    pub numbered: u8,
    /// The size of the paragraph's end mark: the height of a paragraph without text (0: that of the style).
    pub end_size: f32,
    /// Objects that stand on the page beside this paragraph.
    pub floats: Vec<Float>,
    /// The paragraph stands in a frame on the page. Neighbours with the same frame share it.
    pub frame: Option<TextFrame>,
    /// The paragraph starts at the right (Arabic, Hebrew). Its left indent, its left and its right side change places then:
    /// `align` 0 is the side where the lines start.
    pub rtl: Option<bool>,
    /// The letters of complex scripts in a style.
    pub complex: Option<Complex>,
    /// How the large first letters of the paragraph stand, where `Para::drop_cap` says that it has them.
    pub drop: Option<DropCap>,
    /// The space over and the space under the paragraph are those that Word finds itself, as in a web page.
    pub auto: [Option<bool>; 2],
    /// In a style with such a space: what the file says for paragraphs that do not want it.
    pub plain: [f32; 2],
    /// Whether it leaves out the space between two paragraphs of its style; a style says that in `Look::contextual`.
    pub tight: Option<bool>,
    /// Its lines stand on the grid of the page, where that has one.
    pub on_grid: Option<bool>,
}

/// The large first letters of a paragraph, with its first lines beside them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DropCap {
    /// As high as so many lines.
    pub lines: u8,
    /// How many letters; 0: the first word.
    pub letters: u8,
    /// The room between them and the text.
    pub gap: f32,
    /// They stand in the margin, and the lines keep their width.
    pub margin: bool,
    /// The size of the letters that a Word file says; 0: from the lines.
    pub size: f32,
}

impl Default for DropCap {
    fn default() -> Self {
        DropCap { lines: 3, letters: 1, gap: 0.0, margin: false, size: 0.0 }
    }
}

impl Para {
    /// The large first letters. None: it has none.
    pub fn drop(&self) -> Option<DropCap> {
        self.drop_cap.then(|| self.geo.as_ref().and_then(|g| g.drop).unwrap_or_default())
    }

    pub fn set_drop(&mut self, d: DropCap) {
        self.drop_cap = true;
        let mut g = self.geo.as_deref().cloned().unwrap_or_default();
        g.drop = (d != DropCap::default()).then_some(d);
        self.geo = g.packed();
    }

    /// How many characters of the text are its large first letters.
    pub fn drop_len(&self) -> usize {
        let Some(d) = self.drop() else { return 0 };
        d.len(&self.text())
    }
}

impl DropCap {
    /// How many characters at the start of `text` are large.
    pub fn len(&self, text: &str) -> usize {
        match self.letters {
            0 => text.chars().take_while(|c| !c.is_whitespace()).count(),
            n => text.chars().count().min(n as usize),
        }
    }
}

/// The look of letters of complex scripts (Arabic, Hebrew, Devanagari, Thai), which files give beside that of the others.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Complex {
    /// Empty: the font of the other letters.
    pub font: String,
    pub size: f32,
    pub bold: bool,
    pub italic: bool,
}

/// Whether a letter is of a complex script. None: it is of no script (a space, a digit, a sign).
fn script(c: char) -> Option<bool> {
    match c as u32 {
        0x0590..=0x109F | 0x1780..=0x17FF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFE => Some(true),
        _ if c.is_alphabetic() => Some(false),
        _ => None,
    }
}

/// The parts of a text whose letters are of complex scripts (true) and of others. Signs go with the letters before them.
pub fn scripts(text: &str) -> Vec<(std::ops::Range<usize>, bool)> {
    let mut out: Vec<(std::ops::Range<usize>, bool)> = Vec::new();
    if text.is_ascii() {
        return vec![(0..text.len(), false)];
    }
    let mut now = None;
    let mut from = 0;
    for (i, c) in text.char_indices() {
        let s = script(c);
        if let (Some(a), Some(b)) = (now, s) {
            if a != b {
                out.push((from..i, a));
                from = i;
            }
        }
        now = s.or(now);
    }
    out.push((from..text.len(), now.unwrap_or(false)));
    out
}

/// Whether a letter is Chinese, Japanese or Korean. None: a sign that other texts have too.
fn is_asian(c: char) -> Option<bool> {
    match c as u32 {
        0x1100..=0x11FF | 0x2E80..=0x9FFF | 0xA960..=0xA97F | 0xAC00..=0xD7FF | 0xF900..=0xFAFF | 0xFE30..=0xFE4F | 0xFF00..=0xFFEF | 0x20000..=0x3FFFF => Some(true),
        _ if c.is_alphanumeric() => Some(false),
        _ => None,
    }
}

/// Whether a text has Chinese, Japanese or Korean letters.
pub(crate) fn has_asian(text: &str) -> bool {
    !text.is_ascii() && text.chars().any(|c| is_asian(c) == Some(true))
}

/// The part `at` of a text, cut where Chinese, Japanese and Korean letters (true) and others meet. Signs go with the letters before them.
pub(crate) fn asian_parts(text: &str, at: std::ops::Range<usize>) -> Vec<(std::ops::Range<usize>, bool)> {
    let mut out: Vec<(std::ops::Range<usize>, bool)> = Vec::new();
    let (mut now, mut from) = (None, at.start);
    for (i, c) in text[at.clone()].char_indices() {
        let s = is_asian(c);
        if let (Some(a), Some(b)) = (now, s) {
            if a != b {
                out.push((from..at.start + i, a));
                from = at.start + i;
            }
        }
        now = s.or(now);
    }
    out.push((from..at.end, now.unwrap_or(false)));
    out
}

/// Whether the first letter of a text is of a script that runs from right to left.
fn starts_right(text: &str) -> bool {
    text.chars().find(|c| c.is_alphabetic()).is_some_and(|c| matches!(c as u32, 0x0590..=0x08FF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFE))
}

/// Whether the lines of a paragraph start at the right. `told`: only the file says so, and not the text ([`super::Looks::told_sides`]).
pub fn from_right(p: &Para, look: &Look, told: bool) -> bool {
    let of = |g: &Option<Arc<Geo>>| g.as_ref().and_then(|g| g.rtl);
    of(&p.geo).or(of(&look.geo)).unwrap_or_else(|| !told && starts_right(&p.text()))
}

impl Look {
    /// The look for letters of complex scripts.
    pub fn complex(&self) -> std::borrow::Cow<'_, Look> {
        match self.geo.as_ref().and_then(|g| g.complex.as_ref()) {
            Some(c) => std::borrow::Cow::Owned(Look { font: if c.font.is_empty() { self.font.clone() } else { c.font.clone() }, size_pt: c.size, bold: c.bold, italic: c.italic, ..self.clone() }),
            None => std::borrow::Cow::Borrowed(self),
        }
    }
}

/// A frame of Word: a box on the page that holds paragraphs, and the text goes around it.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct TextFrame {
    /// In points; 0: as its text needs.
    pub w: f32,
    pub h: f32,
    /// `h` holds also for higher text.
    pub exact: bool,
    pub x: Spot,
    pub y: Spot,
    /// The room to the text beside it and over and under it.
    pub gap: (f32, f32),
    /// No text beside it.
    pub alone: bool,
}

impl Geo {
    pub fn is_empty(&self) -> bool {
        *self == Geo::default()
    }

    /// The same as `None` when it says nothing.
    pub fn packed(self) -> Option<Arc<Geo>> {
        (!self.is_empty()).then(|| Arc::new(self))
    }

    /// Takes over what a later style or the paragraph says.
    pub fn add_stops(&mut self, more: &[Stop]) {
        for s in more {
            self.stops.retain(|o| (o.at - s.at).abs() > 0.6);
            self.stops.push(*s);
        }
        self.stops.sort_by(|a, b| a.at.total_cmp(&b.at));
    }

    /// Everything that changes how the paragraph is drawn.
    pub fn hash_into(&self, h: &mut impl Hasher) {
        let f = |v: Option<f32>, h: &mut dyn FnMut(u32)| h(v.map_or(u32::MAX, f32::to_bits));
        let mut put = |v: u32| v.hash(h);
        f(self.left, &mut put);
        f(self.first, &mut put);
        f(self.right, &mut put);
        for s in &self.stops {
            put(s.at.to_bits());
            put(s.kind as u32);
            put(s.lead.map_or(0, |c| c as u32));
        }
        match self.line {
            None => put(0),
            Some(LineRule::Exact(v)) => { put(1); put(v.to_bits()) }
            Some(LineRule::AtLeast(v)) => { put(2); put(v.to_bits()) }
        }
        for r in &self.rules {
            match r {
                None => put(7),
                Some(r) => [r.width.to_bits(), r.color as u32, r.space.to_bits(), u32::from(r.kind)].into_iter().for_each(&mut put),
            }
        }
        put(self.shade.map_or(1, |c| c as u32));
        put(self.kern.map_or(2, u32::from));
        put(self.rtl.map_or(2, u32::from));
        put(u32::from(self.numbered));
        put(self.end_size.to_bits());
        for f in &self.floats {
            f.hash_into(h);
        }
        if let Some(c) = &self.complex {
            (&c.font, c.size.to_bits(), c.bold, c.italic).hash(h);
        }
        if let Some(f) = &self.frame {
            [f.w, f.h, f.x.by, f.y.by, f.gap.0, f.gap.1].map(f32::to_bits).hash(h);
            (f.exact, f.alone, f.x.from, f.x.align, f.y.from, f.y.align).hash(h);
        }
    }
}

/// The place of a paragraph after the style, the list and the paragraph itself had their say.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Place {
    /// From the edges of the column to the text.
    pub left: f32,
    pub right: f32,
    /// From `left` to the first line (below 0: a hanging indent).
    pub first: f32,
    /// The stops that apply, in order.
    pub stops: Vec<Stop>,
    pub line: Option<LineRule>,
    /// How many times the height of the font, where `line` does not say it.
    pub spacing: f32,
    pub rules: [Rule; 4],
    pub shade: i32,
    /// The list level of the file that places the number. None: the rules of the app.
    pub level: Option<ListLevel>,
    /// The lines start at the right. None: nothing says so.
    pub rtl: Option<bool>,
    /// No space between this paragraph and one of the same style.
    pub tight: bool,
    /// The lines stand on the grid of the page, where that has one.
    pub on_grid: bool,
}

/// The level that numbers a paragraph: that of its list, or of a numbered heading.
fn level_of(p: &Para) -> Option<(&Arc<ListShape>, usize)> {
    let g = p.geo.as_ref()?;
    let l = g.list.as_ref()?;
    let at = if lists::is_list(p) { p.level.clamp(0, lists::MAX) } else if g.numbered > 0 && !p.is_block() { i32::from(g.numbered) - 1 } else { return None };
    let at = at as usize;
    (at < l.levels.len()).then_some((l, at))
}

/// Puts together what the style, the list level and the paragraph say, in the order that Word uses: a list of the style gives
/// way to the indent of the style, a list of the paragraph does not.
pub fn place(p: &Para, look: &Look) -> Place {
    let none = Geo::default();
    let style = look.geo.as_deref().unwrap_or(&none);
    let own = p.geo.as_deref().unwrap_or(&none);
    let level = level_of(p).map(|(l, k)| l.levels[k].clone());
    let from_style = style.list.is_some();
    let pick = |s: Option<f32>, l: Option<f32>| if from_style { s.or(l) } else { l.or(s) }.unwrap_or(0.0);
    let left = if p.indent != 0.0 || own.left.is_some() { p.indent } else { pick(style.left, level.as_ref().map(|l| l.left)) };
    let first = if p.first_line != 0.0 || own.first.is_some() { p.first_line } else { pick(style.first, level.as_ref().map(|l| l.first)) };
    let mut stops = Geo { stops: style.stops.clone(), ..Default::default() };
    if let Some(at) = level.as_ref().and_then(|l| l.stop) {
        stops.add_stops(&[Stop { at, ..Default::default() }]);
    }
    stops.add_stops(&own.stops);
    stops.stops.retain(|s| s.kind != StopKind::Clear);
    let mut rules = [Rule::default(); 4];
    for (k, r) in rules.iter_mut().enumerate() {
        *r = own.rules[k].or(style.rules[k]).unwrap_or_default();
    }
    let line = match (own.line, p.line) {
        (Some(l), _) => Some(l),
        (None, Some(_)) => None,
        (None, None) => style.line,
    };
    Place {
        left: left.clamp(-500.0, 2000.0),
        right: own.right.or(style.right).unwrap_or(0.0).clamp(-500.0, 2000.0),
        first: first.clamp(-1000.0, 1000.0),
        stops: stops.stops,
        line,
        spacing: p.line.unwrap_or(look.line),
        rules,
        shade: own.shade.or(style.shade).unwrap_or(0),
        level,
        rtl: own.rtl.or(style.rtl),
        tight: own.tight.unwrap_or(look.contextual),
        on_grid: own.on_grid.or(style.on_grid).unwrap_or(true),
    }
}

/// The frame that a paragraph stands in, its own or that of its style.
pub fn frame_of(p: &Para, look: &Look) -> Option<TextFrame> {
    if p.is_block() || p.drop_cap {
        return None;
    }
    let of = |g: &Option<Arc<Geo>>| g.as_ref().and_then(|g| g.frame);
    of(&p.geo).or_else(|| of(&look.geo))
}

/// The numbers of the levels of its list at each paragraph that has a number or a bullet (0: that level has none yet).
pub fn counts(ps: &[Para]) -> Vec<Option<[i32; lists::MAX as usize + 1]>> {
    let numbers = lists::numbers(ps);
    // The numbers so far, for each list of the file. Lists of the app itself start again after a paragraph between them.
    let mut known: std::collections::HashMap<usize, [i32; lists::MAX as usize + 1]> = std::collections::HashMap::new();
    ps.iter()
        .enumerate()
        .map(|(i, p)| {
            let shape = level_of(p);
            if shape.is_none() && !lists::is_list(p) {
                return None;
            }
            let l = shape.map_or(p.level.clamp(0, lists::MAX) as usize, |s| s.1);
            let c = known.entry(shape.map_or(0, |s| Arc::as_ptr(s.0) as usize)).or_insert([0; lists::MAX as usize + 1]);
            if let (Some((s, _)), false) = (shape, lists::is_list(p)) {
                c[l] = if p.start != 0 { p.start.max(0) } else if c[l] == 0 { s.levels[l].start } else { c[l] + 1 };
            } else if p.style == PStyle::Number {
                c[l] = numbers[i];
            }
            c.iter_mut().skip(l + 1).for_each(|v| *v = 0);
            Some(*c)
        })
        .collect()
}

/// What [`counts`] gives by itself, for a reader that knows the number of each item.
#[derive(Default)]
pub(crate) struct States(std::collections::HashMap<usize, [i32; lists::MAX as usize + 1]>);

impl States {
    /// The number that a heading has to state (`Para::start`), because counting on gives another one. 0: none. To be called for
    /// the items of the list too.
    pub(crate) fn state(&mut self, shape: &Arc<ListShape>, level: usize, n: i32) -> i32 {
        let c = self.0.entry(Arc::as_ptr(shape) as usize).or_default();
        let by_itself = if c[level] == 0 { shape.levels[level].start } else { c[level] + 1 };
        c[level] = n;
        c.iter_mut().skip(level + 1).for_each(|v| *v = 0);
        if by_itself == n { 0 } else { lists::stated(n) }
    }
}

/// The definition of the list that numbers a paragraph, and its level in it.
pub fn shape_of(p: &Para) -> Option<(&Arc<ListShape>, usize)> {
    level_of(p)
}

/// The text of the number or bullet of each paragraph ("" where it has none).
pub fn labels(ps: &[Para], bullet: &dyn Fn(i32) -> String) -> Vec<String> {
    let counts = counts(ps);
    ps.iter()
        .zip(counts)
        .map(|(p, c)| {
            let Some(c) = c else { return String::new() };
            let Some((shape, l)) = level_of(p) else {
                return if p.style == PStyle::Number { lists::number(p.level, c[p.level.clamp(0, lists::MAX) as usize]) } else { bullet(p.level) };
            };
            let level = &shape.levels[l];
            if level.format == "bullet" || (p.style == PStyle::Bullet && level.format != "none") {
                return if level.text.is_empty() { bullet(l as i32) } else { level.text.clone() };
            }
            // Word writes "%1" for the number of the first level, and so on.
            let mut out = String::new();
            let mut it = level.text.chars().peekable();
            while let Some(ch) = it.next() {
                match it.peek().and_then(|d| d.to_digit(10)).filter(|d| ch == '%' && *d > 0) {
                    Some(d) => {
                        it.next();
                        let k = d as usize - 1;
                        if let (Some(v), Some(of)) = (c.get(k), shape.levels.get(k)) {
                            // A legal number has only 1, 2, 3, also for the levels over it that count in letters.
                            let format = if level.legal && of.format != "none" { "decimal" } else { &of.format };
                            out.push_str(&numerals::text(format, if *v == 0 { of.start } else { *v }));
                        }
                    }
                    None => out.push(ch),
                }
            }
            out
        })
        .collect()
}

/// Where a table stands and how much room its cells have, as the file says it. A table without this has the rules of the app:
/// the width of the text, one space in all cells, and paragraphs without space between them.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct TablePlace {
    /// From the left edge of the text to the table (used for `align` 0).
    pub x: f32,
    pub align: i32,
    /// In points; 0 for the width of the text.
    pub width: f32,
    /// Space in the cells: top, left, bottom, right.
    pub pads: [f32; 4],
    pub cell_pads: Vec<((u32, u32), [f32; 4])>,
    /// The space over and under the table.
    pub over: f32,
    pub under: f32,
    /// Rows with a height of their own: (row, points, exactly).
    pub heights: Vec<(u32, f32, bool)>,
    /// Rows that do not go on over two pages.
    pub whole: Vec<u32>,
    /// Lines of single cells: top, left, bottom, right (None: the line of the table).
    pub edges: Vec<((u32, u32), [Option<super::Edge>; 4])>,
    /// The table stands on the page like a picture, and the text goes around it.
    pub float: Option<TableFloat>,
    /// The first column is at the right (Arabic, Hebrew).
    pub rtl: bool,
    /// Rows that start later or end earlier than the others: (row, its first column, the column after its last). An empty cell
    /// without lines fills each gap.
    pub gaps: Vec<(u32, u32, u32)>,
    /// What a Word file says of the table, its rows and its cells and the app does not show, for the save.
    pub more: String,
    pub row_more: Vec<(u32, String)>,
    pub cell_more: Vec<((u32, u32), String)>,
}

/// The place of a table that stands on the page, and the room around it: left, top, right, bottom.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct TableFloat {
    pub x: Spot,
    pub y: Spot,
    pub room: [f32; 4],
}

impl TablePlace {
    pub fn pads_at(&self, r: usize, c: usize) -> [f32; 4] {
        self.cell_pads.iter().find(|(k, _)| *k == (r as u32, c as u32)).map_or(self.pads, |(_, p)| *p)
    }

    /// Moves what belongs to rows and columns after some were put in or taken out. `mv` gives the new place of a cell.
    pub fn remap(&mut self, mv: &dyn Fn(u32, u32) -> Option<(u32, u32)>) {
        fn go<V: Clone>(v: &mut Vec<((u32, u32), V)>, mv: &dyn Fn(u32, u32) -> Option<(u32, u32)>) {
            *v = v.iter().filter_map(|((r, c), x)| Some((mv(*r, *c)?, x.clone()))).collect();
            v.sort_by_key(|e| e.0);
        }
        go(&mut self.cell_pads, mv);
        go(&mut self.edges, mv);
        go(&mut self.cell_more, mv);
        self.row_more = self.row_more.iter().filter_map(|(r, x)| Some((mv(*r, 0).or_else(|| mv(*r, 1))?.0, x.clone()))).collect();
        self.gaps = self
            .gaps
            .iter()
            .filter_map(|&(r, a, b)| {
                let (row, first) = (a..b).find_map(|c| mv(r, c))?;
                Some((row, if a == 0 { 0 } else { first }, (a..b).rev().find_map(|c| mv(r, c))?.1 + 1))
            })
            .collect();
        self.whole = self.whole.iter().filter_map(|r| Some(mv(*r, 0).or_else(|| mv(*r, 1))?.0)).collect();
        self.heights = self.heights.iter().filter_map(|(r, h, e)| Some((mv(*r, 0).or_else(|| mv(*r, 1))?.0, *h, *e))).collect();
    }
}

/// A header or footer as the file has it, with its pictures, tab stops and tables. It is shown and saved while its text is
/// still the text of the header (`Doc::header` and the others); after an edit of that text the plain header is used.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct HfBody {
    pub footer: bool,
    /// The kind of page as `hf` numbers them (default, first, even).
    pub kind: u8,
    pub section: usize,
    pub text: String,
    pub paras: Vec<Para>,
}

/// The body of a header that is shown as `text`: that of the same section and kind first, else another with the same words.
pub fn hf_body<'a>(all: &'a [HfBody], footer: bool, kind: u8, section: usize, text: &str) -> Option<&'a HfBody> {
    let same = |b: &&HfBody| b.footer == footer && b.text == text;
    all.iter()
        .filter(same)
        .find(|b| b.kind == kind && b.section == section)
        .or_else(|| all.iter().filter(same).filter(|b| b.kind == kind && b.section <= section).next_back())
        .or_else(|| all.iter().filter(same).find(|_| !text.trim().is_empty()))
}

/// Where a tab ends, and what fills its space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TabEnd {
    /// The place where the text after the tab starts, from the left edge of the column.
    pub to: f32,
    pub lead: Option<char>,
}

/// The end of a tab at `x`. `place` has the stops and the indents, `every` is the distance of the stops that no paragraph sets
/// (0: half an inch), and `width` the width of the column. `rest` is the width of the text up to the next tab or the end of the
/// line, and `whole` the part of it before a decimal sign.
pub fn tab_end(place: &Place, x: f32, every: f32, width: f32, rest: f32, whole: f32) -> TabEnd {
    let after = |at: f32| at > x + 0.05;
    let edge = (width - place.right).max(1.0);
    // In a hanging indent the indent itself is a stop too.
    let hang = (place.first < 0.0 && after(place.left)).then_some(place.left);
    let own = place.stops.iter().find(|s| after(s.at)).filter(|s| hang.is_none_or(|h| s.at <= h));
    if let Some(s) = own {
        // A stop outside the column that text ends at counts as its edge.
        let at = if matches!(s.kind, StopKind::Left | StopKind::Clear) { s.at } else { s.at.min(edge.max(x)) };
        let back = match s.kind {
            StopKind::Right => rest,
            StopKind::Centre => rest / 2.0,
            StopKind::Decimal => whole,
            StopKind::Left | StopKind::Clear => 0.0,
        };
        return TabEnd { to: (at - back).max(x), lead: s.lead };
    }
    let every = if every > 0.5 { every } else { 36.0 };
    TabEnd { to: hang.unwrap_or_else(|| ((x + 0.05) / every).floor() * every + every), lead: None }
}
