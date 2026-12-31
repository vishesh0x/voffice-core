//! Two old text formats of sheets: SYLK (.slk) and DIF (.dif).

use std::collections::HashMap;

use crate::sheet::{Border, CellFmt, Sheet, text_raw};

const MAX_ROWS: u32 = 1_048_576;
const MAX_COLS: u32 = 16_384;

/// The sheet of a file that is SYLK or DIF.
pub(crate) fn read(bytes: &[u8]) -> Option<Sheet> {
    if bytes.starts_with(b"ID;") {
        return Some(sylk(bytes));
    }
    // Old Mac files end their lines with CR alone.
    let head = &bytes[..bytes.len().min(64)];
    if head.len() > 6 && head[..5].eq_ignore_ascii_case(b"TABLE") && (head[5] == b'\n' || head[5] == b'\r') && head[6..].iter().find(|c| !c.is_ascii_whitespace()) == Some(&b'0') {
        return dif(&ends(crate::office_logic::decode_text(bytes)));
    }
    None
}

fn ends(t: String) -> String {
    if t.contains('\r') { t.replace("\r\n", "\n").replace('\r', "\n") } else { t }
}

// ------------------------------------------------------------------ SYLK

/// The parts of a line, between ";". Two of them are one that belongs to the text.
fn fields(line: &str) -> Vec<String> {
    let mut out = vec![String::new()];
    let mut it = line.chars().peekable();
    while let Some(c) = it.next() {
        if c == '\u{1B}' && it.peek() == Some(&';') {
            it.next();
            if let Some(l) = out.last_mut() {
                l.push(';');
            }
        } else if c == ';' {
            if it.peek() == Some(&';') {
                it.next();
                if let Some(l) = out.last_mut() {
                    l.push(';');
                }
            } else if out.last().is_some_and(|l| l.starts_with("K\"") && (l.len() == 2 || !l.ends_with('"'))) && it.clone().any(|c| c == '"') {
                // A sign that stands in quotes.
                if let Some(l) = out.last_mut() {
                    l.push(';');
                }
            } else {
                out.push(String::new());
            }
        } else if let Some(l) = out.last_mut() {
            l.push(c);
        }
    }
    out
}

/// Letters with an accent in old files: ESC N, a sign and a letter; and any byte as ESC with two digits of 16.
fn letters(t: &str) -> String {
    if !t.contains('\u{1B}') {
        return t.to_string();
    }
    let ch: Vec<char> = t.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < ch.len() {
        if ch[i] != '\u{1B}' {
            out.push(ch[i]);
            i += 1;
            continue;
        }
        let rest = &ch[i + 1..];
        if let ['N', a, b, ..] = rest {
            let mark = match a {
                'A' => Some('\u{300}'),
                'B' => Some('\u{301}'),
                'C' => Some('\u{302}'),
                'D' => Some('\u{303}'),
                'H' => Some('\u{308}'),
                'J' => Some('\u{30A}'),
                'K' => Some('\u{327}'),
                _ => None,
            };
            if let Some(m) = mark {
                out.push(joined(*b, m));
                i += 4;
                continue;
            }
        }
        if let ['N', a, ..] = rest {
            let single = match a {
                'a' => 'Æ',
                'q' => 'æ',
                'i' => 'Ø',
                'y' => 'ø',
                '{' => 'ß',
                '#' => '£',
                '\'' => '§',
                '0' => '°',
                _ => '\0',
            };
            if single != '\0' {
                out.push(single);
                i += 3;
                continue;
            }
        }
        // ESC and two letters: the high part from 0x20, the low part from 0x30.
        if let [a, b, ..] = rest {
            let (h, l) = ((*a as u32).wrapping_sub(0x20), (*b as u32).wrapping_sub(0x30));
            if h < 16 && l < 16 {
                out.push(crate::office_logic::cp1252((h * 16 + l) as u8));
                i += 3;
                continue;
            }
        }
        i += 1;
    }
    out
}

/// A letter with a sign over or under it, as one letter.
fn joined(c: char, mark: char) -> char {
    const ALL: &str = "ÀàÈèÌìÒòÙùÁáÉéÍíÓóÚúÝýÂâÊêÎîÔôÛûÃãÑñÕõÄäËëÏïÖöÜüÿÅåÇç";
    const BASE: &str = "AaEeIiOoUuAaEeIiOoUuYyAaEeIiOoUuAaNnOoAaEeIiOoUuyAaCc";
    const MARKS: &str = "\u{300}\u{300}\u{300}\u{300}\u{300}\u{300}\u{300}\u{300}\u{300}\u{300}\u{301}\u{301}\u{301}\u{301}\u{301}\u{301}\u{301}\u{301}\u{301}\u{301}\u{301}\u{301}\u{302}\u{302}\u{302}\u{302}\u{302}\u{302}\u{302}\u{302}\u{302}\u{302}\u{303}\u{303}\u{303}\u{303}\u{303}\u{303}\u{308}\u{308}\u{308}\u{308}\u{308}\u{308}\u{308}\u{308}\u{308}\u{308}\u{308}\u{30A}\u{30A}\u{327}\u{327}";
    ALL.chars().zip(BASE.chars().zip(MARKS.chars())).find(|(_, (b, m))| *b == c && *m == mark).map_or(c, |x| x.0)
}

/// The place in a formula from the cell (r, c): R1C1 to A1.
fn formula(e: &str, r: u32, c: u32) -> Option<String> {
    crate::spreadsheetml::r1c1_to_a1(&format!("={e}"), r, c)
}

fn sylk(bytes: &[u8]) -> Sheet {
    let text = if bytes.iter().any(|b| *b >= 0x80) && std::str::from_utf8(bytes).is_err() { bytes.iter().map(|b| crate::office_logic::cp1252(*b)).collect() } else { crate::office_logic::decode_text(bytes) };
    let text = ends(text);
    let mut sh = Sheet::new();
    // Rows and columns count from 1; a line without them goes on with the last ones.
    let (mut r, mut c) = (1u32, 1u32);
    let mut formats: Vec<String> = Vec::new();
    let mut fonts: Vec<CellFmt> = Vec::new();
    // Formulas that other cells take: by their cell.
    let mut shared: HashMap<(u32, u32), String> = HashMap::new();
    let mut usual: Option<String> = None;
    for line in text.lines().take(20_000_000) {
        let f = fields(line);
        match f[0].as_str() {
            "P" => {
                let mut font = CellFmt::default();
                let mut is_font = false;
                for x in &f[1..] {
                    match x.chars().next() {
                        Some('P') => formats.push(letters(&x[1..])),
                        Some('F' | 'E') => is_font = true,
                        Some('S') => {
                            font.bold |= x[1..].contains('B');
                            font.italic |= x[1..].contains('I');
                            font.underline |= x[1..].contains('U');
                        }
                        Some('M') => font.size = x[1..].parse::<u32>().ok().map_or(0, |m| (m / 10).min(800) as u16),
                        _ => {}
                    }
                }
                if is_font {
                    fonts.push(font);
                }
            }
            "C" => {
                let (mut value, mut expr, mut take) = (None, None, None);
                let (mut from_r, mut from_c, mut matrix) = (None, None, false);
                for x in &f[1..] {
                    let Some(k) = x.chars().next().filter(char::is_ascii) else { continue };
                    let v = &x[1..];
                    let n = || v.trim().parse::<u32>().ok().filter(|n| *n >= 1);
                    match k {
                        'Y' => r = n().unwrap_or(r),
                        'X' => c = n().unwrap_or(c),
                        'K' => value = Some(v.to_string()),
                        'E' => expr = Some(v.to_string()),
                        'M' => {
                            expr = Some(v.to_string());
                            matrix = true;
                        }
                        'R' => from_r = n(),
                        'C' => from_c = n(),
                        'S' => take = Some(()),
                        _ => {}
                    }
                }
                if r > MAX_ROWS || c > MAX_COLS {
                    continue;
                }
                let (at_r, at_c) = (r - 1, c - 1);
                // The last cell of a matrix, or the cell whose formula this one takes.
                let (from_r, from_c) = (from_r.unwrap_or(r), from_c.unwrap_or(c));
                if take.is_some() && expr.is_none() {
                    expr = shared.get(&(from_r, from_c)).cloned();
                }
                let own = value.as_deref().map(|v| match v.strip_prefix('"') {
                    Some(t) => text_raw(&letters(t.strip_suffix('"').unwrap_or(t))).into_owned(),
                    None => letters(v),
                });
                if let Some(a1) = expr.as_deref().and_then(|e| formula(e, at_r, at_c)) {
                    if let Some(e) = expr {
                        shared.insert((r, c), e);
                    }
                    if matrix && from_r >= r && from_c >= c {
                        sh.set_array_formula(at_r, at_c, &a1, from_r.min(MAX_ROWS) - r + 1, from_c.min(MAX_COLS) - c + 1);
                    } else {
                        sh.set_plain_formula(at_r, at_c, &a1, false);
                    }
                } else if let Some(v) = own {
                    sh.set(at_r, at_c, &v);
                }
            }
            "F" => {
                let (mut num, mut look) = (None, None);
                let (mut row, mut col) = (None, None);
                let (mut own_r, mut own_c) = (false, false);
                let mut fmt = CellFmt::default();
                let mut any = false;
                for x in &f[1..] {
                    let Some(k) = x.chars().next().filter(char::is_ascii) else { continue };
                    let v = &x[1..];
                    let n = || v.trim().parse::<u32>().ok().filter(|n| *n >= 1);
                    match k {
                        'Y' => (r, own_r) = (n().unwrap_or(r), true),
                        'X' => (c, own_c) = (n().unwrap_or(c), true),
                        'R' => row = n(),
                        'C' => col = n(),
                        'P' => num = v.parse::<usize>().ok().and_then(|p| formats.get(p)).cloned(),
                        'D' if usual.is_none() => usual = simple(v),
                        'F' => num = num.or_else(|| simple(v)),
                        'S' => {
                            for s in v.chars() {
                                match s {
                                    'D' => fmt.bold = true,
                                    'I' => fmt.italic = true,
                                    'T' => fmt.border[2] = Border { style: 1, color: 0xFF00_0000 },
                                    'B' => fmt.border[3] = Border { style: 1, color: 0xFF00_0000 },
                                    'L' => fmt.border[0] = Border { style: 1, color: 0xFF00_0000 },
                                    'R' => fmt.border[1] = Border { style: 1, color: 0xFF00_0000 },
                                    'S' => fmt.fill = 0xFFC0_C0C0,
                                    _ => continue,
                                }
                                any = true;
                            }
                            // SM and a number: a font of the list, from 0.
                            if let Some(i) = v.find('M').and_then(|i| v[i + 1..].chars().take_while(char::is_ascii_digit).collect::<String>().parse::<usize>().ok()) {
                                look = fonts.get(i).copied();
                            }
                        }
                        'W' => {
                            let mut p = v.split(' ').filter_map(|n| n.parse::<u32>().ok());
                            if let (Some(a), Some(b), Some(w)) = (p.next(), p.next(), p.next()) {
                                if a >= 1 && b <= MAX_COLS && w > 0 && w < 256 {
                                    (a - 1..b).for_each(|c| sh.set_col_width(c, Some(w as f32)));
                                }
                            }
                        }
                        'G' | 'E' => {}
                        _ => {}
                    }
                }
                if let Some(l) = look {
                    (fmt.bold, fmt.italic, fmt.underline) = (fmt.bold || l.bold, fmt.italic || l.italic, l.underline);
                    any |= fmt.bold || fmt.italic || fmt.underline;
                }
                let (code, own) = num.as_deref().map(crate::spreadsheetml::num_format).unwrap_or_default();
                fmt.num = code;
                if !any && code == 0 {
                    continue;
                }
                match (row, col) {
                    (Some(n), _) if n <= MAX_ROWS => sh.bands.add(true, n - 1, n - 1, fmt, own),
                    (_, Some(n)) if n <= MAX_COLS => sh.bands.add(false, n - 1, n - 1, fmt, own),
                    _ if (own_r || own_c || (row.is_none() && col.is_none())) && r <= MAX_ROWS && c <= MAX_COLS => {
                        sh.put_fmt(r - 1, c - 1, fmt);
                        sh.num_fmt_text.extend(own.map(|t| ((r - 1, c - 1), t)));
                    }
                    _ => {}
                }
            }
            "E" => break,
            _ => {}
        }
    }
    sh
}

/// A format as one letter, the digits after the point and the place: "F2R".
fn simple(v: &str) -> Option<String> {
    let kind = v.chars().next()?;
    let n: usize = v[1..].chars().take_while(char::is_ascii_digit).collect::<String>().parse().unwrap_or(0);
    let part = if n == 0 { String::new() } else { format!(".{}", "0".repeat(n.min(30))) };
    match kind {
        'F' => Some(format!("0{part}")),
        'E' => Some(format!("0{part}E+00")),
        '$' => Some(format!("$#,##0{part}")),
        '%' => Some(format!("0{part}%")),
        _ => None,
    }
}

// ------------------------------------------------------------------ DIF

/// Each value has two lines: its kind and its number, then its text.
fn dif(text: &str) -> Option<Sheet> {
    let mut lines = text.lines();
    // The head: a name, two numbers and a text each, until DATA.
    loop {
        let name = lines.next()?;
        lines.next()?;
        lines.next()?;
        if name.trim().eq_ignore_ascii_case("DATA") {
            break;
        }
    }
    let mut sh = Sheet::new();
    let (mut r, mut c) = (0u32, 0u32);
    let mut started = false;
    while let Some(head) = lines.next() {
        let Some((kind, number)) = head.split_once(',') else { continue };
        let Some(second) = lines.next() else { break };
        let word = second.trim();
        match kind.trim() {
            "-1" => match word.to_ascii_uppercase().as_str() {
                "BOT" => {
                    r += u32::from(started);
                    started = true;
                    c = 0;
                }
                "EOD" => break,
                _ => {}
            },
            "0" => {
                if r < MAX_ROWS && c < MAX_COLS {
                    let v = match word.to_ascii_uppercase().as_str() {
                        "TRUE" | "FALSE" => word.to_ascii_uppercase(),
                        "NA" => "#N/A".to_string(),
                        "ERROR" => "#VALUE!".to_string(),
                        // V, or nothing: the number.
                        "V" | "" => crate::value::parse_number(&number.trim().replace(' ', "")).filter(|n| n.is_finite()).map(|_| number.trim().to_string()).unwrap_or_default(),
                        // Other programs put the shown text here.
                        _ => number.trim().to_string(),
                    };
                    sh.set(r, c, &v);
                }
                c += 1;
            }
            "1" => {
                // A text in quotes can go over lines.
                let mut t = second.to_string();
                if t.starts_with('"') {
                    while !closed(&t) {
                        let Some(more) = lines.next() else { break };
                        t.push('\n');
                        t += more;
                    }
                    let inner = &t[1..];
                    t = inner.trim_end().strip_suffix('"').unwrap_or(inner).replace("\"\"", "\"");
                }
                if r < MAX_ROWS && c < MAX_COLS && !t.is_empty() {
                    sh.set_text(r, c, &t);
                }
                c += 1;
            }
            _ => c += 1,
        }
    }
    Some(sh)
}

/// Whether a text that starts with a quote also ends with one of its own.
fn closed(t: &str) -> bool {
    t.len() > 1 && t.trim_end().ends_with('"') && t.matches('"').count() % 2 == 0
}
