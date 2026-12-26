//! Excel number format codes, for the TEXT function and for cells: sections (positive;negative;zero;text) with [conditions], digit placeholders 0 # ?,
//! grouping and scaling commas, %, scientific E+ / E-, fractions (# ?/?, ?/8), dates and times (y m d h s, AM/PM, [h] [m] [s],
//! fractions of a second), "General", @, quoted text, \x, _x (a space), [$€-407] currency and languages, [Red] and [Color10], Buddhist
//! years (b), eras (g, e) and quarters and weeks (Q, WW; only OpenDocument files have them). *x fills are dropped.
//! `numfmt.rs` has the fixed cell formats; numbers are rounded with `numfmt::fixed`.

use crate::locale_names;
use crate::numfmt;
use crate::numfmt::{civil, epoch};

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Dt {
    Y2,
    Y4,
    M1,
    M2,
    M3,
    M4,
    M5,
    D1,
    D2,
    D3,
    D4,
    H1,
    H2,
    Mi1,
    Mi2,
    S1,
    S2,
    /// AM/PM (0: AM/PM, 1: am/pm, 2: A/P, 3: a/p).
    Ampm(u8),
    /// [h], [m], [s] with the count of letters.
    EH(u8),
    EM(u8),
    ES(u8),
    /// .0, .00, .000 after seconds.
    Sub(u8),
    /// The Buddhist year with two or four digits.
    B2,
    B4,
    /// The name of the era (count of letters) and the year in it.
    Era(u8),
    EraYear(u8),
    /// "Q1" (1) or "1st quarter" (2).
    Quarter(u8),
    /// The ISO week of the year.
    Week,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Tok {
    Lit(String),
    /// _x: a blank as wide as x. *x: x fills the cell. [$€-407]: a currency symbol with its language number. These three are
    /// only in what `parse_all` gives; `parse` makes them literal text.
    Blank(char),
    Fill(char),
    Symbol(String, u32),
    Digit(char),
    Point,
    Comma,
    Percent,
    /// E+ (true) or E- (false).
    Exp(bool),
    Slash,
    At,
    General,
    Date(Dt),
}

#[derive(Debug, Default)]
pub(crate) struct Section {
    pub(crate) toks: Vec<Tok>,
    pub(crate) cond: Option<(String, f64)>,
    /// The colour that the section asks for, 0xRRGGBB.
    pub(crate) color: Option<u32>,
    /// The Windows language number of [$-407], with the calendar in bits 16 to 23.
    pub(crate) lcid: u32,
}

impl Section {
    fn is_elapsed(&self) -> bool {
        self.toks.iter().any(|t| matches!(t, Tok::Date(Dt::EH(_) | Dt::EM(_) | Dt::ES(_))))
    }
    fn is_date(&self) -> bool {
        self.toks.iter().any(|t| matches!(t, Tok::Date(_)))
    }

    /// A section that is for text: it has @ and nothing that shows a number.
    pub(crate) fn is_text(&self) -> bool {
        self.toks.contains(&Tok::At) && self.toks.iter().all(|t| matches!(t, Tok::At | Tok::Lit(_)))
    }
}

/// The colour of [Red] or [Color10], 0xRRGGBB (Excel's own palette).
pub(crate) fn color_of(name: &str) -> Option<u32> {
    let low = name.trim().to_ascii_lowercase();
    Some(match low.as_str() {
        "black" => 0x000000,
        "blue" => 0x0000FF,
        "cyan" => 0x00FFFF,
        "green" => 0x00FF00,
        "magenta" => 0xFF00FF,
        "red" => 0xFF0000,
        "white" => 0xFFFFFF,
        "yellow" => 0xFFFF00,
        _ => {
            let n: usize = low.strip_prefix("color")?.trim().parse().ok()?;
            // Colour 1 is number 8 of the palette.
            *crate::xls_look::PALETTE.get(n.checked_sub(1)? + 8)?
        }
    })
}

/// The sections of a format code as the formatter uses them: blanks and currency symbols are literal text, fills are left out.
fn parse(code: &str) -> Vec<Section> {
    let mut out = parse_all(code);
    for s in &mut out {
        if !s.toks.iter().any(|t| matches!(t, Tok::Blank(_) | Tok::Fill(_) | Tok::Symbol(..))) {
            continue;
        }
        let mut toks: Vec<Tok> = Vec::with_capacity(s.toks.len());
        for t in std::mem::take(&mut s.toks) {
            let text = match t {
                Tok::Fill(_) => continue,
                Tok::Blank(_) => " ".to_string(),
                Tok::Symbol(sym, _) => sym,
                Tok::Lit(l) => l,
                t => {
                    toks.push(t);
                    continue;
                }
            };
            match toks.last_mut() {
                Some(Tok::Lit(prev)) => prev.push_str(&text),
                _ => toks.push(Tok::Lit(text)),
            }
        }
        s.toks = toks;
    }
    out
}

/// The sections of a format code with everything that they hold.
pub(crate) fn parse_all(code: &str) -> Vec<Section> {
    let c: Vec<char> = code.chars().collect();
    let mut out = vec![Section::default()];
    let mut i = 0;
    let lit = |s: &mut Section, x: String| {
        if let Some(Tok::Lit(prev)) = s.toks.last_mut() {
            prev.push_str(&x);
        } else {
            s.toks.push(Tok::Lit(x));
        }
    };
    while i < c.len() {
        let ch = c[i];
        let Some(s) = out.last_mut() else { break };
        let run = |ch: char| c[i..].iter().take_while(|x| x.eq_ignore_ascii_case(&ch)).count();
        match ch {
            ';' => {
                out.push(Section::default());
                i += 1;
            }
            '"' => {
                let mut j = i + 1;
                let mut t = String::new();
                while j < c.len() && c[j] != '"' {
                    t.push(c[j]);
                    j += 1;
                }
                lit(s, t);
                i = j + 1;
            }
            '\\' => {
                if let Some(x) = c.get(i + 1) {
                    lit(s, x.to_string());
                }
                i += 2;
            }
            '_' => {
                s.toks.push(Tok::Blank(c.get(i + 1).copied().unwrap_or(' ')));
                i += 2;
            }
            '*' => {
                s.toks.push(Tok::Fill(c.get(i + 1).copied().unwrap_or(' ')));
                i += 2;
            }
            '[' => {
                let mut j = i + 1;
                while j < c.len() && c[j] != ']' {
                    j += 1;
                }
                let inner: String = c[i + 1..j.min(c.len())].iter().collect();
                let low = inner.to_lowercase();
                if let Some(cur) = inner.strip_prefix('$') {
                    let (sym, lang) = cur.rsplit_once('-').unwrap_or((cur, ""));
                    let id = u32::from_str_radix(lang.split(',').next().unwrap_or(""), 16).unwrap_or(0);
                    if !sym.is_empty() {
                        s.toks.push(Tok::Symbol(sym.to_string(), id));
                    }
                    if id != 0 {
                        s.lcid = id;
                    }
                } else if let Some(c) = color_of(&inner) {
                    s.color = Some(c);
                } else if inner.starts_with(['<', '>', '=']) {
                    let op_len = inner.chars().take_while(|x| matches!(x, '<' | '>' | '=')).count();
                    if let Ok(v) = inner[op_len..].trim().parse::<f64>() {
                        s.cond = Some((inner[..op_len].to_string(), v));
                    }
                } else if !low.is_empty() && low.chars().all(|x| x == 'h') {
                    s.toks.push(Tok::Date(Dt::EH(low.len() as u8)));
                } else if !low.is_empty() && low.chars().all(|x| x == 'm') {
                    s.toks.push(Tok::Date(Dt::EM(low.len() as u8)));
                } else if !low.is_empty() && low.chars().all(|x| x == 's') {
                    s.toks.push(Tok::Date(Dt::ES(low.len() as u8)));
                }
                i = j + 1;
            }
            '0' | '#' | '?' => {
                // Zeros right after seconds are fractions of a second.
                let after_sec = matches!(s.toks.last(), Some(Tok::Point))
                    && s.toks.len() >= 2
                    && matches!(s.toks[s.toks.len() - 2], Tok::Date(Dt::S1 | Dt::S2 | Dt::ES(_)));
                if ch == '0' && after_sec {
                    let n = c[i..].iter().take_while(|x| **x == '0').count();
                    s.toks.pop();
                    s.toks.push(Tok::Date(Dt::Sub(n.min(6) as u8)));
                    i += n;
                } else {
                    s.toks.push(Tok::Digit(ch));
                    i += 1;
                }
            }
            '.' => {
                s.toks.push(Tok::Point);
                i += 1;
            }
            ',' => {
                s.toks.push(Tok::Comma);
                i += 1;
            }
            '%' => {
                s.toks.push(Tok::Percent);
                i += 1;
            }
            '/' => {
                s.toks.push(Tok::Slash);
                i += 1;
            }
            '@' => {
                s.toks.push(Tok::At);
                i += 1;
            }
            'E' | 'e' if matches!(c.get(i + 1), Some('+') | Some('-')) => {
                s.toks.push(Tok::Exp(c[i + 1] == '+'));
                i += 2;
            }
            'G' | 'g' if c[i..].iter().take(7).collect::<String>().eq_ignore_ascii_case("general") => {
                s.toks.push(Tok::General);
                i += 7;
            }
            'A' | 'a' if c[i..].iter().take(5).collect::<String>().eq_ignore_ascii_case("am/pm") => {
                s.toks.push(Tok::Date(Dt::Ampm(if ch == 'a' { 1 } else { 0 })));
                i += 5;
            }
            'A' | 'a' if c[i..].iter().take(3).collect::<String>().eq_ignore_ascii_case("a/p") => {
                s.toks.push(Tok::Date(Dt::Ampm(if ch == 'a' { 3 } else { 2 })));
                i += 3;
            }
            '上' if c[i..].iter().take(5).collect::<String>() == "上午/下午" => {
                s.toks.push(Tok::Date(Dt::Ampm(4)));
                i += 5;
            }
            // The day name in Japanese and Chinese formats.
            'a' | 'A' if matches!(run('a'), 3 | 4) => {
                let n = run('a');
                s.toks.push(Tok::Date(if n == 3 { Dt::D3 } else { Dt::D4 }));
                i += n;
            }
            'b' | 'B' if matches!(run('b'), 2 | 4) => {
                let n = run('b');
                s.toks.push(Tok::Date(if n == 2 { Dt::B2 } else { Dt::B4 }));
                i += n;
            }
            'g' | 'G' => {
                let n = run('g');
                s.toks.push(Tok::Date(Dt::Era(n.min(3) as u8)));
                i += n;
            }
            'e' | 'E' => {
                let n = run('e');
                s.toks.push(Tok::Date(Dt::EraYear(n.min(2) as u8)));
                i += n;
            }
            'Q' if run('q') <= 2 => {
                let n = run('q');
                s.toks.push(Tok::Date(Dt::Quarter(n as u8)));
                i += n;
            }
            'W' if run('w') == 2 => {
                s.toks.push(Tok::Date(Dt::Week));
                i += 2;
            }
            'y' | 'Y' => {
                let n = run('y');
                s.toks.push(Tok::Date(if n <= 2 { Dt::Y2 } else { Dt::Y4 }));
                i += n;
            }
            'm' | 'M' => {
                let n = run('m');
                s.toks.push(Tok::Date([Dt::M1, Dt::M2, Dt::M3, Dt::M4, Dt::M5][n.min(5) - 1]));
                i += n;
            }
            'd' | 'D' => {
                let n = run('d');
                s.toks.push(Tok::Date([Dt::D1, Dt::D2, Dt::D3, Dt::D4][n.min(4) - 1]));
                i += n;
            }
            'h' | 'H' => {
                let n = run('h');
                s.toks.push(Tok::Date(if n == 1 { Dt::H1 } else { Dt::H2 }));
                i += n;
            }
            's' | 'S' => {
                let n = run('s');
                s.toks.push(Tok::Date(if n == 1 { Dt::S1 } else { Dt::S2 }));
                i += n;
            }
            x => {
                lit(s, x.to_string());
                i += 1;
            }
        }
    }
    // m / mm right after hours or right before seconds are minutes.
    for s in &mut out {
        let dates: Vec<usize> = (0..s.toks.len()).filter(|&k| matches!(s.toks[k], Tok::Date(_))).collect();
        for (n, &k) in dates.iter().enumerate() {
            let Tok::Date(d @ (Dt::M1 | Dt::M2)) = s.toks[k] else { continue };
            let prev = dates[..n].iter().rev().map(|&p| &s.toks[p]).find(|t| !matches!(t, Tok::Date(Dt::Ampm(_))));
            let next = dates.get(n + 1).map(|&q| &s.toks[q]);
            let after_h = matches!(prev, Some(Tok::Date(Dt::H1 | Dt::H2 | Dt::EH(_))));
            let before_s = matches!(next, Some(Tok::Date(Dt::S1 | Dt::S2 | Dt::ES(_))));
            if after_h || before_s {
                s.toks[k] = Tok::Date(if d == Dt::M1 { Dt::Mi1 } else { Dt::Mi2 });
            }
        }
    }
    out
}

/// Excel's General format as TEXT gives it: at most 11 characters for the digits, the point and the exponent (the sign aside).
pub(crate) fn general(x: f64) -> String {
    if x == 0.0 || !x.is_finite() {
        return "0".into();
    }
    let a = x.abs();
    let sign = if x < 0.0 { "-" } else { "" };
    let e = a.log10().floor() as i32;
    if (-4..11).contains(&e) {
        let int_digits = (e + 1).max(1);
        let dec = (10 - int_digits).max(0) as usize;
        let s = trim_zeros(numfmt::fixed(a, dec));
        if s.split('.').next().unwrap_or("").len() <= 11 {
            return format!("{sign}{s}");
        }
    }
    format!("{sign}{}", sci_general(a))
}

fn trim_zeros(s: String) -> String {
    if s.contains('.') {
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    } else {
        s
    }
}

fn sci_general(a: f64) -> String {
    let mut e = a.log10().floor() as i32;
    for _ in 0..2 {
        let exp = format!("E{}{:02}", if e < 0 { '-' } else { '+' }, e.abs());
        let dec = (11 - 2 - exp.len() as i32).max(0) as usize;
        let m = trim_zeros(numfmt::fixed(a / 10f64.powi(e), dec));
        if m.starts_with("10") {
            e += 1;
            continue;
        }
        return format!("{m}{exp}");
    }
    "0".into()
}

/// Adds thousands separators to a string of digits.
pub(crate) fn group3(int: &str) -> String {
    let mut g = String::new();
    let n = int.len();
    for (k, ch) in int.chars().enumerate() {
        if k > 0 && (n - k) % 3 == 0 {
            g.push(',');
        }
        g.push(ch);
    }
    g
}

/// The section for text: the 4th, or the last one when it has @ and nothing for numbers.
pub(crate) fn text_section(secs: &[Section]) -> Option<usize> {
    if secs.len() >= 4 {
        Some(3)
    } else {
        (secs.last()?.is_text()).then_some(secs.len() - 1)
    }
}

/// Formats text with a format code: its text section, or the text as it is.
pub(crate) fn format_text(s: &str, code: &str) -> String {
    let secs = parse(code);
    text_section(&secs).map_or_else(|| s.to_string(), |k| through(&secs[k], s))
}

/// A section for text with `s` in the place of each @.
fn through(sec: &Section, s: &str) -> String {
    sec.toks
        .iter()
        .map(|t| match t {
            Tok::Lit(l) => l.as_str(),
            Tok::At => s,
            _ => "",
        })
        .collect()
}

/// What a cell shows: the text, and the colour that the number format asks for (0xRRGGBB).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Shown {
    pub text: String,
    pub color: Option<u32>,
}

/// Text in a cell with a custom number format ("@ kg" shows "5 kg"; ";;;" hides it).
pub(crate) fn cell_text(s: &str, code: &str) -> Shown {
    let secs = parse(code);
    match text_section(&secs) {
        Some(k) => Shown { text: through(&secs[k], s), color: secs[k].color },
        None => Shown { text: s.to_string(), color: secs.first().filter(|_| secs.len() == 1).and_then(|x| x.color) },
    }
}

/// What a number shows in a cell with a custom number format. A date that cannot be shown gives hashes, as in Excel.
pub(crate) fn cell_number(x: f64, code: &str) -> Shown {
    let secs = parse(code);
    let Some((k, minus)) = pick(x, &secs) else {
        return Shown { text: numfmt::fmt(x), color: None };
    };
    let text = show(x, &secs[k], minus, true).unwrap_or_else(|_| "#######".into());
    Shown { text, color: secs[k].color }
}

/// True when a format shows a part of a date or of a time.
pub(crate) fn is_moment(code: &str) -> bool {
    parse(code).first().is_some_and(|s| s.toks.iter().any(|t| matches!(t, Tok::Date(_))))
}

/// True when a format shows a number in hundredths.
pub(crate) fn is_percent(code: &str) -> bool {
    parse(code).first().is_some_and(|s| s.toks.iter().any(|t| matches!(t, Tok::Percent)))
}

/// True when the section that shows positive numbers shows a calendar date (not only a time).
pub(crate) fn is_calendar(code: &str) -> bool {
    let time = |d: &Dt| matches!(d, Dt::H1 | Dt::H2 | Dt::Mi1 | Dt::Mi2 | Dt::S1 | Dt::S2 | Dt::Ampm(_) | Dt::EH(_) | Dt::EM(_) | Dt::ES(_) | Dt::Sub(_));
    parse(code).first().is_some_and(|s| s.toks.iter().any(|t| matches!(t, Tok::Date(d) if !time(d) && !matches!(d, Dt::M1 | Dt::M2))))
}

fn cond_true(c: &Option<(String, f64)>, x: f64) -> Option<bool> {
    let (op, v) = c.as_ref()?;
    Some(match op.as_str() {
        "<" => x < *v,
        "<=" | "=<" => x <= *v,
        ">" => x > *v,
        ">=" | "=>" => x >= *v,
        "<>" => x != *v,
        _ => x == *v,
    })
}

/// Formats a number with a format code; Err("#VALUE!") when the code cannot show it (a negative date, no section).
pub(crate) fn format_number(x: f64, code: &str) -> Result<String, String> {
    let secs = parse(code);
    let (k, minus) = pick(x, &secs).ok_or("#VALUE!")?;
    show(x, &secs[k], minus, false)
}

/// The section for a number and whether a negative number gets its sign there; None when no section fits.
fn pick(x: f64, secs: &[Section]) -> Option<(usize, bool)> {
    // The number sections are the first three; the one for text does not count.
    let mut n = secs.len().min(3);
    if n > 1 && text_section(secs) == Some(n - 1) {
        n -= 1;
    }
    if secs[..n].iter().all(|s| s.cond.is_none()) {
        return Some(if n == 1 || x > 0.0 || (x == 0.0 && n == 2) || x.is_nan() {
            (0, x < 0.0 && n == 1)
        } else if x < 0.0 {
            (1, false)
        } else {
            (2, false)
        });
    }
    let first = secs[0].cond.as_ref();
    let hit = |s: &Section, other: bool| cond_true(&s.cond, x).unwrap_or(other);
    let k = if hit(&secs[0], if n > 2 { x > 0.0 } else { x >= 0.0 }) {
        0
    } else if n > 1 && {
        // Without a condition of its own, the second of three sections is for the negative numbers (for the positive ones
        // when the first section takes the negative ones).
        let other = match first {
            _ if n == 2 => true,
            Some((op, v)) if op.starts_with('<') && *v <= 0.0 => x > 0.0,
            _ => x < 0.0,
        };
        hit(&secs[1], other)
    } {
        1
    } else if n > 2 {
        2
    } else {
        return None;
    };
    // A section that is only for negative numbers writes its own sign.
    let own = match k {
        0 => matches!(first, Some((op, v)) if matches!(op.as_str(), "<" | "<=" | "=<") && *v <= 0.0),
        1 => {
            let rest = match first {
                None => true,
                Some((op, v)) => *v == 0.0 && op.starts_with('>'),
            };
            match secs[1].cond.as_ref() {
                None => rest,
                Some((op, v)) => matches!(op.as_str(), "<" | "<=" | "=<") && *v <= 0.0,
            }
        }
        _ => false,
    };
    Some((k, x < 0.0 && !own))
}

/// A number through one section. `cell`: as a cell shows it (General with 10 digits, LibreOffice's day 0, no blanks around
/// fractions, negative elapsed time); otherwise as Excel's TEXT gives it.
fn show(x: f64, sec: &Section, minus: bool, cell: bool) -> Result<String, String> {
    let v = x.abs();
    // A day before 1899-12-30 is no negative number.
    let minus = minus && !(sec.is_date() && x < 0.0 && !numfmt::has_excel_days() && numfmt::is_day(x) && !sec.is_elapsed());
    let plain = |v: f64| if cell { numfmt::fmt(v) } else { general(v) };
    let general_of = |v: f64| -> String {
        sec.toks
            .iter()
            .map(|t| match t {
                Tok::Lit(l) => l.clone(),
                Tok::General | Tok::At => plain(v),
                Tok::Percent => "%".into(),
                Tok::Comma => ",".into(),
                Tok::Point => ".".into(),
                Tok::Slash => "/".into(),
                _ => String::new(),
            })
            .collect()
    };
    let body = if sec.toks.contains(&Tok::General) {
        general_of(if sec.toks.contains(&Tok::Percent) { v * 100.0 } else { v })
    } else if sec.is_date() {
        date(v, sec, x < 0.0, cell)?
    } else if sec.is_text() {
        // A format that is only for text shows a number as General in it.
        general_of(v)
    } else {
        // Digits after the 15th are not shown, as in Excel and LibreOffice.
        number(format!("{v:.14e}").parse().ok().filter(|r: &f64| r.is_finite()).unwrap_or(v), &sec.toks, cell)
    };
    let shows_digits = body.chars().any(|c| c.is_ascii_digit());
    Ok(if minus && (shows_digits || sec.toks.iter().any(|t| matches!(t, Tok::Digit(_)))) { format!("-{body}") } else { body })
}

fn number(v: f64, toks: &[Tok], cell: bool) -> String {
    let mut v = v;
    for t in toks {
        if *t == Tok::Percent {
            v *= 100.0;
        }
    }
    if let Some(e) = toks.iter().position(|t| matches!(t, Tok::Exp(_))) {
        return scientific(v, toks, e);
    }
    if let Some(sl) = fraction_slash(toks) {
        return fraction(v, toks, sl, cell);
    }
    let point = toks.iter().position(|t| *t == Tok::Point);
    let int_end = point.unwrap_or(toks.len());
    let int_ph: Vec<usize> = (0..int_end).filter(|&k| matches!(toks[k], Tok::Digit(_))).collect();
    let frac_ph: Vec<usize> = (int_end..toks.len()).filter(|&k| matches!(toks[k], Tok::Digit(_))).collect();
    // Commas: between integer placeholders they group; right after the last one (before the point or end) each scales by 1000.
    let mut group = false;
    let mut scale_commas = Vec::new();
    if let (Some(&first), Some(&last)) = (int_ph.first(), int_ph.last()) {
        for k in first..int_end {
            if toks[k] == Tok::Comma {
                if k < last {
                    group = true;
                } else {
                    scale_commas.push(k);
                }
            }
        }
    }
    // Scaling commas also count when they follow the fraction placeholders ("0.0,,").
    if let Some(&last) = frac_ph.last() {
        let mut k = last + 1;
        while k < toks.len() && toks[k] == Tok::Comma {
            scale_commas.push(k);
            k += 1;
        }
    }
    v /= 1000f64.powi(scale_commas.len() as i32);
    let fixed = numfmt::fixed(v, frac_ph.len());
    let (ip, fp) = fixed.split_once('.').unwrap_or((&fixed, ""));
    let digits: &str = if ip == "0" { "" } else { ip };
    let fd: Vec<char> = fp.chars().collect();
    // The fraction digits that show: trailing zeros go away under # and become spaces under ?.
    let mut frac_out: Vec<Option<char>> = fd.iter().map(|c| Some(*c)).collect();
    for (j, &k) in frac_ph.iter().enumerate().rev() {
        let Tok::Digit(p) = toks[k] else { break };
        if fd[j] != '0' || p == '0' {
            break;
        }
        frac_out[j] = if p == '?' { Some(' ') } else { None };
    }
    let i_count = int_ph.len();
    let dl = digits.len();
    let dch: Vec<char> = digits.chars().collect();
    let mut out = String::new();
    let mut seen = 0usize;
    let mut fseen = 0usize;
    // The position from the right of a digit, for the grouping commas.
    let push_digit = |out: &mut String, ch: char, pos: usize| {
        out.push(ch);
        if group && pos > 0 && pos % 3 == 0 && ch != ' ' {
            out.push(',');
        }
    };
    for (k, t) in toks.iter().enumerate() {
        match t {
            Tok::Digit(p) if k < int_end => {
                let pos = i_count - 1 - seen; // this placeholder's place from the right
                if seen == 0 && dl > i_count {
                    for (j, ch) in dch[..dl - i_count].iter().enumerate() {
                        push_digit(&mut out, *ch, dl - 1 - j);
                    }
                }
                if pos < dl {
                    push_digit(&mut out, dch[dl - 1 - pos], pos);
                } else if *p == '0' {
                    push_digit(&mut out, '0', pos);
                } else if *p == '?' {
                    out.push(' ');
                }
                seen += 1;
            }
            Tok::Digit(_) => {
                if let Some(ch) = frac_out[fseen] {
                    out.push(ch);
                }
                fseen += 1;
            }
            Tok::Point => {
                if i_count == 0 {
                    out.push_str(digits);
                }
                out.push('.');
            }
            Tok::Comma => {
                if int_ph.is_empty() || k < int_ph[0] {
                    out.push(',');
                }
            }
            Tok::Percent => out.push('%'),
            Tok::Lit(l) => out.push_str(l),
            Tok::Slash => out.push('/'),
            Tok::At => out.push_str(&general(v)),
            _ => {}
        }
    }
    out
}

/// The slash of a fraction format: digit placeholders before it and placeholders or digits after it.
fn fraction_slash(toks: &[Tok]) -> Option<usize> {
    let sl = toks.iter().position(|t| *t == Tok::Slash)?;
    let before = sl > 0 && matches!(toks[sl - 1], Tok::Digit(_));
    let after = match toks.get(sl + 1) {
        Some(Tok::Digit(_)) => true,
        Some(Tok::Lit(l)) => l.starts_with(|c: char| c.is_ascii_digit()),
        _ => false,
    };
    (before && after).then_some(sl)
}

/// The best fraction p/q for 0 <= f < 1 (or any f with no whole part) with q <= max_den (continued fractions).
fn best_fraction(f: f64, max_den: u64) -> (u64, u64) {
    let (mut p0, mut q0, mut p1, mut q1) = (0u64, 1u64, 1u64, 0u64);
    let mut x = f;
    for _ in 0..64 {
        let a = x.floor();
        if a > 1e15 {
            break;
        }
        let a = a as u64;
        let q2 = a * q1 + q0;
        if q2 > max_den {
            // The best semi-convergent below the bound.
            let t = (max_den - q0) / q1.max(1);
            let (ps, qs) = (t * p1 + p0, t * q1 + q0);
            let err_s = (f - ps as f64 / qs as f64).abs();
            let err_c = (f - p1 as f64 / q1 as f64).abs();
            return if q1 > 0 && err_c <= err_s { (p1, q1) } else { (ps, qs) };
        }
        let p2 = a * p1 + p0;
        (p0, q0, p1, q1) = (p1, q1, p2, q2);
        let r = x - a as f64;
        if r.abs() < 1e-12 || (f - p1 as f64 / q1 as f64).abs() < 1e-15 {
            break;
        }
        x = 1.0 / r;
    }
    if q1 == 0 {
        (0, 1)
    } else {
        (p1, q1)
    }
}

fn pad(s: &str, phs: &[char], left: bool) -> String {
    let n = s.chars().count();
    if n >= phs.len() {
        return s.to_string();
    }
    let extra = &phs[..phs.len() - n];
    let fill: String = extra
        .iter()
        .filter_map(|p| match p {
            '0' => Some('0'),
            '?' => Some(' '),
            _ => None,
        })
        .collect();
    if left {
        format!("{fill}{s}")
    } else {
        format!("{s}{}", fill.replace('0', " "))
    }
}

fn fraction(v: f64, toks: &[Tok], sl: usize, cell: bool) -> String {
    // Numerator: the placeholders just before the slash; whole part: placeholders before those.
    let mut ns = sl;
    while ns > 0 && matches!(toks[ns - 1], Tok::Digit(_)) {
        ns -= 1;
    }
    // A cell shows no blanks for the empty places.
    let place = |t: &Tok| match t {
        Tok::Digit('?') if cell => Some('#'),
        Tok::Digit(p) => Some(*p),
        _ => None,
    };
    let num_ph: Vec<char> = toks[ns..sl].iter().filter_map(place).collect();
    let whole_ph: Vec<char> = toks[..ns].iter().filter_map(place).collect();
    let mut de = sl + 1;
    let mut den_ph = Vec::new();
    let mut fixed_den: Option<u64> = None;
    let mut den_rest = String::new();
    match toks.get(de) {
        Some(Tok::Lit(l)) => {
            let d: String = l.chars().take_while(|c| c.is_ascii_digit()).collect();
            fixed_den = d.parse().ok();
            den_rest = l[d.len()..].to_string();
            de += 1;
        }
        _ => {
            while let Some(p) = toks.get(de).and_then(place) {
                den_ph.push(p);
                de += 1;
            }
        }
    }
    let has_whole = !whole_ph.is_empty();
    let (mut whole, f) = if has_whole { (v.floor(), v - v.floor()) } else { (0.0, v) };
    let (mut p, q) = match fixed_den {
        Some(d) if d > 0 => ((f * d as f64).round() as u64, d),
        _ => {
            let max_den = 10u64.pow(den_ph.len().clamp(1, 7) as u32) - 1;
            best_fraction(f, max_den)
        }
    };
    if has_whole && p >= q && q > 0 {
        whole += (p / q) as f64;
        p %= q;
    }
    let mut out = String::new();
    // The whole part and the text before the fraction.
    let whole_s = if whole == 0.0 && p != 0 { String::new() } else { format!("{}", whole as u64) };
    let mut placed_whole = false;
    // Zeros and separators of the whole part ("000 ?/?", "#,##0 ?/?").
    let wide = whole_ph.contains(&'0') && whole_ph.len() > 1 || toks[..ns].contains(&Tok::Comma);
    let whole_toks: Vec<Tok> = toks[..ns].iter().filter(|t| matches!(t, Tok::Digit(_) | Tok::Comma)).cloned().collect();
    let whole_s = if wide { number(whole, &whole_toks, cell).trim_start_matches(' ').to_string() } else { whole_s };
    for (k, t) in toks[..ns].iter().enumerate() {
        match t {
            // The blank between the whole part and the fraction goes away with either of them.
            Tok::Lit(l) if cell && k + 1 == ns && k > 0 && l == " " && has_whole && (whole_s.is_empty() || p == 0) => {}
            Tok::Digit(_) => {
                if !placed_whole {
                    let s = if whole_s.is_empty() { pad("", &whole_ph, true) } else { whole_s.clone() };
                    out.push_str(&s);
                    placed_whole = true;
                }
            }
            Tok::Lit(l) => out.push_str(l),
            Tok::Percent => out.push('%'),
            _ => {}
        }
    }
    let den_s = match fixed_den {
        Some(d) => d.to_string(),
        None => pad(&q.to_string(), &den_ph, false),
    };
    if has_whole && p == 0 && cell {
        // Only the whole number shows.
    } else if has_whole && p == 0 {
        // Excel leaves the place of an empty fraction blank.
        let width = pad("", &num_ph, true).len().max(1) + 1 + den_s.len();
        out.push_str(&" ".repeat(width));
    } else {
        out.push_str(&pad(&p.to_string(), &num_ph, true));
        out.push('/');
        out.push_str(&den_s);
    }
    out.push_str(&den_rest);
    for t in &toks[de.min(toks.len())..] {
        match t {
            Tok::Lit(l) => out.push_str(l),
            Tok::Percent => out.push('%'),
            _ => {}
        }
    }
    out
}

fn scientific(v: f64, toks: &[Tok], e_at: usize) -> String {
    let point = toks[..e_at].iter().position(|t| *t == Tok::Point);
    let int_end = point.unwrap_or(e_at);
    let int_ph: Vec<char> = toks[..int_end].iter().filter_map(|t| if let Tok::Digit(p) = t { Some(*p) } else { None }).collect();
    let frac_n = toks[int_end..e_at].iter().filter(|t| matches!(t, Tok::Digit(_))).count();
    let exp_n = toks[e_at + 1..].iter().take_while(|t| matches!(t, Tok::Digit(_))).count();
    let ic = int_ph.len().max(1) as i32;
    let engineering = int_ph.len() > 1 && int_ph.iter().any(|c| *c != '0');
    let (mut exp, mut mant) = (0i32, 0.0);
    if v != 0.0 {
        let e10 = v.log10().floor() as i32;
        exp = if engineering {
            e10.div_euclid(ic) * ic
        } else if int_ph.is_empty() {
            e10 + 1
        } else {
            e10 - (ic - 1)
        };
        mant = v / 10f64.powi(exp);
        let limit = 10f64.powi(if engineering || int_ph.is_empty() { ic.max(1) } else { ic });
        let r: f64 = numfmt::fixed(mant, frac_n).parse().unwrap_or(mant);
        if r >= limit {
            exp += if engineering { ic } else { 1 };
            mant = v / 10f64.powi(exp);
        }
    }
    let fixed = numfmt::fixed(mant, frac_n);
    let (ip, fp) = fixed.split_once('.').unwrap_or((&fixed, ""));
    let mut out = String::new();
    let digits = if ip == "0" { "" } else { ip };
    let mut seen = 0;
    let n = int_ph.len();
    let dl = digits.len();
    for t in &toks[..int_end] {
        match t {
            Tok::Digit(p) => {
                let pos = n - 1 - seen;
                if seen == 0 && dl > n {
                    out.push_str(&digits[..dl - n]);
                }
                if pos < dl {
                    out.push(digits.as_bytes()[dl - 1 - pos] as char);
                } else if *p == '0' {
                    out.push('0');
                } else if *p == '?' {
                    out.push(' ');
                }
                seen += 1;
            }
            Tok::Lit(l) => out.push_str(l),
            _ => {}
        }
    }
    if point.is_some() {
        out.push('.');
        out.push_str(fp);
    }
    let Tok::Exp(plus) = toks[e_at] else { return out };
    out.push('E');
    if exp < 0 {
        out.push('-');
    } else if plus {
        out.push('+');
    }
    out.push_str(&format!("{:0w$}", exp.abs(), w = exp_n.max(1)));
    for t in &toks[e_at + 1 + exp_n..] {
        match t {
            Tok::Lit(l) => out.push_str(l),
            Tok::Percent => out.push('%'),
            _ => {}
        }
    }
    out
}

/// Year, month, day and weekday (0 = Sunday) of a day number, as the workbook counts days.
pub(crate) fn ymd(day: i64) -> (i64, i64, i64, usize) {
    let (y, m, d) = numfmt::date_of(day);
    (y, m, d, (day + 6).rem_euclid(7) as usize)
}

/// The Japanese eras: first year, month and day, then the names.
const ERAS: [(i64, i64, i64, &str, &str); 5] =
    [(2019, 5, 1, "R", "令和"), (1989, 1, 8, "H", "平成"), (1926, 12, 25, "S", "昭和"), (1912, 7, 30, "T", "大正"), (1868, 1, 25, "M", "明治")];

/// The era of a date in the language of the format: its short and full name and the year in it.
fn era(lcid: u32, y: i64, m: i64, d: i64) -> (&'static str, &'static str, i64) {
    match lcid & 0xFFFF {
        0x411 => ERAS.iter().find(|e| (y, m, d) >= (e.0, e.1, e.2)).map_or(("", "", y), |e| (e.3, e.4, y - e.0 + 1)),
        0x404 | 0xC04 | 0x1404 if y > 1911 => ("", "中華民國", y - 1911),
        _ => ("", "", y),
    }
}

/// The ISO week of a day number.
fn iso_week(day: i64) -> i64 {
    let monday = day - (day + 5).rem_euclid(7);
    let (y, _, _) = civil(monday + 3 + epoch());
    let jan4 = numfmt::days_from_civil(y, 1, 4) - epoch();
    (monday - (jan4 - (jan4 + 5).rem_euclid(7))) / 7 + 1
}

fn date(v: f64, sec: &Section, negative: bool, cell: bool) -> Result<String, String> {
    let toks = &sec.toks[..];
    let elapsed = sec.is_elapsed();
    // Elapsed time in a cell may have any size and may be below zero (the caller writes the sign).
    let before = negative && !elapsed && numfmt::is_day(-v);
    let v = if before { -v } else { v };
    if !v.is_finite() || v >= 1e11 || (!(cell && elapsed) && ((negative && !before) || v >= 2_958_466.0)) {
        return Err("#VALUE!".into());
    }
    let sub_n = toks.iter().filter_map(|t| if let Tok::Date(Dt::Sub(n)) = t { Some(*n as u32) } else { None }).max().unwrap_or(0);
    let unit = 10i128.pow(sub_n);
    let per_day = 86_400 * unit;
    let total = (v * per_day as f64).round() as i128;
    let day = total.div_euclid(per_day) as i64;
    let rem = total.rem_euclid(per_day);
    let secs = (rem / unit) as i64;
    let sub = (rem % unit) as i64;
    let (h, mi, s) = (secs / 3600, secs / 60 % 60, secs % 60);
    let (y, mo, d, wd) = ymd(day);
    let names = locale_names::names(sec.lcid);
    let with_day = toks.iter().any(|t| matches!(t, Tok::Date(Dt::D1 | Dt::D2)));
    // Calendar 7 of the language number is the Buddhist one.
    let buddhist = (sec.lcid >> 16) & 0xFF == 7;
    let shown_year = if buddhist { y + 543 } else { y };
    let ampm = toks.iter().any(|t| matches!(t, Tok::Date(Dt::Ampm(_))));
    let h12 = if ampm {
        if h % 12 == 0 {
            12
        } else {
            h % 12
        }
    } else {
        h
    };
    let mut out = String::new();
    for t in toks {
        match t {
            Tok::Lit(l) => out.push_str(l),
            Tok::Date(dt) => match dt {
                Dt::Y2 => out.push_str(&format!("{:02}", shown_year.rem_euclid(100))),
                Dt::Y4 => out.push_str(&format!("{shown_year:04}")),
                Dt::B2 => out.push_str(&format!("{:02}", (y + 543).rem_euclid(100))),
                Dt::B4 => out.push_str(&format!("{:04}", y + 543)),
                Dt::Era(n) => {
                    let (short, full, _) = era(sec.lcid, y, mo, d);
                    match n {
                        1 => out.push_str(short),
                        2 => out.extend(if full.chars().count() > 2 { full.chars().skip(2).collect::<Vec<_>>() } else { full.chars().take(1).collect() }),
                        _ => out.push_str(full),
                    }
                }
                Dt::EraYear(n) => out.push_str(&format!("{:0w$}", era(sec.lcid, y, mo, d).2, w = *n as usize)),
                Dt::Quarter(n) => {
                    let q = (mo + 2) / 3;
                    out.push_str(&if *n == 1 { format!("Q{q}") } else { format!("{q}{} quarter", ["st", "nd", "rd", "th"][q as usize - 1]) });
                }
                Dt::Week => out.push_str(&iso_week(day).to_string()),
                Dt::M1 => out.push_str(&mo.to_string()),
                Dt::M2 => out.push_str(&format!("{mo:02}")),
                Dt::M3 => out.push_str(names.months_short[mo as usize - 1]),
                Dt::M4 => out.push_str(names.month(mo as usize - 1, with_day)),
                Dt::M5 => out.extend(names.months[mo as usize - 1].chars().next()),
                Dt::D1 => out.push_str(&d.to_string()),
                Dt::D2 => out.push_str(&format!("{d:02}")),
                Dt::D3 => out.push_str(names.days_short[wd]),
                Dt::D4 => out.push_str(names.days[wd]),
                Dt::H1 => out.push_str(&h12.to_string()),
                Dt::H2 => out.push_str(&format!("{h12:02}")),
                Dt::Mi1 => out.push_str(&mi.to_string()),
                Dt::Mi2 => out.push_str(&format!("{mi:02}")),
                Dt::S1 => out.push_str(&s.to_string()),
                Dt::S2 => out.push_str(&format!("{s:02}")),
                Dt::Ampm(k) => {
                    let pm = h >= 12;
                    out.push_str(match (k, pm) {
                        (0, false) => "AM",
                        (0, true) => "PM",
                        (1, false) => "am",
                        (1, true) => "pm",
                        (2, false) => "A",
                        (2, true) => "P",
                        (4, false) => "上午",
                        (4, true) => "下午",
                        (_, false) => "a",
                        (_, true) => "p",
                    })
                }
                Dt::EH(n) => out.push_str(&format!("{:0w$}", day * 24 + h, w = *n as usize)),
                Dt::EM(n) => out.push_str(&format!("{:0w$}", (day * 86_400 + secs) / 60, w = *n as usize)),
                Dt::ES(n) => out.push_str(&format!("{:0w$}", day * 86_400 + secs, w = *n as usize)),
                Dt::Sub(n) => {
                    let n = *n as u32;
                    out.push('.');
                    out.push_str(&format!("{:0w$}", sub / 10i64.pow(sub_n - n), w = n as usize));
                }
            },
            Tok::Point => out.push('.'),
            Tok::Comma => out.push(','),
            Tok::Slash => out.push('/'),
            Tok::Percent => out.push('%'),
            Tok::Digit(c) => out.push(*c),
            _ => {}
        }
    }
    Ok(out)
}
