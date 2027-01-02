//! The reader. A file is a tree of groups; each group takes over the settings of the group around it and gives them back at its
//! end. What a group holds goes to one place (`Dest`): the text, a name, a picture, or nowhere. A piece of the document with
//! paragraphs of its own (the body, a header, a note, a text box, a comment) is a `Story`.

mod finish;
mod words;

use super::lex::{Lex, Tok};
use super::list_table::{Lists, Pn};
use super::table::{Def, Level};
use crate::doc::geo::{self, Geo, HfBody, Inline, LineRule, Rule, Stop, StopKind};
use crate::doc::{
    Columns, PageBorders,
    codepage, endnotes, kt, lists, notes, runs, Bookmark, Comment, Doc, DocError, Image, Look, Looks, PStyle, PageSetup, Para, RevBy, Run, SectionHeads, SectionProps, TextBox,
};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

/// Where the content of a group goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Dest {
    /// To the paragraphs of the story.
    Text,
    /// Nowhere.
    Skip,
    Fonts,
    Colors,
    Styles,
    Lists,
    /// `\leveltext`: the bytes 0 to 8 stand for the numbers of the levels.
    LevelText,
    Pict,
    /// A drawing object: only its text, its properties and its pictures count.
    Shape,
    /// The instruction of a field, the label of a list item, and the other short texts that `Reader::close` uses.
    Field,
    Label,
    PnBefore,
    PnAfter,
    PropName,
    PropValue,
    BookStart,
    NoteId,
    NoteAuthor,
    NoteDate,
    RangeStart,
    RangeEnd,
    RevAuthors,
    FormItem,
    Title,
    Author,
    Subject,
}

/// The letters: what `\plain` sets back.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Ch {
    pub b: bool,
    pub i: bool,
    u: bool,
    u_style: i32,
    spacing: f32,
    small_caps: bool,
    strike: bool,
    dstrike: bool,
    caps: bool,
    hidden: bool,
    /// Half points.
    pub fs: i32,
    /// The fonts of plain letters, of accented letters and of Asian text (-1: that of the document), and which of them is on.
    fonts: [i32; 3],
    slot: usize,
    picked: bool,
    /// The code page that `\cchs` asks for (0: that of the font).
    page: u32,
    pub cf: i32,
    hl: i32,
    va: i32,
    /// A recorded change: 1 put in, 2 taken out, with its author and date.
    rev: i32,
    rev_by: i32,
    rev_at: i32,
}

impl Default for Ch {
    fn default() -> Ch {
        Ch { b: false, i: false, u: false, u_style: 0, spacing: 0.0, small_caps: false, strike: false, dstrike: false, caps: false, hidden: false, fs: 0, fonts: [-1; 3], slot: 0, picked: false, page: 0, cf: 0, hl: 0, va: 0, rev: 0, rev_by: 0, rev_at: 0 }
    }
}

impl Ch {
    pub(super) fn font(&self) -> i32 {
        self.fonts[self.slot]
    }

    fn set_font(&mut self, n: i32) {
        if self.picked {
            self.fonts[self.slot] = n;
        } else {
            self.fonts = [n; 3];
        }
    }

    fn pick(&mut self, slot: usize) {
        self.slot = slot;
        self.picked = true;
    }
}

/// The side whose line `\brdrw`, `\brdrcf` and the kinds of line set.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub(super) enum Side {
    #[default]
    None,
    Para(usize),
    ParaAll,
    Cell(usize),
    Row(usize),
    /// Of the page.
    Page(usize),
}

/// The paragraph: what `\pard` sets back.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Pf {
    align: i32,
    before: Option<f32>,
    after: Option<f32>,
    /// In twips, and whether it counts lines.
    line: Option<i32>,
    lines: bool,
    pub left: Option<f32>,
    pub first: Option<f32>,
    right: f32,
    keep_next: Option<bool>,
    keep_lines: Option<bool>,
    widow: Option<bool>,
    page_break: bool,
    pub stops: Vec<Stop>,
    stop: Stop,
    rules: [Option<Rule>; 4],
    shade: (i32, i32, i32),
    style: Option<i32>,
    outline: Option<i32>,
    no_line_numbers: bool,
    /// The list and the level in it.
    /// The list of the paragraph (`\ls`); a file can have a list with the number 0.
    ls: Option<i32>,
    ilvl: i32,
    pn: Option<Rc<Pn>>,
    in_table: bool,
    depth: i32,
}

/// The settings of a group.
#[derive(Clone)]
pub(super) struct St {
    pub ch: Ch,
    pub pf: Rc<Pf>,
    pub dest: Dest,
    /// The bytes that stand for a `\u` character in a program that does not know it.
    uc: i32,
    link: Option<Rc<str>>,
    side: Side,
    /// The row properties are those of a table in a cell.
    inner_row: bool,
    /// The next group in this one is the version of a text for old programs.
    old_first: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Body,
    /// The kind of page (0 all or odd, 1 the first, 2 even) and whether it is a footer.
    Head(u8, bool),
    Foot,
    End,
    Box,
    Comment,
}

/// Something that belongs to the paragraph that is being read.
enum Anchor {
    Comment(usize),
    Book(String),
}

struct Story {
    kind: Kind,
    /// How many groups were open when it began, its own included.
    depth: usize,
    out: Vec<Para>,
    runs: Vec<Run>,
    sb: String,
    /// The look of the letters in `sb`.
    ch: Ch,
    link: Option<Rc<str>>,
    /// Pictures and text boxes of the paragraph, and how many of them stand before its text.
    blocks: Vec<Para>,
    ahead: usize,
    pics: Vec<Inline>,
    page_break: bool,
    /// The break of `page_break` is one to the next column.
    col_break: bool,
    label: Option<String>,
    max_fs: i32,
    levels: Vec<Level>,
    /// The first paragraph after the start of a row, while no cell of it has ended.
    row_from: Option<usize>,
    anchors: Vec<Anchor>,
}

impl Story {
    fn new(kind: Kind, depth: usize) -> Story {
        Story { kind, depth, out: Vec::new(), runs: Vec::new(), sb: String::new(), ch: Ch::default(), link: None, blocks: Vec::new(), ahead: 0, pics: Vec::new(), page_break: false, col_break: false, label: None, max_fs: 0, levels: Vec::new(), row_from: None, anchors: Vec::new() }
    }

    fn no_text(&self) -> bool {
        self.sb.is_empty() && self.runs.is_empty()
    }

    fn block(&mut self, p: Para) {
        if self.no_text() {
            self.ahead = self.blocks.len() + 1;
        }
        self.blocks.push(p);
    }
}

/// A short text that is being read, with the group that it belongs to.
struct Cap {
    depth: usize,
    dest: Dest,
    text: String,
}

struct Field {
    depth: usize,
    inst: String,
    done: bool,
    /// The text of the story where the result begins.
    from: usize,
    /// A form field: its type (0 text, 1 box, 2 list), its value and the items of the list.
    form: i32,
    value: i32,
    items: Vec<String>,
}

struct Pict {
    depth: usize,
    half: Option<u8>,
    bytes: Vec<u8>,
    bitmap: bool,
    w: f32,
    h: f32,
    px: (i32, i32),
    scale: (f32, f32),
    /// What is cut off at the left, the right, the top and the bottom, in points.
    crop: [f32; 4],
}

#[derive(Default)]
struct Shape {
    depth: usize,
    name: String,
    kind: i32,
    fill: Option<i32>,
    filled: bool,
    word_art: String,
    text: Vec<Para>,
    pics: Vec<Para>,
    page: bool,
}

struct Font {
    name: String,
    page: Option<u32>,
    symbol: bool,
}

struct Style {
    name: String,
    ch: Ch,
    pf: Rc<Pf>,
}

/// The headers and footers of a section: [kind][footer].
type Heads = [[Option<Vec<Para>>; 2]; 3];

pub(super) struct Reader {
    pub st: St,
    stack: Vec<St>,
    stories: Vec<Story>,
    caps: Vec<Cap>,
    fields: Vec<Field>,
    picts: Vec<Pict>,
    shapes: Vec<Shape>,
    /// The next control word stands after `\*`.
    star: bool,
    opened: bool,
    /// Characters of a stand-in that are still to be left out.
    drop: i32,
    /// The first byte of a two-byte character, and the first half of a character of two units.
    lead: Option<u8>,
    high: Option<u32>,
    fonts: HashMap<i32, Font>,
    font_now: i32,
    ansi: u32,
    pub colors: Vec<i32>,
    rgb: [Option<i32>; 3],
    deff: i32,
    styles: HashMap<i32, Style>,
    style_now: Option<(i32, Ch, Rc<Pf>)>,
    pub lists: Lists,
    authors: Vec<String>,
    states: geo::States,
    page: PageSetup,
    sec: PageSetup,
    /// The column that `\\colw` and `\\colsr` speak of.
    col_no: usize,
    /// Where the sections end that are complete.
    ends: Vec<(usize, PageSetup)>,
    same_section: bool,
    heads: Heads,
    all_heads: Vec<Heads>,
    first_page: bool,
    /// The sections with a first page of their own.
    titled: Vec<usize>,
    facing: bool,
    show_back: bool,
    back: i32,
    tab: f32,
    pub def: Def,
    pub inner: Def,
    footnotes: Vec<String>,
    endnotes: Vec<String>,
    comments: Vec<Comment>,
    comment_ids: Vec<String>,
    ranges: HashMap<String, String>,
    open_ranges: Vec<String>,
    note: (String, String, String),
    books: Vec<Bookmark>,
    watermark: String,
    /// The title, the author and the subject, for the fields that show them.
    info: (String, String, String),
}

fn tw(n: Option<i32>) -> f32 {
    n.unwrap_or(0) as f32 / 20.0
}

fn on(n: Option<i32>) -> bool {
    n != Some(0)
}

/// Groups that hold no text of the document and that have no `\*` before their name.
const NO_TEXT: &[&str] = &[
    "generator", "rsidtbl", "themedata", "colorschememapping", "datastore", "xmlnstbl", "latentstyles", "filetbl", "nonshppict", "objdata", "objclass",
    "objname", "xe", "tc", "tcn", "template", "private", "falt", "panose", "fontemb", "fontfile", "ftnsep", "ftnsepc", "ftncn", "aftnsep", "aftnsepc", "aftncn",
    "listname", "levelnumbers", "listpicture", "picprop", "blipuid", "bkmkend", "nonesttables", "datafield", "ffname", "ffhelptext", "ffstattext", "ffdeftext",
    "ffformat", "ffentrymcr", "ffexitmcr", "pnseclvl", "revtim", "mmathPr", "mmathPict", "keywords",
];

/// Reads an RTF file.
pub fn read(bytes: &[u8]) -> Result<Doc, DocError> {
    let start = bytes.iter().position(|b| !b.is_ascii_whitespace() && *b != 0).unwrap_or(0);
    // Some programs write a byte-order mark in front of the file.
    let src = bytes[start..].strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&bytes[start..]);
    if !src.starts_with(b"{\\rtf") {
        return Err(DocError("Not an RTF file".into()));
    }
    let mut r = Reader {
        st: St { ch: Ch::default(), pf: Rc::default(), dest: Dest::Text, uc: 1, link: None, side: Side::None, inner_row: false, old_first: false },
        stack: Vec::new(),
        stories: vec![Story::new(Kind::Body, 0)],
        caps: Vec::new(),
        fields: Vec::new(),
        picts: Vec::new(),
        shapes: Vec::new(),
        star: false,
        opened: false,
        drop: 0,
        lead: None,
        high: None,
        fonts: HashMap::new(),
        font_now: 0,
        ansi: 1252,
        colors: Vec::new(),
        rgb: [None; 3],
        deff: 0,
        styles: HashMap::new(),
        style_now: None,
        lists: Lists::default(),
        authors: Vec::new(),
        states: Default::default(),
        page: PageSetup::default(),
        sec: PageSetup::default(),
        col_no: 0,
        ends: Vec::new(),
        same_section: false,
        heads: Heads::default(),
        all_heads: Vec::new(),
        first_page: false,
        titled: Vec::new(),
        facing: false,
        show_back: false,
        back: 0,
        tab: 0.0,
        def: Def::default(),
        inner: Def::default(),
        footnotes: Vec::new(),
        endnotes: Vec::new(),
        comments: Vec::new(),
        comment_ids: Vec::new(),
        ranges: HashMap::new(),
        open_ranges: Vec::new(),
        note: Default::default(),
        books: Vec::new(),
        watermark: String::new(),
        info: Default::default(),
    };
    let mut lex = Lex::new(src);
    while let Some(t) = lex.next() {
        r.token(t);
        if let (Tok::Text(_), Some(lead)) = (t, r.lead) {
            let page = r.code_page();
            if let Some(b) = lex.second_byte(|b| codepage::decode2(page, lead, b).is_some()) {
                r.bytes(&[b]);
            }
        }
        // What stands after the end of the file's own group is no part of it.
        if r.stack.is_empty() {
            break;
        }
    }
    // A file that was cut short has groups that are still open.
    while !r.stack.is_empty() {
        r.close();
    }
    Ok(r.finish())
}

impl Reader {
    // ------------------------------------------------------------------ groups

    fn token(&mut self, t: Tok) {
        // `\*` counts only at the start of a group; some programs write it in the middle of the text.
        let first = std::mem::replace(&mut self.opened, t == Tok::Open);
        if !matches!(t, Tok::Word(..)) {
            self.star = t == Tok::Sign(b'*') && first;
        }
        match t {
            Tok::Open => {
                self.drop = 0;
                self.lead = None;
                let old = std::mem::take(&mut self.st.old_first);
                self.stack.push(self.st.clone());
                if old {
                    self.st.dest = Dest::Skip;
                }
                // Each style of the table of styles has a group.
                if self.st.dest == Dest::Styles && !self.caps.iter().any(|c| c.dest == Dest::Styles) {
                    self.cap(Dest::Styles);
                    self.st.ch = Ch::default();
                    self.st.pf = Rc::default();
                }
            }
            Tok::Close => {
                self.drop = 0;
                self.lead = None;
                self.close();
            }
            Tok::Hex(b) => {
                if self.drop > 0 {
                    self.drop -= 1;
                } else if matches!(b, 10 | 13) && self.st.dest == Dest::Text {
                    self.end_para(false);
                } else {
                    self.bytes(&[b]);
                }
            }
            Tok::Text(b) => {
                let n = (self.drop.max(0) as usize).min(b.len());
                self.drop -= n as i32;
                self.bytes(&b[n..]);
            }
            Tok::Bin(b) => {
                if let (Dest::Pict, Some(p)) = (self.st.dest, self.picts.last_mut()) {
                    p.bytes.extend_from_slice(b);
                }
            }
            Tok::Sign(c) => self.sign(c),
            Tok::Word(w, n) => {
                let star = std::mem::take(&mut self.star);
                if self.st.dest == Dest::Skip {
                    return;
                }
                if self.drop > 0 && symbol(w).is_some() {
                    self.drop -= 1;
                    return;
                }
                self.drop = 0;
                self.word(w, n, star);
            }
        }
    }

    fn sign(&mut self, c: u8) {
        if c == b'*' {
            return;
        }
        if self.drop > 0 && c != b'\n' {
            self.drop -= 1;
            return;
        }
        match c {
            b'\\' | b'{' | b'}' => self.put(&(c as char).to_string()),
            b'~' => self.put("\u{A0}"),
            b'_' => self.put("\u{2011}"),
            b'-' => {}
            b'\t' => self.put("\t"),
            // A line end after a backslash is the end of a paragraph.
            b'\n' if self.st.dest != Dest::Skip => self.word("par", None, false),
            _ => {}
        }
    }

    fn cap(&mut self, dest: Dest) {
        self.st.dest = dest;
        self.caps.push(Cap { depth: self.stack.len(), dest, text: String::new() });
    }

    fn story(&mut self, kind: Kind) {
        self.st.dest = Dest::Text;
        self.st.pf = Rc::default();
        self.st.link = None;
        self.st.ch = Ch { rev: 0, ..self.st.ch };
        self.stories.push(Story::new(kind, self.stack.len()));
    }

    /// The end of a group: what it held goes to its place, with the settings of the group around it.
    fn close(&mut self) {
        let depth = self.stack.len();
        if self.stories.len() > 1 && self.stories.last().is_some_and(|s| s.depth == depth) {
            self.finish_story();
        }
        // The last paragraph can end with the group of the document: it keeps the settings of that group.
        if depth == 1 && self.st.dest == Dest::Text && self.stories.len() == 1 && !self.stories[0].no_text() {
            self.end_para(false);
        }
        if self.st.dest == Dest::Lists {
            let ch = &self.st.ch;
            let look = (if ch.font() >= 0 { self.font_name(ch.font()) } else { None }, self.color(ch.cf));
            self.lists.close(depth, &self.st, look);
        }
        if self.st.dest == Dest::Styles && self.caps.last().is_some_and(|c| c.depth == depth) {
            self.style_now = Some((self.st.pf.style.unwrap_or(0), self.st.ch, self.st.pf.clone()));
        }
        let Some(back) = self.stack.pop() else { return };
        self.st = back;
        while self.caps.last().is_some_and(|c| c.depth == depth) {
            if let Some(c) = self.caps.pop() {
                self.captured(c);
            }
        }
        if self.picts.last().is_some_and(|p| p.depth == depth) {
            if let Some(p) = self.picts.pop() {
                self.picture(p);
            }
        }
        if self.shapes.last().is_some_and(|s| s.depth == depth) {
            if let Some(s) = self.shapes.pop() {
                self.shape(s);
            }
        }
        if self.fields.last().is_some_and(|f| f.depth == depth) {
            if let Some(f) = self.fields.pop() {
                self.field(f);
            }
        }
        if let Some(pn) = self.lists.pn_done(depth) {
            Rc::make_mut(&mut self.st.pf).pn = Some(Rc::new(pn));
        }
    }

    // ------------------------------------------------------------------ text

    fn code_page(&self) -> u32 {
        if self.st.ch.page != 0 {
            return self.st.ch.page;
        }
        let f = if self.st.dest == Dest::Fonts { self.font_now } else { self.st.ch.font() };
        self.fonts.get(&if f >= 0 { f } else { self.deff }).and_then(|f| f.page).unwrap_or(self.ansi)
    }

    /// Bytes of text in the code page of the font. A Japanese, Chinese or Korean character has two of them.
    fn bytes(&mut self, b: &[u8]) {
        match self.st.dest {
            Dest::Skip | Dest::Shape => return,
            Dest::Pict => {
                let Some(p) = self.picts.last_mut() else { return };
                for d in b.iter().filter_map(|b| (*b as char).to_digit(16)) {
                    match p.half.take() {
                        Some(h) => p.bytes.push(h << 4 | d as u8),
                        None => p.half = Some(d as u8),
                    }
                }
                return;
            }
            Dest::LevelText if b.len() == 1 && b[0] < 32 => return self.put(&(b[0] as char).to_string()),
            _ => {}
        }
        if self.lead.is_none() && b.is_ascii() {
            return self.put(std::str::from_utf8(b).unwrap_or(""));
        }
        let cp = self.code_page();
        if cp == 65001 {
            return self.put(&String::from_utf8_lossy(b));
        }
        let symbol = self.st.dest != Dest::Fonts && self.fonts.get(&self.st.ch.font()).is_some_and(|f| f.symbol);
        let mut out = String::with_capacity(b.len());
        for &b in b {
            if let Some(lead) = self.lead.take() {
                out.push(codepage::decode2(cp, lead, b).unwrap_or('\u{FFFD}'));
            } else if symbol && b >= 0x80 {
                // Fonts of signs have their characters in the private area, as Word writes them.
                out.extend(char::from_u32(0xF000 + u32::from(b)));
            } else if codepage::is_lead(cp, b) {
                self.lead = Some(b);
            } else {
                out.push(codepage::decode(cp, b).unwrap_or_else(|| super::cp1252(b)));
            }
        }
        self.put(&out);
    }

    /// One unit of `\uN`: two of them can make one character.
    fn unit(&mut self, u: u32) {
        match (self.high.take(), u) {
            (Some(h), 0xDC00..=0xDFFF) => {
                let c = char::from_u32(0x10000 + ((h - 0xD800) << 10) + (u - 0xDC00)).unwrap_or('\u{FFFD}');
                self.put_text(&c.to_string());
            }
            (h, 0xD800..=0xDBFF) => {
                if h.is_some() {
                    self.put_text("\u{FFFD}");
                }
                self.high = Some(u);
            }
            (h, _) => {
                if h.is_some() {
                    self.put_text("\u{FFFD}");
                }
                self.put_text(&char::from_u32(u).unwrap_or('\u{FFFD}').to_string());
            }
        }
    }

    fn put(&mut self, s: &str) {
        if !s.is_empty() && self.high.take().is_some() {
            self.put_text("\u{FFFD}");
        }
        self.put_text(s);
    }

    fn put_text(&mut self, s: &str) {
        if s.is_empty() {
            return;
        }
        match self.st.dest {
            Dest::Skip | Dest::Shape | Dest::Pict | Dest::Lists => {}
            Dest::Fonts => self.font_text(s),
            Dest::Colors => {
                for _ in s.matches(';') {
                    let c = std::mem::take(&mut self.rgb);
                    let v = |k: usize| c[k].unwrap_or(0).clamp(0, 255);
                    self.colors.push(if c == [None; 3] { 0 } else { (0xFF << 24) | v(0) << 16 | v(1) << 8 | v(2) });
                }
            }
            Dest::Text => {
                for id in &self.open_ranges {
                    if let (Some(t), 1) = (self.ranges.get_mut(id), self.stories.len()) {
                        t.push_str(s);
                    }
                }
                let (ch, link) = (self.st.ch, self.st.link.clone());
                self.flush_if(|st| st.ch != ch || st.link != link);
                if let Some(st) = self.stories.last_mut() {
                    st.ch = ch;
                    st.link = link;
                    st.sb.push_str(s);
                    if !kt::blank(s) {
                        st.max_fs = st.max_fs.max(ch.fs);
                    }
                }
            }
            _ => {
                if let Some(c) = self.caps.last_mut() {
                    c.text.push_str(s);
                }
            }
        }
    }

    fn font_text(&mut self, s: &str) {
        for (k, part) in s.split(';').enumerate() {
            if k > 0 {
                // "Arial CYR" and the like are the names that old Windows gave to one font with several code pages.
                let old = [(" cyr", 1251), (" ce", 1250), (" greek", 1253), (" tur", 1254), (" baltic", 1257), (" (hebrew)", 1255), (" (arabic)", 1256), (" (vietnamese)", 1258)];
                if let Some(f) = self.fonts.get_mut(&self.font_now) {
                    f.name = f.name.trim().to_string();
                    if let Some((end, page)) = old.iter().find(|(e, _)| f.name.to_lowercase().ends_with(e)) {
                        f.name.truncate(f.name.len() - end.len());
                        f.page = Some(*page);
                    }
                }
                self.font_now = i32::MIN;
            }
            if let Some(f) = self.fonts.get_mut(&self.font_now) {
                f.name.push_str(part);
            }
        }
    }

    pub fn color(&self, i: i32) -> i32 {
        usize::try_from(i).ok().and_then(|i| self.colors.get(i)).copied().unwrap_or(0)
    }

    /// A colour made of a share (in hundredths of a percent) of one colour over another.
    pub fn mix(&self, (share, fore, back): (i32, i32, i32)) -> i32 {
        let (f, b) = (self.color(fore), self.color(back));
        if share <= 0 {
            return b;
        }
        let (f, b) = (if f == 0 { 0xFF000000u32 as i32 } else { f }, if b == 0 { -1 } else { b });
        let s = share.clamp(0, 10_000);
        let one = |k: i32| (((f >> k) & 255) * s + ((b >> k) & 255) * (10_000 - s) + 5_000) / 10_000;
        (0xFF << 24) | one(16) << 16 | one(8) << 8 | one(0)
    }

    fn font_name(&self, f: i32) -> Option<String> {
        self.fonts.get(&if f >= 0 { f } else { self.deff }).map(|f| f.name.clone()).filter(|n| !n.is_empty())
    }

    fn rev(&self, ch: &Ch) -> Option<Arc<RevBy>> {
        (ch.rev != 0).then(|| Arc::new(RevBy { author: usize::try_from(ch.rev_by).ok().and_then(|k| self.authors.get(k)).cloned().unwrap_or_default(), date: super::date(ch.rev_at) }))
    }

    fn flush(&mut self) {
        self.flush_if(|_| true);
    }

    fn flush_if(&mut self, f: impl Fn(&Story) -> bool) {
        let Some(st) = self.stories.last_mut().filter(|s| !s.sb.is_empty() && f(s)) else { return };
        let (c, text, link) = (st.ch, std::mem::take(&mut st.sb), st.link.clone());
        let run = Run {
            text,
            b: c.b,
            i: c.i,
            u: c.u,
            size: if c.fs > 0 { c.fs as f32 / 2.0 } else { 0.0 },
            color: self.color(c.cf),
            font: self.font_name(c.font()),
            strike: c.strike,
            hl: self.color(c.hl),
            va: c.va,
            link: link.map(|l| l.to_string()),
            rev: c.rev,
            by: self.rev(&c),
            u_style: c.u_style,
            spacing: c.spacing,
            small_caps: c.small_caps,
            double_strike: c.dstrike,
            caps: c.caps,
            hidden: c.hidden,
            ..Default::default()
        };
        if let Some(st) = self.stories.last_mut() {
            st.runs.push(run);
        }
    }

    // ------------------------------------------------------------------ paragraphs

    fn body(&self) -> bool {
        self.stories.len() == 1
    }

    /// The app style of the paragraph, from the name or the level of its style in the file.
    fn style_of(&self, pf: &Pf) -> PStyle {
        pf.style.and_then(|n| self.styles.get(&n)).map_or(PStyle::Body, |s| app_style(&s.name, s.pf.outline))
    }

    fn make_para(&mut self) -> Para {
        self.flush();
        let pf = self.st.pf.clone();
        let Some(st) = self.stories.last_mut() else { return Para::default() };
        let (runs, label, max_fs) = (runs::norm(std::mem::take(&mut st.runs)), st.label.take(), std::mem::take(&mut st.max_fs));
        let runs = crate::doc::art::with_objects(runs, std::mem::take(&mut st.pics));
        let mut style = self.style_of(&pf);
        let mut g = Geo { right: (pf.right != 0.0).then_some(pf.right), stops: pf.stops.clone(), rules: pf.rules, ..Default::default() };
        if !pf.stops.is_empty() {
            g.stops.sort_by(|a, b| a.at.total_cmp(&b.at));
        }
        for r in g.rules.iter_mut().flatten() {
            r.color = self.color(r.color);
        }
        g.rules.iter_mut().for_each(|r| *r = r.filter(|r| r.width > 0.0));
        let shade = self.mix(pf.shade);
        g.shade = (shade != 0).then_some(shade);
        let mut p = Para::default();
        // The list: from the table of lists, from the settings of old programs, or only from the label.
        let plain = style == PStyle::Body;
        if let Some(item) = self.lists.item(pf.ls, pf.ilvl, pf.pn.as_deref()) {
            if plain && item.shows {
                style = if item.bullet { PStyle::Bullet } else { PStyle::Number };
                p.level = item.level;
                p.start = if item.bullet { 0 } else { lists::stated(item.number) };
            } else if item.shows {
                g.numbered = item.level as u8 + 1;
            }
            if !item.bullet && item.shows {
                let stated = self.states.state(&item.shape, item.level as usize, item.number);
                if !plain {
                    p.start = stated;
                }
            }
            if !item.shows {
                let l = &item.shape.levels[item.level as usize];
                p.indent = if pf.left.is_none() { l.left } else { 0.0 };
                p.first_line = if pf.first.is_none() { l.first } else { 0.0 };
            } else {
                g.list = Some(item.shape);
                g.left = pf.left;
                g.first = pf.first;
            }
        } else if let (Some(l), true) = (label.filter(|l| !l.trim().is_empty()), plain) {
            style = if l.chars().any(|c| c.is_alphanumeric()) { PStyle::Number } else { PStyle::Bullet };
        }
        // Programs without styles show a heading only by its size.
        if style == PStyle::Body && self.styles.is_empty() {
            style = match max_fs {
                44.. => PStyle::Title,
                36.. => PStyle::H1,
                30.. => PStyle::H2,
                _ => PStyle::Body,
            };
        }
        p.style = style;
        p.runs = runs;
        p.align = pf.align;
        // The file writes the spaces of a style in each paragraph, so a missing one is no space.
        let styled = style != PStyle::Body && !self.styles.is_empty();
        p.before = pf.before.or(styled.then_some(0.0));
        p.after = pf.after.or(styled.then_some(0.0));
        match pf.line {
            Some(v) if v != 0 && pf.lines => p.line = Some((v.unsigned_abs() as f32 / 240.0).clamp(0.25, 20.0)),
            Some(v) if v < 0 => g.line = Some(LineRule::Exact((v.unsigned_abs() as f32 / 20.0).min(1584.0))),
            Some(v) if v > 0 => g.line = Some(LineRule::AtLeast((v as f32 / 20.0).min(1584.0))),
            _ => {}
        }
        if let Some(v) = pf.left {
            p.indent = v;
        }
        if let Some(v) = pf.first {
            p.first_line = v;
        }
        (p.keep_next, p.keep_lines, p.widow) = (pf.keep_next, pf.keep_lines, pf.widow);
        p.no_line_numbers = pf.no_line_numbers;
        let ch = self.st.ch;
        p.hidden = ch.hidden;
        p.end_rev = ch.rev;
        p.end_by = self.rev(&ch);
        if p.runs.is_empty() && ch.fs > 0 && !self.styles.is_empty() {
            g.end_size = ch.fs as f32 / 2.0;
        }
        p.geo = g.packed();
        p
    }

    /// The end of a paragraph (`\par`), or of the last one in a cell.
    fn end_para(&mut self, cell_end: bool) {
        let mut p = self.make_para();
        let pf = self.st.pf.clone();
        let deep = if pf.in_table || pf.depth > 0 { pf.depth.clamp(1, 20) as usize } else { 0 };
        let Some(st) = self.stories.last_mut() else { return };
        p.col_break = std::mem::take(&mut st.col_break) && st.page_break;
        p.page_break = std::mem::take(&mut st.page_break) || pf.page_break;
        let mut blocks = std::mem::take(&mut st.blocks);
        let after = blocks.split_off(std::mem::take(&mut st.ahead).min(blocks.len()));
        let empty = p.runs.is_empty();
        let align = p.align;
        blocks.iter_mut().for_each(|b| b.align = align);
        let mut all = blocks;
        if empty && (!all.is_empty() || !after.is_empty()) {
            // The paragraph of a picture. Whether the platform can show a picture that is not PNG or JPEG is not known yet: a
            // stand-in keeps the place of one that it cannot.
            if all.iter().filter_map(|b| b.image.as_ref()).any(|im| !im.ready()) {
                all.insert(0, Para { stand_in: true, ..p });
            } else if let Some(b) = all.first_mut() {
                (b.page_break, b.col_break) = (p.page_break, p.col_break);
            }
        } else if !(empty && cell_end && self.cell_has_more(deep)) {
            all.push(p);
        }
        all.extend(after.into_iter().map(|b| Para { align, ..b }));
        for p in all {
            self.push(p, deep);
        }
    }

    /// Whether the cell already has its last paragraph: a table in a cell has an empty one after it.
    fn cell_has_more(&self, deep: usize) -> bool {
        self.stories.last().and_then(|s| s.levels.get(deep.max(1) - 1)).and_then(|l| l.cell.last()).is_some_and(|p| p.table.is_some())
    }

    fn push(&mut self, p: Para, deep: usize) {
        self.settle(deep);
        let body = self.body();
        let Some(st) = self.stories.last_mut() else { return };
        if deep > 0 {
            while st.levels.len() < deep {
                st.levels.push(Level::default());
            }
            st.levels[deep - 1].cell.push(p);
            return;
        }
        st.out.push(p);
        let at = st.out.len() - 1;
        if body {
            self.anchor(at);
        }
    }

    fn anchor(&mut self, at: usize) {
        let Some(st) = self.stories.last_mut() else { return };
        for a in std::mem::take(&mut st.anchors) {
            match a {
                Anchor::Comment(k) => {
                    if let Some(c) = self.comments.get_mut(k) {
                        c.para = Some(at);
                    }
                }
                Anchor::Book(name) => self.books.push(Bookmark { name, para: Some(at) }),
            }
        }
    }

    /// Ends the tables that are deeper than `deep` cells.
    fn settle(&mut self, deep: usize) {
        let width = self.sec.text_width();
        while self.stories.last().is_some_and(|s| s.levels.len() > deep) {
            let Some(st) = self.stories.last_mut() else { return };
            // A row that has only begun: the paragraphs after its start can still be its cells.
            if deep == 0 && st.row_from.is_some() && st.levels.len() == 1 && st.levels[0].rows.is_empty() {
                return;
            }
            let Some(mut l) = st.levels.pop() else { return };
            l.end_row(if deep == 0 { &self.def } else { &self.inner });
            // A break before the first paragraph of a table is that of the table.
            let first = l.rows.first_mut().and_then(|r| r.1.first_mut()).and_then(|c| c.first_mut());
            let (page_break, col_break) = first.map_or((false, false), |p| (std::mem::take(&mut p.page_break), std::mem::take(&mut p.col_break)));
            let Some(t) = l.table(self, width) else { continue };
            let p = Para { table: Some(t), page_break, col_break, ..Para::default() };
            let above = self.stories.last().map_or(0, |s| s.levels.len());
            let body = self.body();
            let Some(st) = self.stories.last_mut() else { return };
            if above > 0 {
                st.levels[above - 1].cell.push(p);
                continue;
            }
            // The text after the start of a row that never came stands after the table.
            let at = st.row_from.take().map_or(st.out.len(), |k| k.min(st.out.len()));
            st.out.insert(at, p);
            if body {
                self.anchor(at);
            }
        }
    }

    /// `\cell` and `\nestcell`.
    fn end_cell(&mut self, inner: bool) {
        let deep = if inner { self.st.pf.depth.clamp(2, 20) as usize } else { 1 };
        // Some programs leave out `\intbl`: the paragraphs since the start of the row are then those of its cell.
        let pf = Rc::make_mut(&mut self.st.pf);
        let (was, depth) = (pf.in_table, pf.depth);
        pf.in_table = true;
        pf.depth = deep as i32;
        if let Some(st) = self.stories.last_mut().filter(|_| deep == 1) {
            if let Some(from) = st.row_from.filter(|k| *k < st.out.len()) {
                let ps: Vec<Para> = st.out.drain(from..).collect();
                if st.levels.is_empty() {
                    st.levels.push(Level::default());
                }
                st.levels[0].cell.extend(ps);
            }
        }
        self.end_para(true);
        self.settle(deep);
        if let Some(st) = self.stories.last_mut() {
            if let Some(l) = st.levels.get_mut(deep - 1) {
                l.end_cell();
            }
            if deep == 1 && st.row_from.is_some() {
                st.row_from = Some(st.out.len());
            }
        }
        let pf = Rc::make_mut(&mut self.st.pf);
        (pf.in_table, pf.depth) = (was, depth);
    }

    fn end_row(&mut self, inner: bool) {
        let deep = if inner { self.st.pf.depth.clamp(2, 20) as usize } else { 1 };
        self.settle(deep);
        let def = if inner { &self.inner } else { &self.def };
        let Some(st) = self.stories.last_mut() else { return };
        if let Some(l) = st.levels.get_mut(deep - 1) {
            l.end_row(def);
        }
        if deep == 1 {
            st.row_from = None;
        }
    }

    // ------------------------------------------------------------------ what a group gives at its end

    fn finish_story(&mut self) {
        let left = self.stories.last().is_some_and(|s| !s.no_text() || !s.blocks.is_empty() || !s.pics.is_empty());
        if left {
            self.end_para(false);
        }
        if let Some(s) = self.stories.last_mut() {
            s.row_from = None;
        }
        self.settle(0);
        let Some(s) = self.stories.pop() else { return };
        let mut ps = s.out;
        match s.kind {
            Kind::Head(kind, footer) => {
                while ps.len() > 1 && ps.last().is_some_and(blank) {
                    ps.pop();
                }
                self.heads[kind as usize][usize::from(footer)] = Some(ps);
            }
            Kind::Foot | Kind::End => {
                let text = kt::trim(&super::text_of(&ps)).to_string();
                // The mark goes where the note stands, with the look of the text around it.
                let (list, mark) = if s.kind == Kind::Foot { (&mut self.footnotes, notes::sup as fn(usize) -> String) } else { (&mut self.endnotes, endnotes::sup as fn(usize) -> String) };
                list.push(text);
                let before = self.stories.last().and_then(|s| s.sb.chars().last().or_else(|| s.runs.last()?.text.chars().last()));
                let mark = notes::beside(before, mark(list.len()));
                if let Some(back) = self.stack.last().filter(|b| b.dest == Dest::Text).cloned() {
                    let now = std::mem::replace(&mut self.st, St { ch: Ch { va: 0, ..back.ch }, ..back });
                    self.put(&mark);
                    self.st = now;
                }
            }
            Kind::Box => {
                while ps.last().is_some_and(blank) {
                    ps.pop();
                }
                match self.shapes.last_mut() {
                    Some(sh) => sh.text.append(&mut ps),
                    None => self.shape(Shape { text: ps, ..Default::default() }),
                }
            }
            Kind::Comment => {
                let (id, author, date) = std::mem::take(&mut self.note);
                let at = self.comments.len();
                self.comments.push(Comment { author, date, text: kt::trim(&super::text_of(&ps)).to_string(), ..Default::default() });
                self.comment_ids.push(id);
                if let Some(b) = self.stories.first_mut() {
                    b.anchors.push(Anchor::Comment(at));
                }
            }
            Kind::Body => {}
        }
    }

    fn captured(&mut self, c: Cap) {
        let text = c.text;
        match c.dest {
            Dest::Styles => {
                // `\s1 ... heading 1;` in a group of its own.
                let name = text.trim().trim_end_matches(';').trim();
                if let Some(k) = self.style_now.take().filter(|k| k.0 >= 0 && !name.is_empty()) {
                    self.styles.insert(k.0, Style { name: name.into(), ch: k.1, pf: k.2 });
                }
            }
            Dest::Field => {
                if let Some(f) = self.fields.last_mut() {
                    f.inst.push_str(&text);
                }
            }
            Dest::Label => {
                if let Some(s) = self.stories.last_mut() {
                    s.label = Some(text);
                }
            }
            Dest::PnBefore => self.lists.pn_text(true, text),
            Dest::PnAfter => self.lists.pn_text(false, text),
            Dest::LevelText => self.lists.level_text(text),
            Dest::PropName => {
                if let Some(s) = self.shapes.last_mut() {
                    s.name = text.trim().into();
                }
            }
            Dest::PropValue => self.prop(text.trim()),
            Dest::BookStart => {
                let name = text.trim();
                // Names that start with a line are Word's own.
                if !name.is_empty() && !name.starts_with('_') {
                    if let Some(b) = self.stories.first_mut() {
                        b.anchors.push(Anchor::Book(name.into()));
                    }
                }
            }
            Dest::Title => self.info.0 = text,
            Dest::Author => self.info.1 = text,
            Dest::Subject => self.info.2 = text,
            Dest::NoteId => self.note.0 = text.trim().into(),
            Dest::NoteAuthor => self.note.1 = text.trim().into(),
            Dest::NoteDate => self.note.2 = super::date(text.trim().parse().unwrap_or(0)),
            Dest::RangeStart => {
                let id = text.trim().to_string();
                self.ranges.insert(id.clone(), String::new());
                self.open_ranges.push(id);
            }
            Dest::RangeEnd => self.open_ranges.retain(|r| r != text.trim()),
            Dest::RevAuthors => self.authors.extend(text.split(';').map(|t| t.trim().to_string()).take(text.matches(';').count())),
            Dest::FormItem => {
                if let Some(f) = self.fields.last_mut() {
                    f.items.push(text);
                }
            }
            _ => {}
        }
    }

    fn prop(&mut self, v: &str) {
        let n = v.parse::<i64>().unwrap_or(0) as i32;
        // The colours have blue first.
        let color = (0xFF << 24) | (n & 0xFF) << 16 | (n & 0xFF00) | (n >> 16) & 0xFF;
        let Some(s) = self.shapes.last_mut() else { return };
        match s.name.as_str() {
            "shapeType" => s.kind = n,
            "fillColor" => s.fill = Some(color),
            "fFilled" => s.filled = n != 0,
            "gtextUNICODE" => s.word_art = v.replace("\r\n", "\n"),
            _ => {}
        }
    }

    fn picture(&mut self, p: Pict) {
        let mut bytes = p.bytes;
        if bytes.is_empty() {
            return;
        }
        if p.bitmap {
            bytes = super::bitmap_file(bytes);
        }
        let known = crate::doc::picture::size_of(&bytes);
        let px = |v: i32| if v > 0 { v as f32 * 0.75 } else { 0.0 };
        let mut w = if p.w > 0.0 { p.w } else { known.map_or(px(p.px.0), |k| px(k.0)) } * p.scale.0;
        let mut h = if p.h > 0.0 { p.h } else { known.map_or(px(p.px.1), |k| px(k.1)) } * p.scale.1;
        if !(w > 0.0 && h > 0.0) {
            (w, h) = (w.max(self.sec.text_width() * 0.6), h.max(72.0));
        }
        // The size is that of the whole picture.
        let cut = [p.crop[0] / w * p.scale.0, p.crop[1] / w * p.scale.0, p.crop[2] / h * p.scale.1, p.crop[3] / h * p.scale.1].map(|v| v.clamp(0.0, 0.9));
        w *= (1.0 - cut[0] - cut[1]).max(0.05);
        h *= (1.0 - cut[2] - cut[3]).max(0.05);
        let frac = (w / self.sec.text_width()).clamp(0.01, 1.0);
        let mut im = Image::from_raw(bytes.clone(), frac).unwrap_or(Image { bytes, ext: String::new(), w: 0, h: 0, frac, crop_l: 0.0, crop_t: 0.0, crop_r: 0.0, crop_b: 0.0, rotation: 0, wrap: 0 });
        [im.crop_l, im.crop_r, im.crop_t, im.crop_b] = cut;
        match self.st.dest {
            Dest::PropValue | Dest::Shape => {
                if let Some(s) = self.shapes.last_mut() {
                    s.pics.push(Para { image: Some(im), ..Para::default() });
                }
            }
            Dest::Text => {
                if self.in_head() {
                    self.put(&geo::PIC.to_string());
                    if let Some(s) = self.stories.last_mut() {
                        s.pics.push(Inline { art: geo::Art::Picture(im), w, h });
                    }
                } else if let Some(s) = self.stories.last_mut() {
                    s.block(Para { image: Some(im), ..Para::default() });
                }
            }
            _ => {}
        }
    }

    fn in_head(&self) -> bool {
        self.stories.last().is_some_and(|s| matches!(s.kind, Kind::Head(..)))
    }

    fn shape(&mut self, mut s: Shape) {
        if s.page {
            self.back = s.fill.unwrap_or(0);
            return;
        }
        if self.st.dest == Dest::Shape {
            if let Some(o) = self.shapes.last_mut().filter(|o| o.page) {
                o.fill = s.fill;
                return;
            }
            // A shape in a group of shapes.
            if let Some(o) = self.shapes.last_mut() {
                o.text.append(&mut s.text);
                o.pics.append(&mut s.pics);
                if !s.word_art.is_empty() {
                    o.word_art = s.word_art;
                }
            }
            return;
        }
        if self.st.dest != Dest::Text {
            return;
        }
        let head = self.in_head();
        if head && !s.word_art.trim().is_empty() {
            self.watermark = s.word_art.replace('\n', " ").trim().into();
            return;
        }
        if !s.word_art.trim().is_empty() {
            s.text.push(Para::text_para(PStyle::Body, s.word_art.trim()));
        }
        // Text without pictures and tables is a text box of the app. Anything else goes on in the text, so that all of it stays.
        let simple = s.text.iter().all(|p| !p.is_block());
        let text = super::text_of(&s.text);
        let mut out = s.pics;
        if head {
            let Some(st) = self.stories.last_mut() else { return };
            for p in &mut out {
                if let Some(im) = p.image.take() {
                    let w = im.frac * 450.0;
                    st.pics.push(Inline { h: if im.w > 0 { w * im.h as f32 / im.w as f32 } else { w }, w, art: geo::Art::Picture(im) });
                    st.sb.push(geo::PIC);
                }
            }
            if !text.trim().is_empty() {
                st.out.extend(s.text);
            }
            return;
        }
        if simple && (!text.trim().is_empty() || s.kind == 20) {
            let shape = match s.kind { 2 => 1, 3 => 2, 20 => 3, _ => 0 };
            let fill = if s.filled || s.kind == 202 { s.fill.unwrap_or(0) } else { 0 };
            out.push(Para { text_box: Some(TextBox { text: kt::trim(&text).to_string(), shape, fill }), ..Para::default() });
        } else if !simple {
            out.append(&mut s.text);
        }
        if let Some(st) = self.stories.last_mut() {
            out.into_iter().for_each(|p| st.block(p));
        }
    }

    /// How much text the story has.
    fn length(&self) -> usize {
        self.stories.last().map_or(0, |s| s.sb.len() + s.runs.iter().map(|r| r.text.len()).sum::<usize>())
    }

    fn field(&mut self, f: Field) {
        let word = f.inst.split_whitespace().next().unwrap_or("").to_ascii_uppercase();
        // Letters over letters and simple formulas often have no result: their text is only in the instruction.
        let empty = word == "EQ" && f.from == self.length();
        if (f.done && !empty) || self.st.dest != Dest::Text {
            return;
        }
        let text = match word.as_str() {
            "PAGE" if self.in_head() => notes::PAGE.to_string(),
            "NUMPAGES" | "SECTIONPAGES" if self.in_head() => notes::PAGES.to_string(),
            "EQ" => super::eq_text(f.inst.trim_start()[2..].trim()),
            "TITLE" => self.info.0.clone(),
            "AUTHOR" => self.info.1.clone(),
            "SUBJECT" => self.info.2.clone(),
            "SYMBOL" => symbol_field(&f.inst).unwrap_or_default(),
            "FORMCHECKBOX" => if f.value == 1 { "☑" } else { "☐" }.into(),
            "FORMDROPDOWN" => f.items.get(f.value.max(0) as usize).cloned().unwrap_or_default(),
            _ => return,
        };
        self.put(&text);
    }
}

/// A paragraph with nothing in it.
fn blank(p: &Para) -> bool {
    p.runs.is_empty() && !p.is_block() && p.geo.as_ref().is_none_or(|g| g.rules.iter().all(Option::is_none))
}

fn symbol_field(inst: &str) -> Option<String> {
    let mut it = inst.split_whitespace().skip(1);
    let n = it.next()?;
    let n = match n.strip_prefix("0x") { Some(h) => u32::from_str_radix(h, 16).ok()?, None => n.parse().ok()? };
    // `\u`: the number is that of Unicode, else it is one of the font.
    let rest: Vec<&str> = it.collect();
    let sign = inst.to_ascii_lowercase();
    let c = if rest.contains(&"\\u") || n < 128 { n } else if n < 256 && (sign.contains("symbol\"") || sign.contains("wingdings") || sign.contains("\\f symbol")) { 0xF000 + n } else { n };
    char::from_u32(c).filter(|c| !c.is_control()).map(|c| c.to_string())
}

/// The app's style for one of the file. The names of Word's own styles are English in every RTF file of an English Word; other
/// languages are known by the outline level.
fn app_style(name: &str, outline: Option<i32>) -> PStyle {
    let n = name.split(',').next().unwrap_or("").trim().to_lowercase();
    let heading = |k: i32| match k { 1 => PStyle::H1, 2 => PStyle::H2, 3 => PStyle::H3, 4 => PStyle::H4, 5 => PStyle::H5, _ => PStyle::H6 };
    if let Some(k) = n.strip_prefix("heading ").and_then(|k| k.trim().parse::<i32>().ok()).filter(|k| (1..=9).contains(k)) {
        return heading(k);
    }
    match n.as_str() {
        "title" => PStyle::Title,
        "subtitle" => PStyle::Subtitle,
        "quote" | "intense quote" => PStyle::Quote,
        "html preformatted" | "code" | "preformatted text" => PStyle::Code,
        _ => outline.filter(|k| (0..9).contains(k)).map_or(PStyle::Body, |k| heading(k + 1)),
    }
}

/// The character of a control word that stands for one.
fn symbol(w: &str) -> Option<&'static str> {
    Some(match w {
        "tab" => "\t",
        "line" | "softline" | "lbr" => "\n",
        "emdash" => "—",
        "endash" => "–",
        "bullet" => "•",
        "lquote" => "‘",
        "rquote" => "’",
        "ldblquote" => "“",
        "rdblquote" => "”",
        "emspace" => "\u{2003}",
        "enspace" => "\u{2002}",
        "qmspace" => "\u{2005}",
        "zwj" => "\u{200D}",
        "zwnj" => "\u{200C}",
        "ltrmark" => "\u{200E}",
        "rtlmark" => "\u{200F}",
        _ => return None,
    })
}
