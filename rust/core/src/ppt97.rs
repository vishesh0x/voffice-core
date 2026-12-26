//! PowerPoint 97 to 2003 files (.ppt, .pps, .pot) as a .pptx package: masters, layouts, text styles, bullets, colours,
//! drawings, pictures, links, footers, notes and changes between slides. The reader of .pptx files does the rest.

use crate::escher::{self, blip_at, blip_in, i32_at, records, u16_at, Props, Rec};
use crate::xml::esc;
use std::collections::{BTreeSet, HashMap};
use std::fmt::Write as _;

const NS: &str = "xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" xmlns:p=\"http://schemas.openxmlformats.org/presentationml/2006/main\"";
const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const RELS: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
const MAP: &str = "bg1=\"lt1\" tx1=\"dk1\" bg2=\"lt2\" tx2=\"dk2\" accent1=\"accent1\" accent2=\"accent2\" accent3=\"accent3\" accent4=\"accent4\" accent5=\"accent5\" accent6=\"accent6\" hlink=\"hlink\" folHlink=\"folHlink\"";
/// The names of the eight colours of a scheme.
const NAMES: [&str; 8] = ["bg1", "tx1", "bg2", "tx2", "accent1", "accent2", "hlink", "folHlink"];
/// The unit of the file: 576 to an inch.
const UNIT: f64 = 1587.5;

fn wide(b: &[u8]) -> Vec<u16> {
    b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect()
}

/// Reads numbers one after the other.
struct Cursor<'a> {
    b: &'a [u8],
    at: usize,
}

impl Cursor<'_> {
    fn u16(&mut self) -> Option<u16> {
        let v = u16_at(self.b, self.at)?;
        self.at += 2;
        Some(v)
    }

    fn i16(&mut self) -> Option<i16> {
        Some(self.u16()? as i16)
    }

    fn u32(&mut self) -> Option<u32> {
        let v = i32_at(self.b, self.at)?;
        self.at += 4;
        Some(v as u32)
    }
}

/// What a paragraph, or a level of a style, says of itself.
#[derive(Clone, Debug, Default, PartialEq)]
struct ParaLook {
    /// Which of the four marks of the bullet it says (shown, own font, own colour, own size), and their values.
    said: u16,
    marks: u16,
    letter: Option<u16>,
    font: Option<u16>,
    size: Option<i16>,
    color: Option<u32>,
    align: Option<u16>,
    line: Option<i16>,
    before: Option<i16>,
    after: Option<i16>,
    left: Option<i16>,
    first: Option<i16>,
    tab: Option<i16>,
    stops: Option<Vec<(i16, u16)>>,
    rtl: Option<bool>,
    /// The kind of an automatic number and its start.
    number: Option<(u16, u16)>,
}

impl ParaLook {
    fn read(c: &mut Cursor) -> Option<ParaLook> {
        let m = c.u32()?;
        let mut p = ParaLook::default();
        if m & 0xF != 0 {
            p.said = (m & 0xF) as u16;
            p.marks = c.u16()?;
        }
        let has = |bit: u32| m >> bit & 1 != 0;
        if has(7) {
            p.letter = Some(c.u16()?);
        }
        if has(4) {
            p.font = Some(c.u16()?);
        }
        if has(6) {
            p.size = Some(c.i16()?);
        }
        if has(5) {
            p.color = Some(c.u32()?);
        }
        if has(11) {
            p.align = Some(c.u16()?);
        }
        if has(12) {
            p.line = Some(c.i16()?);
        }
        if has(13) {
            p.before = Some(c.i16()?);
        }
        if has(14) {
            p.after = Some(c.i16()?);
        }
        if has(8) {
            p.left = Some(c.i16()?);
        }
        if has(10) {
            p.first = Some(c.i16()?);
        }
        if has(15) {
            p.tab = Some(c.i16()?);
        }
        if has(20) {
            p.stops = Some(stops(c)?);
        }
        if has(16) {
            c.u16()?;
        }
        if m & 0xE_0000 != 0 {
            c.u16()?;
        }
        if has(21) {
            p.rtl = Some(c.u16()? & 1 != 0);
        }
        Some(p)
    }

    /// What this one does not say comes from `base`.
    fn over(&self, base: &ParaLook) -> ParaLook {
        ParaLook {
            said: self.said | base.said,
            marks: self.marks & self.said | base.marks & !self.said,
            letter: self.letter.or(base.letter),
            font: self.font.or(base.font),
            size: self.size.or(base.size),
            color: self.color.or(base.color),
            align: self.align.or(base.align),
            line: self.line.or(base.line),
            before: self.before.or(base.before),
            after: self.after.or(base.after),
            left: self.left.or(base.left),
            first: self.first.or(base.first),
            tab: self.tab.or(base.tab),
            stops: self.stops.clone().or_else(|| base.stops.clone()),
            rtl: self.rtl.or(base.rtl),
            number: self.number.or(base.number),
        }
    }
}

fn stops(c: &mut Cursor) -> Option<Vec<(i16, u16)>> {
    let n = c.u16()?;
    (0..n.min(200)).map(|_| Some((c.i16()?, c.u16()?))).collect()
}

/// What letters say of themselves.
#[derive(Clone, Debug, Default, PartialEq)]
struct TextLook {
    said: u16,
    marks: u16,
    font: Option<u16>,
    east: Option<u16>,
    size: Option<u16>,
    color: Option<u32>,
    lift: Option<i16>,
}

impl TextLook {
    fn read(c: &mut Cursor) -> Option<TextLook> {
        let m = c.u32()?;
        let mut t = TextLook::default();
        if m & 0x3FFF != 0 {
            t.said = (m & 0xFFFF) as u16;
            t.marks = c.u16()?;
        }
        let has = |bit: u32| m >> bit & 1 != 0;
        if has(16) {
            t.font = Some(c.u16()?);
        }
        if has(21) {
            t.east = Some(c.u16()?);
        }
        if has(22) {
            c.u16()?;
        }
        if has(23) {
            c.u16()?;
        }
        if has(17) {
            t.size = Some(c.u16()?).filter(|s| (1..=4000).contains(s));
        }
        if has(18) {
            t.color = Some(c.u32()?);
        }
        if has(19) {
            t.lift = Some(c.i16()?);
        }
        Some(t)
    }

    fn over(&self, base: &TextLook) -> TextLook {
        TextLook {
            said: self.said | base.said,
            marks: self.marks & self.said | base.marks & !self.said,
            font: self.font.or(base.font),
            east: self.east.or(base.east),
            size: self.size.or(base.size),
            color: self.color.or(base.color),
            lift: self.lift.or(base.lift),
        }
    }
}

type Level = (ParaLook, TextLook);

/// The kinds of text of the file.
const TITLE: usize = 0;
const BODY: usize = 1;
const OTHER: usize = 4;
const SUBTITLE: usize = 5;
const MIDDLE_TITLE: usize = 6;

/// The text styles of a master, for each kind of text; each has five levels.
#[derive(Clone, Default)]
struct Styles([Vec<Level>; 9]);

impl Styles {
    fn read(&mut self, b: &[u8], r: &Rec) {
        let Some(kind) = usize::try_from(r.inst).ok().filter(|k| *k < 9) else { return };
        let mut c = Cursor { b: &b[..r.end], at: r.body };
        let count = c.u16().unwrap_or(0).min(5);
        let mut list: Vec<Level> = Vec::new();
        for _ in 0..count {
            if kind >= 5 && c.u16().is_none() {
                break;
            }
            let (Some(p), Some(t)) = (ParaLook::read(&mut c), TextLook::read(&mut c)) else { break };
            // A level has what the one before it has.
            list.push(match list.last() {
                Some(l) => (p.over(&l.0), t.over(&l.1)),
                None => (p, t),
            });
        }
        self.0[kind] = list;
    }

    /// The kinds that start from another kind get what they do not say.
    fn fill(&mut self) {
        for (kind, from) in [(SUBTITLE, BODY), (MIDDLE_TITLE, TITLE), (7, BODY), (8, BODY)] {
            let base = self.0[from].clone();
            let own = std::mem::take(&mut self.0[kind]);
            let n = base.len().max(own.len());
            self.0[kind] = (0..n)
                .filter_map(|k| match (own.get(k), base.get(k)) {
                    (Some(o), Some(b)) => Some((o.0.over(&b.0), o.1.over(&b.1))),
                    (Some(o), None) => Some(o.clone()),
                    (None, b) => b.cloned(),
                })
                .collect();
        }
    }

    fn level(&self, kind: usize, level: usize) -> Level {
        let l = &self.0[kind.min(8)];
        l.get(level).or(l.last()).cloned().unwrap_or_default()
    }
}

/// A place in the text that the program fills.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Field {
    Number,
    Date(u8),
    UserDate,
    Header,
    Footer,
}

/// The text of a shape.
#[derive(Clone, Debug, Default)]
struct Words {
    kind: usize,
    units: Vec<u16>,
    paras: Vec<(usize, usize, ParaLook)>,
    runs: Vec<(usize, TextLook)>,
    fields: Vec<(usize, Field)>,
    links: Vec<(usize, usize, String)>,
    /// The indents of the levels that the ruler of the shape gives: left, first line.
    ruler: [(Option<i16>, Option<i16>); 5],
    tab: Option<i16>,
    stops: Option<Vec<(i16, u16)>>,
    /// The automatic numbers of the newer files, for the runs in their order.
    numbers: Vec<Option<(u16, u16)>>,
}

/// The dates, footers and numbers that slides show.
#[derive(Clone, Debug, Default)]
struct Foot {
    format: u8,
    flags: u16,
    texts: [Option<String>; 3],
}

struct Placeholder {
    kind: u8,
}

/// What a part has beside its words: the relations that it needs.
struct Ctx<'c> {
    scheme: &'c [u32; 8],
    styles: &'c Styles,
    foot: Option<&'c Foot>,
    number: usize,
    /// The place of the shapes: 0 a slide, 1 a layout, 2 a master.
    place: u8,
}

struct Ppt<'a> {
    b: &'a [u8],
    persist: HashMap<u32, usize>,
    fonts: Vec<(String, u8)>,
    store: Vec<Option<(Vec<u8>, String)>>,
    usual: Props,
    media: Vec<(Vec<u8>, String)>,
    kept: HashMap<usize, usize>,
    /// Where links go: an address, or the number of a slide.
    links: HashMap<i32, (String, Option<i32>)>,
    slide_ids: HashMap<i32, usize>,
    outline: Vec<Words>,
    ids: usize,
    /// The shapes that may still be made, so that a damaged file ends.
    left: usize,
    /// The numbers of the shapes with an effect: its order, the number here, the settings.
    effects: Vec<(i32, u32, [u8; 8])>,
}

/// The .pptx package for the streams of a .ppt file. None when there is no presentation in it.
pub(crate) fn package(main: &[u8], pictures: Option<&[u8]>) -> Option<Vec<u8>> {
    let mut p = Ppt {
        b: main,
        persist: HashMap::new(),
        fonts: Vec::new(),
        store: Vec::new(),
        usual: Props::default(),
        media: Vec::new(),
        kept: HashMap::new(),
        links: HashMap::new(),
        slide_ids: HashMap::new(),
        outline: Vec::new(),
        ids: 1,
        left: 60_000,
        effects: Vec::new(),
    };
    p.make(pictures)
}

/// A master with one set of colours, and its layouts.
struct Master {
    at: usize,
    scheme: [u32; 8],
    /// The key of each layout and its number.
    layouts: Vec<(String, usize)>,
}

impl<'a> Ppt<'a> {
    fn rec(&self, at: usize) -> Option<Rec> {
        let len = usize::try_from(i32_at(self.b, at.checked_add(4)?)?).ok()?;
        records(self.b, at, at.checked_add(8)?.checked_add(len)?.min(self.b.len())).into_iter().next()
    }

    fn kids(&self, r: &Rec) -> Vec<Rec> {
        records(self.b, r.body, r.end)
    }

    fn kid(&self, r: &Rec, kind: i32) -> Option<Rec> {
        self.kids(r).into_iter().find(|k| k.kind == kind)
    }

    fn int(&self, at: usize) -> i32 {
        i32_at(self.b, at).unwrap_or(0)
    }

    fn string(&self, r: &Rec) -> String {
        let t = String::from_utf16_lossy(&wide(&self.b[r.body..r.end]));
        t.trim_end_matches('\0').to_string()
    }

    fn make(&mut self, pictures: Option<&[u8]>) -> Option<Vec<u8>> {
        // The lists of places, and the document; a later one (from a quick save) counts more.
        let (mut doc, mut said) = (None, None);
        for r in records(self.b, 0, self.b.len()) {
            match r.kind {
                0x1772 => {
                    let mut q = r.body;
                    while q + 4 <= r.end {
                        let h = self.int(q) as u32;
                        q += 4;
                        for k in 0..h >> 20 {
                            if q + 4 > r.end {
                                break;
                            }
                            self.persist.insert((h & 0xF_FFFF) + k, self.int(q) as u32 as usize);
                            q += 4;
                        }
                    }
                }
                0x03E8 => doc = Some(r),
                0x0FF5 if r.end - r.body >= 20 => said = Some(self.int(r.body + 16) as u32),
                _ => {}
            }
        }
        let doc = said.and_then(|id| self.rec(*self.persist.get(&id)?)).filter(|r| r.kind == 0x03E8).or(doc)?;
        let kids = self.kids(&doc);
        let (mut w, mut h) = (5760, 4320);
        let mut first = 1;
        let mut omit = false;
        let mut env = Styles::default();
        let mut foot = Foot::default();
        let mut lists: [Option<Rec>; 3] = [None; 3];
        for k in &kids {
            match k.kind {
                0x03E9 if k.end - k.body >= 8 => {
                    (w, h) = (self.int(k.body), self.int(k.body + 4));
                    first = u16_at(self.b, k.body + 32).map_or(1, i32::from);
                    omit = self.b.get(k.body + 37).is_some_and(|b| *b != 0);
                }
                0x03F2 => self.environment(k, &mut env),
                0x040B => self.drawings(k, pictures),
                0x0409 => self.objects(k),
                0x0FD9 if k.inst == 3 => foot = self.foot(k),
                0x0FF0 => {
                    if let Some(l) = usize::try_from(k.inst).ok().and_then(|i| lists.get_mut(i)) {
                        *l = Some(*k);
                    }
                }
                _ => {}
            }
        }
        if w <= 0 || h <= 0 || w > 60_000 || h > 60_000 {
            (w, h) = (5760, 4320);
        }
        let masters = lists[1].map(|l| self.list(&l)).unwrap_or_default();
        let notes = lists[2].map(|l| self.list(&l)).unwrap_or_default();
        let place = |s: &Self, list: &[(u32, i32, Vec<Words>)], id: i32| list.iter().find(|e| e.1 == id).and_then(|e| s.persist.get(&e.0)).copied();
        let slides: Vec<(usize, i32, Vec<Words>)> = lists[0]
            .map(|l| self.list(&l))
            .unwrap_or_default()
            .into_iter()
            .filter_map(|(at, id, words)| Some((*self.persist.get(&at)?, id, words)))
            .filter(|s| self.rec(s.0).is_some_and(|r| r.kind == 0x03EE))
            .take(5_000)
            .collect();
        self.slide_ids = slides.iter().enumerate().map(|(k, s)| (s.1, k)).collect();
        // The other text has a style of the whole file, which each master can change.
        env.fill();
        let mut parts: Vec<(String, Vec<u8>)> = Vec::new();
        let mut made: Vec<Master> = Vec::new();
        let mut layouts = 0;
        let mut texts: Vec<(usize, String)> = Vec::new();
        let mut moves: Vec<(usize, Vec<(i32, u32, [u8; 8])>)> = Vec::new();
        let mut usual_text = String::new();
        for (n, (at, _, words)) in slides.iter().enumerate() {
            let r = self.rec(*at)?;
            let atom = self.kid(&r, 0x03EF).filter(|a| a.end - a.body >= 22);
            let (geom, master_id, notes_id, flags) = match &atom {
                Some(a) => (self.int(a.body), self.int(a.body + 12), self.int(a.body + 16), u16_at(self.b, a.body + 20).unwrap_or(7)),
                None => (16, 0, 0, 7),
            };
            // A slide with the look of a title page follows a master of its own, which follows the main one.
            let own = place(self, &masters, master_id).or_else(|| masters.iter().find_map(|m| self.persist.get(&m.0).copied())).and_then(|o| self.rec(o));
            let title = own.filter(|m| m.kind == 0x03EE);
            let title_atom = title.and_then(|t| self.kid(&t, 0x03EF)).filter(|a| a.end - a.body >= 22);
            let main = match title_atom {
                Some(a) => place(self, &masters, self.int(a.body + 12)).and_then(|o| self.rec(o)).filter(|m| m.kind == 0x03F8),
                None => own.filter(|m| m.kind == 0x03F8),
            }
            .or_else(|| masters.iter().filter_map(|m| self.rec(*self.persist.get(&m.0)?)).find(|m| m.kind == 0x03F8));
            let title_flags = title_atom.and_then(|a| u16_at(self.b, a.body + 20)).unwrap_or(7);
            let scheme = (flags & 2 == 0)
                .then(|| self.scheme(&r))
                .flatten()
                .or_else(|| title.filter(|_| title_flags & 2 == 0).and_then(|t| self.scheme(&t)))
                .or_else(|| main.and_then(|m| self.scheme(&m)))
                .unwrap_or([0xFF_FFFF, 0, 0x80_8080, 0, 0xBB_E0E3, 0x33_3399, 0x00_9999, 0x99_CC00]);
            let mut styles = Styles::default();
            if let Some(m) = &main {
                for k in self.kids(m).iter().filter(|k| k.kind == 0x0FA3) {
                    styles.read(self.b, k);
                }
            }
            if styles.0[OTHER].is_empty() {
                styles.0[OTHER] = env.0[OTHER].clone();
            } else {
                styles.0[OTHER] = (0..5).map(|k| { let (o, b) = (styles.level(OTHER, k), env.level(OTHER, k)); (o.0.over(&b.0), o.1.over(&b.1)) }).collect();
            }
            for k in [TITLE, BODY] {
                if styles.0[k].is_empty() {
                    styles.0[k] = env.0[k].clone();
                }
            }
            styles.fill();
            let main_at = main.map_or(0, |m| m.body);
            let m = match made.iter().position(|m| m.at == main_at && m.scheme == scheme) {
                Some(m) => m,
                None => {
                    made.push(Master { at: main_at, scheme, layouts: Vec::new() });
                    let c = Ctx { scheme: &scheme, styles: &styles, foot: Some(&foot), number: 0, place: 2 };
                    let k = made.len();
                    let x = self.master_xml(main.as_ref(), &c);
                    parts.push((format!("ppt/slideMasters/slideMaster{k}.xml"), x.into_bytes()));
                    parts.push((format!("ppt/theme/theme{k}.xml"), self.theme(&scheme, &styles, k).into_bytes()));
                    if usual_text.is_empty() {
                        usual_text = self.levels(&styles, OTHER, &c);
                    }
                    k - 1
                }
            };
            // The text of the slide, and the places that it fills.
            self.outline = words.clone();
            let own_foot = self.kid(&r, 0x0FD9).map(|k| self.foot(&k));
            let shown = own_foot.unwrap_or_else(|| foot.clone());
            let shown = if omit && (geom == 0 || title.is_some()) { Foot::default() } else { shown };
            let holders = self.holders(&r);
            let key = format!("{}|{geom}|{holders:?}", title.map_or(0, |t| t.body));
            let layout = match made[m].layouts.iter().find(|l| l.0 == key) {
                Some(l) => l.1,
                None => {
                    layouts += 1;
                    let c = Ctx { scheme: &scheme, styles: &styles, foot: Some(&foot), number: 0, place: 1 };
                    let x = self.layout_xml(title.as_ref(), title_flags, geom, &holders, main.as_ref(), &c);
                    parts.push((format!("ppt/slideLayouts/slideLayout{layouts}.xml"), x.into_bytes()));
                    parts.push((format!("ppt/slideLayouts/_rels/slideLayout{layouts}.xml.rels"), rels(&format!("<Relationship Id=\"rM\" Type=\"{REL}/slideMaster\" Target=\"../slideMasters/slideMaster{}.xml\"/>", m + 1))));
                    made[m].layouts.push((key, layouts));
                    layouts
                }
            };
            self.effects.clear();
            let number = usize::try_from(first).unwrap_or(1) + n;
            let c = Ctx { scheme: &scheme, styles: &styles, foot: Some(&shown), number, place: 0 };
            let x = self.slide_xml(&r, flags, &holders, main.as_ref(), title.as_ref(), &c);
            parts.push((format!("ppt/slides/slide{}.xml", n + 1), x.into_bytes()));
            parts.push((format!("ppt/slides/_rels/slide{}.xml.rels", n + 1), rels(&format!("<Relationship Id=\"rY\" Type=\"{REL}/slideLayout\" Target=\"../slideLayouts/slideLayout{layout}.xml\"/>"))));
            if !self.effects.is_empty() {
                moves.push((n, std::mem::take(&mut self.effects)));
            }
            if let Some(t) = (notes_id != 0).then(|| place(self, &notes, notes_id)).flatten().and_then(|o| self.rec(o)).map(|r| self.notes(&r)).filter(|t| !t.is_empty()) {
                texts.push((n, t));
            }
        }
        if slides.is_empty() {
            return None;
        }
        let bytes = self.finish(parts, &made, slides.len(), (w, h), &usual_text, first)?;
        if texts.is_empty() && moves.is_empty() {
            return Some(bytes);
        }
        self.beside(&bytes, &texts, &moves).or(Some(bytes))
    }

    /// Puts the notes and the effects in the package, in the way that the program writes its own.
    fn beside(&self, bytes: &[u8], texts: &[(usize, String)], moves: &[(usize, Vec<(i32, u32, [u8; 8])>)]) -> Option<Vec<u8>> {
        use crate::slides::fx::{entrance, Anim, EffectClass, Trigger};
        use crate::slides::model::DeckEditor as _;
        let mut d = crate::slides::pptx::PptxDoc::from_bytes(bytes).ok()?;
        for (n, t) in texts {
            d.set_notes(*n as i32, t);
        }
        for (n, list) in moves {
            let mut list = list.clone();
            list.sort_by_key(|e| e.0);
            let anims: Vec<Anim> = list
                .iter()
                .map(|(_, key, v)| {
                    // Byte 0: 1 after the one before; 2 to 5: the wait; 6: the effect.
                    let wait = u32::from_le_bytes([v[2], v[3], v[4], v[5]]).min(600_000);
                    let effect = match v[6] {
                        0 => entrance::APPEAR,
                        6 | 23 | 5 => entrance::FADE,
                        10 | 2 | 8 | 3 => entrance::WIPE,
                        11 | 27 => entrance::ZOOM,
                        12 => entrance::FLY_IN,
                        _ => entrance::FADE,
                    };
                    Anim::new(*key, EffectClass::Entrance, effect, if v[0] != 0 { Trigger::AfterPrevious } else { Trigger::OnClick }, if v[0] != 0 { wait } else { 0 }, 0)
                })
                .collect();
            d.set_anims(*n as i32, &anims);
        }
        Some(d.write())
    }

    fn finish(&mut self, mut parts: Vec<(String, Vec<u8>)>, made: &[Master], slides: usize, (w, h): (i32, i32), usual_text: &str, first: i32) -> Option<Vec<u8>> {
        for (k, m) in made.iter().enumerate() {
            let list: String = m.layouts.iter().map(|l| format!("<Relationship Id=\"rY{0}\" Type=\"{REL}/slideLayout\" Target=\"../slideLayouts/slideLayout{0}.xml\"/>", l.1)).collect();
            parts.push((format!("ppt/slideMasters/_rels/slideMaster{}.xml.rels", k + 1), rels(&format!("{list}<Relationship Id=\"rT\" Type=\"{REL}/theme\" Target=\"../theme/theme{}.xml\"/>", k + 1))));
            // The list of layouts goes in after the colours.
            let ids: String = m.layouts.iter().map(|l| format!("<p:sldLayoutId id=\"{}\" r:id=\"rY{}\"/>", 2_147_484_000u32 + l.1 as u32, l.1)).collect();
            let name = format!("ppt/slideMasters/slideMaster{}.xml", k + 1);
            if let Some(p) = parts.iter_mut().find(|p| p.0 == name) {
                p.1 = String::from_utf8_lossy(&p.1).replacen("<!--L-->", &format!("<p:sldLayoutIdLst>{ids}</p:sldLayoutIdLst>"), 1).into_bytes();
            }
        }
        // Each part says which pictures, slides and addresses it uses.
        let names: Vec<String> = parts.iter().map(|p| p.0.clone()).filter(|n| !n.contains("/_rels/") && !n.contains("/theme/")).collect();
        for n in names {
            let text = String::from_utf8_lossy(&parts.iter().find(|p| p.0 == n)?.1).into_owned();
            let used: BTreeSet<&str> = text.split("\"rQ").skip(1).filter_map(|t| t.split('"').next()).collect();
            let list: String = used
                .into_iter()
                .filter_map(|u| {
                    let id: usize = u.get(1..)?.parse().ok()?;
                    Some(match u.as_bytes()[0] {
                        b'P' => format!("<Relationship Id=\"rQP{id}\" Type=\"{REL}/image\" Target=\"../media/image{}.{}\"/>", id + 1, self.media.get(id)?.1),
                        b'S' => format!("<Relationship Id=\"rQS{id}\" Type=\"{REL}/slide\" Target=\"slide{}.xml\"/>", id + 1),
                        _ => {
                            let (to, _) = self.links.get(&i32::try_from(id).ok()?)?;
                            format!("<Relationship Id=\"rQL{id}\" Type=\"{REL}/hyperlink\" Target=\"{}\" TargetMode=\"External\"/>", esc(to))
                        }
                    })
                })
                .collect();
            let (dir, file) = n.rsplit_once('/')?;
            let rel = format!("{dir}/_rels/{file}.rels");
            if let Some(p) = parts.iter_mut().find(|p| p.0 == rel) {
                let t = String::from_utf8_lossy(&p.1).replacen("</Relationships>", &format!("{list}</Relationships>"), 1);
                p.1 = t.into_bytes();
            }
        }
        for (k, (d, ext)) in std::mem::take(&mut self.media).into_iter().enumerate() {
            parts.push((format!("ppt/media/image{}.{ext}", k + 1), d));
        }
        let mut list = String::new();
        let mut x = format!("<p:presentation {NS}{}><p:sldMasterIdLst>", if first == 1 { String::new() } else { format!(" firstSlideNum=\"{first}\"") });
        for k in 1..=made.len() {
            let _ = write!(x, "<p:sldMasterId id=\"{}\" r:id=\"rM{k}\"/>", 2_147_483_648u32 + k as u32 - 1);
            let _ = write!(list, "<Relationship Id=\"rM{k}\" Type=\"{REL}/slideMaster\" Target=\"slideMasters/slideMaster{k}.xml\"/>");
        }
        x += "</p:sldMasterIdLst><p:sldIdLst>";
        for k in 1..=slides {
            let _ = write!(x, "<p:sldId id=\"{}\" r:id=\"rS{k}\"/>", 255 + k);
            let _ = write!(list, "<Relationship Id=\"rS{k}\" Type=\"{REL}/slide\" Target=\"slides/slide{k}.xml\"/>");
        }
        let _ = write!(x, "</p:sldIdLst><p:sldSz cx=\"{:.0}\" cy=\"{:.0}\"/><p:notesSz cx=\"6858000\" cy=\"9144000\"/><p:defaultTextStyle>{usual_text}</p:defaultTextStyle></p:presentation>", f64::from(w) * UNIT, f64::from(h) * UNIT);
        let _ = write!(list, "<Relationship Id=\"rT\" Type=\"{REL}/theme\" Target=\"theme/theme1.xml\"/>");
        parts.push(("ppt/presentation.xml".into(), x.into_bytes()));
        parts.push(("ppt/_rels/presentation.xml.rels".into(), rels(&list)));
        parts.push(("_rels/.rels".into(), rels(&format!("<Relationship Id=\"r1\" Type=\"{REL}/officeDocument\" Target=\"ppt/presentation.xml\"/>"))));
        let mut types = String::from("<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/>");
        for (e, t) in [("png", "png"), ("jpeg", "jpeg"), ("bmp", "bmp"), ("tiff", "tiff"), ("emf", "x-emf"), ("wmf", "x-wmf")] {
            let _ = write!(types, "<Default Extension=\"{e}\" ContentType=\"image/{t}\"/>");
        }
        for (name, _) in &parts {
            let kind = match name.split('/').nth(1).filter(|_| name.ends_with(".xml") && !name.starts_with('_')) {
                Some("slides") => "presentationml.slide",
                Some("slideLayouts") => "presentationml.slideLayout",
                Some("slideMasters") => "presentationml.slideMaster",
                Some("theme") => "theme",
                Some("presentation.xml") => "presentationml.presentation.main",
                _ => continue,
            };
            let _ = write!(types, "<Override PartName=\"/{name}\" ContentType=\"application/vnd.openxmlformats-officedocument.{kind}+xml\"/>");
        }
        parts.insert(0, ("[Content_Types].xml".into(), (types + "</Types>").into_bytes()));
        let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        let o = zip::write::SimpleFileOptions::default();
        for (name, body) in parts {
            z.start_file(name, o).ok()?;
            std::io::Write::write_all(&mut z, &body).ok()?;
        }
        Some(z.finish().ok()?.into_inner())
    }

    // ------------------------------------------------------------ what the document says

    /// The fonts, and the style of text that is in no place of a master.
    fn environment(&mut self, r: &Rec, env: &mut Styles) {
        for k in self.kids(r) {
            match k.kind {
                0x07D5 => {
                    for f in self.kids(&k).iter().filter(|f| f.kind == 0x0FB7 && f.end - f.body >= 65) {
                        let name = wide(&self.b[f.body..f.body + 64]);
                        let name = String::from_utf16_lossy(&name[..name.iter().position(|c| *c == 0).unwrap_or(name.len())]);
                        let at = usize::try_from(f.inst).unwrap_or(0).min(4_000);
                        if self.fonts.len() <= at {
                            self.fonts.resize(at + 1, (String::new(), 0));
                        }
                        self.fonts[at] = (name, self.b[f.body + 64]);
                    }
                }
                0x0FA3 => env.read(self.b, &k),
                _ => {}
            }
        }
    }

    fn drawings(&mut self, r: &Rec, pictures: Option<&[u8]>) {
        let Some(top) = self.kid(r, 0xF000) else { return };
        for k in self.kids(&top) {
            match k.kind {
                0xF001 => {
                    for e in self.kids(&k) {
                        let far = (e.kind == 0xF007).then(|| usize::try_from(i32_at(self.b, e.body + 28)?).ok()).flatten();
                        let blip = far.zip(pictures).and_then(|(at, p)| blip_at(p, at)).or_else(|| blip_in(self.b, &e));
                        self.store.push(blip.filter(|b| !b.0.is_empty()));
                    }
                }
                0xF00B => self.usual.read(self.b, &k),
                _ => {}
            }
        }
    }

    /// The links of the document.
    fn objects(&mut self, r: &Rec) {
        for k in self.kids(r).iter().filter(|k| k.kind == 0x0FD7) {
            let kids = self.kids(k);
            let Some(id) = kids.iter().find(|a| a.kind == 0x0FD3).map(|a| self.int(a.body)) else { continue };
            let text = |n: i32| kids.iter().find(|a| a.kind == 0x0FBA && a.inst == n).map(|a| self.string(a)).unwrap_or_default();
            let (to, place) = (text(1), text(3));
            // A place in this file: the number of the slide, its place, its title.
            let slide = place.split(',').next().and_then(|n| n.trim().parse().ok()).filter(|_| to.is_empty());
            let to = if place.is_empty() || slide.is_some() || to.contains('#') { to } else { format!("{to}#{place}") };
            self.links.insert(id, (to, slide));
        }
    }

    fn foot(&self, r: &Rec) -> Foot {
        let mut f = Foot::default();
        for k in self.kids(r) {
            match k.kind {
                0x0FDA => {
                    f.format = self.b.get(k.body).copied().unwrap_or(0);
                    f.flags = u16_at(self.b, k.body + 2).unwrap_or(0);
                }
                0x0FBA => {
                    if let Some(t) = usize::try_from(k.inst).ok().and_then(|i| f.texts.get_mut(i)) {
                        *t = Some(self.string(&k));
                    }
                }
                _ => {}
            }
        }
        f
    }

    /// A list of slides, masters or notes: the place of each, its number, and the text that the list has for it.
    fn list(&self, r: &Rec) -> Vec<(u32, i32, Vec<Words>)> {
        let mut out: Vec<(u32, i32, Vec<Words>)> = Vec::new();
        let kids = self.kids(r);
        let starts: Vec<usize> = kids.iter().enumerate().filter(|(_, k)| k.kind == 0x03F3 && k.end - k.body >= 16).map(|(i, _)| i).collect();
        for (n, i) in starts.iter().enumerate() {
            let k = &kids[*i];
            let rest = &kids[i + 1..starts.get(n + 1).copied().unwrap_or(kids.len())];
            out.push((self.int(k.body) as u32, self.int(k.body + 12), self.words(rest)));
        }
        out
    }

    /// The texts in a row of records.
    fn words(&self, list: &[Rec]) -> Vec<Words> {
        let mut out: Vec<Words> = Vec::new();
        let mut styles: Vec<Option<Rec>> = Vec::new();
        let mut link = None;
        for k in list {
            if k.kind == 0x0F9F {
                out.push(Words { kind: usize::try_from(self.int(k.body)).unwrap_or(OTHER).min(8), ..Words::default() });
                styles.push(None);
                continue;
            }
            let (Some(w), Some(st)) = (out.last_mut(), styles.last_mut()) else { continue };
            let b = &self.b[k.body..k.end];
            let at = usize::try_from(i32_at(b, 0).unwrap_or(0)).unwrap_or(0);
            match k.kind {
                0x0FA0 => w.units = wide(b),
                0x0FA8 => w.units = b.iter().map(|c| u16::from(*c)).collect(),
                0x0FA1 => *st = Some(*k),
                0x0FA6 => ruler(b, w),
                0x0FD8 => w.fields.push((at, Field::Number)),
                0x0FF7 => w.fields.push((at, Field::Date(b.get(4).copied().unwrap_or(0)))),
                0x0FF8 | 0x1015 => w.fields.push((at, Field::UserDate)),
                0x0FF9 => w.fields.push((at, Field::Header)),
                0x0FFA => w.fields.push((at, Field::Footer)),
                0x0FF2 => link = self.link(k),
                0x0FDF => {
                    if let Some(l) = link.take() {
                        w.links.push((at, usize::try_from(i32_at(b, 4).unwrap_or(0)).unwrap_or(0), l));
                    }
                }
                _ => {}
            }
        }
        for (w, st) in out.iter_mut().zip(styles) {
            if let Some(r) = st {
                looks(&self.b[r.body..r.end], w);
            }
        }
        out
    }

    /// Where a click goes, as the settings of a link element.
    fn link(&self, r: &Rec) -> Option<String> {
        let a = self.kid(r, 0x0FF3).filter(|a| a.end - a.body >= 12)?;
        let (id, act, jump) = (self.int(a.body + 4), self.b[a.body + 8], self.b[a.body + 10]);
        match act {
            3 => {
                let to = match jump {
                    1 => "nextslide",
                    2 => "previousslide",
                    3 => "firstslide",
                    4 => "lastslide",
                    5 => "lastslideviewed",
                    6 => "endshow",
                    _ => return None,
                };
                Some(format!("r:id=\"\" action=\"ppaction://hlinkshowjump?jump={to}\""))
            }
            4 => match self.links.get(&id)? {
                (_, Some(slide)) => Some(format!("r:id=\"rQS{}\" action=\"ppaction://hlinksldjump\"", self.slide_ids.get(slide)?)),
                (to, None) if !to.is_empty() && id >= 0 => Some(format!("r:id=\"rQL{id}\"")),
                _ => None,
            },
            _ => None,
        }
    }

    fn scheme(&self, r: &Rec) -> Option<[u32; 8]> {
        let a = self.kids(r).into_iter().find(|k| k.kind == 0x07F0 && k.inst == 1 && k.end - k.body >= 32)?;
        let mut out = [0; 8];
        for (i, c) in out.iter_mut().enumerate() {
            let v = &self.b[a.body + i * 4..];
            *c = u32::from(v[0]) << 16 | u32::from(v[1]) << 8 | u32::from(v[2]);
        }
        Some(out)
    }

    // ------------------------------------------------------------ colours

    /// A colour of a drawing. `p` has the other colours of the shape, because one can start from another.
    fn paint(&self, v: i32, p: &Props, scheme: &[u32; 8]) -> escher::Paint {
        let u = v as u32;
        let hex = |c: u32| ("srgbClr", format!("{:06X}", c & 0xFF_FFFF));
        match u >> 24 {
            f if f & 8 != 0 => NAMES.get((u & 0xFF) as usize).map_or_else(|| hex(0), |n| ("schemeClr", (*n).to_string())),
            f if f & 0x10 != 0 => {
                // Another colour of the shape, darker or lighter.
                let from = match u & 0xFF {
                    0xF0 | 0xF7 => p.get(0x181).unwrap_or(0xFF_FFFF),
                    0xF1 | 0xF2 => p.get(0x1C0).unwrap_or(0),
                    0xF3 => p.get(0x201).unwrap_or(0x80_8080),
                    0xF5 => p.get(0x183).unwrap_or(0xFF_FFFF),
                    0xF6 => p.get(0x1C2).unwrap_or(0xFF_FFFF),
                    5 => return hex(0xFF_FFFF),
                    _ => return hex(0),
                };
                if from as u32 >> 24 & 0x10 != 0 {
                    return hex(0);
                }
                let c = self.plain(from, scheme);
                let much = u >> 16 & 0xFF;
                let each = |f: &dyn Fn(u32) -> u32| [16, 8, 0].iter().map(|s| f(c >> s & 0xFF).min(255) << s).sum::<u32>();
                hex(match u >> 8 & 0xF {
                    1 => each(&|v| v * much / 255),
                    2 => each(&|v| 255 - (255 - v) * much / 255),
                    3 => each(&|v| v + much),
                    4 => each(&|v| v.saturating_sub(much)),
                    5 => each(&|v| much.saturating_sub(v)),
                    _ => c,
                })
            }
            _ => hex(self.plain(v, scheme)),
        }
    }

    fn plain(&self, v: i32, scheme: &[u32; 8]) -> u32 {
        let u = v as u32;
        if u >> 24 & 8 != 0 {
            return scheme.get((u & 0xFF) as usize).copied().unwrap_or(0);
        }
        (u & 0xFF) << 16 | u & 0xFF00 | u >> 16 & 0xFF
    }

    /// A colour of text: red, green, blue, and a number of the scheme or 254.
    fn ink(&self, v: u32) -> Option<String> {
        let c = match v >> 24 {
            k @ 0..=7 => format!("<a:schemeClr val=\"{}\"/>", NAMES[k as usize]),
            0xFE => format!("<a:srgbClr val=\"{:02X}{:02X}{:02X}\"/>", v & 0xFF, v >> 8 & 0xFF, v >> 16 & 0xFF),
            _ => return None,
        };
        Some(c)
    }

    fn keep(&mut self, k: usize) -> Option<usize> {
        if let Some(id) = self.kept.get(&k) {
            return Some(*id);
        }
        let blip = self.store.get(k)?.clone()?;
        self.media.push(blip);
        self.kept.insert(k, self.media.len() - 1);
        Some(self.media.len() - 1)
    }

    // ------------------------------------------------------------ text

    fn theme(&self, c: &[u32; 8], styles: &Styles, k: usize) -> String {
        let one = |tag: &str, v: u32| format!("<a:{tag}><a:srgbClr val=\"{v:06X}\"/></a:{tag}>");
        let mix = |a: u32, b: u32| [16, 8, 0].iter().map(|s| ((a >> s & 0xFF) + (b >> s & 0xFF)) / 2 << s).sum::<u32>();
        let colors: String = [("dk1", c[1]), ("lt1", c[0]), ("dk2", c[3]), ("lt2", c[2]), ("accent1", c[4]), ("accent2", c[5]), ("accent3", mix(c[0], c[4])), ("accent4", mix(c[1], c[5])), ("accent5", mix(c[4], c[2])), ("accent6", mix(c[5], c[2])), ("hlink", c[6]), ("folHlink", c[7])]
            .iter()
            .map(|(t, v)| one(t, *v))
            .collect();
        let font = |kind: usize| styles.level(kind, 0).1.font.and_then(|f| self.fonts.get(usize::from(f))).map(|f| f.0.clone()).filter(|f| !f.is_empty()).unwrap_or_else(|| "Arial".into());
        let face = |tag: &str, f: &str| format!("<a:{tag}><a:latin typeface=\"{}\"/><a:ea typeface=\"\"/><a:cs typeface=\"\"/></a:{tag}>", esc(f));
        let fill = "<a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill>".repeat(3);
        let line = "<a:ln w=\"9525\"><a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill></a:ln>".repeat(3);
        let effect = "<a:effectStyle><a:effectLst/></a:effectStyle>".repeat(3);
        format!(
            "<a:theme xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" name=\"Design {k}\"><a:themeElements><a:clrScheme name=\"Design {k}\">{colors}</a:clrScheme><a:fontScheme name=\"Design {k}\">{}{}</a:fontScheme><a:fmtScheme name=\"Design {k}\"><a:fillStyleLst>{fill}</a:fillStyleLst><a:lnStyleLst>{line}</a:lnStyleLst><a:effectStyleLst>{effect}</a:effectStyleLst><a:bgFillStyleLst>{fill}</a:bgFillStyleLst></a:fmtScheme></a:themeElements></a:theme>",
            face("majorFont", &font(TITLE)),
            face("minorFont", &font(BODY))
        )
    }

    /// The levels of a kind of text, as the elements of a list of styles.
    fn levels(&self, styles: &Styles, kind: usize, c: &Ctx) -> String {
        let mut x = String::new();
        for k in 0..styles.0[kind].len().min(5) {
            let (p, t) = styles.level(kind, k);
            x += &self.para_look(&format!("a:lvl{}pPr", k + 1), "", &p, None, &t, &self.text_look("a:defRPr", &t, "", c));
        }
        x
    }

    /// The settings of a paragraph. `base`: what it would have without its own (for a place that needs two numbers).
    fn para_look(&self, tag: &str, attrs: &str, p: &ParaLook, base: Option<&ParaLook>, text: &TextLook, inside: &str) -> String {
        let mut x = format!("<{tag}{attrs}");
        let of = |own: Option<i16>, get: &dyn Fn(&ParaLook) -> Option<i16>| own.or_else(|| base.and_then(get)).unwrap_or(0);
        if p.left.is_some() || p.first.is_some() {
            let (left, first) = (of(p.left, &|b| b.left), of(p.first, &|b| b.first));
            let _ = write!(x, " marL=\"{:.0}\" indent=\"{:.0}\"", f64::from(left.max(0)) * UNIT, f64::from(i32::from(first) - i32::from(left)) * UNIT);
        }
        if let Some(a) = p.align {
            let _ = write!(x, " algn=\"{}\"", ["l", "ctr", "r", "just", "dist", "thaiDist", "justLow"].get(usize::from(a)).unwrap_or(&"l"));
        }
        if let Some(t) = p.tab.filter(|t| *t > 0) {
            let _ = write!(x, " defTabSz=\"{:.0}\"", f64::from(t) * UNIT);
        }
        if let Some(r) = p.rtl {
            let _ = write!(x, " rtl=\"{}\"", u8::from(r));
        }
        x.push('>');
        for (v, name) in [(p.line, "lnSpc"), (p.before, "spcBef"), (p.after, "spcAft")] {
            // Positive: percent of a line; negative: a height.
            let _ = match v {
                Some(v) if v >= 0 => write!(x, "<a:{name}><a:spcPct val=\"{}\"/></a:{name}>", i32::from(v).min(13_200) * 1000),
                Some(v) => write!(x, "<a:{name}><a:spcPts val=\"{:.0}\"/></a:{name}>", (-f64::from(v) * 12.5).min(158_400.0)),
                None => Ok(()),
            };
        }
        let on = |bit: u16| (p.said >> bit & 1 != 0).then_some(p.marks >> bit & 1 != 0);
        // Whether the bullet has a colour, a size and a font of its own, or those of its text.
        let own = |bit: u16, there: bool| match on(bit) {
            Some(v) => Some(v && there),
            None => there.then_some(true).filter(|_| base.is_none_or(|b| b.said >> bit & 1 == 0 || b.marks >> bit & 1 != 0)),
        };
        match own(2, p.color.is_some()) {
            Some(true) => x += &p.color.and_then(|c| self.ink(c)).map(|c| format!("<a:buClr>{c}</a:buClr>")).unwrap_or_default(),
            Some(false) if on(0) != Some(false) => x += "<a:buClrTx/>",
            _ => {}
        }
        match own(3, p.size.is_some()) {
            Some(true) => {
                let _ = match p.size.unwrap_or(100) {
                    s @ 25..=400 => write!(x, "<a:buSzPct val=\"{}\"/>", i32::from(s) * 1000),
                    s if s < 0 => write!(x, "<a:buSzPts val=\"{}\"/>", -i32::from(s) * 100),
                    _ => Ok(()),
                };
            }
            Some(false) if on(0) != Some(false) => x += "<a:buSzTx/>",
            _ => {}
        }
        match own(1, p.font.is_some()) {
            Some(true) => {
                if let Some((f, set)) = p.font.and_then(|f| self.fonts.get(usize::from(f))).filter(|f| !f.0.is_empty()) {
                    let _ = write!(x, "<a:buFont typeface=\"{}\"{}/>", esc(f), if *set == 2 { " charset=\"2\"" } else { "" });
                }
            }
            Some(false) if on(0) != Some(false) => x += "<a:buFontTx/>",
            _ => {}
        }
        let _ = text;
        let shown = on(0);
        if shown == Some(false) {
            x += "<a:buNone/>";
        } else if let Some((kind, start)) = p.number {
            let _ = write!(x, "<a:buAutoNum type=\"{}\"{}/>", number_kind(kind), if start > 1 { format!(" startAt=\"{start}\"") } else { String::new() });
        } else if shown == Some(true) || p.letter.is_some() {
            let hidden = shown.is_none() && base.is_some_and(|b| b.marks & 1 == 0);
            if let Some(c) = p.letter.or_else(|| base.and_then(|b| b.letter)).filter(|_| !hidden) {
                let c = if (0xF000..=0xF0FF).contains(&c) { c - 0xF000 } else { c };
                let c = char::from_u32(u32::from(c)).filter(|c| !c.is_control()).unwrap_or('•');
                let _ = write!(x, "<a:buChar char=\"{}\"/>", esc(&c.to_string()));
            }
        }
        if let Some(s) = p.stops.as_ref().filter(|s| !s.is_empty()) {
            x += "<a:tabLst>";
            for (at, kind) in s {
                let _ = write!(x, "<a:tab pos=\"{:.0}\" algn=\"{}\"/>", f64::from(*at) * UNIT, ["l", "ctr", "r", "dec"].get(usize::from(*kind)).unwrap_or(&"l"));
            }
            x += "</a:tabLst>";
        }
        x + inside + &format!("</{tag}>")
    }

    /// The settings of letters.
    fn text_look(&self, tag: &str, t: &TextLook, link: &str, _c: &Ctx) -> String {
        let mut x = format!("<{tag}");
        let on = |bit: u16| (t.said >> bit & 1 != 0).then_some(t.marks >> bit & 1 != 0);
        if let Some(s) = t.size {
            let _ = write!(x, " sz=\"{}\"", u32::from(s) * 100);
        }
        for (bit, name, yes, no) in [(0, "b", "1", "0"), (1, "i", "1", "0"), (2, "u", "sng", "none")] {
            if let Some(v) = on(bit) {
                let _ = write!(x, " {name}=\"{}\"", if v { yes } else { no });
            }
        }
        if let Some(l) = t.lift.filter(|l| (-100..=100).contains(l)) {
            let _ = write!(x, " baseline=\"{}\"", i32::from(l) * 1000);
        }
        x.push('>');
        if let Some(c) = t.color.and_then(|c| self.ink(c)) {
            let _ = write!(x, "<a:solidFill>{c}</a:solidFill>");
        }
        for (f, name) in [(t.font, "latin"), (t.east, "ea")] {
            if let Some((f, set)) = f.and_then(|f| self.fonts.get(usize::from(f))).filter(|f| !f.0.is_empty()) {
                let _ = write!(x, "<a:{name} typeface=\"{}\"{}/>", esc(f), if *set == 2 { " charset=\"2\"" } else { "" });
            }
        }
        if !link.is_empty() {
            let _ = write!(x, "<a:hlinkClick {link}/>");
        }
        x + &format!("</{tag}>")
    }

    /// The paragraphs of a text.
    fn paragraphs(&self, w: &Words, c: &Ctx) -> String {
        let mut x = String::new();
        let n = w.units.len();
        // Where each run and each paragraph with its own look ends.
        let mut run_ends = Vec::new();
        let mut at = 0usize;
        for (len, _) in &w.runs {
            at = at.saturating_add(*len);
            run_ends.push(at);
        }
        let run_at = |i: usize| run_ends.partition_point(|e| *e <= i);
        let mut start = 0;
        let (mut para, mut para_end) = (0, w.paras.first().map_or(0, |p| p.0));
        for _ in 0..200_000 {
            let end = w.units[start..].iter().position(|u| *u == 13).map_or(n, |k| start + k);
            while start >= para_end && para + 1 < w.paras.len() {
                para += 1;
                para_end = para_end.saturating_add(w.paras[para].0);
            }
            let (level, mut own) = w.paras.get(para).map(|p| (p.1.min(4), p.2.clone())).unwrap_or_default();
            let base = c.styles.level(w.kind, level);
            let (left, first) = w.ruler[level];
            own.left = own.left.or(left);
            own.first = own.first.or(first);
            own.tab = own.tab.or(w.tab);
            own.stops = own.stops.or_else(|| w.stops.clone());
            // The first run says which of the newer settings the paragraph has.
            if let Some(Some(num)) = w.runs.get(run_at(start)).and_then(|r| w.numbers.get(usize::from(r.1.marks >> 10 & 15))) {
                own.number = Some(*num);
            }
            let look = w.runs.get(run_at(start)).map(|r| r.1.clone()).unwrap_or_default();
            let attrs = if level > 0 { format!(" lvl=\"{level}\"") } else { String::new() };
            x += "<a:p>";
            x += &self.para_look("a:pPr", &attrs, &own, Some(&base.0), &look.over(&base.1), "");
            let mut i = start;
            while i < end {
                let k = run_at(i);
                let look = w.runs.get(k).map(|r| r.1.clone()).unwrap_or_default();
                let mut stop = run_ends.get(k).copied().unwrap_or(end).clamp(i + 1, end);
                let link = w.links.iter().find(|l| l.0 <= i && i < l.1);
                for l in &w.links {
                    for e in [l.0, l.1] {
                        if e > i && e < stop {
                            stop = e;
                        }
                    }
                }
                if let Some(f) = w.fields.iter().find(|f| f.0 == i) {
                    x += &self.field(f.1, &look, c);
                    i += 1;
                    continue;
                }
                if let Some(f) = w.fields.iter().map(|f| f.0).filter(|f| *f > i && *f < stop).min() {
                    stop = f;
                }
                let r = self.text_look("a:rPr", &look, link.map_or("", |l| &l.2), c);
                if w.units[i] == 11 {
                    let _ = write!(x, "<a:br>{r}</a:br>");
                    i += 1;
                    continue;
                }
                if let Some(b) = w.units[i..stop].iter().position(|u| *u == 11) {
                    stop = i + b;
                }
                let symbol = look.font.and_then(|f| self.fonts.get(usize::from(f))).is_some_and(|f| f.1 == 2);
                let t: Vec<u16> = w.units[i..stop].iter().filter(|u| **u >= 32 || **u == 9).map(|u| if !symbol && (0x80..0xA0).contains(u) { u32::from(crate::office_logic::cp1252(*u as u8)) as u16 } else { *u }).collect();
                let _ = write!(x, "<a:r>{r}<a:t>{}</a:t></a:r>", esc(&String::from_utf16_lossy(&t)));
                i = stop;
            }
            let look = w.runs.get(run_at(end).min(w.runs.len().saturating_sub(1))).map(|r| r.1.clone()).unwrap_or_default();
            x += &self.text_look("a:endParaRPr", &look, "", c);
            x += "</a:p>";
            if end >= n {
                break;
            }
            start = end + 1;
        }
        x
    }

    fn field(&self, f: Field, look: &TextLook, c: &Ctx) -> String {
        let r = self.text_look("a:rPr", look, "", c);
        let plain = |t: &str| if t.is_empty() { String::new() } else { format!("<a:r>{r}<a:t>{}</a:t></a:r>", esc(t)) };
        let foot = |k: usize| c.foot.and_then(|f| f.texts[k].clone()).unwrap_or_default();
        let made = |kind: &str, t: &str| format!("<a:fld id=\"{{B6F15528-21DE-4FAA-801E-634DDDAF4B2B}}\" type=\"{kind}\">{r}<a:t>{t}</a:t></a:fld>");
        match f {
            Field::Number => made("slidenum", &if c.place == 0 { c.number.to_string() } else { "‹#›".into() }),
            Field::Date(n) => made(&format!("datetime{}", n.min(12) + 1), &date(n)),
            Field::UserDate => match c.foot {
                Some(f) if f.flags & 2 != 0 => made(&format!("datetime{}", f.format.min(12) + 1), &date(f.format)),
                _ => plain(&foot(0)),
            },
            Field::Header => plain(&foot(1)),
            Field::Footer => plain(&foot(2)),
        }
    }

    // ------------------------------------------------------------ parts

    /// The first drawing of a slide or master.
    fn drawing(&self, r: &Rec) -> Option<Rec> {
        let d = self.kid(r, 0x040C)?;
        self.kid(&d, 0xF002)
    }

    /// The numbers of the places that the shapes of a slide fill.
    fn holders(&self, r: &Rec) -> Vec<u8> {
        let Some(top) = self.drawing(r).and_then(|d| self.kid(&d, 0xF003)) else { return Vec::new() };
        self.kids(&top).iter().filter(|k| k.kind == 0xF004).filter_map(|k| self.holder(&self.kids(k))).map(|h| h.kind).filter(|k| *k != 0).collect()
    }

    fn holder(&self, own: &[Rec]) -> Option<Placeholder> {
        let client = own.iter().find(|k| k.kind == 0xF011)?;
        let p = self.kid(client, 0x0BC3).filter(|p| p.end - p.body >= 6)?;
        Some(Placeholder { kind: self.b[p.body + 4] })
    }

    /// The background of a slide, when it has one.
    fn background(&mut self, r: &Rec, c: &Ctx) -> String {
        let Some(d) = self.drawing(r) else { return String::new() };
        let Some(sp) = self.kids(&d).into_iter().find(|k| k.kind == 0xF004) else { return String::new() };
        // What the file says for all drawings does not count here.
        let mut q = Props::default();
        self.kids(&sp).iter().filter(|k| matches!(k.kind, 0xF00B | 0xF122)).for_each(|k| q.read(self.b, k));
        let pic = q.get(0x186).and_then(|k| usize::try_from(k).ok()?.checked_sub(1)).filter(|_| matches!(q.get(0x180), Some(1..=3))).and_then(|k| self.keep(k));
        // A background without a fill has the colour of the scheme.
        if q.flag(0x1BF, 4) == Some(false) {
            q.all.insert(0x181, 0x0800_0000);
            q.all.insert(0x180, 0);
            q.all.insert(0x1BF, 0x10_0010);
        }
        let fill = escher::fill_line(1, &q, &|v| self.paint(v, &q, c.scheme), &|_| pic.map(|p| format!("rQP{p}"))).0;
        format!("<p:bg><p:bgPr>{fill}<a:effectLst/></p:bgPr></p:bg>")
    }

    fn tree(inside: &str) -> String {
        format!("<p:spTree><p:nvGrpSpPr><p:cNvPr id=\"1\" name=\"\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"0\" cy=\"0\"/><a:chOff x=\"0\" y=\"0\"/><a:chExt cx=\"0\" cy=\"0\"/></a:xfrm></p:grpSpPr>{inside}</p:spTree>")
    }

    fn shapes(&mut self, r: &Rec, c: &Ctx, holders: &mut Vec<(u8, usize)>) -> String {
        let Some(d) = self.drawing(r) else { return String::new() };
        self.ids = 1;
        let mut x = String::new();
        if let Some(top) = self.kid(&d, 0xF003) {
            for k in self.kids(&top).iter().skip(1) {
                x += &self.object(k, c, holders, None, 0);
            }
        }
        x
    }

    fn master_xml(&mut self, r: Option<&Rec>, c: &Ctx) -> String {
        let (bg, shapes) = match r {
            Some(r) => (self.background(r, c), self.shapes(r, c, &mut Vec::new())),
            None => (String::new(), String::new()),
        };
        let bg = if bg.is_empty() { "<p:bg><p:bgPr><a:solidFill><a:schemeClr val=\"bg1\"/></a:solidFill><a:effectLst/></p:bgPr></p:bg>".into() } else { bg };
        format!(
            "<p:sldMaster {NS}><p:cSld>{bg}{}</p:cSld><p:clrMap {MAP}/><!--L--><p:txStyles><p:titleStyle>{}</p:titleStyle><p:bodyStyle>{}</p:bodyStyle><p:otherStyle>{}</p:otherStyle></p:txStyles></p:sldMaster>",
            Self::tree(&shapes),
            self.levels(c.styles, TITLE, c),
            self.levels(c.styles, BODY, c),
            self.levels(c.styles, OTHER, c)
        )
    }

    /// The places of a master for the date, the footer and the number.
    fn foot_places(&self, r: Option<&Rec>) -> Vec<u8> {
        r.map(|r| self.holders(r)).unwrap_or_default().into_iter().filter(|k| (7..=9).contains(k)).collect()
    }

    fn layout_xml(&mut self, title: Option<&Rec>, flags: u16, geom: i32, holders: &[u8], main: Option<&Rec>, c: &Ctx) -> String {
        let (name, kind) = match geom {
            0 => ("Title slide", "title"),
            1 | 2 => ("Title and content", "obj"),
            7 => ("Title only", "titleOnly"),
            8 | 13 | 14 => ("Two contents", "twoObj"),
            16 => ("Blank", "blank"),
            _ => ("Slide", "cust"),
        };
        let mut have = Vec::new();
        let mut list = String::new();
        let mut bg = String::new();
        if let Some(t) = title {
            if flags & 4 == 0 {
                bg = self.background(t, c);
            }
            list = self.shapes(t, c, &mut have);
        } else {
            self.ids = 1;
        }
        // A place for each one that the slides fill; they have the box of the master.
        let mut bodies = have.iter().filter(|h| h.0 == b'b').count();
        let mut places: Vec<(u8, usize)> = holders.iter().map(|k| place_of(*k, &mut bodies)).collect();
        places.extend(self.foot_places(main).into_iter().map(|k| place_of(k, &mut 0)));
        let mut done: BTreeSet<(u8, usize)> = have.into_iter().collect();
        for (k, p) in places.into_iter().enumerate() {
            if !done.insert(p) {
                continue;
            }
            self.ids += 1;
            let style = match holders.get(k) {
                Some(0x0F | 3) => self.levels(c.styles, MIDDLE_TITLE, c),
                Some(0x10 | 4) => self.levels(c.styles, SUBTITLE, c),
                _ => String::new(),
            };
            let _ = write!(
                list,
                "<p:sp><p:nvSpPr><p:cNvPr id=\"{0}\" name=\"Place {0}\"/><p:cNvSpPr><a:spLocks noGrp=\"1\"/></p:cNvSpPr><p:nvPr>{1}</p:nvPr></p:nvSpPr><p:spPr/><p:txBody><a:bodyPr/><a:lstStyle>{style}</a:lstStyle><a:p><a:endParaRPr/></a:p></p:txBody></p:sp>",
                self.ids,
                place_xml(p)
            );
        }
        let show = if title.is_some() && flags & 1 == 0 { " showMasterSp=\"0\"" } else { "" };
        format!("<p:sldLayout {NS} type=\"{kind}\" preserve=\"1\"{show}><p:cSld name=\"{name}\">{bg}{}</p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sldLayout>", Self::tree(&list))
    }

    fn slide_xml(&mut self, r: &Rec, flags: u16, holders: &[u8], main: Option<&Rec>, title: Option<&Rec>, c: &Ctx) -> String {
        let bg = if flags & 4 == 0 { self.background(r, c) } else { String::new() };
        let mut list = self.shapes(r, c, &mut Vec::new());
        // The date, the footer and the number show when the slide says so and the master has a place for them.
        if flags & 1 != 0 {
            let mut there = self.foot_places(title);
            there.extend(self.foot_places(main));
            let f = c.foot.cloned().unwrap_or_default();
            for (kind, on) in [(7, f.flags & 1 != 0), (9, f.flags & 32 != 0), (8, f.flags & 8 != 0)] {
                if !on || holders.contains(&kind) || !there.contains(&kind) {
                    continue;
                }
                let field = match kind {
                    7 => Field::UserDate,
                    9 => Field::Footer,
                    _ => Field::Number,
                };
                self.ids += 1;
                let _ = write!(
                    list,
                    "<p:sp><p:nvSpPr><p:cNvPr id=\"{0}\" name=\"Place {0}\"/><p:cNvSpPr><a:spLocks noGrp=\"1\"/></p:cNvSpPr><p:nvPr>{1}</p:nvPr></p:nvSpPr><p:spPr/><p:txBody><a:bodyPr/><a:lstStyle/><a:p>{2}</a:p></p:txBody></p:sp>",
                    self.ids,
                    place_xml(place_of(kind, &mut 0)),
                    self.field(field, &TextLook::default(), c)
                );
            }
        }
        let info = self.kid(r, 0x03F9).filter(|i| i.end - i.body >= 13).map(|i| self.b[i.body..i.body + 13].to_vec());
        let hidden = info.as_ref().is_some_and(|i| i[10] & 4 != 0);
        let show = if flags & 1 == 0 { " showMasterSp=\"0\"" } else { "" };
        format!(
            "<p:sld {NS}{show}{}><p:cSld>{bg}{}</p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr>{}</p:sld>",
            if hidden { " show=\"0\"" } else { "" },
            Self::tree(&list),
            info.map(|i| transition(&i)).unwrap_or_default()
        )
    }

    /// The text of the notes of a slide.
    fn notes(&self, r: &Rec) -> String {
        let Some(top) = self.drawing(r).and_then(|d| self.kid(&d, 0xF003)) else { return String::new() };
        let mut out = String::new();
        for k in self.kids(&top) {
            let own = self.kids(&k);
            let Some(t) = own.iter().find(|k| k.kind == 0xF00D) else { continue };
            for w in self.words(&self.kids(t)).iter().filter(|w| w.kind == 2) {
                out += &String::from_utf16_lossy(&w.units).replace(['\r', '\u{B}'], "\n");
            }
        }
        out.trim().to_string()
    }

    // ------------------------------------------------------------ shapes

    /// A shape or a group. `at`: the place, for one that the caller knows.
    fn object(&mut self, r: &Rec, c: &Ctx, holders: &mut Vec<(u8, usize)>, inner: Option<()>, deep: usize) -> String {
        let Some(left) = self.left.checked_sub(1) else { return String::new() };
        self.left = left;
        match r.kind {
            0xF004 => self.shape(r, c, holders, inner.is_some()).unwrap_or_default(),
            0xF003 if deep < 12 => self.group(r, c, inner.is_some(), deep).unwrap_or_default(),
            _ => String::new(),
        }
    }

    /// The box of a shape, in the units of its parent.
    fn edges(&self, own: &[Rec], inner: bool) -> Option<[f64; 4]> {
        let client = own.iter().find(|k| k.kind == 0xF010);
        let child = own.iter().find(|k| k.kind == 0xF00F && k.end - k.body >= 16);
        let v = |at: usize| f64::from(self.int(at));
        let s = |at: usize| f64::from(u16_at(self.b, at).unwrap_or(0) as i16);
        match (client, child) {
            (_, Some(a)) if inner => Some([v(a.body), v(a.body + 4), v(a.body + 8), v(a.body + 12)]),
            // Top, left, right, bottom.
            (Some(a), _) if a.end - a.body >= 16 => Some([v(a.body + 4), v(a.body), v(a.body + 8), v(a.body + 12)]),
            (Some(a), _) if a.end - a.body >= 8 => Some([s(a.body + 2), s(a.body), s(a.body + 4), s(a.body + 6)]),
            (_, Some(a)) => Some([v(a.body), v(a.body + 4), v(a.body + 8), v(a.body + 12)]),
            _ => None,
        }
    }

    fn group(&mut self, g: &Rec, c: &Ctx, inner: bool, deep: usize) -> Option<String> {
        let kids = self.kids(g);
        let head = kids.first().filter(|k| k.kind == 0xF004)?;
        let own = self.kids(head);
        let space = own.iter().find(|k| k.kind == 0xF009 && k.end - k.body >= 16)?;
        let v = |k: usize| f64::from(self.int(space.body + k * 4));
        let box_in = [v(0), v(1), v(2), v(3)];
        let at = self.edges(&own, inner)?;
        let mut q = Props::default();
        own.iter().filter(|k| matches!(k.kind, 0xF00B | 0xF122)).for_each(|k| q.read(self.b, k));
        if q.flag(0x3BF, 1) == Some(true) {
            return None;
        }
        self.ids += 1;
        let id = self.ids;
        self.effect(&own, id);
        let link = own.iter().find(|k| k.kind == 0xF011).and_then(|k| self.kid(k, 0x0FF2)).and_then(|k| self.link(&k));
        let flips = own.iter().find(|k| k.kind == 0xF00A).map_or(0, |k| self.int(k.body + 4));
        let mut list = String::new();
        for k in kids.iter().skip(1) {
            list += &self.object(k, c, &mut Vec::new(), Some(()), deep + 1);
        }
        if list.is_empty() {
            return None;
        }
        let pair = |tag: &str, a: &str, b: &str, x: f64, y: f64| format!("<a:{tag} {a}=\"{:.0}\" {b}=\"{:.0}\"/>", x * UNIT, y * UNIT);
        let size = |e: &[f64; 4]| ((e[2] - e[0]).abs().max(1.0), (e[3] - e[1]).abs().max(1.0));
        let (w, h) = size(&at);
        let (iw, ih) = size(&box_in);
        Some(format!(
            "<p:grpSp><p:nvGrpSpPr>{}<p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr><a:xfrm{}>{}{}{}{}</a:xfrm></p:grpSpPr>{list}</p:grpSp>",
            names(id, &q, "Group", link),
            turned(q.turn(), flips),
            pair("off", "x", "y", at[0].min(at[2]), at[1].min(at[3])),
            pair("ext", "cx", "cy", w, h),
            pair("chOff", "x", "y", box_in[0].min(box_in[2]), box_in[1].min(box_in[3])),
            pair("chExt", "cx", "cy", iw, ih)
        ))
    }

    /// Notes the effect of a shape in the show.
    fn effect(&mut self, own: &[Rec], id: usize) {
        let info = own.iter().find(|k| k.kind == 0xF011).and_then(|k| self.kid(k, 0x1014)).and_then(|k| self.kid(&k, 0x0FF1)).filter(|a| a.end - a.body >= 24);
        if let Some(a) = info {
            let b = &self.b[a.body..a.end];
            // Whether it starts by itself, the wait, the effect and its direction.
            let v = [u8::from(b[4] & 4 != 0), 0, b[12], b[13], b[14], b[15], b[21], b[22]];
            self.effects.push((i32::from(u16_at(b, 16).unwrap_or(0) as i16), id as u32, v));
        }
    }

    fn shape(&mut self, sp: &Rec, c: &Ctx, holders: &mut Vec<(u8, usize)>, inner: bool) -> Option<String> {
        let own = self.kids(sp);
        let fsp = own.iter().find(|k| k.kind == 0xF00A)?;
        let (kind, flags) = (fsp.inst, self.int(fsp.body + 4));
        // The patriarch, deleted ones, the background.
        if flags & 0x40C != 0 {
            return None;
        }
        let holder = self.holder(&own).map(|h| h.kind).filter(|k| *k != 0 && !matches!(k, 5 | 6 | 0x0A..=0x0C));
        // What the shape itself says, and that over what all have. One in a place has what its master has.
        let mut said = Props::default();
        own.iter().filter(|k| matches!(k.kind, 0xF00B | 0xF122)).for_each(|k| said.read(self.b, k));
        let mut q = if holder.is_some() || kind == 75 { Props::default() } else { self.usual.clone() };
        own.iter().filter(|k| matches!(k.kind, 0xF00B | 0xF122)).for_each(|k| q.read(self.b, k));
        if q.flag(0x3BF, 1) == Some(true) {
            return None;
        }
        let e = self.edges(&own, inner)?;
        let turn = q.turn();
        let [mut l, mut t, mut r, mut b] = [e[0].min(e[2]), e[1].min(e[3]), e[0].max(e[2]), e[1].max(e[3])];
        if (45.0..135.0).contains(&turn) || (225.0..315.0).contains(&turn) {
            // The box is that of the turned shape.
            let (cx, cy, hw, hh) = ((l + r) / 2.0, (t + b) / 2.0, (b - t) / 2.0, (r - l) / 2.0);
            [l, t, r, b] = [cx - hw, cy - hh, cx + hw, cy + hh];
        }
        let xfrm = format!("<a:xfrm{}><a:off x=\"{:.0}\" y=\"{:.0}\"/><a:ext cx=\"{:.0}\" cy=\"{:.0}\"/></a:xfrm>", turned(turn, flags), l * UNIT, t * UNIT, (r - l) * UNIT, (b - t) * UNIT);
        self.ids += 1;
        let id = self.ids;
        self.effect(&own, id);
        let client = own.iter().find(|k| k.kind == 0xF011).copied();
        let link = client.and_then(|k| self.kid(&k, 0x0FF2)).and_then(|k| self.link(&k));
        let pick = |s: &Self, id: u16| q.get(id).and_then(|k| usize::try_from(k).ok()?.checked_sub(1)).filter(|k| *k < s.store.len());
        let pic = pick(self, 0x104).filter(|_| kind != 202).and_then(|k| self.keep(k));
        let fill_pic = pick(self, 0x186).filter(|_| matches!(q.get(0x180), Some(1..=3))).and_then(|k| self.keep(k));
        let (fill, line) = escher::fill_line(if pic.is_some() { 75 } else { kind }, &q, &|v| self.paint(v, &q, c.scheme), &|_| fill_pic.map(|p| format!("rQP{p}")));
        let shadow = if q.flag(0x23F, 1) == Some(true) && holder.is_none() {
            let (x, y) = (f64::from(q.get(0x205).unwrap_or(25_400)), f64::from(q.get(0x206).unwrap_or(25_400)));
            let (tag, val) = self.paint(q.get(0x201).unwrap_or(0x80_8080), &q, c.scheme);
            let alpha = i64::from(q.get(0x204).unwrap_or(65_536)).clamp(0, 65_536) * 100_000 / 65_536;
            format!("<a:effectLst><a:outerShdw dist=\"{:.0}\" dir=\"{:.0}\" algn=\"ctr\" rotWithShape=\"0\"><a:{tag} val=\"{val}\"><a:alpha val=\"{alpha}\"/></a:{tag}></a:outerShdw></a:effectLst>", x.hypot(y), y.atan2(x).to_degrees().rem_euclid(360.0) * 60_000.0)
        } else {
            String::new()
        };
        if let Some(p) = pic {
            let change = match q.get(0x107) {
                Some(v) => {
                    let c = self.plain(v, c.scheme);
                    format!("<a:clrChange><a:clrFrom><a:srgbClr val=\"{c:06X}\"/></a:clrFrom><a:clrTo><a:srgbClr val=\"{c:06X}\"><a:alpha val=\"0\"/></a:srgbClr></a:clrTo></a:clrChange>")
                }
                None => String::new(),
            };
            // How light it is, and how strong: parts of 32768 and 65536.
            let light = q.get(0x109).unwrap_or(0).clamp(-32_768, 32_768);
            let strong = q.get(0x108).unwrap_or(65_536);
            let strong = if strong <= 65_536 { f64::from(strong) / 65_536.0 - 1.0 } else { 1.0 - 65_536.0 / f64::from(strong) };
            let lum = if light == 0 && strong.abs() < 0.001 { String::new() } else { format!("<a:lum bright=\"{}\" contrast=\"{:.0}\"/>", i64::from(light) * 100_000 / 32_768, strong * 100_000.0) };
            let fill = if fill == "<a:noFill/>" { String::new() } else { fill };
            let shape = if matches!(kind, 0 | 1 | 75) { "<a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom>".to_string() } else { escher::geometry(kind, &q) };
            return Some(format!(
                "<p:pic><p:nvPicPr>{}<p:cNvPicPr/><p:nvPr/></p:nvPicPr><p:blipFill><a:blip r:embed=\"rQP{p}\">{change}{lum}</a:blip>{}<a:stretch><a:fillRect/></a:stretch></p:blipFill><p:spPr>{xfrm}{shape}{fill}{line}{shadow}</p:spPr></p:pic>",
                names(id, &q, "Picture", link),
                escher::crop(&q)
            ));
        }
        // WordArt has its words in the settings.
        if let Some(art) = q.text(0xC0).filter(|_| (24..32).contains(&kind) || (136..176).contains(&kind)) {
            let lines: Vec<&str> = art.split(['\r', '\n']).filter(|l| !l.is_empty()).collect();
            // The words fill the box: as high as it is, but not wider.
            let long = lines.iter().map(|l| l.chars().count()).max().unwrap_or(1).max(1);
            let size = ((b - t) / 8.0 / lines.len().max(1) as f64 * 0.75).min((r - l) / 8.0 / long as f64 / 0.6).clamp(1.0, 400.0);
            let (fill, ink) = (if fill == "<a:noFill/>" { String::new() } else { fill }, if line.contains("noFill") { String::new() } else { line });
            let marks = q.get(0xFF).unwrap_or(0);
            let set = |bit: u32| if marks >> bit & 1 != 0 { "1" } else { "0" };
            let font = q.text(0xC5).map(|f| format!("<a:latin typeface=\"{}\"/>", esc(&f))).unwrap_or_default();
            let look = format!("<a:rPr sz=\"{:.0}\" b=\"{}\" i=\"{}\">{ink}{fill}{font}</a:rPr>", size * 100.0, set(5), set(4));
            let text: String = lines.iter().map(|l| format!("<a:p><a:pPr algn=\"ctr\"><a:buNone/></a:pPr><a:r>{look}<a:t>{}</a:t></a:r></a:p>", esc(l))).collect();
            return Some(format!(
                "<p:sp><p:nvSpPr>{}<p:cNvSpPr txBox=\"1\"/><p:nvPr/></p:nvSpPr><p:spPr>{xfrm}<a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom><a:noFill/></p:spPr><p:txBody><a:bodyPr wrap=\"none\" lIns=\"0\" tIns=\"0\" rIns=\"0\" bIns=\"0\" anchor=\"ctr\"><a:prstTxWarp prst=\"textPlain\"><a:avLst/></a:prstTxWarp></a:bodyPr><a:lstStyle/>{text}</p:txBody></p:sp>",
                names(id, &q, "WordArt", link)
            ));
        }
        let mut words = own.iter().find(|k| k.kind == 0xF00D).and_then(|k| {
            let kids = self.kids(k);
            // The text can be in the list of slides.
            match kids.iter().find(|k| k.kind == 0x0F9E) {
                Some(o) => {
                    let mut w = usize::try_from(self.int(o.body)).ok().and_then(|n| self.outline.get(n)).cloned()?;
                    // Links and places come with the shape.
                    let mut all = vec![Rec { inst: 0, kind: 0x0F9F, body: o.body, end: o.end }];
                    all.extend(kids.iter().filter(|k| !matches!(k.kind, 0x0F9E | 0x0FA0 | 0x0FA8 | 0x0FA1)));
                    if let Some(own) = self.words(&all).into_iter().next() {
                        w.fields.extend(own.fields);
                        w.links.extend(own.links);
                        if own.ruler.iter().any(|r| r.0.is_some() || r.1.is_some()) {
                            w.ruler = own.ruler;
                        }
                        w.tab = own.tab.or(w.tab);
                        w.stops = own.stops.or(w.stops);
                    }
                    Some(w)
                }
                None => self.words(&kids).into_iter().next(),
            }
        });
        if let Some(w) = words.as_mut() {
            w.numbers = client.map(|k| self.numbers(&k)).unwrap_or_default();
        }
        let place = holder.map(|k| {
            let mut bodies = holders.iter().filter(|h| h.0 == b'b').count();
            let p = place_of(k, &mut bodies);
            holders.push(p);
            p
        });
        let mut x = format!("<p:nvSpPr>{}<p:cNvSpPr{}", names(id, &q, if holder.is_some() { "Place" } else { "Shape" }, link), if kind == 202 && holder.is_none() { " txBox=\"1\"/>" } else { "/>" });
        let _ = write!(x, "<p:nvPr>{}</p:nvPr></p:nvSpPr><p:spPr>{xfrm}", place.map(place_xml).unwrap_or_default());
        x += &escher::geometry(kind, &q);
        // A place says only what it has of its own.
        if holder.is_none() || said.flag(0x1BF, 4).is_some() {
            x += &fill;
        }
        if holder.is_none() || said.flag(0x1FF, 3).is_some() {
            x += &line;
        }
        x += &shadow;
        x += "</p:spPr>";
        let empty = words.as_ref().is_none_or(|w| w.units.is_empty());
        if empty && words.is_none() && holder.is_none() {
            return Some(format!("<p:sp>{x}</p:sp>"));
        }
        x += "<p:txBody><a:bodyPr";
        let full = holder.is_none() || c.place == 2;
        for (id, name, usual) in [(0x81, "lIns", 91_440), (0x82, "tIns", 45_720), (0x83, "rIns", 91_440), (0x84, "bIns", 45_720)] {
            if let Some(v) = q.get(id).or(full.then_some(usual)) {
                let _ = write!(x, " {name}=\"{}\"", v.clamp(0, 20_000_000));
            }
        }
        if let Some(v) = q.get(0x85).or(full.then_some(0)) {
            x += if v == 2 { " wrap=\"none\"" } else { " wrap=\"square\"" };
        }
        if let Some(v) = q.get(0x87).or(full.then_some(0)) {
            let (at, middle) = match v {
                1 => ("ctr", 0),
                2 => ("b", 0),
                3 => ("t", 1),
                4 => ("ctr", 1),
                5 => ("b", 1),
                _ => ("t", 0),
            };
            let _ = write!(x, " anchor=\"{at}\" anchorCtr=\"{middle}\"");
        }
        match q.get(0x88).unwrap_or(0) {
            1 | 3 | 5 => x += " vert=\"vert\"",
            2 => x += " vert=\"vert270\"",
            _ => {}
        }
        x.push('>');
        if q.flag(0xBF, 1) == Some(true) {
            x += "<a:spAutoFit/>";
        }
        x += "</a:bodyPr><a:lstStyle>";
        let w = words.unwrap_or_else(|| Words { kind: OTHER, ..Words::default() });
        // The date, the footer and the number of a master give their look to the slides.
        if c.place != 0 && holder.is_some_and(|k| (7..=9).contains(&k)) {
            let (base, own) = (c.styles.level(w.kind, 0), (w.paras.first().map(|p| p.2.clone()).unwrap_or_default(), w.runs.first().map(|r| r.1.clone()).unwrap_or_default()));
            let (p, t) = (own.0.over(&base.0), own.1.over(&base.1));
            x += &self.para_look("a:lvl1pPr", "", &p, None, &t, &self.text_look("a:defRPr", &t, "", c));
        } else {
            // The kind of the text that the place, or a free shape, has by itself.
            let usual = match place.map(|p| p.0) {
                Some(b't') => if matches!(holder, Some(0x0F | 3)) { MIDDLE_TITLE } else { TITLE },
                Some(b'b' | b's') => if matches!(holder, Some(0x10 | 4)) { SUBTITLE } else { BODY },
                _ => OTHER,
            };
            if w.kind != usual || c.place == 1 && !matches!(usual, TITLE | BODY | OTHER) {
                x += &self.levels(c.styles, w.kind, c);
            }
        }
        x += "</a:lstStyle>";
        x += &self.paragraphs(&w, c);
        Some(format!("<p:sp>{x}</p:txBody></p:sp>"))
    }

    /// The automatic numbers that PowerPoint 2000 and later keep beside the shape.
    fn numbers(&self, client: &Rec) -> Vec<Option<(u16, u16)>> {
        let Some(tags) = self.kid(client, 0x1388) else { return Vec::new() };
        for t in self.kids(&tags).iter().filter(|k| k.kind == 0x138A) {
            let kids = self.kids(t);
            if kids.first().is_none_or(|n| n.kind != 0x0FBA || self.string(n) != "___PPT9") {
                continue;
            }
            let Some(list) = kids.iter().find(|k| k.kind == 0x138B).and_then(|k| self.kid(k, 0x0FAC)) else { continue };
            let mut c = Cursor { b: &self.b[..list.end], at: list.body };
            let mut out = Vec::new();
            while c.at < list.end && out.len() < 16 {
                let Some(n) = nine(&mut c) else { break };
                out.push(n);
            }
            return out;
        }
        Vec::new()
    }
}

/// One entry of the newer settings: the automatic number.
fn nine(c: &mut Cursor) -> Option<Option<(u16, u16)>> {
    let m = c.u32()?;
    if m >> 23 & 1 != 0 {
        c.u16()?;
    }
    let on = if m >> 25 & 1 != 0 { c.u16()? != 0 } else { m >> 24 & 1 != 0 };
    let number = if m >> 24 & 1 != 0 { Some((c.u16()?, c.u16()?)) } else { None };
    let t = c.u32()?;
    if t >> 20 & 1 != 0 {
        c.u32()?;
    }
    let s = c.u32()?;
    for bit in [0, 1, 2] {
        if s >> bit & 1 != 0 {
            c.u16()?;
        }
    }
    if s >> 5 & 1 != 0 {
        c.u32()?;
    }
    Some(if on { number.or(Some((3, 1))) } else { None })
}

fn number_kind(k: u16) -> &'static str {
    const KINDS: [&str; 41] = [
        "alphaLcPeriod", "alphaUcPeriod", "arabicParenR", "arabicPeriod", "romanLcParenBoth", "romanLcParenR", "romanLcPeriod", "romanUcPeriod", "alphaLcParenBoth", "alphaLcParenR", "alphaUcParenBoth", "alphaUcParenR",
        "arabicParenBoth", "arabicPlain", "romanUcParenBoth", "romanUcParenR", "ea1ChsPlain", "ea1ChsPeriod", "circleNumDbPlain", "circleNumWdWhitePlain", "circleNumWdBlackPlain", "ea1ChtPlain", "ea1ChtPeriod",
        "arabic1Minus", "arabic2Minus", "hebrew2Minus", "ea1JpnKorPlain", "ea1JpnKorPeriod", "arabicDbPlain", "arabicDbPeriod", "thaiAlphaPeriod", "thaiAlphaParenR", "thaiAlphaParenBoth", "thaiNumPeriod",
        "thaiNumParenR", "thaiNumParenBoth", "hindiAlphaPeriod", "hindiNumPeriod", "ea1JpnChsDbPeriod", "hindiNumParenR", "hindiAlpha1Period",
    ];
    KINDS.get(usize::from(k)).copied().unwrap_or("arabicPeriod")
}

/// The looks of the paragraphs and letters of a text.
fn looks(b: &[u8], w: &mut Words) {
    let all = w.units.len() + 1;
    let mut c = Cursor { b, at: 0 };
    let mut got = 0;
    while got < all {
        let (Some(n), Some(level)) = (c.u32(), c.u16()) else { return };
        let Some(p) = ParaLook::read(&mut c) else { return };
        got = got.saturating_add(n as usize);
        w.paras.push((n as usize, usize::from(level), p));
        if n == 0 {
            break;
        }
    }
    got = 0;
    while got < all {
        let Some(n) = c.u32() else { return };
        let Some(t) = TextLook::read(&mut c) else { return };
        got = got.saturating_add(n as usize);
        w.runs.push((n as usize, t));
        if n == 0 {
            break;
        }
    }
}

/// The ruler of a text: the usual tab, the tabs, and the indents of the levels.
fn ruler(b: &[u8], w: &mut Words) {
    let mut c = Cursor { b, at: 0 };
    let mut read = || -> Option<()> {
        let m = c.u32()?;
        if m & 2 != 0 {
            c.u16()?;
        }
        if m & 1 != 0 {
            w.tab = Some(c.i16()?);
        }
        if m & 4 != 0 {
            w.stops = Some(stops(&mut c)?);
        }
        for k in 0..5 {
            if m >> (3 + k) & 1 != 0 {
                w.ruler[k].0 = Some(c.i16()?);
            }
            if m >> (8 + k) & 1 != 0 {
                w.ruler[k].1 = Some(c.i16()?);
            }
        }
        Some(())
    };
    let _ = read();
}

/// The kind of a place (t title, s subtitle, b body, d date, f footer, n number, o object) and its number in the layout.
fn place_of(k: u8, bodies: &mut usize) -> (u8, usize) {
    match k {
        1 | 3 | 0x0D | 0x0F | 0x11 => (if matches!(k, 3 | 0x0F) { b'T' } else { b't' }, 0),
        7 => (b'd', 10),
        8 => (b'n', 12),
        9 => (b'f', 11),
        4 | 0x10 => (b's', 1),
        _ => {
            *bodies += 1;
            (b'b', *bodies)
        }
    }
}

fn place_xml(p: (u8, usize)) -> String {
    match p.0 {
        b't' => "<p:ph type=\"title\"/>".into(),
        b'T' => "<p:ph type=\"ctrTitle\"/>".into(),
        b'd' => "<p:ph type=\"dt\" sz=\"half\" idx=\"10\"/>".into(),
        b'n' => "<p:ph type=\"sldNum\" sz=\"quarter\" idx=\"12\"/>".into(),
        b'f' => "<p:ph type=\"ftr\" sz=\"quarter\" idx=\"11\"/>".into(),
        b's' => "<p:ph type=\"subTitle\" idx=\"1\"/>".into(),
        _ => format!("<p:ph type=\"body\" idx=\"{}\"/>", p.1),
    }
}

fn turned(turn: f64, flags: i32) -> String {
    let mut x = String::new();
    if turn > 0.01 {
        let _ = write!(x, " rot=\"{:.0}\"", turn * 60_000.0);
    }
    if flags & 0x40 != 0 {
        x += " flipH=\"1\"";
    }
    if flags & 0x80 != 0 {
        x += " flipV=\"1\"";
    }
    x
}

fn names(id: usize, q: &Props, usual: &str, link: Option<String>) -> String {
    let name = q.text(0x380).unwrap_or_else(|| format!("{usual} {id}"));
    let descr = q.text(0x381).map(|t| format!(" descr=\"{}\"", esc(&t))).unwrap_or_default();
    match link {
        Some(l) => format!("<p:cNvPr id=\"{id}\" name=\"{}\"{descr}><a:hlinkClick {l}/></p:cNvPr>", esc(&name)),
        None => format!("<p:cNvPr id=\"{id}\" name=\"{}\"{descr}/>", esc(&name)),
    }
}

/// Today, in the form of a date field.
fn date(form: u8) -> String {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
    let (y, m, d) = crate::numfmt::civil(secs.div_euclid(86_400));
    let (hour, minute, second) = (secs / 3600 % 24, secs / 60 % 60, secs % 60);
    const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
    const DAYS: [&str; 7] = ["Thursday", "Friday", "Saturday", "Sunday", "Monday", "Tuesday", "Wednesday"];
    let month = MONTHS[(m.clamp(1, 12) - 1) as usize];
    let day = DAYS[secs.div_euclid(86_400).rem_euclid(7) as usize];
    let (noon, half) = (if hour % 12 == 0 { 12 } else { hour % 12 }, if hour < 12 { "AM" } else { "PM" });
    match form {
        1 => format!("{day}, {month} {d:02}, {y}"),
        2 => format!("{d} {month} {y}"),
        3 => format!("{month} {d:02}, {y}"),
        4 => format!("{d:02}-{}-{:02}", &month[..3], y % 100),
        5 => format!("{month} {:02}", y % 100),
        6 => format!("{}-{:02}", &month[..3], y % 100),
        7 => format!("{m}/{d}/{y} {noon}:{minute:02} {half}"),
        8 => format!("{m}/{d}/{y} {noon}:{minute:02}:{second:02} {half}"),
        9 => format!("{hour:02}:{minute:02}"),
        10 => format!("{hour:02}:{minute:02}:{second:02}"),
        11 => format!("{noon}:{minute:02} {half}"),
        12 => format!("{noon}:{minute:02}:{second:02} {half}"),
        _ => format!("{m}/{d}/{y}"),
    }
}

fn rels(list: &str) -> Vec<u8> {
    format!("<Relationships xmlns=\"{RELS}\">{list}</Relationships>").into_bytes()
}

/// How the show goes to a slide.
fn transition(i: &[u8]) -> String {
    let (dir, kind, flags, speed) = (i[8], i[9], u16::from_le_bytes([i[10], i[11]]), i[12]);
    let side = ["l", "u", "r", "d", "lu", "ru", "ld", "rd"].get(usize::from(dir)).copied().unwrap_or("l");
    let line = if dir == 0 { "horz" } else { "vert" };
    let what = match kind {
        0 if dir != 0 => "<p:cut thruBlk=\"1\"/>".to_string(),
        1 => "<p:random/>".into(),
        2 => format!("<p:blinds dir=\"{}\"/>", if dir == 0 { "vert" } else { "horz" }),
        3 => format!("<p:checker dir=\"{line}\"/>"),
        4 => format!("<p:cover dir=\"{side}\"/>"),
        5 => "<p:dissolve/>".into(),
        6 => "<p:fade thruBlk=\"1\"/>".into(),
        7 => format!("<p:pull dir=\"{side}\"/>"),
        8 => format!("<p:randomBar dir=\"{line}\"/>"),
        9 => format!("<p:strips dir=\"{}\"/>", if side.len() == 2 { side } else { "lu" }),
        10 => format!("<p:wipe dir=\"{}\"/>", if side.len() == 1 { side } else { "l" }),
        11 => format!("<p:zoom dir=\"{}\"/>", if dir == 0 { "out" } else { "in" }),
        13 => format!("<p:split orient=\"{}\" dir=\"{}\"/>", if dir < 2 { "horz" } else { "vert" }, if dir & 1 == 0 { "out" } else { "in" }),
        17 => "<p:diamond/>".into(),
        18 => "<p:plus/>".into(),
        19 => "<p:wedge/>".into(),
        20 => format!("<p:push dir=\"{}\"/>", if side.len() == 1 { side } else { "l" }),
        21 => format!("<p:comb dir=\"{line}\"/>"),
        22 => "<p:newsflash/>".into(),
        23 => "<p:fade/>".into(),
        26 => format!("<p:wheel spokes=\"{}\"/>", dir.clamp(1, 8)),
        27 => "<p:circle/>".into(),
        _ => String::new(),
    };
    let after = flags & 0x400 != 0;
    if what.is_empty() && !after {
        return String::new();
    }
    let ms = i32::from_le_bytes([i[0], i[1], i[2], i[3]]).clamp(0, 86_400_000);
    format!(
        "<p:transition spd=\"{}\"{}{}>{what}</p:transition>",
        ["slow", "med", "fast"].get(usize::from(speed)).unwrap_or(&"fast"),
        if flags & 1 == 0 { " advClick=\"0\"" } else { "" },
        if after { format!(" advTm=\"{ms}\"") } else { String::new() }
    )
}
