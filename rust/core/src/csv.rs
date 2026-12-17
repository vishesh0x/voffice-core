//! CSV reading and writing (port of `Xlsx.readCsv` / `Xlsx.writeCsv`).

use crate::sheet::Sheet;

/// Parses CSV text into a sheet. The delimiter (`,` `;` or tab) is the most frequent one on the first line;
/// quotes may appear anywhere and `""` inside quotes is a literal quote, exactly like the Kotlin reader. A leading BOM is ignored.
pub fn read(text: &str) -> Sheet {
    let text = text.strip_prefix('\u{FEFF}').unwrap_or(text);
    let first = text.split('\n').next().unwrap_or("").trim_end_matches('\r');
    let delim = [',', ';', '\t']
        .into_iter()
        .fold((',', 0usize), |best, d| {
            let n = first.chars().filter(|&c| c == d).count();
            if n > best.1 { (d, n) } else { best }
        })
        .0;
    let chars: Vec<char> = text.chars().collect();
    let mut sh = Sheet::new();
    let (mut r, mut c) = (0u32, 0u32);
    let mut cell = String::new();
    let mut quoted = false;
    let mut i = 0;
    while i < chars.len() {
        let ch = chars[i];
        if quoted && ch == '"' && chars.get(i + 1) == Some(&'"') {
            cell.push('"');
            i += 1;
        } else if ch == '"' {
            quoted = !quoted;
        } else if !quoted && ch == delim {
            sh.set(r, c, &std::mem::take(&mut cell));
            c += 1;
        } else if !quoted && ch == '\n' {
            sh.set(r, c, &std::mem::take(&mut cell));
            r += 1;
            c = 0;
        } else if !quoted && ch == '\r' {
        } else {
            cell.push(ch);
        }
        i += 1;
    }
    if !cell.is_empty() || c > 0 {
        sh.set(r, c, &cell);
    }
    sh
}

/// Writes the displayed (General-format) values, comma separated, quoting cells that contain a comma, quote or newline.
pub fn write(s: &Sheet) -> String {
    let mut out = String::new();
    for r in 0..s.rows() {
        for c in 0..s.cols() {
            if c > 0 {
                out.push(',');
            }
            let v = s.display(r, c);
            if v.contains([',', '"', '\n']) {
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
