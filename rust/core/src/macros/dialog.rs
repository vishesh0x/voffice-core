//! The dialogs that belong to the macros of a file: what is on them, read from the file.
//!
//! A dialog of Visual Basic is a folder of the VBA project with packed records (published as [MS-OFORMS]). A dialog of LibreOffice
//! is an XML part. Both become the same plain list of controls here, which an app can draw with the controls that it has.

use crate::legacy::Cfb;
use crate::xml::Node;

/// How much a unit of the dialogs of LibreOffice is in 1/100 mm. The units are parts of the letters of the system: about 1.75 and
/// 2 points of a screen with 96 in an inch.
pub(super) const ACROSS: f64 = 1.75 * 2540.0 / 96.0;
pub(super) const DOWN: f64 = 2.0 * 2540.0 / 96.0;

/// What a control is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    Label,
    /// A field for text; also one for a number, a date or a time.
    Text,
    Button,
    Check,
    /// One of several choices.
    Radio,
    /// A button that stays down.
    Toggle,
    List,
    /// A field with a list that opens.
    Combo,
    /// A box with a title around other controls.
    Frame,
    /// A page of a control with tabs: the parent is the control, the text is the title.
    Page,
    Tabs,
    Picture,
    Spin,
    Scroll,
    Progress,
    Line,
}

/// A control. Places are in 1/100 mm, from the corner of its parent.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Control {
    pub name: String,
    pub kind: Kind,
    /// The frame or the page that holds it, by its place in the list.
    pub parent: Option<usize>,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    /// The words on it.
    pub text: String,
    /// The text in a field.
    pub value: String,
    /// Whether a box or a button is on; None: between the two.
    pub on: Option<bool>,
    /// The third state between on and off can be picked.
    pub three: bool,
    /// The rows of a list, with a text for each column.
    pub items: Vec<Vec<String>>,
    pub picked: Vec<usize>,
    pub columns: usize,
    pub enabled: bool,
    pub visible: bool,
    /// The person can read it, but not change it.
    pub locked: bool,
    pub lines: bool,
    pub password: bool,
    /// More than one row can be picked.
    pub many: bool,
    /// A list field takes text that is not in its list.
    pub typed: bool,
    /// The longest text; 0: no limit.
    pub limit: usize,
    pub min: i32,
    pub max: i32,
    pub now: i32,
    pub step: i32,
    pub big_step: i32,
    pub upright: bool,
    /// Radio buttons with one name here stand together.
    pub group: String,
    pub tip: String,
    pub tag: String,
    /// Enter presses this button.
    pub default: bool,
    /// Escape presses this button.
    pub cancel: bool,
    /// What a button of LibreOffice does by itself: 1 says OK, 2 says Cancel.
    pub closes: u8,
    pub bold: bool,
    pub italic: bool,
    /// The size of the letters in 1/20 point; 0: the usual one.
    pub size: u32,
    /// 0 left, 1 in the middle, 2 right.
    pub align: u8,
    /// RGB
    pub ink: Option<u32>,
    pub fill: Option<u32>,
    /// The bytes of a picture file.
    pub picture: Vec<u8>,
    /// The step of a LibreOffice dialog that shows it; 0: all.
    pub page: i32,
    pub order: i32,
    /// The cells that a list of Visual Basic takes its rows from.
    pub rows: String,
    /// The cell that has the value of the control.
    pub cell: String,
    /// What starts a macro: the name of the event and of the macro.
    pub events: Vec<(String, String)>,
}

impl Control {
    pub fn new(name: &str, kind: Kind) -> Control {
        Control { name: name.into(), kind, enabled: true, visible: true, on: Some(false), columns: 1, max: 100, step: 1, big_step: 10, ..Default::default() }
    }
}

/// A dialog.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Dialog {
    pub name: String,
    /// The library that holds it; empty in a VBA project.
    pub library: String,
    pub title: String,
    pub w: i32,
    pub h: i32,
    pub fill: Option<u32>,
    pub controls: Vec<Control>,
    /// The step that shows now; 0: all.
    pub page: i32,
    pub events: Vec<(String, String)>,
}

impl Dialog {
    pub fn find(&self, name: &str) -> Option<usize> {
        self.controls.iter().position(|c| c.name.eq_ignore_ascii_case(name))
    }

    /// Whether the person can see a control: it and all that hold it show.
    pub fn shows(&self, i: usize) -> bool {
        let mut at = Some(i);
        let mut left = 64;
        while let Some(c) = at.and_then(|i| self.controls.get(i)) {
            if !c.visible || c.name.starts_with('\u{1}') || (c.page != 0 && self.page != 0 && c.page != self.page) || left == 0 {
                return false;
            }
            // Of the pages of a control with tabs, one shows.
            if let (Kind::Page, Some(p)) = (c.kind, c.parent) {
                let before = at.map_or(0, |i| self.controls[..i].iter().filter(|x| x.kind == Kind::Page && x.parent == Some(p) && !x.name.is_empty()).count());
                if self.controls.get(p).is_some_and(|t| t.now != before as i32) {
                    return false;
                }
            }
            left -= 1;
            at = c.parent;
        }
        true
    }
}

/// What the person did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    Click,
    Double,
    /// A new value, which `given` holds.
    Change,
    /// The control got the keys, or lost them.
    Enter,
    Leave,
    /// The arrows of a spin button.
    Up,
    Down,
    /// The dialog itself: its close button. The dialog closes only when the macro lets it.
    Close,
}

/// The new value of a control.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Given {
    Text(String),
    On(Option<bool>),
    Picked(Vec<usize>),
    Number(i32),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Event {
    pub dialog: u32,
    /// None: the dialog.
    pub control: Option<usize>,
    pub act: Act,
    pub given: Option<Given>,
    /// The one letter that the person typed, when the change is only that, and the text before it.
    pub typed: Option<char>,
    pub before: Option<String>,
}

impl Event {
    pub fn new(dialog: u32, control: Option<usize>, act: Act) -> Event {
        Event { dialog, control, act, given: None, typed: None, before: None }
    }

    pub fn change(dialog: u32, control: usize, given: Given) -> Event {
        Event { given: Some(given), ..Event::new(dialog, Some(control), Act::Change) }
    }

    /// A new text in a field that had another one.
    pub fn text(dialog: u32, control: usize, before: &str, now: &str) -> Event {
        let start = before.chars().zip(now.chars()).take_while(|(a, b)| a == b).count();
        let (n, m) = (before.chars().count(), now.chars().count());
        let one = m == n + 1 && before.chars().skip(start).eq(now.chars().skip(start + 1));
        let typed = if one { now.chars().nth(start) } else { None };
        Event { typed, before: Some(before.into()), ..Event::change(dialog, control, Given::Text(now.into())) }
    }
}

/// What a macro changed in a dialog that shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    /// The dialog without its controls.
    pub dialog: Dialog,
    /// Controls by their place in the list; one after the last is new.
    pub controls: Vec<(usize, Control)>,
    /// The control that gets the keys.
    pub focus: Option<usize>,
}

// -------------------------------------------------------------------- records of Visual Basic

#[derive(Clone, Debug, PartialEq)]
enum Got {
    None,
    Num(u32),
    Text(String),
    Pair(i32, i32),
    Texts(Vec<String>),
    Data(Vec<u8>),
}

impl Got {
    fn num(&self) -> Option<u32> {
        if let Got::Num(n) = self { Some(*n) } else { None }
    }
    fn text(&self) -> String {
        if let Got::Text(t) = self { t.clone() } else { String::new() }
    }
    fn pair(&self) -> Option<(i32, i32)> {
        if let Got::Pair(x, y) = self { Some((*x, *y)) } else { None }
    }
}

fn u16_at(b: &[u8], at: usize) -> Option<usize> {
    Some(usize::from(u16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?)))
}

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

/// A text whose length word says whether each letter has one byte or two.
fn letters(b: &[u8], at: usize, size: u32, chars: bool) -> Option<(String, usize)> {
    let n = (size & 0x7FFF_FFFF) as usize;
    let packed = size >> 31 == 1;
    let bytes = if packed || !chars { n } else { n.checked_mul(2)? };
    let b = b.get(at..at.checked_add(bytes)?)?;
    let t = if packed { b.iter().map(|c| char::from(*c)).collect() } else { String::from_utf16_lossy(&b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect::<Vec<_>>()) };
    Some((t, bytes))
}

/// Reads one record. `spec` has a letter for each value that the record can have: `1 2 4` numbers with so many bytes, `s` a text,
/// `p` a pair, `b` a mark without data, `a` a list of texts, `i` a picture, `f` a font, `-` nothing. The end of the record and of
/// what follows it comes back too.
fn record(b: &[u8], at: usize, wide: bool, spec: &str) -> Option<(Vec<Got>, usize)> {
    let end = at + 4 + u16_at(b, at + 2)?;
    let mut mask = u64::from(u32_at(b, at + 4)?);
    let mut p = 8usize;
    if wide {
        mask |= u64::from(u32_at(b, at + 8)?) << 32;
        p = 12;
    }
    let mut out = vec![Got::None; spec.len()];
    let (mut later, mut last) = (Vec::new(), Vec::new());
    for (i, k) in spec.bytes().enumerate() {
        if mask >> i & 1 == 0 {
            continue;
        }
        let n = match k {
            b'1' => 1usize,
            b'2' | b'i' | b'f' => 2,
            b'4' | b's' | b'a' => 4,
            b'p' => {
                later.push((i, k, 0));
                continue;
            }
            b'b' => {
                out[i] = Got::Num(1);
                continue;
            }
            _ => continue,
        };
        p = p.div_ceil(n) * n;
        let d = b.get(at + p..at + p + n)?;
        p += n;
        let v = d.iter().rev().fold(0u32, |v, x| v << 8 | u32::from(*x));
        match k {
            b's' | b'a' => later.push((i, k, v)),
            b'i' | b'f' => last.push((i, k)),
            _ => out[i] = Got::Num(v),
        }
    }
    for (i, k, size) in later {
        p = p.div_ceil(4) * 4;
        match k {
            b'p' => {
                out[i] = Got::Pair(u32_at(b, at + p)? as i32, u32_at(b, at + p + 4)? as i32);
                p += 8;
            }
            b's' => {
                let (t, n) = letters(b, at + p, size, false)?;
                out[i] = Got::Text(t);
                p += n;
            }
            _ => {
                let stop = p + size as usize;
                let mut l = Vec::new();
                while p < stop {
                    let (t, n) = letters(b, at + p + 4, u32_at(b, at + p)?, true)?;
                    l.push(t);
                    p = (p + 4 + n).div_ceil(4) * 4;
                }
                out[i] = Got::Texts(l);
            }
        }
    }
    let mut end = end;
    for (i, k) in last {
        let id = u32_at(b, end)?;
        end += 16;
        if k == b'i' {
            let n = u32_at(b, end + 4)? as usize;
            out[i] = Got::Data(b.get(end + 8..end.checked_add(8)?.checked_add(n)?)?.to_vec());
            end += 8 + n;
        } else if id == 0xAFC2_0920 {
            end = record(b, end, false, FONT)?.1;
        } else {
            end += 11 + usize::from(*b.get(end + 10)?);
        }
    }
    Some((out, end))
}

const FONT: &str = "s44-1112";
const FORM: &str = "-444--4111ppp4-i114sfi41b144";
const SITE: &str = "ss444422p2-ssss";
const COMMAND: &str = "444s4p1i2bi";
const LABEL: &str = "444s4p1422i2i";
const IMAGE: &str = "--b441111pi1b4i";
const TABS: &str = "444-pa1-44b44b-a-a4b4a4ai";
const MORPH: &str = "44441111p2422222111-11ss444ii2-bs";
const SPIN: &str = "444p444444444i1";
const SCROLL: &str = "444p144444444424i";

/// A color of Visual Basic. Colors of the system stay with the app.
fn color(g: &Got) -> Option<u32> {
    let c = g.num().filter(|c| c >> 24 == 0 || c >> 24 == 2)?;
    Some((c & 0xFF) << 16 | (c & 0xFF00) | (c >> 16 & 0xFF))
}

fn font(b: &[u8], at: usize, c: &mut Control) {
    let Some((g, _)) = record(b, at, false, FONT) else { return };
    let effects = g[1].num().unwrap_or(0);
    c.bold = effects & 1 != 0;
    c.italic = effects & 2 != 0;
    c.size = g[2].num().unwrap_or(0);
    c.align = match g[6].num() {
        Some(2) => 2,
        Some(3) => 1,
        _ => 0,
    };
}

/// The control of a record in the stream "o".
fn control(b: &[u8], at: usize, class: usize, c: &mut Control) -> Option<()> {
    let flags = |g: &Got, usual: u32, c: &mut Control| {
        let f = g.num().unwrap_or(usual);
        c.enabled = f & 2 != 0;
        c.locked = f & 4 != 0;
        f
    };
    match class {
        17 => {
            let (g, end) = record(b, at, false, COMMAND)?;
            c.kind = Kind::Button;
            (c.ink, c.fill) = (color(&g[0]), color(&g[1]));
            flags(&g[2], 0x1B, c);
            c.text = g[3].text();
            if let Got::Data(d) = &g[7] {
                c.picture = d.clone();
            }
            size(&g[5], c);
            font(b, end, c);
        }
        21 => {
            let (g, end) = record(b, at, false, LABEL)?;
            c.kind = Kind::Label;
            (c.ink, c.fill) = (color(&g[0]), color(&g[1]));
            if flags(&g[2], 0x0080_001B, c) & 8 == 0 {
                c.fill = None;
            }
            c.text = g[3].text();
            size(&g[5], c);
            font(b, end, c);
        }
        12 => {
            let (g, _) = record(b, at, false, IMAGE)?;
            c.kind = Kind::Picture;
            size(&g[9], c);
            if let Got::Data(d) = &g[10] {
                c.picture = d.clone();
            }
        }
        16 | 47 => {
            let spin = class == 16;
            let (g, _) = record(b, at, false, if spin { SPIN } else { SCROLL })?;
            c.kind = if spin { Kind::Spin } else { Kind::Scroll };
            flags(&g[2], 0x1B, c);
            size(&g[3], c);
            let n = |i: usize, or: i32| g[i].num().map_or(or, |v| v as i32);
            (c.min, c.max) = (n(5, 0), n(6, if spin { 100 } else { 32767 }));
            c.now = n(7, 0);
            let (small, way) = if spin { (10, 11) } else { (11, 13) };
            c.step = n(small, 1);
            c.big_step = if spin { c.step } else { n(12, 1) };
            c.upright = match g[way].num().map(|v| v as i32) {
                Some(0) => true,
                Some(1) => false,
                _ => c.h > c.w,
            };
        }
        23..=28 => {
            let (g, end) = record(b, at, true, MORPH)?;
            let f = flags(&g[0], 0x2C80_081B, c);
            c.kind = match class {
                23 => Kind::Text,
                24 => Kind::List,
                25 => Kind::Combo,
                26 => Kind::Check,
                27 => Kind::Radio,
                _ => Kind::Toggle,
            };
            (c.fill, c.ink) = (color(&g[1]), color(&g[2]));
            c.limit = g[3].num().unwrap_or(0) as usize;
            size(&g[8], c);
            c.password = g[9].num().is_some_and(|p| p != 0);
            c.columns = g[13].num().map_or(1, |n| (n as i16).max(1) as usize);
            c.many = g[21].num().is_some_and(|m| m != 0);
            c.lines = f >> 31 == 1;
            c.typed = g[6].num() != Some(7);
            let v = g[22].text();
            c.text = g[23].text();
            c.group = g[32].text();
            match c.kind {
                Kind::Check | Kind::Radio | Kind::Toggle => {
                    c.three = c.many;
                    c.many = false;
                    c.on = match v.as_str() {
                        "0" | "" => Some(false),
                        "2" => None,
                        _ => Some(true),
                    };
                }
                _ => c.value = v,
            }
            font(b, end, c);
        }
        18 => {
            let (g, end) = record(b, at, false, TABS)?;
            c.kind = Kind::Tabs;
            size(&g[4], c);
            c.now = g[0].num().unwrap_or(0) as i32;
            if let Got::Texts(l) = &g[5] {
                c.items = l.iter().map(|t| vec![t.clone()]).collect();
            }
            font(b, end, c);
        }
        _ => return None,
    }
    Some(())
}

fn size(g: &Got, c: &mut Control) {
    if let Some((w, h)) = g.pair() {
        (c.w, c.h) = (w, h);
    }
}

/// What a folder of the project holds: the record of the form, a list of its controls, and their records.
fn container(file: &Cfb, folder: &str, parent: Option<usize>, out: &mut Vec<Control>, depth: usize) -> Option<Vec<Got>> {
    let b = file.open_path(&format!("{folder}f"))?;
    let (form, mut at) = record(&b, 0, false, FORM)?;
    let flags = form[6].num().unwrap_or(4);
    if flags & 0x8000 == 0 {
        let n = u16_at(&b, at)?;
        at += 2;
        for _ in 0..n {
            at += 4 + u16_at(&b, at + 2)?;
        }
    }
    let count = (u32_at(&b, at)? as usize).min(10_000);
    let start = at;
    at += 8;
    let mut n = 0;
    while n < count {
        let k = *b.get(at + 1)?;
        if k & 0x80 != 0 {
            n += usize::from(k & 0x7F).max(1);
            at += 3;
        } else {
            n += 1;
            at += 2;
        }
    }
    at = start + (at - start).div_ceil(4) * 4;
    let o = file.open_path(&format!("{folder}o")).unwrap_or_default();
    let mut from = 0;
    for _ in 0..count {
        let Some((g, end)) = record(&b, at, false, SITE) else { break };
        at = end;
        let class = g[7].num().unwrap_or(0x7FFF) as usize;
        let marks = g[4].num().unwrap_or(0x33);
        let mut c = Control::new(&g[0].text(), Kind::Label);
        c.tag = g[1].text();
        c.visible = marks & 2 != 0;
        c.default = marks & 4 != 0;
        c.cancel = marks & 8 != 0;
        c.order = g[6].num().map_or(-1, |n| n as i32);
        (c.x, c.y) = g[8].pair().unwrap_or((0, 0));
        c.parent = parent;
        c.tip = g[11].text();
        (c.cell, c.rows) = (g[13].text(), g[14].text());
        let me = out.len();
        if marks & 0x10 != 0 {
            // Its record is the next piece of "o".
            let known = control(&o, from, class, &mut c).is_some();
            from = from.saturating_add(g[5].num().unwrap_or(0) as usize);
            if !known {
                (c.w, c.h) = (c.w.max(500), c.h.max(500));
                c.enabled = false;
            }
            if c.name.is_empty() && class != 18 {
                c.name = format!("Control{me}");
            }
            out.push(c);
            continue;
        }
        let id = g[2].num().unwrap_or(0);
        c.kind = match class {
            57 => Kind::Tabs,
            7 => Kind::Page,
            _ => Kind::Frame,
        };
        out.push(c);
        if depth < 12 {
            if let Some(h) = container(file, &format!("{folder}i{id:02}/"), Some(me), out, depth + 1) {
                let c = &mut out[me];
                size(&h[10], c);
                c.text = h[19].text();
                c.enabled = h[6].num().unwrap_or(4) & 4 != 0;
                (c.fill, c.ink) = (color(&h[1]), color(&h[2]));
            }
        }
        if class == 57 {
            pages(file, &format!("{folder}i{id:02}/x"), me, out);
        }
    }
    Some(form)
}

/// The control with the titles of the pages stands beside the pages: its words go to them, and it goes.
fn pages(_file: &Cfb, _x: &str, me: usize, out: &mut Vec<Control>) {
    let Some(strip) = (me + 1..out.len()).find(|i| out[*i].parent == Some(me) && out[*i].kind == Kind::Tabs) else { return };
    let titles = std::mem::take(&mut out[strip].items);
    out[me].now = out[strip].now;
    let l: Vec<usize> = (me + 1..out.len()).filter(|i| out[*i].parent == Some(me) && out[*i].kind == Kind::Page).collect();
    for (i, t) in l.into_iter().zip(titles) {
        out[i].text = t.into_iter().next().unwrap_or_default();
    }
    // Nothing stands in it, so only the places of the later controls change.
    out.remove(strip);
    for c in out.iter_mut() {
        if let Some(p) = c.parent.as_mut().filter(|p| **p > strip) {
            *p -= 1;
        }
    }
}

/// The dialog of a form module. `folder` is where the project keeps it.
/// An ActiveX control of an Office Open XML file: its part with the class, and the data that this part names. Only the controls
/// that come with Office can be read.
pub(crate) fn of_active_x(part: &crate::doc::object::Part) -> Option<Control> {
    use crate::doc::object::Target;
    let x = crate::xml::parse(&part.bytes).ok()?;
    let get = |n: &Node, k: &str| n.attrs.iter().find(|a| a.0.rsplit(':').next() == Some(k)).map(|a| a.1.clone());
    let class = match get(&x, "classid")?.trim_matches(['{', '}']).to_ascii_uppercase().as_str() {
        "D7053240-CE69-11CD-A777-00DD01143C57" => 17,
        "978C9E23-D4B0-11CE-BF2D-00AA003F40D0" => 21,
        "8BD21D10-EC42-11CE-9E0D-00AA006002F3" => 23,
        "8BD21D20-EC42-11CE-9E0D-00AA006002F3" => 24,
        "8BD21D30-EC42-11CE-9E0D-00AA006002F3" => 25,
        "8BD21D40-EC42-11CE-9E0D-00AA006002F3" => 26,
        "8BD21D50-EC42-11CE-9E0D-00AA006002F3" => 27,
        "8BD21D60-EC42-11CE-9E0D-00AA006002F3" => 28,
        "79176FB0-B7F2-11CE-97EF-00AA006D2776" => 16,
        "DFD181E0-5E2F-11CE-A449-00AA004A803D" => 47,
        _ => return None,
    };
    let mut c = Control::new("", Kind::Label);
    // The data start with the class once more.
    let data = get(&x, "id").and_then(|id| part.links.iter().find(|l| l.0 == id)).and_then(|l| if let Target::Part(p) = &l.1.to { Some(p) } else { None });
    if let Some(d) = data {
        // A file of the compound kind has them in one of its streams.
        let inner = d.bytes.starts_with(&[0xD0, 0xCF, 0x11, 0xE0]).then(|| Cfb::new(d.bytes.clone()).ok()?.open("contents")).flatten();
        match &inner {
            Some(b) => control(b, 0, class, &mut c)?,
            None => control(&d.bytes, 16, class, &mut c)?,
        }
        return Some(c);
    }
    c.kind = match class { 17 | 28 => Kind::Button, 21 => Kind::Label, 23 => Kind::Text, 24 => Kind::List, 25 => Kind::Combo, 26 => Kind::Check, 27 => Kind::Radio, 16 => Kind::Spin, _ => Kind::Scroll };
    for p in x.children.iter().filter(|n| local(n) == "ocxPr") {
        let v = get(p, "value").unwrap_or_default();
        match get(p, "name").unwrap_or_default().as_str() {
            "Caption" => c.text = v,
            "Value" if matches!(class, 26..=28) => c.on = Some(!matches!(v.as_str(), "" | "0")),
            "Value" => c.value = v,
            _ => {}
        }
    }
    Some(c)
}

pub(super) fn of_vba(file: &Cfb, folder: &str, name: &str, text: impl Fn(&[u8]) -> String) -> Option<Dialog> {
    let folder = format!("{folder}{name}/");
    let mut d = Dialog { name: name.into(), title: name.into(), ..Default::default() };
    let form = container(file, &folder, None, &mut d.controls, 0)?;
    (d.w, d.h) = form[10].pair().unwrap_or((8000, 6000));
    d.fill = color(&form[1]);
    let words = file.open_path(&format!("{folder}\u{3}VBFrame")).map(|b| text(&b)).unwrap_or_default();
    for l in words.lines() {
        let Some((k, v)) = l.split_once('=') else { continue };
        let v = v.trim();
        // 1440 of these are an inch.
        let long = || v.split_whitespace().next().and_then(|n| n.parse::<f64>().ok()).map(|n| (n * 2540.0 / 1440.0) as i32);
        match k.trim() {
            "Caption" => d.title = v.trim_matches('"').replace("\"\"", "\""),
            "ClientWidth" => d.w = long().unwrap_or(d.w),
            "ClientHeight" => d.h = long().unwrap_or(d.h),
            _ => {}
        }
    }
    Some(d)
}

// -------------------------------------------------------------------- the XML of LibreOffice

fn local(x: &Node) -> &str {
    x.name.rsplit(':').next().unwrap_or("")
}

/// A dialog of a "Dialogs" part.
pub(super) fn of_xml(root: &Node, library: &str) -> Option<Dialog> {
    if local(root) != "window" {
        return None;
    }
    let text = |x: &Node, n: &str| x.attr_local(n).unwrap_or("").to_string();
    let yes = |x: &Node, n: &str| x.attr_local(n) == Some("true");
    let num = |x: &Node, n: &str| x.attr_local(n).and_then(|v| v.parse::<f64>().ok()).map(|v| v as i32);
    let across = |v: Option<i32>| (f64::from(v.unwrap_or(0).clamp(-10_000, 10_000)) * ACROSS) as i32;
    let down = |v: Option<i32>| (f64::from(v.unwrap_or(0).clamp(-10_000, 10_000)) * DOWN) as i32;
    let events = |x: &Node| -> Vec<(String, String)> {
        let l = x.children.iter().filter(|e| local(e) == "event" || local(e) == "listener-event");
        l.filter_map(|e| {
            let name = e.attr_local("event-name").or_else(|| e.attr_local("event-method"))?;
            Some((name.to_string(), e.attr_local("macro-name").or_else(|| e.attr_local("script-code"))?.to_string()))
        })
        .collect()
    };
    let mut styles: Vec<&Node> = Vec::new();
    let mut d = Dialog {
        name: text(root, "id"),
        library: library.into(),
        title: text(root, "title"),
        w: across(num(root, "width")),
        h: down(num(root, "height")),
        page: num(root, "page").unwrap_or(0),
        events: events(root),
        ..Default::default()
    };
    let mut todo: Vec<(&Node, usize, Option<usize>)> = root.children.iter().rev().map(|x| (x, 0, None)).collect();
    let mut group = 0;
    while let Some((x, of, box_of)) = todo.pop() {
        let mut c = Control::new(&text(x, "id"), Kind::Label);
        let mut inside = false;
        match local(x) {
            "styles" => {
                styles.extend(x.children.iter());
                continue;
            }
            "bulletinboard" => {
                todo.extend(x.children.iter().rev().map(|y| (y, of, box_of)));
                continue;
            }
            "radiogroup" => {
                group += 1;
                todo.extend(x.children.iter().rev().map(|y| (y, group, box_of)));
                continue;
            }
            "text" | "fixedhyperlink" => {}
            "button" => {
                c.kind = Kind::Button;
                c.default = yes(x, "default");
                match x.attr_local("button-type") {
                    Some("ok") => (c.closes, c.text) = (1, "OK".into()),
                    Some("cancel") => (c.closes, c.text, c.cancel) = (2, "Cancel".into(), true),
                    Some("help") => c.text = "Help".into(),
                    _ => {}
                }
            }
            "checkbox" | "radio" => {
                c.kind = if local(x) == "radio" { Kind::Radio } else { Kind::Check };
                c.three = yes(x, "tristate");
                c.on = match x.attr_local("checked") {
                    Some("true") => Some(true),
                    None if c.three => None,
                    _ => Some(false),
                };
                c.group = x.attr_local("group-name").map_or_else(|| format!("#{of}"), str::to_string);
            }
            "textfield" | "numericfield" | "currencyfield" | "datefield" | "timefield" | "patternfield" | "formattedfield" | "filecontrol" => {
                c.kind = Kind::Text;
                c.lines = yes(x, "multiline");
                c.password = x.attr_local("echochar").is_some();
                c.limit = num(x, "maxlength").unwrap_or(0).max(0) as usize;
            }
            "menulist" | "combobox" => {
                let combo = local(x) == "combobox";
                c.kind = if combo || yes(x, "spin") || yes(x, "dropdown") { Kind::Combo } else { Kind::List };
                c.typed = combo;
                c.many = yes(x, "multiselection");
                for i in x.children.iter().filter(|m| local(m) == "menupopup").flat_map(|m| &m.children) {
                    if i.attr_local("selected") == Some("true") {
                        c.picked.push(c.items.len());
                    }
                    c.items.push(vec![text(i, "value")]);
                }
            }
            "titledbox" => {
                c.kind = Kind::Frame;
                c.text = x.children.iter().find(|t| local(t) == "title").map_or(String::new(), |t| text(t, "value"));
                inside = true;
            }
            "fixedline" => c.kind = Kind::Line,
            "img" => c.kind = Kind::Picture,
            "progressmeter" => c.kind = Kind::Progress,
            "scrollbar" => c.kind = Kind::Scroll,
            "spinbutton" => c.kind = Kind::Spin,
            _ if x.attr_local("id").is_some() && x.attr_local("width").is_some() => c.enabled = false,
            _ => continue,
        }
        (c.x, c.y, c.w, c.h) = (across(num(x, "left")), down(num(x, "top")), across(num(x, "width")), down(num(x, "height")));
        match (c.kind, x.attr_local("value")) {
            (Kind::Text | Kind::Combo, Some(v)) => c.value = v.into(),
            (Kind::Frame, _) | (_, None) => {}
            (_, Some(v)) => c.text = v.into(),
        }
        c.enabled &= !yes(x, "disabled");
        c.locked = yes(x, "readonly");
        c.visible = x.attr_local("visible") != Some("false");
        c.tip = text(x, "help-text");
        c.tag = text(x, "tag");
        c.page = num(x, "page").unwrap_or(0);
        c.order = num(x, "tab-index").unwrap_or(-1);
        c.upright = x.attr_local("align") == Some("vertical");
        c.align = match x.attr_local("align") {
            Some("center") => 1,
            Some("right") => 2,
            _ => 0,
        };
        let any = |l: &[&str]| l.iter().find_map(|n| num(x, n));
        (c.min, c.max) = (any(&["minpos", "value-min", "minval"]).unwrap_or(0), any(&["maxpos", "value-max", "maxval"]).unwrap_or(100));
        if c.kind == Kind::Text {
            (c.min, c.max) = (num(x, "value-min").unwrap_or(-1_000_000), num(x, "value-max").unwrap_or(1_000_000));
        }
        c.now = any(&["curpos", "curval"]).or(if matches!(c.kind, Kind::Progress | Kind::Scroll | Kind::Spin) { num(x, "value") } else { None }).unwrap_or(0);
        c.step = any(&["increment", "value-step"]).unwrap_or(1);
        c.big_step = any(&["pageincrement"]).unwrap_or(10);
        c.events = events(x);
        if let Some(s) = x.attr_local("style-id").and_then(|id| styles.iter().find(|s| s.attr_local("style-id") == Some(id))) {
            let ink = |n: &str| s.attr_local(n).and_then(|v| u32::from_str_radix(v.trim_start_matches("0x"), 16).ok()).map(|v| v & 0xFF_FFFF);
            (c.ink, c.fill) = (ink("text-color"), ink("background-color"));
            c.bold = s.attr_local("font-weight").and_then(|w| w.parse::<f64>().ok()).is_some_and(|w| w > 100.0);
            c.italic = matches!(s.attr_local("font-slant"), Some("italic" | "oblique"));
            c.size = num(s, "font-height").unwrap_or(0).clamp(0, 400) as u32 * 20;
        }
        c.parent = box_of;
        d.controls.push(c);
        if inside {
            group += 1;
            let me = Some(d.controls.len() - 1);
            todo.extend(x.children.iter().rev().filter(|t| local(t) != "title" && local(t) != "event").map(|y| (y, group, me)));
        }
    }
    Some(d)
}
