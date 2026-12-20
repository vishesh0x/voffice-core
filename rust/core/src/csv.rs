//! CSV reading and writing (port of `Xlsx.readCsv` / `Xlsx.writeCsv`).

use crate::sheet::Sheet;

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

/// Parses CSV text into a sheet, as Excel does. A first line "sep=X" names the delimiter; otherwise it is the one of
/// `,` `;` tab `|` that splits the first lines most evenly. A quote starts a quoted field only at the start of a field,
/// so `5" pipe` stays as it is; inside quotes `""` is a literal quote. Lines may end with LF, CR LF or CR alone. A
/// leading BOM is ignored, and cells past the size of a sheet are dropped.
pub fn read(text: &str) -> Sheet {
    let mut text = text.strip_prefix('\u{FEFF}').unwrap_or(text);
    let first = text.split('\n').next().unwrap_or("");
    let delim = match sep_line(first) {
        Some(d) => {
            text = &text[(first.len() + 1).min(text.len())..];
            d
        }
        None => guess_delim(text),
    };
    let mut sh = Sheet::new();
    let (mut r, mut c) = (0u32, 0u32);
    let mut cell = String::new();
    // In a quoted field; and whether the field has any character yet (a quote after that is literal).
    let (mut quoted, mut started) = (false, false);
    let put = |sh: &mut Sheet, r: u32, c: u32, cell: &mut String| {
        let v = std::mem::take(cell);
        if r < MAX_ROWS && c < MAX_COLS && !v.is_empty() {
            sh.set(r, c, &v);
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
            } else {
                cell.push(ch);
            }
            continue;
        }
        if ch == '"' && !started {
            quoted = true;
            started = true;
        } else if ch == delim {
            put(&mut sh, r, c, &mut cell);
            c = c.saturating_add(1);
            started = false;
        } else if ch == '\n' || ch == '\r' {
            if ch == '\r' && chars.peek() == Some(&'\n') {
                chars.next();
            }
            put(&mut sh, r, c, &mut cell);
            r = r.saturating_add(1);
            c = 0;
            started = false;
            if r >= MAX_ROWS {
                break;
            }
        } else {
            cell.push(ch);
            started = true;
        }
    }
    put(&mut sh, r, c, &mut cell);
    sh
}

/// Writes the displayed (General-format) values, comma separated, quoting cells that contain a comma, quote or line end.
pub fn write(s: &Sheet) -> String {
    let mut out = String::new();
    // rows() and cols() look at every cell: once, not once per row (that made a 40,000-row sheet take 17 s).
    let (rows, cols) = (s.rows(), s.cols());
    for r in 0..rows {
        for c in 0..cols {
            if c > 0 {
                out.push(',');
            }
            let v = s.display(r, c);
            if v.contains([',', '"', '\n', '\r']) {
                out.push('"');
                out.push_str(&v.replace('"', "\"\""));
                out.push('"');
            } else {
                out.push_str(&v);
            }
        }
        out.push('\n');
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
