//! Looks that Japanese and Chinese text has, and that a run does not say by itself: small letters over it, two lines in one,
//! letters one over the other, a sign around a letter, and text that fits a width. The apps draw them.

use super::{rtf, Code, Run};

/// Where the small letters stand over a text that is wider.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Align {
    /// With equal space between them.
    #[default]
    Spread,
    Center,
    Left,
    Right,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Asian {
    /// Small letters over the text. `size` and `raise` (from line to line) in points; 0: half the size of the text, just over it.
    Ruby { text: String, size: f32, raise: f32, align: Align, below: bool },
    /// The text in two lines of half the size, in the height of one.
    TwoLines { open: String, close: String },
    /// Two lines of small letters in the place of one; the first one has `first` letters.
    Stacked { first: usize },
    /// The first `sign` letters are a sign (a circle, a square) around the others.
    Around { sign: usize },
    /// The text takes this width in points. Runs next to each other with one `id` share it.
    Fit { width: f32, id: i32 },
}

/// The value of an element with `w:val` in the XML of a file.
fn val<'a>(xml: &'a str, name: &str) -> Option<&'a str> {
    attr(xml, name, "w:val")
}

fn attr<'a>(xml: &'a str, name: &str, key: &str) -> Option<&'a str> {
    let at = xml.match_indices(&format!("<{name}")).find(|(i, t)| xml[i + t.len()..].starts_with([' ', '/', '>']))?.0;
    let tag = xml[at..].split('>').next()?;
    tag.split(&format!(" {key}=\"")).nth(1)?.split('"').next()
}

fn on(v: Option<&str>) -> bool {
    v.is_some_and(|v| !matches!(v, "0" | "false" | "off"))
}

/// What the text of a run has of these looks.
pub fn of(r: &Run) -> Option<Asian> {
    if let Some(c) = &r.code {
        if let Some(text) = c.ruby_text() {
            let n = |name: &str| val(&c.xml, name).and_then(|v| v.parse::<f32>().ok()).filter(|v| (1.0..400.0).contains(v)).unwrap_or(0.0) / 2.0;
            return Some(Asian::Ruby { text: text.to_string(), size: n("w:hps"), raise: n("w:hpsRaise"), align: c.align, below: c.below });
        }
        if let Some(a) = equation(c, &r.text) {
            return Some(a);
        }
    }
    let xml = &r.more.as_ref()?.xml;
    if on(attr(xml, "w:eastAsianLayout", "w:combine")) {
        let (open, close) = brackets(attr(xml, "w:eastAsianLayout", "w:combineBrackets").unwrap_or("none"));
        return Some(Asian::TwoLines { open: open.into(), close: close.into() });
    }
    let width = val(xml, "w:fitText").and_then(|v| v.parse::<f32>().ok()).filter(|v| (1.0..32000.0).contains(v))? / 20.0;
    Some(Asian::Fit { width, id: attr(xml, "w:fitText", "w:id").and_then(|v| v.parse().ok()).unwrap_or(0) })
}

/// The signs of `w:combineBrackets`.
fn brackets(kind: &str) -> (&'static str, &'static str) {
    match kind {
        "round" => ("(", ")"),
        "square" => ("[", "]"),
        "angle" => ("<", ">"),
        "curly" => ("{", "}"),
        _ => ("", ""),
    }
}

/// `w:eastAsianLayout` for two lines in one between two signs.
pub fn two_lines_xml(open: &str, close: &str) -> String {
    let kind = ["round", "square", "angle", "curly"].into_iter().find(|k| brackets(k) == (open, close));
    format!("<w:eastAsianLayout w:id=\"1\" w:combine=\"1\"{}/>", kind.map_or(String::new(), |k| format!(" w:combineBrackets=\"{k}\"")))
}

/// Small letters as Word's ruby, up to the start of the text under them.
pub(crate) fn ruby_xml(c: &Code, text: &str, size: f32) -> String {
    if !c.xml.is_empty() {
        return c.xml.clone();
    }
    let base = if size > 0.0 { size } else { 10.5 };
    let align = match c.align {
        Align::Spread => "distributeSpace",
        Align::Center => "center",
        Align::Left => "left",
        Align::Right => "right",
    };
    let (hps, raise, base) = (base.round() as i32, (base * 1.75).round() as i32, (base * 2.0).round() as i32);
    format!(
        "<w:r><w:ruby><w:rubyPr><w:rubyAlign w:val=\"{align}\"/><w:hps w:val=\"{hps}\"/><w:hpsRaise w:val=\"{raise}\"/><w:hpsBaseText w:val=\"{base}\"/><w:lid w:val=\"ja-JP\"/></w:rubyPr>\
         <w:rt><w:r><w:rPr><w:sz w:val=\"{hps}\"/></w:rPr><w:t>{}</w:t></w:r></w:rt><w:rubyBase>",
        crate::xml::esc(text)
    )
}

pub(crate) fn align_of(kind: &str) -> Align {
    match kind {
        "center" => Align::Center,
        "left" => Align::Left,
        "right" | "rightVertical" => Align::Right,
        _ => Align::Spread,
    }
}

/// The older forms: `EQ \o\ad(\s\up 9(small),text)`, `EQ \o(\s\up 5(ab),\s\do 2(cd))` and `EQ \o\ac(○,1)`.
fn equation(c: &Code, shown: &str) -> Option<Asian> {
    let t = c.instr.trim();
    if c.name() != "EQ" || c.made.as_deref() != Some(shown) {
        return None;
    }
    let open = t.find('(')?;
    let head = t[2..open].to_lowercase();
    // Words between the switches: a fraction or a root is none of these.
    let switch = |s: &str| head.replace(' ', "").split('\\').any(|p| p == s);
    if !switch("o") && !head.trim_end().ends_with("\\o") || !t.ends_with(')') {
        return None;
    }
    let number = |key: &str| head.split(key).nth(1).map(|r| r.chars().take_while(char::is_ascii_digit).collect::<String>()).and_then(|n| n.parse::<f32>().ok());
    let parts = parts(&t[open + 1..t.len() - 1]);
    let [a, b] = &parts[..] else { return None };
    let up = |p: &str| {
        // `\s\up 9(text)`: how far up, and the text.
        let low = p.trim().to_lowercase();
        let rest = low.strip_prefix("\\s")?.trim_start().strip_prefix('\\')?.to_string();
        let down = rest.starts_with("do");
        let n: f32 = rest.trim_start_matches(char::is_alphabetic).trim_start().chars().take_while(char::is_ascii_digit).collect::<String>().parse().unwrap_or(0.0);
        let text = rtf::eq_text(p.trim());
        Some((if down { -n } else { n }, text))
    };
    match (up(a), up(b)) {
        (Some((raise, text)), None) if raise > 0.0 && !text.is_empty() => {
            let align = match number("jc") {
                Some(n) if n == 0.0 => Align::Center,
                Some(n) if n == 3.0 => Align::Left,
                Some(n) if n == 4.0 => Align::Right,
                _ => Align::Spread,
            };
            Some(Asian::Ruby { text, size: number("hps").filter(|n| *n > 1.0).unwrap_or(0.0) / 2.0, raise, align, below: false })
        }
        (Some((_, x)), Some((_, y))) if !x.is_empty() && !y.is_empty() => Some(Asian::Stacked { first: x.chars().count() }),
        (None, None) => {
            let n = rtf::eq_text(a).chars().count();
            (n == 1 && shown.chars().count() > 1).then_some(Asian::Around { sign: n })
        }
        _ => None,
    }
}

/// The parts between commas or semicolons that stand in no brackets.
fn parts(t: &str) -> Vec<String> {
    let (mut out, mut depth, mut quoted) = (vec![String::new()], 0, false);
    for c in t.chars() {
        if !quoted {
            match c {
                '(' => depth += 1,
                ')' => depth -= 1,
                ',' | ';' if depth == 0 => {
                    out.push(String::new());
                    continue;
                }
                _ => {}
            }
        }
        quoted = c == '\\' && !quoted;
        if let Some(l) = out.last_mut() {
            l.push(c);
        }
    }
    out
}
