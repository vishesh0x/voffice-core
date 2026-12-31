//! Sheet files that are text, not Excel's binary or zip forms: "XML Spreadsheet 2003" (SpreadsheetML, written by Excel
//! 2003 and by many web exports, often with an .xls name), and tab- or comma-separated text that a web site gave an .xls
//! or .xlsx name. The .xls and .xlsx readers come here when the bytes are not an OLE2 or zip file.

use crate::refs::col_name;
use crate::sheet::{CellFmt, Sheet};
use crate::spreadsheetml_more as more;
use crate::xml::{self, Node};
use std::collections::HashMap;

const MAX_ROWS: u32 = 1_048_576;
const MAX_COLS: u32 = 16_384;

/// True when `bytes` start an XML Spreadsheet 2003 file.
pub fn is_spreadsheet_ml(bytes: &[u8]) -> bool {
    let head = crate::office_logic::decode_text(&bytes[..bytes.len().min(4096)]);
    head.contains("urn:schemas-microsoft-com:office:spreadsheet") && head.contains("Workbook")
}

/// The sheets of a sheet file that is text: SpreadsheetML, else CSV or TSV text. None when the bytes are not text.
pub fn read_text_sheets(bytes: &[u8]) -> Option<Vec<Sheet>> {
    if is_spreadsheet_ml(bytes) {
        return read(bytes).ok();
    }
    if let Some(s) = crate::sylk::read(bytes) {
        return Some(vec![s]);
    }
    if let Some(s) = crate::html_sheet::read(bytes) {
        return Some(s);
    }
    if bytes.is_empty() || crate::office_logic::looks_binary(bytes) {
        return None;
    }
    Some(vec![crate::csv::read(&crate::office_logic::decode_text(bytes))])
}

/// The name without its prefix ("ss:Row" -> "Row").
fn local(name: &str) -> &str {
    name.rsplit(':').next().unwrap_or(name)
}

pub(crate) fn attr<'a>(n: &'a Node, key: &str) -> Option<&'a str> {
    n.attrs.iter().find(|(k, _)| local(k) == key).map(|(_, v)| v.as_str())
}

pub(crate) fn kids<'a>(n: &'a Node, name: &'a str) -> impl Iterator<Item = &'a Node> + 'a {
    n.children.iter().filter(move |c| local(&c.name) == name)
}

/// All the text inside a node (a Data element may hold HTML formatting: <B>, <Font>).
pub(crate) fn all_text(n: &Node) -> String {
    let mut out = String::new();
    for item in &n.order {
        match item {
            xml::Item::Text(t) => out.push_str(t),
            xml::Item::Child(i) => {
                let c = &n.children[*i];
                if local(&c.name).eq_ignore_ascii_case("br") {
                    out.push('\n');
                } else {
                    out.push_str(&all_text(c));
                }
            }
        }
    }
    if out.is_empty() {
        out = n.text.clone();
    }
    out
}

fn index(n: &Node, key: &str) -> Option<u32> {
    attr(n, key).and_then(|v| v.trim().parse::<u32>().ok()).filter(|v| *v >= 1).map(|v| v - 1)
}

/// A number format of a SpreadsheetML style: its named formats, or a format code.
pub(crate) fn num_format(code: &str) -> (u8, Option<String>) {
    match code {
        "" | "General" => (0, None),
        "General Number" => (0, None),
        "Short Date" | "Medium Date" | "Long Date" => (5, None),
        "General Date" => (9, None),
        "Short Time" | "Medium Time" => (16, Some("h:mm".into())),
        "Long Time" => (8, None),
        "Fixed" => (1, None),
        "Standard" => (4, None),
        "Percent" => (13, None),
        "Scientific" => (11, None),
        "Currency" | "Euro Currency" => (16, Some("#,##0.00".into())),
        "Yes/No" | "True/False" | "On/Off" => (0, None),
        _ => match crate::numfmt::code_of_text(code) {
            16 => (16, Some(code.to_string())),
            c => (c, None),
        },
    }
}

/// "=R[-1]C+RC[2]*R1C1" (relative and absolute R1C1 references from cell (r, c)) -> "=A1+C2*$A$1". None when a
/// reference cannot be turned into A1 form.
pub fn r1c1_to_a1(f: &str, r: u32, c: u32) -> Option<String> {
    let chars: Vec<char> = f.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    let part = |chars: &[char], i: &mut usize, here: u32| -> Option<(i64, bool)> {
        // After R or C: [n] relative, n absolute, nothing = this row / column.
        if chars.get(*i) == Some(&'[') {
            let start = *i + 1;
            let end = start + chars[start..].iter().position(|&ch| ch == ']')?;
            let n: i64 = chars[start..end].iter().collect::<String>().parse().ok()?;
            *i = end + 1;
            Some((here as i64 + n, false))
        } else {
            let start = *i;
            while chars.get(*i).is_some_and(|ch| ch.is_ascii_digit()) {
                *i += 1;
            }
            if *i == start {
                Some((here as i64, false))
            } else {
                let n: i64 = chars[start..*i].iter().collect::<String>().parse().ok()?;
                Some((n - 1, true))
            }
        }
    };
    while i < chars.len() {
        let ch = chars[i];
        if ch == '"' || ch == '\'' {
            out.push(ch);
            i += 1;
            while i < chars.len() {
                out.push(chars[i]);
                i += 1;
                if chars[i - 1] == ch {
                    break;
                }
            }
            continue;
        }
        let word_before = i > 0 && (chars[i - 1].is_alphanumeric() || chars[i - 1] == '_' || chars[i - 1] == '.');
        if (ch == 'R' || ch == 'r') && !word_before {
            let mut j = i + 1;
            let save = j;
            if let Some((row, row_abs)) = part(&chars, &mut j, r) {
                if chars.get(j).is_some_and(|x| *x == 'C' || *x == 'c') {
                    let mut k = j + 1;
                    if let Some((col, col_abs)) = part(&chars, &mut k, c) {
                        let next_word = chars.get(k).is_some_and(|x| x.is_alphanumeric() || *x == '_' || *x == '(');
                        if !next_word {
                            if !(0..MAX_ROWS as i64).contains(&row) || !(0..MAX_COLS as i64).contains(&col) {
                                return None;
                            }
                            out.push_str(&format!(
                                "{}{}{}{}",
                                if col_abs { "$" } else { "" },
                                col_name(col as u32),
                                if row_abs { "$" } else { "" },
                                row + 1
                            ));
                            i = k;
                            continue;
                        }
                    }
                }
            }
            let _ = save;
        }
        // R1:R2 is whole rows and C[-1] a whole column, which A1 form always writes with both ends.
        if matches!(ch, 'R' | 'r' | 'C' | 'c') && !word_before {
            let rows = matches!(ch, 'R' | 'r');
            let one = |i: &mut usize| -> Option<String> {
                let from = *i + 1;
                let mut j = from;
                let (n, fixed) = part(&chars, &mut j, if rows { r } else { c })?;
                let word = chars.get(j).is_some_and(|x| x.is_alphanumeric() || matches!(x, '_' | '(' | '.' | '!'));
                if j == from || word || n < 0 || n >= if rows { MAX_ROWS } else { MAX_COLS } as i64 {
                    return None;
                }
                *i = j;
                Some(format!("{}{}", if fixed { "$" } else { "" }, if rows { (n + 1).to_string() } else { col_name(n as u32) }))
            };
            let mut j = i;
            if let Some(a) = one(&mut j) {
                let mut b = None;
                if chars.get(j) == Some(&':') && chars.get(j + 1).is_some_and(|x| x.eq_ignore_ascii_case(&ch)) {
                    let mut k = j + 1;
                    b = one(&mut k);
                    if b.is_some() {
                        j = k;
                    }
                }
                out.push_str(&format!("{a}:{}", b.unwrap_or_else(|| a.clone())));
                i = j;
                continue;
            }
        }
        out.push(ch);
        i += 1;
    }
    Some(out)
}

/// Reads an XML Spreadsheet 2003 file: sheets, cells (numbers, text, Booleans, dates, errors), formulas (R1C1 turned
/// into A1, with the saved value kept), merges, hidden rows and columns, row heights, column widths, and what
/// `spreadsheetml_more` reads.
pub fn read(bytes: &[u8]) -> Result<Vec<Sheet>, String> {
    let doc = xml::parse(bytes).map_err(|e| format!("Not an XML spreadsheet: {e}"))?;
    let wb = if local(&doc.name) == "Workbook" { &doc } else { return Err("Not an XML spreadsheet".into()) };
    let (styles, usual) = more::styles(wb);
    let names: std::sync::Arc<Vec<_>> = std::sync::Arc::new(more::names(wb).into_iter().filter(|n| more::print_name(&n.0).is_none()).collect());
    let book = kids(wb, "ExcelWorkbook").next();
    let book_number = |k: &str| book.and_then(|b| kids(b, k).next()).and_then(|n| n.text.trim().parse::<usize>().ok());
    let active = book_number("ActiveSheet").unwrap_or(0);
    let mut sheets = Vec::new();
    for ws in kids(wb, "Worksheet") {
        let mut sh = Sheet::named(attr(ws, "Name").filter(|n| !n.is_empty()).unwrap_or(&format!("Sheet{}", sheets.len() + 1)));
        sh.usual_look = usual;
        sh.names = names.clone();
        for (name, to) in more::names(ws) {
            match more::print_name(&name) {
                None => sh.own_names.push((name, to)),
                Some("") => {}
                Some(name) => sh.print.names.push((name.to_string(), to)),
            }
        }
        // The styles of whole columns and rows.
        let mut col_styles: HashMap<u32, &str> = HashMap::new();
        let looked = |id: Option<&str>| id.and_then(|id| styles.get(id)).filter(|s| !s.0.is_plain() || s.1.is_some());
        // The usual style of the file is that of each cell without one.
        let default = looked(Some("Default"));
        if let Some(table) = kids(ws, "Table").next() {
            let points = |k: &str| attr(table, k).and_then(|v| v.trim().parse::<f32>().ok()).filter(|w| w.is_finite() && *w > 0.0);
            sh.usual_col = points("DefaultColumnWidth").map(|w| w / 5.25);
            sh.usual_row = points("DefaultRowHeight").filter(|h| *h <= 409.0);
            if let Some((f, t)) = looked(attr(table, "StyleID")).or(default) {
                sh.bands.add(false, 0, MAX_COLS - 1, *f, t.clone());
            }
            let mut col = 0u32;
            for cn in kids(table, "Column") {
                col = index(cn, "Index").unwrap_or(col);
                let span = attr(cn, "Span").and_then(|v| v.trim().parse::<u32>().ok()).unwrap_or(0).min(MAX_COLS);
                for k in 0..=span {
                    let cc = col + k;
                    if cc >= MAX_COLS {
                        break;
                    }
                    // Width in points; a character is about 7 pixels wide at the default size.
                    if let Some(w) = attr(cn, "Width").and_then(|v| v.trim().parse::<f32>().ok()).filter(|w| w.is_finite() && *w > 0.0) {
                        sh.set_col_width(cc, Some(w / 5.25));
                    }
                    if attr(cn, "Hidden") == Some("1") {
                        sh.hidden_cols.insert(cc);
                    }
                    if let Some(id) = attr(cn, "StyleID") {
                        col_styles.insert(cc, id);
                    }
                }
                col = col.saturating_add(span + 1);
            }
            // The columns with a style of their own, between those that have the style of the table.
            if !col_styles.is_empty() {
                let rest = sh.bands.list(false).next().map(|b| (b.2, b.3.cloned()));
                sh.bands = Default::default();
                let mut at = 0;
                let mut own: Vec<u32> = col_styles.keys().copied().collect();
                own.sort_unstable();
                for c in own {
                    if let (Some((f, t)), true) = (&rest, c > at) {
                        sh.bands.add(false, at, c - 1, *f, t.clone());
                    }
                    if let Some((f, t)) = looked(col_styles.get(&c).copied()) {
                        sh.bands.add(false, c, c, *f, t.clone());
                    }
                    at = c + 1;
                }
                if let (Some((f, t)), true) = (&rest, at < MAX_COLS) {
                    sh.bands.add(false, at, MAX_COLS - 1, *f, t.clone());
                }
            }
            let mut row = 0u32;
            // The ranges of the array formulas: first row and column, last row and column.
            let mut arrays: Vec<[u32; 4]> = Vec::new();
            for rn in kids(table, "Row") {
                row = index(rn, "Index").unwrap_or(row);
                if row >= MAX_ROWS {
                    break;
                }
                // A row can stand for the ones below it too.
                let span = attr(rn, "Span").and_then(|v| v.trim().parse::<u32>().ok()).unwrap_or(0).min(MAX_ROWS - 1 - row);
                if attr(rn, "Hidden") == Some("1") {
                    sh.hidden_rows.extend(row..=row + span.min(100_000));
                }
                if let Some((f, t)) = looked(attr(rn, "StyleID")) {
                    sh.bands.add(true, row, row + span, *f, t.clone());
                }
                if let Some(h) = attr(rn, "Height").and_then(|v| v.trim().parse::<f32>().ok()).filter(|h| h.is_finite() && *h > 0.0) {
                    if attr(rn, "AutoFitHeight") != Some("1") {
                        sh.row_heights.extend((row..=row + span.min(100_000)).map(|r| (r, h.min(409.0))));
                    }
                }
                let mut c = 0u32;
                for cell in kids(rn, "Cell") {
                    c = index(cell, "Index").unwrap_or(c);
                    if c >= MAX_COLS {
                        break;
                    }
                    let across = attr(cell, "MergeAcross").and_then(|v| v.trim().parse::<u32>().ok()).unwrap_or(0);
                    let down = attr(cell, "MergeDown").and_then(|v| v.trim().parse::<u32>().ok()).unwrap_or(0);
                    if across > 0 || down > 0 {
                        sh.merges.push([row, c, row.saturating_add(down), c.saturating_add(across)]);
                    }
                    let data = kids(cell, "Data").next();
                    let kind = data.and_then(|d| attr(d, "Type")).unwrap_or("String");
                    let text = data.map(all_text).unwrap_or_default();
                    let value: Option<crate::Value> = data.map(|_| match kind {
                        "Number" => text.trim().parse::<f64>().map(crate::Value::Number).unwrap_or_else(|_| crate::Value::Text(text.clone())),
                        "Boolean" => crate::Value::Bool(text.trim() == "1" || text.trim().eq_ignore_ascii_case("true")),
                        "DateTime" => crate::numfmt::date_serial(text.trim()).map(crate::Value::Number).unwrap_or_else(|| crate::Value::Text(text.clone())),
                        "Error" => crate::Value::Error(text.trim().to_string()),
                        _ => crate::Value::Text(text.clone()),
                    });
                    let formula = attr(cell, "Formula").and_then(|f| r1c1_to_a1(f, row, c)).filter(|f| f.starts_with('='));
                    match (formula, &value) {
                        (Some(f), _) => {
                            // An array formula names its range from the cell itself: "RC:R[2]C".
                            match attr(cell, "ArrayRange").and_then(|a| r1c1_to_a1(&format!("={a}"), row, c)).map(|a| a.replace(['=', '$'], "")) {
                                Some(a) => {
                                    let (a, b) = a.split_once(':').unwrap_or((&a, &a));
                                    let (a, b) = (crate::refs::parse_ref(a).unwrap_or((row, c)), crate::refs::parse_ref(b).unwrap_or((row, c)));
                                    sh.set_array_formula(row, c, &f, b.0.saturating_sub(a.0) + 1, b.1.saturating_sub(a.1) + 1);
                                    arrays.push([row, c, b.0.max(row), b.1.max(c)]);
                                }
                                None => sh.set_plain_formula(row, c, &f, false),
                            }
                            if let Some(v) = value.clone() {
                                sh.saved_values.insert((row, c), v);
                            }
                        }
                        (None, Some(v)) if arrays.iter().any(|a| row >= a[0] && row <= a[2] && c >= a[1] && c <= a[3]) => {
                            sh.saved_values.insert((row, c), v.clone());
                        }
                        (None, Some(crate::Value::Number(n))) => sh.set(row, c, &n.to_string()),
                        (None, Some(crate::Value::Bool(b))) => sh.set(row, c, if *b { "TRUE" } else { "FALSE" }),
                        (None, Some(crate::Value::Error(e))) => sh.set(row, c, e),
                        (None, Some(crate::Value::Text(t))) => sh.set_text(row, c, t),
                        (None, None) => {}
                    }
                    more::cell_extras(cell, (row, c), &mut sh);
                    let style = attr(cell, "StyleID").or_else(|| attr(rn, "StyleID")).or_else(|| col_styles.get(&c).copied()).or(Some("Default"));
                    if let Some((mut f, custom)) = style.and_then(|s| styles.get(s)).cloned() {
                        // The cells that a merge covers have the same lines.
                        if (across > 0 || down > 0) && f.border.iter().any(|b| b.style != 0) && u64::from(across + 1) * u64::from(down.min(MAX_ROWS) + 1) <= 10_000 {
                            for (r2, c2) in (row..=row + down).flat_map(|r| (c..=c + across).map(move |c| (r, c))).skip(1).filter(|p| p.0 < MAX_ROWS && p.1 < MAX_COLS) {
                                sh.put_fmt(r2, c2, f);
                            }
                        }
                        // A DateTime cell with no date format still shows as a date.
                        if kind == "DateTime" && f.num == 0 {
                            f.num = 5;
                        }
                        sh.put_fmt(row, c, f);
                        if let Some(t) = custom {
                            sh.num_fmt_text.insert((row, c), t);
                        }
                    } else if kind == "DateTime" {
                        sh.set_fmt(row, c, CellFmt { num: 5, ..CellFmt::default() });
                    }
                    c = c.saturating_add(across + 1);
                }
                row = row.saturating_add(span + 1);
            }
        }
        // Frozen panes and hidden sheets (x:WorksheetOptions).
        if let Some(opts) = kids(ws, "WorksheetOptions").next() {
            if kids(opts, "FreezePanes").next().is_some() {
                let num = |name: &str| kids(opts, name).next().and_then(|n| n.text.trim().parse::<u32>().ok());
                sh.freeze_rows = num("SplitHorizontal").unwrap_or(0);
                sh.freeze_cols = num("SplitVertical").unwrap_or(0);
            }
            if let Some(v) = kids(opts, "Visible").next() {
                sh.hidden = matches!(v.text.trim(), "SheetHidden" | "SheetVeryHidden");
            }
        }
        more::settings(ws, &mut sh);
        sh.active = sheets.len() == active;
        sh.keep_in_range();
        sheets.push(sh);
    }
    let mut calc = Node::new("calcPr", &[]);
    if book.is_some_and(|b| kids(b, "Iteration").next().is_some()) {
        calc.set_attr("iterate", Some("1"));
    }
    let rules = std::sync::Arc::new(crate::sheet_calc::CalcRules::of_excel(Some(&calc)));
    sheets.iter_mut().for_each(|s| s.rules = rules.clone());
    if sheets.is_empty() {
        sheets.push(Sheet::named("Sheet1"));
    }
    Ok(sheets)
}
