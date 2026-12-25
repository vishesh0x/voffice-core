//! Number formats between OpenDocument data styles (number:number-style and the others) and the format codes that the
//! sheet model keeps ("#,##0.00;[Red]-0"). An OpenDocument style holds the last section of the code; the other sections are
//! styles of their own that a style:map with a condition points to.

use crate::funcs::text::text_format::{color_of, parse_all, text_section, Dt, Section, Tok};
use crate::locale_names;
use crate::xml::{esc, Node};
use std::collections::HashMap;

/// The most digits a format part may ask for. A file can say "min-integer-digits=4000000000";
/// without a cap the pattern alone would take gigabytes of memory.
const MAX_DIGITS: u32 = 30;

/// Every tag that defines a data style.
pub(crate) const TAGS: [&str; 7] = [
    "number:number-style",
    "number:percentage-style",
    "number:currency-style",
    "number:date-style",
    "number:time-style",
    "number:text-style",
    "number:boolean-style",
];

/// The code of a style that shows TRUE and FALSE for numbers.
pub(crate) const BOOLEAN: &str = "\"TRUE\";\"TRUE\";\"FALSE\"";

const COLORS: [(&str, u32); 8] = [
    ("Black", 0x000000),
    ("Blue", 0x0000FF),
    ("Cyan", 0x00FFFF),
    ("Green", 0x00FF00),
    ("Magenta", 0xFF00FF),
    ("Red", 0xFF0000),
    ("White", 0xFFFFFF),
    ("Yellow", 0xFFFF00),
];

// ------------------------------------------------------------------ reading

fn digits(n: &Node, attr: &str) -> Option<u32> {
    n.attr(attr).and_then(|v| v.trim().parse::<u32>().ok()).map(|d| d.min(MAX_DIGITS))
}

/// An attribute of the standard, or the same one under the name that LibreOffice used before it was in the standard.
fn attr<'a>(n: &'a Node, name: &str) -> Option<&'a str> {
    n.attr(&format!("number:{name}")).or_else(|| n.attr(&format!("loext:{name}")))
}

fn long(n: &Node) -> bool {
    n.attr("number:style") == Some("long")
}

fn repeat(c: &str, n: u32) -> String {
    c.repeat(n as usize)
}

/// Literal text of a style as a format code writes it: plain signs bare, everything else quoted.
fn literal(t: &str, kind: &str) -> String {
    let bare = |c: char| {
        matches!(c, ' ' | '-' | '+' | '(' | ')' | ':' | '$' | '\u{20B9}' | '\u{20AC}' | '\u{A3}' | '\u{A5}' | '\u{A0}')
            || (c == '%' && kind == "number:percentage-style")
            || (matches!(c, '/' | '.' | ',') && matches!(kind, "number:date-style" | "number:time-style"))
    };
    let mut out = String::new();
    let mut quoted = false;
    for c in t.chars() {
        if c == '"' {
            if quoted {
                out.push('"');
                quoted = false;
            }
            out.push_str("\\\"");
            continue;
        }
        if bare(c) == quoted {
            out.push('"');
            quoted = !quoted;
        }
        out.push(c);
    }
    if quoted {
        out.push('"');
    }
    out
}

/// Text in which some blanks stand for the width of another character ("_)" in a format code).
fn blanks(n: &Node, kind: &str) -> String {
    let Some(list) = attr(n, "blank-width-char").filter(|l| !l.is_empty()) else { return literal(&n.text, kind) };
    let text: Vec<char> = n.text.chars().collect();
    // The list is "c" or "c12" (the character and the place of its blank), more of them with "_" between.
    let l: Vec<char> = list.chars().collect();
    let mut at: Vec<(usize, char)> = Vec::new();
    let mut i = 0;
    while i < l.len() {
        let c = l[i];
        let place: String = l[i + 1..].iter().take_while(|d| d.is_ascii_digit()).collect();
        at.push((place.parse().unwrap_or(0), c));
        i += 1 + place.len();
        i += usize::from(l.get(i) == Some(&'_'));
    }
    let mut out = String::new();
    let mut run = String::new();
    for (k, &ch) in text.iter().enumerate() {
        match at.iter().find(|a| a.0 == k) {
            Some((_, c)) => {
                out += &literal(&run, kind);
                run.clear();
                out.push('_');
                out.push(*c);
            }
            None => run.push(ch),
        }
    }
    out + &literal(&run, kind)
}

/// The integer places of a number: at least `min` zeros, thousands separators, blanks for `blank` places, and the texts that
/// stand between the digits (place from the right, text).
fn integer_places(min: u32, group: bool, blank: u32, texts: &[(u32, String)]) -> String {
    let least = if group { 4 } else { 1 };
    let inner = texts.iter().map(|t| t.0 + 1).max().unwrap_or(0);
    let n = min.max(least).max(inner);
    let mut out = String::new();
    for place in (0..n).rev() {
        out.push(match place {
            // The blank places are the ones on the left.
            p if p + blank < min => '0',
            p if p < min => '?',
            _ => '#',
        });
        for (_, t) in texts.iter().filter(|t| t.0 == place) {
            out += t;
        }
        if group && place > 0 && place % 3 == 0 {
            out.push(',');
        }
    }
    out
}

fn number(n: &Node, kind: &str) -> String {
    let places = digits(n, "number:decimal-places");
    let group = n.attr("number:grouping") == Some("true");
    let min_int = digits(n, "number:min-integer-digits").unwrap_or(1);
    let texts: Vec<(u32, String)> = n
        .children
        .iter()
        .filter(|c| c.name == "number:embedded-text")
        .filter_map(|c| Some((c.attr("number:position")?.trim().parse::<u32>().ok()?.min(MAX_DIGITS), literal(&c.text, kind))))
        .collect();
    if places.is_none() && !group && texts.is_empty() {
        return "General".to_string();
    }
    let blank = attr(n, "max-blank-integer-digits").and_then(|v| v.parse::<u32>().ok()).unwrap_or(0).min(min_int);
    let mut out = integer_places(min_int, group, blank, &texts);
    let places = places.unwrap_or(0);
    if places > 0 {
        let replace = n.attr("number:decimal-replacement");
        let least = attr(n, "min-decimal-places").and_then(|v| v.parse::<u32>().ok()).unwrap_or(if replace == Some("") { 0 } else { places }).min(places);
        out.push('.');
        out += &repeat("0", least);
        out += &repeat(if replace == Some(" ") { "?" } else { "#" }, places - least);
    }
    // A display factor of 1000 is one comma after the digits.
    let factor: f64 = n.attr("number:display-factor").and_then(|v| v.trim().parse().ok()).unwrap_or(1.0);
    if factor >= 1000.0 && factor.is_finite() {
        out += &repeat(",", ((factor.log10() / 3.0).round() as u32).min(5));
    }
    out
}

fn scientific(n: &Node) -> String {
    let places = digits(n, "number:decimal-places").unwrap_or(2);
    let least = attr(n, "min-decimal-places").and_then(|v| v.parse::<u32>().ok()).unwrap_or(places).min(places);
    let min_int = digits(n, "number:min-integer-digits").unwrap_or(1);
    let step = attr(n, "exponent-interval").and_then(|v| v.parse::<u32>().ok()).unwrap_or(1).min(MAX_DIGITS);
    let exp = digits(n, "number:min-exponent-digits").unwrap_or(2).max(1);
    let mut out = repeat("#", step.saturating_sub(min_int)) + &repeat("0", min_int);
    if places > 0 {
        out.push('.');
        out += &repeat("0", least);
        out += &repeat("#", places - least);
    }
    out + if attr(n, "forced-exponent-sign") == Some("false") { "E-" } else { "E+" } + &repeat("0", exp)
}

fn fraction(n: &Node, kind: &str) -> String {
    let part = |min: u32, max: u32, zeros: u32| {
        let zeros = zeros.min(min);
        repeat("#", max.saturating_sub(min)) + &repeat("?", min - zeros) + &repeat("0", zeros)
    };
    let more = |name: &str| attr(n, name).and_then(|v| v.trim().parse::<u32>().ok()).unwrap_or(0).min(MAX_DIGITS);
    let mut out = String::new();
    if let Some(int) = digits(n, "number:min-integer-digits") {
        out += &integer_places(int, n.attr("number:grouping") == Some("true"), more("max-blank-integer-digits").min(int), &[]);
        out += &match attr(n, "integer-fraction-delimiter") {
            Some(d) if !d.is_empty() => literal(d, kind),
            _ => " ".to_string(),
        };
    }
    let num = digits(n, "number:min-numerator-digits").unwrap_or(1);
    let num_max = more("max-numerator-digits").max(num).max(1);
    out += &part(num, num_max, more("zeros-numerator-digits"));
    out.push('/');
    match n.attr("number:denominator-value").and_then(|d| d.trim().parse::<u64>().ok()).filter(|d| *d > 0) {
        Some(d) => out += &d.to_string(),
        None => {
            let den = digits(n, "number:min-denominator-digits").unwrap_or(1);
            let largest = attr(n, "max-denominator-value").map_or(0, |v| v.trim().len() as u32).min(7);
            out += &part(den, den.max(largest).max(1), more("zeros-denominator-digits"));
        }
    }
    out
}

/// "[Red]" or "[Color10]" for the text colour of a style.
fn color_code(def: &Node) -> String {
    let Some(rgb) = def
        .child("style:text-properties")
        .and_then(|t| t.attr("fo:color"))
        .and_then(|c| u32::from_str_radix(c.trim().strip_prefix('#')?, 16).ok())
    else {
        return String::new();
    };
    color_name(rgb)
}

fn color_name(rgb: u32) -> String {
    if let Some((name, _)) = COLORS.iter().find(|c| c.1 == rgb) {
        return format!("[{name}]");
    }
    // The nearest colour of Excel's palette.
    let part = |c: u32, k: u32| ((c >> k) & 255) as i64;
    let far = |c: u32| [0, 8, 16].iter().map(|k| (part(c, *k) - part(rgb, *k)).pow(2)).sum::<i64>();
    let best = (1..=56).filter_map(|n| Some((far(color_of(&format!("Color{n}"))?), n))).min().map_or(1, |b| b.1);
    format!("[Color{best}]")
}

/// One style without its maps: a section of a format code.
fn section(def: &Node) -> String {
    let kind = def.name.as_str();
    if kind == "number:boolean-style" {
        return "General".into();
    }
    // Time that goes on after 24 hours: the first part of the time has brackets.
    let mut elapsed = def.attr("number:truncate-on-overflow") == Some("false");
    let mut time = |code: &str| {
        if std::mem::take(&mut elapsed) { format!("[{code}]") } else { code.to_string() }
    };
    let calendar = def.children.iter().find_map(|c| c.attr("number:calendar"));
    let gengou = calendar == Some("gengou");
    let mut names = false;
    let mut out = String::new();
    for c in &def.children {
        match c.name.as_str() {
            // Voffice once wrote these format signs as plain text.
            "number:text" if matches!(c.text.as_str(), "_($* " | "_)") => out += &c.text,
            "number:text" | "loext:text" => out += &blanks(c, kind),
            "number:fill-character" | "loext:fill-character" => {
                if let Some(x) = c.text.chars().next() {
                    out.push('*');
                    out.push(x);
                }
            }
            "number:currency-symbol" => out += &currency(c),
            "number:number" => out += &number(c, kind),
            "number:scientific-number" => out += &scientific(c),
            "number:fraction" => out += &fraction(c, kind),
            "number:era" => out += if long(c) { "ggg" } else { "g" },
            "number:year" if gengou || calendar == Some("ROC") => out += if long(c) { "ee" } else { "e" },
            "number:year" => out += if long(c) { "yyyy" } else { "yy" },
            "number:month" if c.attr("number:textual") == Some("true") => {
                names = true;
                out += if long(c) { "mmmm" } else { "mmm" };
            }
            "number:month" => out += if long(c) { "mm" } else { "m" },
            "number:day" => out += if long(c) { "dd" } else { "d" },
            "number:day-of-week" => {
                names = true;
                out += if long(c) { "dddd" } else { "ddd" };
            }
            "number:week-of-year" => out += "WW",
            "number:quarter" => out += if long(c) { "QQ" } else { "Q" },
            "number:hours" => out += &time(if long(c) { "hh" } else { "h" }),
            "number:minutes" => out += &time(if long(c) { "mm" } else { "m" }),
            "number:seconds" => {
                out += &time(if long(c) { "ss" } else { "s" });
                let places = digits(c, "number:decimal-places").unwrap_or(0).min(6);
                if places > 0 {
                    out.push('.');
                    out += &repeat("0", places);
                }
            }
            "number:am-pm" => out += "AM/PM",
            "number:boolean" => out += "General",
            "number:text-content" => out.push('@'),
            _ => {}
        }
    }
    // The language of the month and day names, and a calendar other than ours.
    let id = locale_names::lcid(def.attr("number:language").unwrap_or(""), def.attr("number:country").unwrap_or(""));
    let id = match calendar {
        Some("buddhist") => 0x0107_0000 | if id == 0 { 0x41E } else { id },
        Some("gengou") => 0x411,
        Some("ROC") => 0x404,
        _ if names && id & 0x3FF != 9 => id,
        _ => 0,
    };
    if id != 0 {
        out = format!("[$-{id:X}]{out}");
    }
    color_code(def) + &out
}

fn currency(c: &Node) -> String {
    let id = locale_names::lcid(c.attr("number:language").unwrap_or(""), c.attr("number:country").unwrap_or(""));
    let sym = c.text.trim();
    let sym = match (sym, id) {
        // No symbol: the one of the country.
        ("", 0x4009 | 0x439..=0x44E) => "\u{20B9}",
        ("", 0x809) => "\u{A3}",
        ("", 0x411 | 0x804) => "\u{A5}",
        ("", 0x407 | 0x40C | 0x410 | 0xC0A | 0x413 | 0x816 | 0xC07 | 0x1809 | 0x40B) => "\u{20AC}",
        ("", _) => "$",
        (s, _) => s,
    };
    // The usual sign in its own country needs no language.
    let plain = matches!((sym, id), ("$" | "\u{20B9}" | "\u{20AC}" | "\u{A3}" | "\u{A5}", 0) | ("$", 0x409) | ("\u{20B9}", 0x4009 | 0x439));
    match id {
        _ if plain => sym.to_string(),
        0 => format!("[${sym}]"),
        id => format!("[${sym}-{id:X}]"),
    }
}

/// The condition of a style:map ("value()>=0") as (operator, number).
fn condition(map: &Node) -> Option<(String, f64)> {
    let c: String = map.attr("style:condition")?.chars().filter(|c| !c.is_whitespace()).collect();
    let rest = c.strip_prefix("value()")?;
    let n = rest.chars().take_while(|c| matches!(c, '<' | '>' | '=' | '!')).count();
    let op = match &rest[..n] {
        "!=" => "<>",
        "" => return None,
        op => op,
    };
    Some((op.to_string(), rest[n..].parse().ok()?))
}

/// The format code of a data style, with its maps.
pub(crate) fn code_of(def: &Node, all: &HashMap<String, &Node>) -> String {
    // Our own custom styles carry the exact format code as their display name (see `style_xml`).
    if let (Some(name), Some(display)) = (def.attr("style:name"), def.attr("style:display-name")) {
        if (name.starts_with("NC") || name == "N14") && !display.is_empty() {
            return display.to_string();
        }
    }
    if def.name == "number:boolean-style" {
        return BOOLEAN.into();
    }
    // Voffice once wrote "number:map" in place of "style:map".
    let maps: Vec<(String, f64, String)> = def
        .children
        .iter()
        .filter(|c| matches!(c.name.as_str(), "style:map" | "number:map"))
        .filter_map(|m| {
            let (op, v) = condition(m)?;
            Some((op, v, section(all.get(m.attr("style:apply-style-name")?)?)))
        })
        .take(3)
        .collect();
    let base = section(def);
    let is = |k: usize, op: &str, v: f64| maps.get(k).is_some_and(|m| m.0 == op && m.1 == v);
    let any = |k: usize| maps.get(k).is_some_and(|m| m.0 == "<=" && m.1 > 1e300);
    if maps.is_empty() {
        return base;
    }
    let text = def.name == "number:text-style" || maps.len() == 3;
    // The conditions that a code has without words for them.
    let usual = match (maps.len(), text) {
        (1, false) if is(0, "<", 0.0) => return format!("{base};{}", maps[0].2),
        (1, false) => is(0, ">=", 0.0),
        (1, true) => any(0) || is(0, ">=", 0.0),
        (2, false) | (3, true) => is(0, ">", 0.0) && is(1, "<", 0.0),
        (2, true) => is(0, ">=", 0.0) && (is(1, "<", 0.0) || any(1)),
        _ => false,
    };
    let last_number = maps.len() - 1;
    let mut out = String::new();
    for (k, (op, v, body)) in maps.iter().enumerate() {
        // In a format with a section for text, the last number section takes all the other numbers.
        if !usual && !(text && k == last_number && k > 0) {
            out += &format!("[{op}{}]", crate::numfmt::fmt_full(*v));
        }
        out += body;
        out.push(';');
    }
    out + &base
}

// ------------------------------------------------------------------ writing

fn style_attr(is_long: bool) -> &'static str {
    if is_long { " number:style=\"long\"" } else { "" }
}

fn language_attrs(lcid: u32) -> String {
    locale_names::language(lcid).map_or(String::new(), |(l, c)| format!(" number:language=\"{l}\" number:country=\"{c}\""))
}

/// The digits of a number section, gathered from its placeholders.
fn number_xml(toks: &[Tok]) -> String {
    let is_digit = |t: &Tok| matches!(t, Tok::Digit(_));
    let point = toks.iter().position(|t| *t == Tok::Point);
    let int = &toks[..point.unwrap_or(toks.len())];
    let frac = point.map_or(&[][..], |p| &toks[p + 1..]);
    let count = |s: &[Tok], c: char| s.iter().filter(|t| **t == Tok::Digit(c)).count();
    let int_digits = int.iter().filter(|t| is_digit(t)).count();
    let blank = count(int, '?');
    let min = count(int, '0') + blank;
    let last = int.iter().rposition(is_digit).unwrap_or(0);
    let group = int[..last].contains(&Tok::Comma) && int.iter().position(is_digit).is_some_and(|f| int[f..last].contains(&Tok::Comma));
    let scale = int.iter().skip(last).chain(frac.iter()).filter(|t| **t == Tok::Comma).count();
    let places = frac.iter().filter(|t| is_digit(t)).count();
    let least = count(frac, '0');
    let mut texts = String::new();
    let mut seen = 0;
    for t in int {
        match t {
            Tok::Digit(_) => seen += 1,
            Tok::Lit(l) if seen > 0 && seen < int_digits => {
                texts += &format!("<number:embedded-text number:position=\"{}\">{}</number:embedded-text>", int_digits - seen, esc(l));
            }
            _ => {}
        }
    }
    let attrs = format!(
        "number:decimal-places=\"{places}\" number:min-decimal-places=\"{least}\"{}{} number:min-integer-digits=\"{min}\"{}{}",
        if frac.contains(&Tok::Digit('?')) { " number:decimal-replacement=\" \"" } else { "" },
        if blank > 0 { format!(" loext:max-blank-integer-digits=\"{blank}\"") } else { String::new() },
        if group { " number:grouping=\"true\"" } else { "" },
        if scale > 0 { format!(" number:display-factor=\"1{}\"", "000".repeat(scale)) } else { String::new() },
    );
    if texts.is_empty() { format!("<number:number {attrs}/>") } else { format!("<number:number {attrs}>{texts}</number:number>") }
}

fn scientific_xml(mant: &[Tok], plus: bool, exp: usize) -> String {
    let point = mant.iter().position(|t| *t == Tok::Point).unwrap_or(mant.len());
    let int = mant[..point].iter().filter(|t| matches!(t, Tok::Digit(_))).count();
    let min = mant[..point].iter().filter(|t| **t == Tok::Digit('0')).count().max(1);
    let places = mant[point..].iter().filter(|t| matches!(t, Tok::Digit(_))).count();
    let least = mant[point..].iter().filter(|t| **t == Tok::Digit('0')).count();
    format!(
        "<number:scientific-number number:decimal-places=\"{places}\" number:min-decimal-places=\"{least}\" number:min-integer-digits=\"{min}\" number:min-exponent-digits=\"{}\" number:exponent-interval=\"{}\" number:forced-exponent-sign=\"{plus}\"/>",
        exp.max(1),
        int.max(1),
    )
}

/// Elements of one section, and the kind of style that it needs.
fn section_xml(sec: &Section) -> (&'static str, String) {
    let toks = &sec.toks;
    let has = |f: &dyn Fn(&Dt) -> bool| toks.iter().any(|t| matches!(t, Tok::Date(d) if f(d)));
    let clock = |d: &Dt| matches!(d, Dt::H1 | Dt::H2 | Dt::Mi1 | Dt::Mi2 | Dt::S1 | Dt::S2 | Dt::Ampm(_) | Dt::EH(_) | Dt::EM(_) | Dt::ES(_) | Dt::Sub(_));
    let is_date = has(&|_| true);
    let sign = |l: &str| l.contains(['$', '\u{20B9}', '\u{20AC}', '\u{A3}', '\u{A5}']);
    let money = toks.iter().any(|t| matches!(t, Tok::Symbol(..)) || matches!(t, Tok::Lit(l) if sign(l)));
    let kind = if is_date {
        if has(&|d| !clock(d)) { "date" } else { "time" }
    } else if toks.contains(&Tok::At) {
        "text"
    } else if toks.contains(&Tok::Percent) {
        "percentage"
    } else if money && toks.iter().any(|t| matches!(t, Tok::Digit(_))) {
        "currency"
    } else {
        "number"
    };
    let calendar = match (sec.lcid >> 16 & 0xFF, sec.lcid & 0xFFFF) {
        _ if has(&|d| matches!(d, Dt::B2 | Dt::B4)) => " number:calendar=\"buddhist\"",
        (7, _) => " number:calendar=\"buddhist\"",
        (_, 0x411) if has(&|d| matches!(d, Dt::Era(_) | Dt::EraYear(_))) => " number:calendar=\"gengou\"",
        (_, 0x404) if has(&|d| matches!(d, Dt::Era(_) | Dt::EraYear(_))) => " number:calendar=\"ROC\"",
        _ => "",
    };
    let mut out = String::new();
    let mut text = String::new();
    let flush = |out: &mut String, text: &mut String| {
        if !text.is_empty() {
            *out += &format!("<number:text>{}</number:text>", esc(text));
        }
        text.clear();
    };
    let first = toks.iter().position(|t| matches!(t, Tok::Digit(_)));
    let last = toks.iter().rposition(|t| matches!(t, Tok::Digit(_)));
    let mut symbol_done = false;
    let mut i = 0;
    while i < toks.len() {
        let t = &toks[i];
        // The digits, from the first to the last one, are one element.
        if let (false, Some(a), Some(mut b)) = (is_date, first, last) {
            if i == a || (*t == Tok::Point && i + 1 == a) {
                flush(&mut out, &mut text);
                while toks.get(b + 1).is_some_and(|t| matches!(t, Tok::Comma | Tok::Point)) {
                    b += 1;
                }
                let run = &toks[i..=b];
                if let Some(e) = run.iter().position(|t| matches!(t, Tok::Exp(_))) {
                    out += &scientific_xml(&run[..e], run[e] == Tok::Exp(true), run.len() - e - 1);
                } else if let Some((xml, used)) = fraction_xml(&toks[i..]) {
                    out += &xml;
                    // The rest of a literal that starts with the denominator ("8 in").
                    text += used.1;
                    i += used.0;
                    continue;
                } else {
                    out += &number_xml(run);
                }
                i = b + 1;
                continue;
            }
        }
        let el = match t {
            Tok::Lit(l) if kind == "currency" && !symbol_done && sign(l) => {
                let at = l.find(['$', '\u{20B9}', '\u{20AC}', '\u{A3}', '\u{A5}']).unwrap_or(0);
                let size = l[at..].chars().next().map_or(1, char::len_utf8);
                text += &l[..at];
                flush(&mut out, &mut text);
                out += &format!("<number:currency-symbol>{}</number:currency-symbol>", &l[at..at + size]);
                text += &l[at + size..];
                symbol_done = true;
                i += 1;
                continue;
            }
            Tok::Symbol(s, id) if kind == "currency" && !symbol_done => {
                symbol_done = true;
                format!("<number:currency-symbol{}>{}</number:currency-symbol>", language_attrs(*id), esc(s))
            }
            Tok::Lit(l) | Tok::Symbol(l, _) => {
                text += l;
                i += 1;
                continue;
            }
            // A plain blank: LibreOffice 24.2 shows "_)" for the attribute that it writes itself (loext:blank-width-char).
            Tok::Blank(_) => {
                text.push(' ');
                i += 1;
                continue;
            }
            Tok::Percent | Tok::Slash | Tok::Point | Tok::Comma | Tok::Exp(_) => {
                text.push_str(match t {
                    Tok::Percent => "%",
                    Tok::Slash => "/",
                    Tok::Point => ".",
                    Tok::Comma => ",",
                    _ => "E",
                });
                i += 1;
                continue;
            }
            Tok::Digit(c) => {
                text.push(*c);
                i += 1;
                continue;
            }
            Tok::Fill(c) => format!("<number:fill-character>{}</number:fill-character>", esc(&c.to_string())),
            Tok::At => "<number:text-content/>".into(),
            Tok::General => "<number:number number:min-integer-digits=\"1\"/>".into(),
            Tok::Date(d) => match d {
                Dt::Y2 | Dt::B2 => format!("<number:year{calendar}/>"),
                Dt::Y4 | Dt::B4 => format!("<number:year{calendar} number:style=\"long\"/>"),
                Dt::Era(n) => format!("<number:era{calendar}{}/>", style_attr(*n > 1)),
                Dt::EraYear(n) => format!("<number:year{calendar}{}/>", style_attr(*n > 1)),
                Dt::M1 | Dt::M2 => format!("<number:month{calendar}{}/>", style_attr(*d == Dt::M2)),
                Dt::M3 | Dt::M4 | Dt::M5 => format!("<number:month{calendar} number:textual=\"true\"{}/>", style_attr(*d == Dt::M4)),
                Dt::D1 | Dt::D2 => format!("<number:day{calendar}{}/>", style_attr(*d == Dt::D2)),
                Dt::D3 | Dt::D4 => format!("<number:day-of-week{calendar}{}/>", style_attr(*d == Dt::D4)),
                Dt::Quarter(n) => format!("<number:quarter{}/>", style_attr(*n > 1)),
                Dt::Week => "<number:week-of-year/>".into(),
                Dt::H1 | Dt::H2 => format!("<number:hours{}/>", style_attr(*d == Dt::H2)),
                Dt::EH(n) => format!("<number:hours{}/>", style_attr(*n > 1)),
                Dt::Mi1 | Dt::Mi2 => format!("<number:minutes{}/>", style_attr(*d == Dt::Mi2)),
                Dt::EM(n) => format!("<number:minutes{}/>", style_attr(*n > 1)),
                Dt::S1 | Dt::S2 | Dt::ES(_) => {
                    let places = match toks.get(i + 1) {
                        Some(Tok::Date(Dt::Sub(n))) => format!(" number:decimal-places=\"{n}\""),
                        _ => String::new(),
                    };
                    format!("<number:seconds{}{places}/>", style_attr(matches!(d, Dt::S2 | Dt::ES(2..))))
                }
                Dt::Sub(_) => String::new(),
                Dt::Ampm(_) => "<number:am-pm/>".into(),
            },
        };
        if !el.is_empty() {
            flush(&mut out, &mut text);
            out += &el;
        }
        i += 1;
    }
    flush(&mut out, &mut text);
    (kind, out)
}

/// A fraction that starts at the first digit place: its element, how many tokens it takes and the text left of the last one.
fn fraction_xml(toks: &[Tok]) -> Option<(String, (usize, &str))> {
    let slash = toks.iter().position(|t| *t == Tok::Slash)?;
    let digit = |t: &Tok| matches!(t, Tok::Digit(_));
    let start = slash - toks[..slash].iter().rev().take_while(|t| digit(t)).count();
    if start == slash {
        return None;
    }
    let of = |s: &[Tok], c: char| s.iter().filter(|t| **t == Tok::Digit(c)).count();
    let least = |s: &[Tok]| s.len() - of(s, '#');
    let num = &toks[start..slash];
    let mut attrs = String::new();
    if start > 0 {
        let whole = &toks[..start];
        let between: String = whole.iter().rev().map_while(|t| if let Tok::Lit(l) = t { Some(l.as_str()) } else { None }).collect();
        let blank = of(whole, '?');
        attrs += &format!(" number:min-integer-digits=\"{}\"", of(whole, '0') + blank);
        if blank > 0 {
            attrs += &format!(" loext:max-blank-integer-digits=\"{blank}\"");
        }
        if whole.contains(&Tok::Comma) {
            attrs += " number:grouping=\"true\"";
        }
        if between != " " {
            attrs += &format!(" loext:integer-fraction-delimiter=\"{}\"", esc(&between));
        }
    }
    attrs += &format!(" number:min-numerator-digits=\"{}\" loext:max-numerator-digits=\"{}\"", least(num), num.len());
    if of(num, '0') > 0 {
        attrs += &format!(" loext:zeros-numerator-digits=\"{}\"", of(num, '0'));
    }
    let den = &toks[slash + 1..];
    let n = den.iter().take_while(|t| digit(t)).count();
    let used = if n > 0 {
        attrs += &format!(" number:min-denominator-digits=\"{}\" number:max-denominator-value=\"{}\"", least(&den[..n]), "9".repeat(n));
        if of(&den[..n], '0') > 0 {
            attrs += &format!(" loext:zeros-denominator-digits=\"{}\"", of(&den[..n], '0'));
        }
        (slash + 1 + n, "")
    } else {
        let Some(Tok::Lit(l)) = den.first() else { return None };
        let size = l.len() - l.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        let value: u64 = l[..size].parse().ok()?;
        // "0" after the digits is a digit place for the format ("/10"): it belongs to the denominator.
        let zeros = den[1..].iter().take_while(|t| **t == Tok::Digit('0')).count() * usize::from(size == l.len());
        attrs += &format!(" number:denominator-value=\"{value}{}\"", "0".repeat(zeros));
        (slash + 2 + zeros, &l[size..])
    };
    Some((format!("<number:fraction{attrs}/>"), used))
}

/// A custom format code as OpenDocument data styles: `name`, and `nameP0`... for the sections before the last. The exact
/// code is the display name of the style, so Voffice reads it back as it was.
pub(crate) fn style_xml(name: &str, code: &str) -> String {
    data_styles(name, code, &format!(" style:display-name=\"{}\"", esc(code)))
}

/// One of the model's own format codes (1..=15) as data styles.
pub(crate) fn built_in_xml(num: u8) -> String {
    let code = crate::numfmt::code_text(num).unwrap_or("General");
    // The blanks of the accounting format are only in its code.
    let attrs = if num == 14 { format!(" style:display-name=\"{}\"", esc(code)) } else { String::new() };
    data_styles(&format!("N{num}"), code, &attrs)
}

fn data_styles(name: &str, code: &str, attrs: &str) -> String {
    let mut secs = parse_all(code);
    secs.truncate(4);
    let text = text_section(&secs);
    let numbers = text.unwrap_or(secs.len());
    let last = secs.len() - 1;
    let mut out = String::new();
    let mut maps = String::new();
    for (k, sec) in secs.iter().enumerate().take(last) {
        let (op, v) = match (&sec.cond, k, numbers) {
            (Some((op, v)), _, _) => (op.as_str(), crate::numfmt::fmt_full(*v)),
            (None, 0, 1) => ("<=", "1.7976931348623157E+308".into()),
            (None, 0, 2) => (">=", "0".into()),
            (None, 0, _) => (">", "0".into()),
            (None, 1, _) => ("<", "0".into()),
            _ => ("=", "0".into()),
        };
        let op = match op {
            "<>" => "!=",
            "=<" => "<=",
            "=>" => ">=",
            op => op,
        };
        maps += &format!("<style:map style:condition=\"value(){}{v}\" style:apply-style-name=\"{name}P{k}\"/>", esc(op));
        out += &one_style(&format!("{name}P{k}"), " style:volatile=\"true\"", sec, "");
    }
    out + &one_style(name, attrs, &secs[last], &maps)
}

fn one_style(name: &str, attrs: &str, sec: &Section, maps: &str) -> String {
    let (kind, mut body) = section_xml(sec);
    // An empty section shows nothing; as the 4th one it is for text.
    let kind = if body.is_empty() && maps.matches("<style:map ").count() == 3 { "text" } else { kind };
    if body.is_empty() {
        body = "<number:text/>".into();
    }
    let color = sec.color.map_or(String::new(), |c| format!("<style:text-properties fo:color=\"#{c:06x}\"/>"));
    let language = if kind == "date" && sec.lcid != 0 { language_attrs(sec.lcid) } else { String::new() };
    let elapsed = if sec.toks.iter().any(|t| matches!(t, Tok::Date(Dt::EH(_) | Dt::EM(_) | Dt::ES(_)))) { " number:truncate-on-overflow=\"false\"" } else { "" };
    format!("<number:{kind}-style style:name=\"{name}\"{attrs}{language}{elapsed}>{color}{body}{maps}</number:{kind}-style>")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Writes a code as styles, takes the exact code away and reads the styles as another program's.
    fn again(code: &str) -> String {
        let xml = format!("<r>{}</r>", data_styles("N7", code, ""));
        let root = crate::xml::parse(xml.as_bytes()).unwrap();
        let mut all = HashMap::new();
        for tag in TAGS {
            for d in root.all(tag) {
                all.insert(d.attr("style:name").unwrap().to_string(), d);
            }
        }
        code_of(all["N7"], &all)
    }

    #[test]
    fn libreoffice_blanks_with_the_width_of_a_sign() {
        let xml = "<r><number:number-style style:name=\"N1\"><number:text loext:blank-width-char=\"(\"> </number:text><number:fill-character> </number:fill-character>\
<number:text loext:blank-width-char=\")1\">- </number:text></number:number-style></r>";
        let root = crate::xml::parse(xml.as_bytes()).unwrap();
        assert_eq!(code_of(root.all("number:number-style")[0], &HashMap::new()), "_(* -_)");
    }

    #[test]
    fn codes_come_back_from_the_styles_alone() {
        for code in [
            "0.00", "#,##0", "#,##0.00;[Red]-#,##0.00", "0;@", "0;-0;@", "0;-0;0;@", "[>=1000]0.0,\"K\";0", "[Red]0;[Color10]-0;0", "@\" kg\"", "General\" kg\"",
"[h]:mm:ss", "[mm]:ss.00", "# ?/8", "# ??/??", "?/?", "##0.0E+0", "0.00E-00", "0.0,,", "00-00",
            "(000) 000-0000", "[$€-407] #,##0.00", "#,##0.00 [$zł-415]", "[$-407]dddd, d. mmmm yyyy", "[$-107041E]d/m/yyyy", "[$-411]ggge\"年\"m\"月\"d\"日\"",
            "??00", "0.0??", "0.0##", "#,##0 ?/?", "000 ??/??", "#,###", "0000", "0,000", "[<0]\"neg\";[>5]\"pos\";0", "0.0%", "0.0\" %\"", "h:mm AM/PM", "\"Q\"0", "[=1]\"one\";[=2]\"two\";0",
            "yyyy\"y\" m\"m\"", "mm:ss.0", "\"a\"\\\"\"b\"0", "[$USD] 0", "0*-", "???", "Q yyyy", "QQ", "WW", "$#,##0.00", "#.00", "# ?/10", "yyyy-mm-dd hh:mm:ss",
        ] {
            // Quotes may stand in other places.
            let got = again(code);
            assert_eq!(format!("{:?}", parse_all(&got)), format!("{:?}", parse_all(code)), "{code} came back as {got}");
        }
        // A blank section stays blank, and the date of Windows' own long form keeps its parts.
        assert_eq!(again(";;;"), ";;;");
        assert_eq!(again("0;;"), "0;;");
        assert_eq!(again("[$-F800]dddd, mmmm dd, yyyy"), "dddd, mmmm dd, yyyy");
    }
}
