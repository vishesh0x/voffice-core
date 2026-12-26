//! CSV reading and writing (port of `Xlsx.readCsv` / `Xlsx.writeCsv`).

use crate::sheet::Sheet;
use crate::typed::{self, Order};

const MAX_ROWS: u32 = 1_048_576;
const MAX_COLS: u32 = 16_384;
const DELIMS: [char; 4] = [',', ';', '\t', '|'];

/// An Excel "sep=;" first line names the delimiter (also when quoted: "sep=;").
fn sep_line(first: &str) -> Option<char> {
    let line = first.trim_end_matches('\r');
    let line = line.strip_prefix('"').and_then(|l| l.strip_suffix('"')).unwrap_or(line);
    let rest = line.strip_prefix("sep=").or_else(|| line.strip_prefix("SEP="))?;
    let mut it = rest.chars();
    let d = it.next()?;
    (it.next().is_none() && d != '"' && d != '\n').then_some(d)
}

/// The delimiter that splits the first lines into the same number of fields most often. Counts outside quotes only, so a
/// title line or commas inside quoted text do not decide it. A tie goes to the earlier one in `,` `;` tab `|`.
fn guess_delim(text: &str) -> char {
    let mut counts: Vec<[usize; 4]> = Vec::new();
    let mut cur = [0usize; 4];
    let (mut quoted, mut at_start) = (false, true);
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        if quoted {
            if ch == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                } else {
                    quoted = false;
                }
            }
            continue;
        }
        match ch {
            '"' if at_start => quoted = true,
            '\n' | '\r' => {
                if ch == '\r' && chars.peek() == Some(&'\n') {
                    chars.next();
                }
                counts.push(std::mem::take(&mut cur));
                if counts.len() >= 50 {
                    break;
                }
                at_start = true;
                continue;
            }
            _ => {
                if let Some(k) = DELIMS.iter().position(|&d| d == ch) {
                    cur[k] += 1;
                    at_start = true;
                    continue;
                }
            }
        }
        at_start = false;
    }
    if cur.iter().any(|&n| n > 0) {
        counts.push(cur);
    }
    let mut best = (',', 0usize, 0usize);
    for (k, &d) in DELIMS.iter().enumerate() {
        // The most common count above zero, and on how many lines it occurs.
        let mut freq: Vec<(usize, usize)> = Vec::new();
        for line in &counts {
            let n = line[k];
            if n == 0 {
                continue;
            }
            match freq.iter_mut().find(|f| f.0 == n) {
                Some(f) => f.1 += 1,
                None => freq.push((n, 1)),
            }
        }
        if let Some(&(n, lines)) = freq.iter().max_by(|a, b| a.1.cmp(&b.1).then(a.0.cmp(&b.0))) {
            if lines > best.2 || (lines == best.2 && n > best.1) {
                best = (d, n, lines);
            }
        }
    }
    best.0
}

/// How a CSV file is written, so that a save makes the same kind of file.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Form {
    /// The sign between the cells.
    pub delim: char,
    /// The first line names that sign: "sep=;".
    pub names_it: bool,
    /// Every cell stands in quotes.
    pub quotes: bool,
    /// 1.234,50 and not 1,234.50.
    pub comma: bool,
    /// The last line has an end too.
    pub closed: bool,
    /// The letters and the line ends, as `office_logic::text_form` has them. A read from text knows only the line ends.
    pub text: i32,
}

impl Default for Form {
    fn default() -> Form {
        Form { delim: ',', names_it: false, quotes: false, comma: false, closed: true, text: 0 }
    }
}

/// `,` for `.` and the other way round.
fn swapped(t: &str) -> String {
    t.chars().map(|c| match c { ',' => '.', '.' => ',', c => c }).collect()
}

/// Whether the numbers of a file have a comma before their part: 1,5 or 1.234,50.
pub(crate) fn has_commas(cells: &[(u32, u32, String)]) -> bool {
    let number = |t: &str| {
        let t = t.trim_matches(|c: char| matches!(c, '%' | '-' | ' ' | '\u{20AC}' | '\u{A3}' | '$'));
        t.bytes().any(|c| matches!(c, b',' | b'.')) && t.bytes().all(|c| c.is_ascii_digit() || matches!(c, b',' | b'.')) && {
            let (whole, part) = t.rsplit_once('.').unwrap_or((t, ""));
            let groups: Vec<&str> = whole.split(',').collect();
            !part.contains(',') && !whole.contains('.') && groups[0].len() <= if groups.len() > 1 { 3 } else { 15 } && !groups[0].is_empty() && groups[1..].iter().all(|g| g.len() == 3)
        }
    };
    let mut comma = false;
    for (_, _, t) in cells {
        match (number(t), number(&swapped(t))) {
            // A point before the part: the other form.
            (true, false) => return false,
            (false, true) => comma = true,
            _ => {}
        }
    }
    comma
}

/// The text of a cell that looks like a number and is none: 007, a phone number, a number that is too long to keep exactly.
fn is_name(t: &str) -> bool {
    let x = t.strip_prefix(['+', '-']).unwrap_or(t);
    let digits = x.bytes().filter(u8::is_ascii_digit).count();
    let b = x.as_bytes();
    (b.len() > 1 && b[0] == b'0' && b[1].is_ascii_digit()) || digits > 15 && !x.contains(['e', 'E']) || (t.starts_with('+') && digits > 7) || b.iter().any(u8::is_ascii_alphabetic) && !x.starts_with(|c: char| c.is_ascii_digit())
}

/// Parses CSV text into a sheet, as Excel does. A first line "sep=X" names the delimiter; otherwise it is the one of
/// `,` `;` tab `|` that splits the first lines most evenly. A quote starts a quoted field only at the start of a field,
/// so `5" pipe` stays as it is; inside quotes `""` is a literal quote. Lines may end with LF, CR LF or CR alone. A
/// leading BOM is ignored, and cells past the size of a sheet are dropped.
///
/// Dates, percents, money and numbers with groups become numbers with a format that shows the same text. What would lose
/// something as a number stays text: 007, or a card number of 16 digits.
pub fn read(text: &str) -> Sheet {
    read_form(text).0
}

/// The sheet, and how the file is written.
pub fn read_form(text: &str) -> (Sheet, Form) {
    let mut form = Form::default();
    let mut text = text.strip_prefix('\u{FEFF}').unwrap_or(text);
    let first = text.split('\n').next().unwrap_or("");
    form.delim = match sep_line(first) {
        Some(d) => {
            text = &text[(first.len() + 1).min(text.len())..];
            form.names_it = true;
            d
        }
        None => guess_delim(text),
    };
    form.closed = text.is_empty() || text.ends_with(['\n', '\r']);
    let delim = form.delim;
    let mut cells: Vec<(u32, u32, String)> = Vec::new();
    let (mut r, mut c) = (0u32, 0u32);
    let mut cell = String::new();
    // In a quoted field; and whether the field has any character yet (a quote after that is literal).
    let (mut quoted, mut started) = (false, false);
    let (mut bare, mut any_quotes) = (false, false);
    let mut put = |r: u32, c: u32, cell: &mut String| {
        let v = std::mem::take(cell);
        if r < MAX_ROWS && c < MAX_COLS && !v.is_empty() {
            cells.push((r, c, v));
        }
    };
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        if quoted {
            if ch == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    cell.push('"');
                } else {
                    quoted = false;
                }
            } else if ch != '\r' || chars.peek() != Some(&'\n') {
                cell.push(ch);
            }
            continue;
        }
        if ch == '"' && !started {
            quoted = true;
            started = true;
            any_quotes = true;
        } else if ch == delim {
            put(r, c, &mut cell);
            c = c.saturating_add(1);
            started = false;
        } else if ch == '\n' || ch == '\r' {
            let both = ch == '\r' && chars.peek() == Some(&'\n');
            if both {
                chars.next();
            }
            if r == 0 {
                form.text = match (both, ch) {
                    (true, _) => 1 << 3,
                    (_, '\r') => 2 << 3,
                    _ => 0,
                };
            }
            put(r, c, &mut cell);
            r = r.saturating_add(1);
            c = 0;
            started = false;
            if r >= MAX_ROWS {
                break;
            }
        } else {
            bare |= !started;
            cell.push(ch);
            started = true;
        }
    }
    put(r, c, &mut cell);
    form.quotes = any_quotes && !bare;
    form.comma = delim != ',' && has_commas(&cells);
    (sheet(cells, form.comma), form)
}

/// The cells of a file of text as a sheet. `comma`: the numbers have a comma before their part.
pub(crate) fn sheet(cells: Vec<(u32, u32, String)>, comma: bool) -> Sheet {
    // The day or the month first: each column says it, else the whole file, else the day.
    let mut orders: std::collections::HashMap<u32, (bool, bool)> = Default::default();
    for (_, c, t) in &cells {
        let (d, m) = typed::orders(std::iter::once(t.as_str()));
        if d || m {
            let o = orders.entry(*c).or_default();
            *o = (o.0 || d, o.1 || m);
        }
    }
    let of = |o: (bool, bool)| match o {
        (true, true) => None,
        (false, true) => Some(Order::MonthFirst),
        _ => Some(Order::DayFirst),
    };
    let all = orders.values().fold((false, false), |a, b| (a.0 || b.0, a.1 || b.1));
    let all = if all == (true, true) { Some(Order::DayFirst) } else { of(all) };
    let mut sh = Sheet::new();
    for (r, c, t) in cells {
        let number = crate::value::parse_number(&t);
        let turned = if comma && number.is_none() { swapped(&t) } else { String::new() };
        if number.is_some() {
            if is_name(&t) || number.is_some_and(|n| !n.is_finite()) { sh.set_text(r, c, &t) } else { sh.set(r, c, &t) }
        } else if !turned.is_empty() && crate::value::parse_number(&turned).is_some() && !is_name(&turned) {
            sh.set(r, c, &turned);
        } else {
            let order = orders.get(&c).map_or(all, |o| of(*o));
            match typed::exact(&t, order).or_else(|| if turned.is_empty() { None } else { typed::exact(&turned, None) }) {
                Some((v, (num, code))) => {
                    sh.set(r, c, &format!("{v}"));
                    sh.put_fmt(r, c, crate::CellFmt { num, ..Default::default() });
                    if let Some(code) = code {
                        sh.num_fmt_text.insert((r, c), code);
                    }
                }
                None if t.starts_with('\'') => sh.set_text(r, c, &t),
                None => sh.set(r, c, &t),
            }
        }
    }
    sh
}

/// Writes the shown values, comma separated, quoting cells that contain a comma, quote or line end.
pub fn write(s: &Sheet) -> String {
    write_form(s, &Form::default())
}

/// The text of a cell in a file: what the cell shows, but a number with no format has all its digits.
fn field(s: &Sheet, r: u32, c: u32, comma: bool) -> String {
    let raw = s.raw(r, c);
    let turned = |t: String, number: bool| if comma && number { swapped(&t) } else { t };
    if s.fmt_of(r, c).num == 0 {
        if let Some(n) = crate::value::parse_number(&raw).filter(|n| n.is_finite()) {
            // 0.30000000000000004 of another program is 0.3.
            let long = raw.bytes().filter(u8::is_ascii_digit).count() > 15;
            return turned(if long { crate::numfmt::fmt_full(n) } else { raw }, true);
        }
        return match s.value(r, c) {
            crate::Value::Number(n) => turned(crate::numfmt::fmt_full(n), true),
            v => v.display(),
        };
    }
    let number = matches!(s.value(r, c), crate::Value::Number(_)) && !s.num_text(r, c).is_some_and(|t| crate::funcs::text::text_format::is_moment(t));
    // The formats of accounting leave space around the number.
    turned(s.shown(r, c).trim().to_string(), number)
}

/// Writes the shown values in the form of the file that they came from (without its letters: `Form::text` is for the caller).
pub fn write_form(s: &Sheet, form: &Form) -> String {
    let mut out = String::new();
    let end = match form.text >> 3 & 3 {
        1 => "\r\n",
        2 => "\r",
        _ => "\n",
    };
    if form.names_it {
        out += &format!("sep={}{end}", form.delim);
    }
    // rows() and cols() look at every cell: once, not once per row (that made a 40,000-row sheet take 17 s).
    let (rows, cols) = (s.rows(), s.cols());
    for r in 0..rows {
        for c in 0..cols {
            if c > 0 {
                out.push(form.delim);
            }
            let v = field(s, r, c, form.comma);
            if form.quotes || v.contains([form.delim, '"', '\n', '\r']) {
                out.push('"');
                out.push_str(&v.replace('"', "\"\""));
                out.push('"');
            } else {
                out.push_str(&v);
            }
        }
        if form.closed || r + 1 < rows {
            out.push_str(end);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quotes_and_commas() {
        let s = read("a,b\n1,\"x,y\"\n2,\"say \"\"hi\"\"\"\n");
        assert_eq!(s.raw(0, 1), "b");
        assert_eq!(s.raw(1, 1), "x,y");
        assert_eq!(s.raw(2, 1), "say \"hi\"");
        assert_eq!(s.rows(), 3);
    }

    #[test]
    fn delimiter_detection_and_bom() {
        assert_eq!(read("a;b;c\n1;2;3").raw(1, 2), "3");
        assert_eq!(read("a\tb\n1\t2\n").raw(1, 1), "2");
        assert_eq!(read("\u{FEFF}h1,h2\n").raw(0, 0), "h1");
        assert_eq!(read("a,b;c\n").raw(0, 1), "b;c"); // comma wins ties
    }

    #[test]
    fn windows_line_endings_and_embedded_newlines() {
        let s = read("a,b\r\n\"two\nlines\",x\r\n");
        assert_eq!(s.raw(1, 0), "two\nlines");
        assert_eq!(s.raw(1, 1), "x");
        assert_eq!(s.rows(), 2);
    }

    #[test]
    fn trailing_cell_without_newline() {
        let s = read("a,b\n1,2");
        assert_eq!(s.raw(1, 1), "2");
    }

    #[test]
    fn write_quotes_when_needed_and_shows_values() {
        let mut s = Sheet::new();
        s.set(0, 0, "say \"hi\"");
        s.set(0, 1, "a,b");
        s.set(1, 0, "plain");
        s.set(1, 1, "=1+1");
        assert_eq!(write(&s), "\"say \"\"hi\"\"\",\"a,b\"\nplain,2\n");
    }

    #[test]
    fn round_trip() {
        let src = "name,qty\n\"Smith, J\",3\n\"quote \"\"x\"\"\",4\n";
        let s = read(src);
        assert_eq!(write(&s), src);
    }
}
