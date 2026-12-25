//! Other workbooks that formulas read: `[1]Sales!B2`, `'C:/reports/[march.xlsx]Sales'!B2`. A file holds the values that the
//! cells of these workbooks had. Formulas calculate with them; the app does not open the other file.

use crate::sheet::Sheet;
use crate::xml::{self, esc, Node};
use crate::Value;
use std::collections::BTreeMap;

/// A sheet of another workbook with the values that it had.
#[derive(Debug, Default)]
pub struct LinkedSheet {
    pub name: String,
    pub cells: BTreeMap<(u32, u32), Value>,
}

impl LinkedSheet {
    pub fn rows(&self) -> u32 {
        self.cells.keys().next_back().map_or(0, |k| k.0 + 1)
    }

    pub fn cols(&self) -> u32 {
        self.cells.keys().map(|k| k.1 + 1).max().unwrap_or(0)
    }
}

/// The workbooks that a workbook reads, in the order that `[1]`, `[2]` ... name them.
#[derive(Debug, Default)]
pub struct Linked {
    pub books: Vec<LinkedBook>,
}

#[derive(Debug, Default)]
pub struct LinkedBook {
    /// Where the file is, as the workbook says it.
    pub target: String,
    /// Its sheets with the values that the file has. The name of each one is "[2]Sales".
    pub sheets: Vec<LinkedSheet>,
    /// Names of the workbook and what they stand for ("[2]Sales!$A$1:$A$9").
    names: Vec<(String, String)>,
    /// The part of an Excel file and its relationships.
    part: Option<(String, String)>,
}

/// The parts of "C:/reports/[march.xlsx]Sales": folder, file, sheet.
fn split(name: &str) -> Option<(&str, &str, &str)> {
    let (dir, rest) = name.split_once('[')?;
    let (file, sheet) = rest.split_once(']')?;
    Some((dir, file, sheet))
}

/// "my%20file" is "my file".
fn decoded(s: &str) -> String {
    String::from_utf8_lossy(&crate::docs::html::percent_decode(s)).into_owned()
}

/// The name of a file at the end of an address, without the codes of a web address.
fn file_of(target: &str) -> String {
    let t = target.replace('\\', "/");
    decoded(t.rsplit('/').next().unwrap_or(&t)).to_lowercase()
}

fn same_place(a: &str, b: &str) -> bool {
    let n = |t: &str| decoded(&t.replace('\\', "/")).trim_start_matches("file:").trim_start_matches('/').to_lowercase();
    n(a) == n(b)
}

impl Linked {
    /// The place in the list of the workbook that a name with brackets means.
    fn book_of(&self, dir: &str, file: &str) -> Option<usize> {
        if let (true, Ok(n)) = (dir.is_empty(), file.parse::<usize>()) {
            return n.checked_sub(1).filter(|k| *k < self.books.len());
        }
        let whole = format!("{dir}{file}");
        self.books.iter().position(|b| same_place(&b.target, &whole)).or_else(|| self.books.iter().position(|b| file_of(&b.target) == file.to_lowercase()))
    }

    /// The sheet of another workbook that a formula names.
    pub(crate) fn sheet(&self, name: &str) -> Option<&LinkedSheet> {
        let (dir, file, sheet) = split(name)?;
        let k = self.book_of(dir, file)?;
        let want = format!("[{}]{}", k + 1, sheet).to_lowercase();
        self.books[k].sheets.iter().find(|s| s.name.to_lowercase() == want)
    }

    /// What a name of another workbook stands for: `[1]!Rate`, `[1]Sales!Rate`.
    pub(crate) fn name(&self, book: &str, word: &str) -> Option<&str> {
        let (dir, file, _) = split(book)?;
        let b = &self.books[self.book_of(dir, file)?];
        b.names.iter().find(|n| n.0.eq_ignore_ascii_case(word)).map(|n| n.1.as_str())
    }

    /// Adds a workbook and gives its place in the list.
    fn add(&mut self, target: &str) -> usize {
        if let Some(k) = self.books.iter().position(|b| same_place(&b.target, target)) {
            return k;
        }
        self.books.push(LinkedBook { target: target.to_string(), ..Default::default() });
        self.books.len() - 1
    }

    /// Takes the tables out of `sheets` in which an OpenDocument file has the cells of other files: 'file:///c/book.ods'#Sales.
    pub(crate) fn from_odf(sheets: &mut Vec<Sheet>) -> Linked {
        let mut out = Linked::default();
        let mut k = 0;
        while k < sheets.len() {
            let Some((file, sheet)) = sheets[k].name.strip_prefix('\'').and_then(|n| n.split_once("'#")).map(|(f, s)| (f.replace("''", "'"), s.trim_start_matches('$').to_string())) else {
                k += 1;
                continue;
            };
            let s = sheets.remove(k);
            let b = out.add(&file);
            let cells = s.entries().into_iter().map(|(r, c, _)| ((r, c), s.value(r, c))).collect();
            out.books[b].sheets.push(LinkedSheet { name: format!("[{}]{sheet}", b + 1), cells });
        }
        out
    }

    /// Reads one workbook of the list of an Excel file: its part, and the relationships of the part.
    pub(crate) fn read(&mut self, part: &str, rels: &str) {
        let no = self.books.len() + 1;
        let mut book = LinkedBook { part: Some((part.to_string(), rels.to_string())), ..Default::default() };
        let root = xml::parse_lenient(part.as_bytes()).unwrap_or_default();
        if let Some(b) = root.all_local("externalBook").first() {
            let id = b.attrs.iter().find(|(k, _)| k.ends_with(":id")).map(|a| a.1.as_str());
            book.target = xml::parse_lenient(rels.as_bytes())
                .ok()
                .and_then(|r| r.all_local("Relationship").iter().find(|r| r.attr("Id") == id).and_then(|r| r.attr("Target").map(str::to_string)))
                .unwrap_or_default();
            let names: Vec<&str> = b.all_local("sheetName").iter().map(|n| n.attr("val").unwrap_or("")).collect();
            book.sheets = names.iter().map(|n| LinkedSheet { name: format!("[{no}]{n}"), ..Default::default() }).collect();
            for d in b.all_local("sheetData") {
                let Some(s) = d.attr("sheetId").and_then(|i| i.parse::<usize>().ok()).and_then(|i| book.sheets.get_mut(i)) else { continue };
                d.all_local("cell").iter().for_each(|c| set_cell(s, c));
            }
            for n in b.all_local("definedName") {
                let (Some(name), Some(to)) = (n.attr("name"), n.attr("refersTo")) else { continue };
                // "=Sales!$A$1" of that workbook.
                let own = |sheet: &str| Some(if split(sheet).is_some() { sheet.to_string() } else { format!("[{no}]{sheet}") });
                book.names.push((name.to_string(), sheet_names(to.trim_start_matches('='), &own)));
            }
        }
        self.books.push(book);
    }

    /// The parts of an Excel file: the part of each workbook and its relationships.
    pub(crate) fn parts(&self) -> Vec<(String, String)> {
        self.books.iter().map(|b| b.part.clone().unwrap_or_else(|| b.made())).collect()
    }

    /// The tables of an OpenDocument file with the values of the other files.
    pub(crate) fn odf(&self) -> String {
        let mut x = String::new();
        for b in &self.books {
            for s in &b.sheets {
                let Some((_, _, sheet)) = split(&s.name) else { continue };
                let href = address(&b.target);
                let name = format!("'{}'#{sheet}", href.replace('\'', "''"));
                x += &format!(
                    "<table:table table:name=\"{}\" table:print=\"false\" table:style-name=\"ta_extref\"><table:table-source xlink:type=\"simple\" xlink:href=\"{}\" table:table-name=\"{}\" table:mode=\"copy-results-only\"/>",
                    esc(&name), esc(&href), esc(sheet)
                );
                let cols = s.cols().max(1);
                x += &format!("<table:table-column table:number-columns-repeated=\"{cols}\"/>");
                let mut at = 0;
                for r in 0..s.rows().max(1) {
                    if s.cells.range((r, 0)..(r + 1, 0)).next().is_none() && r + 1 < s.rows() {
                        at += 1;
                        continue;
                    }
                    if at > 0 {
                        x += &format!("<table:table-row table:number-rows-repeated=\"{at}\"><table:table-cell table:number-columns-repeated=\"{cols}\"/></table:table-row>");
                        at = 0;
                    }
                    x += "<table:table-row>";
                    for c in 0..cols {
                        x += &match s.cells.get(&(r, c)) {
                            None => "<table:table-cell/>".to_string(),
                            Some(Value::Number(n)) => format!("<table:table-cell office:value-type=\"float\" office:value=\"{n}\"/>"),
                            Some(Value::Bool(b)) => format!("<table:table-cell office:value-type=\"boolean\" office:boolean-value=\"{b}\"/>"),
                            Some(Value::Text(t) | Value::Error(t)) => format!("<table:table-cell office:value-type=\"string\"><text:p>{}</text:p></table:table-cell>", esc(t)),
                        };
                    }
                    x += "</table:table-row>";
                }
                x += "</table:table>";
            }
        }
        x
    }
}

/// An address for an OpenDocument file: "file:///C:/reports/march.xlsx".
fn address(target: &str) -> String {
    let t = target.replace('\\', "/");
    let drive = t.as_bytes().get(1) == Some(&b':');
    if t.starts_with("//") { format!("file:{t}") } else if t.starts_with('/') { format!("file://{t}") } else if drive { format!("file:///{t}") } else { t }
}

fn set_cell(s: &mut LinkedSheet, c: &Node) {
    let Some(at) = c.attr("r").and_then(crate::parse_ref) else { return };
    let v = c.all_local("v").first().map(|v| v.text.clone()).unwrap_or_default();
    let value = match c.attr("t") {
        _ if v.is_empty() => return,
        Some("b") => Value::Bool(v.trim() == "1"),
        Some("n") | None => match v.trim().parse() { Ok(n) => Value::Number(n), Err(_) => Value::Text(v) },
        Some("e") => Value::Error(v.trim().to_string()),
        _ => Value::Text(v),
    };
    s.cells.insert(at, value);
}

impl LinkedBook {
    fn made(&self) -> (String, String) {
        const HDR: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>";
        const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
        let mut names = String::new();
        let mut data = String::new();
        for (i, s) in self.sheets.iter().enumerate() {
            names += &format!("<sheetName val=\"{}\"/>", esc(split(&s.name).map_or("", |n| n.2)));
            data += &format!("<sheetData sheetId=\"{i}\">");
            let mut last = None;
            for (&(r, c), v) in &s.cells {
                if last != Some(r) {
                    data += &format!("{}<row r=\"{}\">", if last.is_some() { "</row>" } else { "" }, r + 1);
                    last = Some(r);
                }
                let (t, v) = match v {
                    Value::Number(n) => ("", n.to_string()),
                    Value::Bool(b) => (" t=\"b\"", u8::from(*b).to_string()),
                    Value::Text(t) => (" t=\"str\"", t.clone()),
                    Value::Error(t) => (" t=\"e\"", t.clone()),
                };
                data += &format!("<cell r=\"{}\"{t}><v>{}</v></cell>", crate::ref_name(r, c), esc(&v));
            }
            data += if last.is_some() { "</row>" } else { "" };
            data += "</sheetData>";
        }
        (
            format!("{HDR}<externalLink xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\"><externalBook xmlns:r=\"{R}\" r:id=\"rId1\"><sheetNames>{names}</sheetNames><sheetDataSet>{data}</sheetDataSet></externalBook></externalLink>"),
            format!("{HDR}<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"{R}/externalLinkPath\" Target=\"{}\" TargetMode=\"External\"/></Relationships>", esc(&self.target)),
        )
    }
}

/// Changes the names of sheets before "!" in a formula: `f` gets each one without its quotes ("[1]Sales", "My data").
pub(crate) fn sheet_names(formula: &str, f: &dyn Fn(&str) -> Option<String>) -> String {
    let s: Vec<char> = formula.chars().collect();
    let word = |c: char| c.is_alphanumeric() || matches!(c, '_' | '.' | '?' | '\\');
    let mut out = String::with_capacity(formula.len());
    let mut i = 0;
    let quoted = |n: &str| {
        let own = split(n);
        let bare = |t: &str| !t.is_empty() && t.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.')) && !t.starts_with(|c: char| c.is_ascii_digit());
        match own {
            Some(("", b, sheet)) if (bare(b) || b.bytes().all(|c| c.is_ascii_digit())) && (sheet.is_empty() || bare(sheet)) => n.to_string(),
            None if crate::refs::sheet_ref_name(n) == n => n.to_string(),
            _ => format!("'{}'", n.replace('\'', "''")),
        }
    };
    while i < s.len() {
        let start = i;
        let mut name = None;
        match s[i] {
            '"' | '\'' => {
                let q = s[i];
                i += 1;
                while i < s.len() && (s[i] != q || s.get(i + 1) == Some(&q)) {
                    i += if s[i] == q { 2 } else { 1 };
                }
                i = (i + 1).min(s.len());
                if q == '\'' && s.get(i) == Some(&'!') {
                    name = Some(s[start + 1..i - 1].iter().collect::<String>().replace("''", "'"));
                }
            }
            c if c == '[' || word(c) => {
                if c == '[' {
                    let mut deep = 0;
                    while i < s.len() {
                        deep += match s[i] { '[' => 1, ']' => -1, _ => 0 };
                        i += 1;
                        if deep == 0 {
                            break;
                        }
                    }
                }
                while i < s.len() && word(s[i]) {
                    i += 1;
                }
                if s.get(i) == Some(&'!') {
                    name = Some(s[start..i].iter().collect());
                }
            }
            _ => i += 1,
        }
        match name.as_deref().and_then(f) {
            Some(new) => out += &quoted(&new),
            None => out.extend(&s[start..i]),
        }
    }
    out
}

/// The sheets as an Excel file (`excel`) or an OpenDocument file has them: `[1]Sales` in the first one, the address of the file
/// in the other. None: no formula names another workbook in the other form.
pub(crate) fn fitted(sheets: &[Sheet], excel: bool) -> Option<Vec<Sheet>> {
    let linked = sheets.first()?.linked.clone();
    if linked.books.is_empty() {
        return None;
    }
    let to = |n: &str| -> Option<String> {
        let (dir, file, sheet) = split(n)?;
        let k = linked.book_of(dir, file)?;
        if excel {
            return Some(format!("[{}]{sheet}", k + 1)).filter(|t| t != n);
        }
        let a = address(&linked.books[k].target);
        let (dir, file) = a.rfind('/').map_or(("", a.as_str()), |i| a.split_at(i + 1));
        Some(format!("{dir}[{file}]{sheet}"))
    };
    let fix = |f: &str| if f.contains('[') { sheet_names(f, &to) } else { f.to_string() };
    let mut out = sheets.to_vec();
    for s in &mut out {
        s.reword(&fix);
        s.own_names.iter_mut().for_each(|n| n.1 = fix(&n.1));
        s.validations.iter_mut().for_each(|v| v.fix(&fix));
        s.cond.iter_mut().for_each(|c| c.fix(&fix));
        if s.names.iter().any(|n| n.1.contains('[')) {
            s.names = std::sync::Arc::new(s.names.iter().map(|n| (n.0.clone(), fix(&n.1))).collect());
        }
    }
    Some(out)
}
