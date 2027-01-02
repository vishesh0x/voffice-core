//! Rich Text Format reader / writer: paragraphs with their styles, lists, tables (merged cells, tables in cells), pictures,
//! text boxes, notes, comments, recorded changes, headers and sections.
//!
//! Endnotes are written where their mark is, as Word writes them (`{\super\chftn}{\footnote\ftnalt ...}`), and a
//! `\footnote` group with `\ftnalt` is read as an endnote, its mark put where the group was.

mod keep;
mod lex;
#[path = "rtf/lists.rs"]
mod list_table;
mod read;
mod table;
mod write;

pub use keep::{keep_info, lost};
pub use read::read;
pub use write::write;

use super::kt;
use super::Para;

/// Windows-1252 as Java decodes it (the five undefined bytes become U+FFFD).
fn cp1252(b: u8) -> char {
    const HI: [u16; 32] = [
        0x20AC, 0xFFFD, 0x201A, 0x0192, 0x201E, 0x2026, 0x2020, 0x2021, 0x02C6, 0x2030, 0x0160, 0x2039, 0x0152, 0xFFFD, 0x017D, 0xFFFD,
        0xFFFD, 0x2018, 0x2019, 0x201C, 0x201D, 0x2022, 0x2013, 0x2014, 0x02DC, 0x2122, 0x0161, 0x203A, 0x0153, 0xFFFD, 0x017E, 0x0178,
    ];
    if (0x80..0xA0).contains(&b) {
        char::from_u32(HI[(b - 0x80) as usize] as u32).unwrap_or('\u{FFFD}')
    } else {
        b as char
    }
}

/// Java's `\s`.
fn is_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\u{0B}' | '\u{0C}' | '\r')
}

fn find(src: &[char], pat: &str, from: usize) -> Option<usize> {
    let p: Vec<char> = pat.chars().collect();
    if p.len() > src.len() {
        return None;
    }
    (from..=src.len() - p.len()).find(|&i| src[i..i + p.len()] == p[..])
}

fn starts(src: &[char], at: usize, pat: &str) -> bool {
    let p: Vec<char> = pat.chars().collect();
    at + p.len() <= src.len() && src[at..at + p.len()] == p[..]
}

/// The link of a field instruction: `HYPERLINK\s+(?:\\l\s+)?"([^"]+)"`, "#name" for a bookmark.
fn hyperlink(inst: &str) -> Option<String> {
    let c: Vec<char> = inst.chars().collect();
    let mut from = 0;
    while let Some(at) = find(&c, "HYPERLINK", from) {
        from = at + 1;
        let mut k = at + 9;
        let ws = k;
        while k < c.len() && is_space(c[k]) {
            k += 1;
        }
        if k == ws {
            continue;
        }
        let try_quote = |mut k: usize| -> Option<String> {
            if k < c.len() && c[k] == '"' {
                k += 1;
                let s = k;
                while k < c.len() && c[k] != '"' {
                    k += 1;
                }
                if k < c.len() && k > s {
                    return Some(c[s..k].iter().collect());
                }
            }
            None
        };
        // The optional `\l` switch first (the regex tries it before skipping it).
        let mut got = None;
        if starts(&c, k, "\\l") {
            let mut j = k + 2;
            let s = j;
            while j < c.len() && is_space(c[j]) {
                j += 1;
            }
            if j > s {
                got = try_quote(j);
            }
        }
        if got.is_none() {
            got = try_quote(k);
        }
        if let Some(u) = got {
            return Some(if inst.contains("\\l ") { format!("#{u}") } else { u });
        }
    }
    None
}


/// The text that an `EQ` field shows: `\\f(1,2)` is "1/2", `\\r(x)` is "√x", and of letters over letters only the lower ones stay.
pub(crate) fn eq_text(t: &str) -> String {
    fn go(c: &[char], at: &mut usize, depth: usize) -> Vec<String> {
        let mut out = vec![String::new()];
        while *at < c.len() {
            let ch = c[*at];
            *at += 1;
            let last = out.len() - 1;
            match ch {
                ')' if depth > 0 => break,
                ',' | ';' if depth > 0 => out.push(String::new()),
                '\\' if c.get(*at).is_some_and(|c| matches!(c, '\\' | ',' | ';' | '(' | ')')) => {
                    // A second backslash belongs to the switch, as programs write it.
                    if c[*at] != '\\' {
                        out[last].push(c[*at]);
                        *at += 1;
                    }
                }
                '\\' => {
                    let from = *at;
                    while c.get(*at).is_some_and(char::is_ascii_alphabetic) {
                        *at += 1;
                    }
                    let name: String = c[from..*at].iter().collect::<String>().to_lowercase();
                    if c.get(*at) == Some(&'*') {
                        // A format switch: `\* jc2 \* "Font:MS Mincho"`.
                        *at += 1;
                        while c.get(*at) == Some(&' ') {
                            *at += 1;
                        }
                        let quoted = c.get(*at) == Some(&'"');
                        *at += usize::from(quoted);
                        while c.get(*at).is_some_and(|c| if quoted { *c != '"' } else { *c != ' ' && *c != '\\' }) {
                            *at += 1;
                        }
                        *at += usize::from(quoted);
                        continue;
                    }
                    // Its number, then its parts, or the next switch.
                    while c.get(*at).is_some_and(|c| c.is_ascii_digit() || *c == ' ' || *c == '-') {
                        *at += 1;
                    }
                    if c.get(*at) != Some(&'(') || depth > 50 {
                        if name == "s" {
                            out[last].push('\u{1}');
                        }
                        continue;
                    }
                    *at += 1;
                    let mut parts = go(c, at, depth + 1);
                    let text = match name.as_str() {
                        "f" => parts.join("/"),
                        "r" => format!("√{}", parts.pop().unwrap_or_default()),
                        "o" | "ad" | "ac" | "al" | "ar" if parts.len() > 1 && parts[0].starts_with('\u{1}') && !parts[1].starts_with('\u{1}') => parts[1..].concat(),
                        "l" | "a" => parts.join(", "),
                        _ => parts.concat(),
                    };
                    out[last].push_str(&text);
                }
                ' ' if out[last].is_empty() => {}
                _ => out[last].push(ch),
            }
        }
        out
    }
    let c: Vec<char> = t.chars().collect();
    go(&c, &mut 0, 0).concat().replace('\u{1}', "").trim().to_string()
}

/// The text of some paragraphs, one line for each; the cells of a table follow each other with tabs.
fn text_of(ps: &[Para]) -> String {
    ps.iter()
        .filter(|p| p.image.is_none())
        .map(|p| match (&p.table, &p.text_box) {
            (Some(t), _) => t
                .rows
                .iter()
                .enumerate()
                .map(|(r, row)| {
                    let cell = |c: usize| t.rich_at(r, c).map_or_else(|| row[c].clone(), |ps| text_of(ps));
                    (0..row.len()).map(cell).filter(|c| !c.is_empty()).collect::<Vec<_>>().join("\t")
                })
                .collect::<Vec<_>>()
                .join("\n"),
            (_, Some(b)) => b.text.clone(),
            _ => p.text(),
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The text of a header: without its pictures, with the tabs that put it at the left, in the middle or at the right.
fn head_text(ps: &[Para]) -> String {
    let text = text_of(ps).replace(super::geo::PIC, "");
    let text = text.trim_matches(|c: char| c != '\t' && c.is_whitespace());
    if kt::blank(text) { String::new() } else { text.into() }
}

/// A date and time of the file (minute, hour, day, month and year in one number) as ISO 8601.
fn date(v: i32) -> String {
    let v = v as u32;
    let (min, hour, day, month, year) = (v & 63, v >> 6 & 31, v >> 11 & 31, v >> 16 & 15, (v >> 20 & 511) + 1900);
    if day == 0 || !(1..=12).contains(&month) { String::new() } else { format!("{year:04}-{month:02}-{day:02}T{hour:02}:{min:02}:00Z") }
}

/// A bitmap of the file, which has no file header, as a .bmp file.
fn bitmap_file(b: Vec<u8>) -> Vec<u8> {
    let int = |at: usize| b.get(at..at + 4).map_or(0, |v| u32::from_le_bytes([v[0], v[1], v[2], v[3]]));
    let head = int(0);
    if !(40..=124).contains(&head) {
        return b;
    }
    let bits = u32::from(b.get(14).copied().unwrap_or(24));
    let colors = if int(32) > 0 { int(32).min(256) } else if bits <= 8 { 1 << bits } else { 0 };
    let masks = if head == 40 && int(16) == 3 { 12 } else { 0 };
    let mut out = b"BM".to_vec();
    out.extend((b.len() as u32 + 14).to_le_bytes());
    out.extend([0; 4]);
    out.extend((14 + head + masks + colors * 4).to_le_bytes());
    out.extend(b);
    out
}

/// The number of the file for a date and time in ISO 8601 (0: none).
fn date_number(iso: &str) -> i32 {
    let n = |r: std::ops::Range<usize>| iso.get(r).and_then(|t| t.parse::<u32>().ok());
    let (Some(y), Some(mo), Some(d)) = (n(0..4), n(5..7), n(8..10)) else { return 0 };
    if !(1900..2411).contains(&y) || !(1..=12).contains(&mo) || !(1..=31).contains(&d) {
        return 0;
    }
    let (h, min) = (n(11..13).unwrap_or(0).min(23), n(14..16).unwrap_or(0).min(59));
    // The day of the week, by the rule of Zeller with the week from Sunday.
    let (a, b) = if mo < 3 { (y - 1, mo + 12) } else { (y, mo) };
    let week = (d + 13 * (b + 1) / 5 + a + a / 4 - a / 100 + a / 400 + 6) % 7;
    (min | h << 6 | d << 11 | mo << 16 | (y - 1900) << 20 | week << 29) as i32
}

#[cfg(test)]
mod tests {
    use super::super::{Doc, Looks, PStyle, PageSetup, Run, Table};
    use super::*;

    fn runs_of(rtf: &str) -> Vec<Run> {
        read(rtf.as_bytes()).unwrap().paras.into_iter().flat_map(|p| p.runs).collect()
    }


    #[test]
    fn the_page_setup_is_kept() {
        let mut d = read(br"{\rtf1\paperw15840\paperh12240\margl1800\margr1440\margt720\margb700\cols2\colsx400 x\par}").unwrap();
        assert_eq!((d.looks.page.w, d.looks.page.left, d.looks.page.cols, d.looks.page.col_gap), (792.0, 90.0, 2, 20.0));
        let first = d.looks.page.clone();
        for _ in 0..2 {
            d = read(&write(&d)).unwrap();
            assert_eq!(d.looks.page, first);
        }
    }

    #[test]
    fn sections_and_spaces_are_kept() {
        let page = |w: f32, h: f32, left: f32| PageSetup { w, h, left, ..PageSetup::default() };
        let mut end = Para { before: Some(12.0), after: Some(0.0), line: Some(1.5), indent: 36.0, first_line: -18.0, ..Para::new(PStyle::Body, vec![Run::plain("tall")]) };
        end.section_break = true;
        end.section_page = Some(std::sync::Arc::new(page(612.0, 792.0, 90.0)));
        let mut table = Para { table: Some(Table::new(vec![vec!["a".into(), "b".into()]], true, None)), ..Default::default() };
        table.section_break = true;
        table.section_page = Some(std::sync::Arc::new(PageSetup { cols: 2, col_gap: 20.0, ..page(792.0, 612.0, 50.0) }));
        let last = Para { page_break: true, ..Para::new(PStyle::Body, vec![Run::plain("last")]) };
        let mut d = Doc::new(vec![end, table, last], Looks::default_looks());
        d.looks.page = page(595.0, 842.0, 60.0);
        d.header = "top".into();
        d.sections = vec![crate::doc::SectionProps { header: "two".into(), footer: "low".into(), heads: None }, Default::default()];
        let (pages, parts) = (d.section_pages(), d.sections.clone());
        for _ in 0..3 {
            d = read(&write(&d)).unwrap();
            assert_eq!(d.paras.len(), 3);
            assert_eq!(d.section_pages(), pages);
            let texts = |l: &[crate::doc::SectionProps]| l.iter().map(|s| (s.header.clone(), s.footer.clone())).collect::<Vec<_>>();
            assert_eq!((d.header.as_str(), texts(&d.sections)), ("top", texts(&parts)));
            let p = &d.paras[0];
            assert_eq!((p.before, p.after, p.line, p.indent, p.first_line), (Some(12.0), Some(0.0), Some(1.5), 36.0, -18.0));
            assert!(d.paras[2].page_break && d.paras[2].text() == "last");
        }
        // A section that goes on on the same page is not another section here.
        let d = read(br"{\rtf1 one\par\sect\sectd\sbknone two\par}").unwrap();
        assert!(d.paras.iter().all(|p| !p.section_break));
    }

    #[test]
    fn adjacent_tables_merge_like_word_rows() {
        // Word writes \row\pard\trowd between the rows of ONE table, so back-to-back tables are
        // indistinguishable from more rows; they merge (splitting here broke every multi-row table).
        let rtf = concat!(
            r"{\rtf1\ansi\pard before\par",
            r"\trowd\cellx9026\pard\intbl one\cell\row\pard",
            r"\trowd\cellx9026\pard\intbl two\cell\row\pard",
            r"\pard after\par}"
        );
        let m = read(rtf.as_bytes()).unwrap();
        let tables: Vec<&Table> = m.paras.iter().filter_map(|p| p.table.as_ref()).collect();
        assert_eq!(tables.len(), 1);
        assert_eq!(tables[0].rows, vec![vec!["one".to_string()], vec!["two".to_string()]]);
    }

    #[test]
    fn header_footer_read_and_round_trip() {
        let rtf = concat!(
            r"{\rtf1\ansi\pard body\par",
            r"{\header\pard HEAD\par}{\footer\pard FOOT {\field{\*\fldinst PAGE}{\fldrslt 1}}\par}",
            r"{\headerf\pard FIRST\par}}"
        );
        let m = read(rtf.as_bytes()).unwrap();
        assert_eq!(m.header, "HEAD");
        assert!(m.footer.starts_with("FOOT"), "{}", m.footer);
        assert_eq!(m.first_header, "FIRST");
        assert!(m.first_page);
        assert!(m.paras.iter().all(|p| !p.text().contains("HEAD")), "header text stays out of the body");
        let back = read(&write(&m)).unwrap();
        assert_eq!(back.header, "HEAD");
        assert!(back.footer.starts_with("FOOT"), "{}", back.footer);
        assert_eq!(back.first_header, "FIRST");
    }

    #[test]
    fn reads_underline_kinds_spacing_and_small_caps() {
        let rs = runs_of(
            concat!(
                r"{\rtf1\ansi\deff0{\fonttbl{\f0 Calibri;}}\pard\fs22{\ul single }{\uldb double }{\uld dotted }{\ulwave wavy }",
                r"{\uldash dashed }{\ulthdash thick-dashed }{\expndtw60 wide }{\expndtw-30 tight }{\expnd2 quarter }{\scaps small }plain\par}"
            ),
        );
        let got: Vec<(&str, bool, i32, f32, bool)> = rs.iter().map(|r| (r.text.trim(), r.u, r.u_style, r.spacing, r.small_caps)).collect();
        assert_eq!(
            got,
            [
                ("single", true, 0, 0.0, false),
                ("double", true, 1, 0.0, false),
                ("dotted", true, 2, 0.0, false),
                ("wavy", true, 3, 0.0, false),
                // \uldash and \ulthdash are the same kind here, so the runs join.
                ("dashed thick-dashed", true, 4, 0.0, false),
                ("wide", false, 0, 3.0, false),
                ("tight", false, 0, -1.5, false),
                ("quarter", false, 0, 0.5, false),
                ("small", false, 0, 0.0, true),
                ("plain", false, 0, 0.0, false),
            ]
        );
    }

    #[test]
    fn ulnone_scaps0_and_plain_turn_them_off() {
        let rs = runs_of(r"{\rtf1\ansi\pard{\ulwave\scaps\expndtw40 on}\ulnone\scaps0\expndtw0 off {\uldb\scaps again}\plain reset\par}");
        let got: Vec<(&str, bool, i32, bool, f32)> = rs.iter().map(|r| (r.text.trim(), r.u, r.u_style, r.small_caps, r.spacing)).collect();
        assert_eq!(got, [("on", true, 3, true, 2.0), ("off", false, 0, false, 0.0), ("again", true, 1, true, 0.0), ("reset", false, 0, false, 0.0)]);
    }

    #[test]
    fn writes_and_rereads_underline_kinds_spacing_and_small_caps() {
        let runs = vec![
            Run { u: true, u_style: 1, ..Run::plain("double ") },
            Run { u: true, u_style: 2, ..Run::plain("dotted ") },
            Run { u: true, u_style: 3, spacing: 2.5, ..Run::plain("wavy ") },
            Run { u: true, u_style: 4, spacing: -0.75, small_caps: true, ..Run::plain("dashed") },
        ];
        let doc = Doc::new(vec![Para::new(PStyle::Body, runs.clone())], Looks::default_looks());
        let bytes = write(&doc);
        let text = String::from_utf8_lossy(&bytes);
        for word in [r"\uldb", r"\uld", r"\ulwave", r"\uldash", r"\expndtw50", r"\expndtw-15", r"\scaps"] {
            assert!(text.contains(word), "{word} in {text}");
        }
        let back = read(&bytes).unwrap();
        let got: Vec<(String, bool, i32, f32, bool)> =
            back.paras[0].runs.iter().map(|r| (r.text.clone(), r.u, r.u_style, r.spacing, r.small_caps)).collect();
        let want: Vec<(String, bool, i32, f32, bool)> = runs.iter().map(|r| (r.text.clone(), r.u, r.u_style, r.spacing, r.small_caps)).collect();
        assert_eq!(got, want);
    }

    #[test]
    fn heading_5_and_6_looks_and_writing() {
        let doc = read(br"{\rtf1\ansi\pard text\par}").unwrap();
        assert!(doc.looks.style(PStyle::H5).is_some_and(|l| l.italic && l.size_pt == 11.0));
        assert!(doc.looks.style(PStyle::H6).is_some_and(|l| l.size_pt == 11.0));
        // The styles keep their name and look, and each paragraph says its look too.
        let doc = Doc::new(
            vec![Para::text_para(PStyle::H5, "Five"), Para::text_para(PStyle::H6, "Six")],
            Looks::default_looks(),
        );
        let text = String::from_utf8_lossy(&write(&doc)).into_owned();
        assert!(text.contains(r"\fs22 \i {Five}") && text.contains("heading 5;"), "{text}");
        assert!(text.contains(r"\fs22 {Six}") && text.contains("heading 6;"), "{text}");
        let back = read(&write(&doc)).unwrap();
        assert_eq!((back.paras[0].style, back.paras[1].style), (PStyle::H5, PStyle::H6));
        assert_eq!(back.looks.style(PStyle::H5).unwrap().font, "Calibri Light");
    }
}
