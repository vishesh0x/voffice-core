//! What only Word and Outlook write into a web page: "mso" styles for lists, pages and lines, and the numbers of lists as text. The HTML
//! reader asks here for what they mean.

use super::html::{css_border, css_colour, css_decls, css_len, css_text};
use super::model::{Block, BorderLine, Document, PageSetup, ParaStyle, Paragraph, StyleDef};
use crate::doc::geo::{LineRule, ListLevel, ListShape, Rule, States, Stop, StopKind, BOTTOM, LEFT, RIGHT, TOP};
use crate::doc::lists;
use std::collections::{BTreeMap, HashMap};
use std::hash::Hash;
use std::sync::Arc;

pub(super) type Decls = Vec<(String, String)>;

const LEVELS: usize = lists::MAX as usize + 1;

/// True for a page of Word or Outlook, and for a mail with a part that one of them wrote.
pub(super) fn is_word(src: &str) -> bool {
    let b = src.as_bytes();
    let has = |from: usize, words: &[&str]| words.iter().any(|w| b.get(from..from + w.len()).is_some_and(|x| x.eq_ignore_ascii_case(w.as_bytes())));
    b.iter().enumerate().any(|(i, c)| match c {
        b'=' => has(i + 1, &["MsoNormal", "\"MsoNormal", "'MsoNormal", "MsoListParagraph", "\"MsoListParagraph", "\"urn:schemas-microsoft-com:office:word", "\"Microsoft Word "]),
        b'm' => has(i, &["mso-list:", "mso-element:"]),
        _ => false,
    })
}

pub(super) fn get<'a>(d: &'a [(String, String)], k: &str) -> Option<&'a str> {
    d.iter().rev().find(|x| x.0 == k).map(|x| x.1.as_str())
}

/// A list of the page as a paragraph names it: "l0 level1 lfo1".
#[derive(Debug, Clone, PartialEq)]
pub(super) struct ListRef {
    pub id: String,
    pub level: usize,
}

pub(super) fn list_ref(v: &str) -> Option<ListRef> {
    let mut w = v.split_whitespace();
    let id = w.next().filter(|l| l.starts_with('l') && l.len() < 20)?;
    let level = w.next()?.strip_prefix("level")?.parse::<usize>().ok().filter(|n| (1..=LEVELS).contains(n))?;
    Some(ListRef { id: format!("{id} {}", w.next().unwrap_or_default()), level: level - 1 })
}

/// What the place of an item says: its list, its number and whether it has a bullet.
pub(super) struct Item {
    pub shape: Arc<ListShape>,
    pub bullet: bool,
    /// For a list item as `Para::start` states it.
    pub number: i32,
}

/// A list that is only known from the marks of its items.
struct Loose {
    shape: Arc<ListShape>,
    format: &'static str,
    text: String,
    next: i32,
}

#[derive(Default)]
pub(super) struct Word {
    /// By "p", ".c" and "p.c", in small letters.
    rules: HashMap<String, Decls>,
    pages: HashMap<String, Decls>,
    /// By "l0:level1" and "l0:level1 lfo2".
    levels: HashMap<String, Decls>,
    shapes: HashMap<String, Option<Arc<ListShape>>>,
    counts: HashMap<usize, [i32; LEVELS]>,
    states: States,
    loose: HashMap<(String, usize), Loose>,
}

impl Word {
    /// Reads the text of a <style>.
    pub(super) fn add_css(&mut self, text: &str) {
        let text = text.replace("<!--", "").replace("-->", "");
        let mut clean = String::with_capacity(text.len());
        for (k, p) in text.split("/*").enumerate() {
            clean += if k == 0 { p } else { p.split_once("*/").map_or("", |x| x.1) };
        }
        let mut rest = clean.as_str();
        while let Some((names, after)) = rest.split_once('{') {
            let (body, next) = block(after);
            rest = next;
            let names = names.trim().trim_start_matches(';').trim();
            let decls = css_decls(&body.replace(['\n', '\r', '\t'], " "));
            if let Some(n) = names.strip_prefix("@page") {
                self.pages.entry(n.trim().to_lowercase()).or_default().extend(decls);
            } else if let Some(n) = names.strip_prefix("@list") {
                self.levels.entry(n.split_whitespace().collect::<Vec<_>>().join(" ")).or_default().extend(decls);
            } else if !names.starts_with('@') {
                for n in names.split(',') {
                    let n = n.trim().to_lowercase();
                    if !n.is_empty() && !n.contains([' ', ':', '>', '#', '\n', '*', '[']) {
                        self.rules.entry(n).or_default().extend(decls.iter().cloned());
                    }
                }
            }
        }
    }

    /// What the styles of the page say of a tag, the weakest first.
    pub(super) fn of(&self, tag: &str, classes: &[String]) -> Decls {
        let mut out: Decls = self.rules.get(tag).cloned().unwrap_or_default();
        for c in classes {
            // How a browser shows the marks of a recorded change is no look of the text.
            if matches!(c.as_str(), "msoins" | "msodel" | "msochangeprop") {
                continue;
            }
            for k in [format!(".{c}"), format!("{tag}.{c}")] {
                out.extend(self.rules.get(&k).into_iter().flatten().cloned());
            }
        }
        out
    }

    /// The page that a section names, and where its headers are: (kind, file, id).
    pub(super) fn page(&self, name: &str) -> Option<(PageSetup, Vec<(&'static str, String, String)>)> {
        let d = self.pages.get(&name.trim().to_lowercase())?;
        let mut p = PageSetup::default();
        let side = |v: f32, max: f32| v.is_finite().then(|| v.clamp(0.0, max));
        if let Some(v) = get(d, "size") {
            let v: Vec<f32> = v.split_whitespace().filter_map(css_len).collect();
            if let [w, h] = v[..] {
                if (36.0..=10_000.0).contains(&w) && (36.0..=10_000.0).contains(&h) {
                    (p.width, p.height) = (w, h);
                }
            }
        }
        if let Some(v) = get(d, "margin") {
            let v: Vec<f32> = v.split_whitespace().filter_map(css_len).filter_map(|v| side(v, 2000.0)).collect();
            (p.top, p.right, p.bottom, p.left) = match v[..] {
                [a] => (a, a, a, a),
                [a, b] => (a, b, a, b),
                [a, b, c] => (a, b, c, b),
                [a, b, c, d] => (a, b, c, d),
                _ => (p.top, p.right, p.bottom, p.left),
            };
        }
        if let Some(v) = get(d, "mso-columns") {
            let mut v = v.split_whitespace();
            p.columns = v.next().and_then(|n| n.parse::<u8>().ok()).filter(|n| (1..=45).contains(n)).unwrap_or(1);
            p.column_gap = v.filter_map(css_len).next().filter(|g| (0.0..1000.0).contains(g)).unwrap_or(36.0);
        }
        let first = get(d, "mso-title-page") == Some("yes");
        let mut heads = Vec::new();
        for k in ["mso-header", "mso-footer", "mso-first-header", "mso-first-footer"] {
            let Some((file, id)) = get(d, k).and_then(|v| v.strip_prefix("url(")?.split_once(')')) else { continue };
            if first || !k.contains("first") {
                heads.push((k, css_text(file), id.trim().to_string()));
            }
        }
        Some((p, heads))
    }

    fn level(&self, list: &str, lfo: &str, k: usize) -> Option<ListLevel> {
        let at = format!("{list}:level{}", k + 1);
        let d = self.levels.get(&at);
        let own = self.levels.get(&format!("{at} {lfo}"));
        (d.is_some() || own.is_some()).then(|| level(&[d, own].into_iter().flatten().flatten().cloned().collect::<Vec<_>>(), k))
    }

    /// The list that the page defines under this name. One with levels of its own counts by itself.
    fn shape(&mut self, id: &str) -> Option<Arc<ListShape>> {
        let (list, lfo) = id.split_once(' ')?;
        let own = (1..=LEVELS).any(|k| self.levels.contains_key(&format!("{list}:level{k} {lfo}")));
        let key = if own { id } else { list };
        if let Some(s) = self.shapes.get(key) {
            return s.clone();
        }
        let given: Vec<Option<ListLevel>> = (0..LEVELS).map(|k| self.level(list, lfo, k)).collect();
        let s = given.iter().any(Option::is_some).then(|| {
            Arc::new(ListShape { levels: given.into_iter().enumerate().map(|(k, l)| l.unwrap_or_else(|| level(&[], k))).collect() })
        });
        self.shapes.insert(key.into(), s.clone());
        s
    }

    /// The list of an item that names it and shows `mark`. `place`: its left indent and its first line.
    pub(super) fn item(&mut self, r: &ListRef, mark: &str, heading: bool, place: (f32, f32)) -> Option<Item> {
        let Some(shape) = self.shape(&r.id) else { return self.item_by_mark(&r.id, r.level, mark, heading, place) };
        let l = &shape.levels[r.level];
        if l.format == "none" {
            return None;
        }
        let (bullet, start) = (l.format == "bullet", l.start);
        let c = self.counts.entry(Arc::as_ptr(&shape) as usize).or_insert([i32::MIN; LEVELS]);
        let n = if c[r.level] == i32::MIN { start } else { c[r.level].saturating_add(1) };
        c[r.level] = n;
        c.iter_mut().skip(r.level + 1).for_each(|v| *v = i32::MIN);
        Some(self.stated(shape, r.level, bullet, n, heading))
    }

    fn stated(&mut self, shape: Arc<ListShape>, level: usize, bullet: bool, n: i32, heading: bool) -> Item {
        let by_itself = self.states.state(&shape, level, n);
        let number = if bullet { 0 } else if heading { by_itself } else { lists::stated(n) };
        Item { shape, bullet, number }
    }

    /// The same where only the mark is known: in a page without the definition, and in one that Word saved without its own styles.
    pub(super) fn item_by_mark(&mut self, id: &str, level: usize, mark: &str, heading: bool, (left, first): (f32, f32)) -> Option<Item> {
        let mark = mark.trim_matches([' ', '\u{A0}', '\t', '\n']);
        if mark.is_empty() || mark.chars().count() > 30 {
            return None;
        }
        let new = |format: &str, text: String, start: i32| {
            let l = ListLevel { left, first, format: format.into(), text, start, ..Default::default() };
            Arc::new(ListShape { levels: vec![l; level + 1] })
        };
        let key = (id.to_string(), level);
        let before = self.loose.get(&key).map(|l| (l.format, l.next));
        let Some((format, n, text)) = number(mark, level, before) else {
            let same = self.loose.get(&key).filter(|l| l.format == "bullet" && l.text == mark).map(|l| l.shape.clone());
            let shape = same.unwrap_or_else(|| new("bullet", mark.into(), 1));
            self.loose.insert(key, Loose { shape: shape.clone(), format: "bullet", text: mark.into(), next: 0 });
            return Some(self.stated(shape, level, true, 0, heading));
        };
        let same = self.loose.get(&key).filter(|l| l.format == format && l.text == text && l.next == n).map(|l| l.shape.clone());
        let shape = same.unwrap_or_else(|| new(format, text.clone(), n));
        self.loose.insert(key, Loose { shape: shape.clone(), format, text, next: n.saturating_add(1) });
        // A list under this one starts again.
        self.loose.retain(|(i, l), _| i != id || *l <= level);
        Some(self.stated(shape, level, false, n, heading))
    }
}

/// The body of a rule up to its closing bracket, and what stands after it.
fn block(s: &str) -> (&str, &str) {
    let mut deep = 0;
    let mut quote = None;
    for (i, b) in s.bytes().enumerate() {
        match b {
            b'"' | b'\'' if quote == Some(b) => quote = None,
            b'"' | b'\'' if quote.is_none() => quote = Some(b),
            b'\n' => quote = None,
            b'{' if quote.is_none() => deep += 1,
            b'}' if quote.is_none() && deep == 0 => return (&s[..i], &s[i + 1..]),
            b'}' if quote.is_none() => deep -= 1,
            _ => {}
        }
    }
    (s, "")
}

/// A level of a list as the page defines it.
fn level(d: &[(String, String)], k: usize) -> ListLevel {
    let format = match get(d, "mso-level-number-format").unwrap_or_default() {
        "" | "arabic" | "decimal" => "decimal",
        "alpha-lower" => "lowerLetter",
        "alpha-upper" => "upperLetter",
        "roman-lower" => "lowerRoman",
        "roman-upper" => "upperRoman",
        "arabic-leading-zero" => "decimalZero",
        "cardinal-text" => "cardinalText",
        "ordinal-text" => "ordinalText",
        "image" => "bullet",
        f @ ("bullet" | "ordinal" | "none") => f,
        _ => "decimal",
    };
    let font = get(d, "font-family").and_then(|f| f.split(',').next()).map(css_text).unwrap_or_default();
    let text = match get(d, "mso-level-text") {
        Some(t) => css_text(t),
        None if format == "bullet" => "•".into(),
        None => format!("%{}.", k + 1),
    };
    let bullet = format == "bullet";
    ListLevel {
        left: get(d, "margin-left").and_then(css_len).unwrap_or(36.0 * (k + 1) as f32),
        first: get(d, "text-indent").and_then(css_len).unwrap_or(-18.0),
        stop: get(d, "mso-level-tab-stop").and_then(css_len),
        format: format.into(),
        text: if bullet { crate::symbols::text(&font, &text) } else { text },
        start: get(d, "mso-level-start-at").and_then(|n| n.trim().parse().ok()).filter(|n| (0..1_000_000).contains(n)).unwrap_or(1),
        after: match get(d, "mso-level-suffix") {
            Some("space") => 1,
            Some("none") => 2,
            _ => 0,
        },
        align: match get(d, "mso-level-number-position") {
            Some("center") => 1,
            Some("right") => 2,
            _ => 0,
        },
        color: get(d, "color").and_then(css_colour).filter(|c| *c != 0xFF00_0000).unwrap_or(0) as i32,
        bold: get(d, "font-weight").map(|w| w.contains("bold")),
        italic: get(d, "font-style").map(|w| w.contains("italic")),
        legal: get(d, "mso-level-legal-format") == Some("yes"),
        ..Default::default()
    }
}

/// The value of a number in Roman letters.
fn roman(s: &str) -> Option<i32> {
    let v: Vec<i32> = s.bytes().map(|b| match b.to_ascii_lowercase() { b'i' => 1, b'v' => 5, b'x' => 10, b'l' => 50, b'c' => 100, b'd' => 500, b'm' => 1000, _ => 0 }).collect();
    if v.is_empty() || v.len() > 15 || v.contains(&0) {
        return None;
    }
    let n = v.iter().enumerate().map(|(i, x)| if v.get(i + 1).is_some_and(|y| y > x) { -x } else { *x }).sum();
    (crate::doc::numerals::text("lowerRoman", n) == s.to_lowercase()).then_some(n)
}

/// The format, the number and the pattern of a mark such as "1.", "(b)" or "2.1.iv)". None: it is a bullet. `before`: the format of the item
/// before it and the number that comes next there.
fn number(mark: &str, level: usize, before: Option<(&'static str, i32)>) -> Option<(&'static str, i32, String)> {
    let end = mark.rfind(|c: char| c.is_ascii_alphanumeric())? + 1;
    let at = mark[..end].rfind(|c: char| !c.is_ascii_alphanumeric()).map_or(0, |i| i + mark[i..].chars().next().map_or(1, char::len_utf8));
    let (lead, word, tail) = (&mark[..at], &mark[at..end], &mark[end..]);
    let pattern = |f: &'static str, n: i32| Some((f, n, format!("{}%{}{tail}", lead.replace('%', ""), level + 1)));
    if word.bytes().all(|b| b.is_ascii_digit()) {
        return pattern("decimal", word.parse().ok().filter(|n| *n < 1_000_000)?);
    }
    // A letter alone is a bullet ("o"), not a number.
    if tail.is_empty() || !word.bytes().all(|b| b.is_ascii_alphabetic()) {
        return None;
    }
    let upper = word.bytes().all(|b| b.is_ascii_uppercase());
    if !upper && !word.bytes().all(|b| b.is_ascii_lowercase()) {
        return None;
    }
    let letter = (word.len() == 1).then(|| i32::from(word.as_bytes()[0].to_ascii_lowercase() - b'a') + 1);
    let (rf, lf) = if upper { ("upperRoman", "upperLetter") } else { ("lowerRoman", "lowerLetter") };
    match (roman(word), letter) {
        (Some(r), Some(l)) => {
            // "i)" begins a list or comes after "h)"; "c)" comes after "b)" and begins no list in Roman numbers.
            if before == Some((lf, l)) || before != Some((rf, r)) && !word.eq_ignore_ascii_case("i") { pattern(lf, l) } else { pattern(rf, r) }
        }
        (Some(r), None) => pattern(rf, r),
        (None, Some(l)) => pattern(lf, l),
        _ => None,
    }
}

/// The mark at the start of a paragraph that Word saved without its own styles: "·", spaces, text. Gives the mark and the length of both.
pub(super) fn leading_mark(text: &str) -> Option<(&str, usize)> {
    let end = text.find('\u{A0}')?;
    let gap = text[end..].find(|c| c != '\u{A0}' && c != ' ').map_or(text.len(), |k| end + k);
    let mark = text[..end].trim_end();
    let spaces = text[end..gap].chars().count();
    let one = mark.chars().count() == 1;
    let fits = !mark.is_empty() && mark.chars().count() <= 12 && !mark.contains(' ') && (one || mark.ends_with(['.', ')', ']', ':', '-']) || mark.bytes().all(|b| b.is_ascii_digit()));
    (fits && spaces >= 2).then_some((mark, gap))
}

/// "right dotted 6.0in", ".5in list 1.0in".
pub(super) fn stops(v: &str) -> Vec<Stop> {
    let mut out: Vec<Stop> = Vec::new();
    let mut s = Stop::default();
    for w in v.split_whitespace().take(200) {
        match w.to_ascii_lowercase().as_str() {
            "left" | "list" | "blank" => s.kind = StopKind::Left,
            "center" => s.kind = StopKind::Centre,
            "right" => s.kind = StopKind::Right,
            "decimal" => s.kind = StopKind::Decimal,
            "clear" => s.kind = StopKind::Clear,
            "dotted" => s.lead = Some('.'),
            "dashed" => s.lead = Some('-'),
            "lined" | "heavy" => s.lead = Some('_'),
            "middot" => s.lead = Some('·'),
            w => {
                if let Some(at) = css_len(w).filter(|a| (-2000.0..5000.0).contains(a)) {
                    out.push(Stop { at, ..s });
                }
                s = Stop::default();
            }
        }
    }
    out
}

/// A line height that is no multiple.
pub(super) fn line(v: &str, exactly: bool) -> Option<LineRule> {
    let v = v.trim();
    let n = css_len(v).filter(|n| v.ends_with(|c: char| c.is_ascii_alphabetic()) && (0.1..2000.0).contains(n))?;
    Some(if exactly { LineRule::Exact(n) } else { LineRule::AtLeast(n) })
}

/// The lines around a paragraph: [`super::model::Borders`] with the space to the text, in the order of `geo`.
pub(super) fn rules(b: &super::model::Borders, space: [f32; 4]) -> [Option<Rule>; 4] {
    let of = |l: &BorderLine, k: usize| {
        (l.width > 0.0).then(|| Rule {
            width: l.width,
            color: if l.color == 0xFF00_0000 { 0 } else { l.color as i32 },
            space: space[k],
            kind: match l.style { 1 => 1, 2 => 3, 3 => 2, _ => 0 },
        })
    };
    let mut out = [None; 4];
    for (k, l) in [(TOP, &b.top), (LEFT, &b.left), (BOTTOM, &b.bottom), (RIGHT, &b.right)] {
        out[k] = of(l, k);
    }
    out
}

/// Word gives browsers lines of at least 1 point and says beside it how wide they are.
pub(super) fn true_widths(d: &[(String, String)], b: &mut super::model::Borders) {
    for (side, l) in [("top", &mut b.top), ("right", &mut b.right), ("bottom", &mut b.bottom), ("left", &mut b.left)] {
        if l.width > 0.0 {
            if let Some(a) = get(d, &format!("mso-border-{side}-alt")).or_else(|| get(d, "mso-border-alt")).map(css_border).filter(|a| a.width > 0.0) {
                l.width = a.width;
            }
        }
    }
}

/// The space inside the lines: "0in 5.4pt 0in 5.4pt" as top, left, bottom, right.
pub(super) fn padding(v: &str) -> Option<[f32; 4]> {
    let v: Vec<f32> = v.split_whitespace().filter_map(css_len).map(|v| v.clamp(0.0, 200.0)).collect();
    Some(match v[..] {
        [a] => [a; 4],
        [a, b] => [a, b, a, b],
        [a, b, c] => [a, b, c, b],
        [a, b, c, d] => [a, d, c, b],
        _ => return None,
    })
}

/// The value that most of the text has.
fn most<K: Hash + Eq + Ord + Clone>(votes: impl Iterator<Item = (K, usize)>) -> Option<K> {
    let mut sum: BTreeMap<K, usize> = BTreeMap::new();
    for (k, n) in votes {
        *sum.entry(k).or_default() += n;
    }
    sum.into_iter().max_by_key(|x| x.1).map(|x| x.0)
}

fn bits(v: Option<f32>) -> Option<i32> {
    v.map(|v| (v * 100.0).round() as i32)
}

/// Gives the styles of the document the look that most of their text has, and takes it from the text. Word writes the look of its styles to
/// each paragraph, and the styles of the app would stay as they are.
pub(super) fn lift(doc: &mut Document) {
    fn all<'a>(blocks: &'a mut [Block]) -> Vec<&'a mut Paragraph> {
        let mut out: Vec<&'a mut Paragraph> = Vec::new();
        for b in blocks {
            match b {
                Block::Para(p) => out.push(p),
                Block::Table(t) => out.extend(t.rows.iter_mut().flat_map(|r| r.cells.iter_mut()).flat_map(|c| c.paras.iter_mut())),
                _ => {}
            }
        }
        out
    }
    let mut ps = all(&mut doc.blocks);
    let styles = [ParaStyle::Body, ParaStyle::Title, ParaStyle::Subtitle, ParaStyle::Bullet, ParaStyle::Number, ParaStyle::Quote]
        .into_iter()
        .chain((1..=6).map(ParaStyle::Heading));
    for style in styles {
        let mut mine: Vec<&mut &mut Paragraph> = ps.iter_mut().filter(|p| p.style == style).collect();
        if mine.is_empty() {
            continue;
        }
        let len = |r: &super::model::Run| r.text.chars().count();
        let runs = || mine.iter().flat_map(|p| p.runs.iter());
        if runs().next().is_none() {
            continue;
        }
        let font = most(runs().map(|r| (r.font.clone(), len(r)))).flatten();
        let size = most(runs().map(|r| ((r.size * 100.0) as i32, len(r)))).unwrap_or(0);
        let color = most(runs().map(|r| (r.color, len(r)))).unwrap_or(0);
        let bold = runs().all(|r| r.bold);
        let italic = runs().all(|r| r.italic);
        let of = |f: fn(&Paragraph) -> Option<f32>| most(mine.iter().map(|p| (bits(f(p)), 1))).flatten();
        let (before, after, line) = (of(|p| p.before), of(|p| p.after), of(|p| p.line));
        let part = |v: Option<i32>, none: f32| v.map_or(none, |v| v as f32 / 100.0);
        for p in &mut mine {
            for r in &mut p.runs {
                if r.font == font {
                    r.font = None;
                }
                if (r.size * 100.0) as i32 == size {
                    r.size = 0.0;
                }
                if r.color == color {
                    r.color = 0;
                }
                r.bold &= !bold;
                r.italic &= !italic;
            }
            for (v, most) in [(&mut p.before, before), (&mut p.after, after), (&mut p.line, line)] {
                if most.is_some() && bits(*v) == most {
                    *v = None;
                }
            }
        }
        doc.looks.push(StyleDef {
            based_on: style,
            font,
            size: size as f32 / 100.0,
            bold,
            italic,
            color,
            before: part(before, -1.0),
            after: part(after, -1.0),
            line: part(line, 0.0),
            ..Default::default()
        });
    }
}
