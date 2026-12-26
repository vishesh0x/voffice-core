//! Binary Excel files (.xlsb). The package is that of an .xlsx file, but its workbook, sheets, texts and looks are lists of
//! records and not XML. This makes the .xlsx package that says the same, so the .xlsx reader does the rest.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::io::{Cursor, Read, Write};

use crate::refs::ref_name as cell_name;
use crate::xls_formula::Links;
use crate::xml::{self, Node, esc};

const MAIN: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const HEAD: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n";
/// The most bytes that a part may have.
const MAX_PART: u64 = 512 << 20;

/// The bytes of a record, read from the start. After its end everything is 0 or nothing.
#[derive(Clone)]
pub(crate) struct Rec<'a> {
    b: &'a [u8],
}

impl<'a> Rec<'a> {
    pub fn of(b: &'a [u8]) -> Rec<'a> {
        Rec { b }
    }
    pub fn take(&mut self, n: usize) -> &'a [u8] {
        let (a, rest) = self.b.split_at(n.min(self.b.len()));
        self.b = rest;
        a
    }
    fn le(&mut self, n: usize) -> u64 {
        self.take(n).iter().rev().fold(0, |v, x| v << 8 | u64::from(*x))
    }
    pub fn u8(&mut self) -> u8 {
        self.le(1) as u8
    }
    pub fn u16(&mut self) -> u16 {
        self.le(2) as u16
    }
    pub fn u32(&mut self) -> u32 {
        self.le(4) as u32
    }
    pub fn f64(&mut self) -> f64 {
        f64::from_bits(self.le(8))
    }
    pub fn is_empty(&self) -> bool {
        self.b.is_empty()
    }
    /// `n` letters of two bytes.
    pub fn letters(&mut self, n: usize) -> String {
        String::from_utf16_lossy(&self.take(n.saturating_mul(2)).chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect::<Vec<_>>())
    }
    /// A text; None: the file says that there is none.
    pub fn maybe(&mut self) -> Option<String> {
        if self.b.len() < 4 {
            return None;
        }
        let n = self.u32();
        (n != u32::MAX).then(|| self.letters(n as usize))
    }
    pub fn text(&mut self) -> String {
        self.maybe().unwrap_or_default()
    }
    /// First row, last row, first column, last column.
    fn area(&mut self) -> [u32; 4] {
        [self.u32(), self.u32(), self.u32(), self.u32()]
    }
    /// A list of areas as the text of `sqref`, and the first cell of it.
    fn areas(&mut self) -> (String, (u32, u32)) {
        let n = self.u32() as usize;
        let mut out = String::new();
        let mut first = None;
        for _ in 0..n.min(self.b.len() / 16) {
            let a = self.area();
            let at = first.get_or_insert((a[0], a[2]));
            *at = (at.0.min(a[0]), at.1.min(a[2]));
            if !out.is_empty() {
                out.push(' ');
            }
            out += &area_name(a);
        }
        (out, first.unwrap_or_default())
    }
    /// A formula: its size, its tokens, then the size of its lists and these.
    fn formula(&mut self, links: &Links, at: (u32, u32)) -> Option<String> {
        let (len, whole) = self.tokens()?;
        links.formula(whole, len, at)
    }
    fn tokens(&mut self) -> Option<(usize, &'a [u8])> {
        let len = self.u32() as usize;
        let more = Rec { b: self.b.get(len..)? }.u32() as usize;
        let whole = self.take(len.checked_add(more)?.checked_add(4)?);
        Some((len, whole)).filter(|_| len > 0)
    }
}

/// The records of a part, in order: number and bytes.
pub(crate) fn records(b: &[u8]) -> impl Iterator<Item = (u16, Rec<'_>)> {
    let mut p = 0;
    std::iter::from_fn(move || {
        let mut op = u16::from(*b.get(p)?);
        p += 1;
        if op & 0x80 != 0 {
            op = op & 0x7F | u16::from(*b.get(p)? & 0x7F) << 7;
            p += 1;
        }
        let mut n = 0usize;
        for k in 0..4 {
            let x = *b.get(p)?;
            p += 1;
            n |= usize::from(x & 0x7F) << (7 * k);
            if x & 0x80 == 0 {
                break;
            }
        }
        let r = &b[p..b.len().min(p + n)];
        p += n;
        Some((op, Rec { b: r }))
    })
}

fn area_name(a: [u32; 4]) -> String {
    let (x, y) = (cell_name(a[0], a[2]), cell_name(a[1], a[3]));
    if x == y { x } else { format!("{x}:{y}") }
}

/// Adds ` name="value"`.
pub(crate) fn attr(out: &mut String, name: &str, v: impl std::fmt::Display) {
    let _ = write!(out, " {name}=\"{}\"", esc(&v.to_string()));
}

/// The colour that the next eight bytes say, as the attributes of a colour. None: no colour of its own.
pub(crate) fn color(r: &mut Rec) -> Option<String> {
    let (kind, index, tint) = (r.u8() >> 1, r.u8(), r.u16() as i16);
    let c = r.take(4);
    let mut out = String::new();
    match kind {
        1 => attr(&mut out, "indexed", index),
        2 if c.len() == 4 => attr(&mut out, "rgb", format!("{:02X}{:02X}{:02X}{:02X}", 255, c[0], c[1], c[2])),
        3 => attr(&mut out, "theme", index),
        _ => return None,
    }
    if tint != 0 {
        attr(&mut out, "tint", f64::from(tint) / 32767.0);
    }
    Some(out)
}

/// A text with its formats: <si>, <text>. `fonts`: the formats by number, as the parts of <rPr>.
fn rich(r: &mut Rec, tag: &str, fonts: &[String]) -> String {
    let how = r.u8();
    let text = r.text();
    let t = |s: &str| format!("<t xml:space=\"preserve\">{}</t>", esc(s));
    let mut out = format!("<{tag}>");
    if how & 1 == 0 {
        out += &t(&text);
    } else {
        let n = r.u32() as usize;
        let runs: Vec<(usize, usize)> = (0..n.min(r.b.len() / 4)).map(|_| (r.u16().into(), r.u16().into())).collect();
        let w: Vec<u16> = text.encode_utf16().collect();
        let part = |a: usize, b: usize| String::from_utf16_lossy(w.get(a.min(w.len())..b.min(w.len())).unwrap_or_default());
        if let Some(first) = runs.first().filter(|f| f.0 > 0) {
            let _ = write!(out, "<r>{}</r>", t(&part(0, first.0)));
        }
        for (k, (from, font)) in runs.iter().enumerate() {
            let s = part(*from, runs.get(k + 1).map_or(w.len(), |n| n.0));
            if !s.is_empty() {
                let look = fonts.get(*font).filter(|f| !f.is_empty()).map(|f| format!("<rPr>{f}</rPr>")).unwrap_or_default();
                let _ = write!(out, "<r>{look}{}</r>", t(&s));
            }
        }
    }
    let _ = write!(out, "</{tag}>");
    out
}

/// The .xlsx package for `bytes` when these are a binary Excel file.
pub(crate) fn from_binary(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut z = zip::ZipArchive::new(Cursor::new(bytes)).ok()?;
    let has = |z: &zip::ZipArchive<_>, n: &str| z.index_for_name(n).is_some();
    if has(&z, "xl/workbook.xml") {
        return None;
    }
    let mut types = String::new();
    z.by_name("[Content_Types].xml").ok()?.take(4 << 20).read_to_string(&mut types).ok()?;
    if !types.contains("ms-excel.sheet.binary") && !has(&z, "xl/workbook.bin") {
        return None;
    }
    to_xlsx(bytes).ok()
}

struct Package {
    parts: HashMap<String, Vec<u8>>,
    order: Vec<String>,
}

impl Package {
    fn read(bytes: &[u8]) -> Result<Package, String> {
        let mut parts = HashMap::new();
        let mut order = Vec::new();
        match zip::ZipArchive::new(Cursor::new(bytes)) {
            Ok(mut z) => {
                for i in 0..z.len().min(20_000) {
                    let Ok(f) = z.by_index(i) else { continue };
                    let Ok(name) = f.name().map(|n| n.replace('\\', "/").trim_start_matches('/').to_string()) else { continue };
                    let mut v = Vec::new();
                    let _ = f.take(MAX_PART).read_to_end(&mut v);
                    order.push(name.clone());
                    parts.insert(name, v);
                }
            }
            Err(e) => {
                for (n, v) in crate::zip_salvage::salvage(bytes) {
                    order.push(n.clone());
                    parts.insert(n, v);
                }
                if parts.is_empty() {
                    return Err(e.to_string());
                }
            }
        }
        Ok(Package { parts, order })
    }

    /// The links of a part: name of the link, last word of its kind, target in the package (or the address outside of it).
    fn rels(&self, part: &str) -> Vec<(String, String, String)> {
        let (dir, name) = part.rsplit_once('/').unwrap_or(("", part));
        let Some(n) = self.parts.get(&format!("{dir}/_rels/{name}.rels")).and_then(|b| xml::parse(b).ok()) else { return Vec::new() };
        let one = |r: &Node| {
            let target = r.attr("Target")?;
            let to = if r.attr("TargetMode") == Some("External") { target.to_string() } else { crate::xlsx::resolve_path(dir, target) };
            Some((r.attr("Id")?.to_string(), r.attr("Type")?.rsplit('/').next()?.to_string(), to))
        };
        n.all("Relationship").into_iter().filter_map(one).collect()
    }

    fn get(&self, name: &str) -> &[u8] {
        self.parts.get(name).map_or(&[], Vec::as_slice)
    }
}

/// The kinds of parts that become XML, by the last word of their content type, and the word for it in an .xlsx file.
const KINDS: &[(&str, &str)] = &[
    ("worksheet", "worksheet"),
    ("chartsheet", "chartsheet"),
    ("styles", "styles"),
    ("sharedStrings", "sharedStrings"),
    ("comments", "comments"),
    ("table", "table"),
    ("externalLink", "externalLink"),
];

/// The .xlsx package that says the same as the .xlsb package in `bytes`.
pub(crate) fn to_xlsx(bytes: &[u8]) -> Result<Vec<u8>, String> {
    let pkg = Package::read(bytes)?;
    let types = String::from_utf8_lossy(pkg.get("[Content_Types].xml")).into_owned();
    let types = xml::parse(types.as_bytes())?;
    let kind_of = |part: &str| {
        let own = types.all("Override").into_iter().find(|n| n.attr("PartName").is_some_and(|p| p.trim_start_matches('/').eq_ignore_ascii_case(part)))?;
        own.attr("ContentType")?.strip_prefix("application/vnd.ms-excel.").map(str::to_string)
    };
    let book = pkg.order.iter().find(|p| kind_of(p).is_some_and(|k| k.starts_with("sheet.binary"))).cloned().unwrap_or_else(|| "xl/workbook.bin".into());
    if pkg.get(&book).is_empty() {
        return Err("Not an .xlsb file".into());
    }
    let kinds: HashMap<&str, &str> = pkg.order.iter().filter_map(|p| Some((p.as_str(), KINDS.iter().find(|k| Some(k.0) == kind_of(p).as_deref())?.1))).collect();

    let looks = crate::xlsb_look::read(records(kinds.iter().find(|k| *k.1 == "styles").map_or(&[], |k| pkg.get(k.0))));
    // Formulas name the tables of all sheets.
    let tables = kinds.iter().filter(|k| *k.1 == "table").filter_map(|k| table_names(pkg.get(k.0))).collect();
    let (workbook, links) = workbook(&pkg, &book, tables);

    let new_name = |p: &str| match kinds.get(p) {
        Some(_) => format!("{}.xml", p.strip_suffix(".bin").unwrap_or(p)),
        None if p == book => "xl/workbook.xml".to_string(),
        None => p.to_string(),
    };
    // What an .xlsx file has in another form, and nothing here reads: these parts do not go into the new package.
    let gone = |p: &str| p != book && !kinds.contains_key(p) && (kind_of(p).is_some_and(|k| k != "printerSettings" && k != "vbaProject" && !k.starts_with("controlproperties")) || p.ends_with("vbaProject.bin"));

    let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let plain = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    let mut put = |name: &str, b: &[u8]| -> Result<(), String> {
        z.start_file(name, plain).map_err(|e| e.to_string())?;
        z.write_all(b).map_err(|e| e.to_string())
    };
    let mut ct = String::new();
    for d in types.all("Default") {
        // Word for a .bin with no name of its own: the workbook in most files.
        if d.attr("Extension").is_some_and(|e| e.eq_ignore_ascii_case("bin")) {
            ct += "<Default Extension=\"bin\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.printerSettings\"/>";
        } else {
            d.to_xml(&mut ct);
        }
    }
    let kind = |k: &str| format!("application/vnd.openxmlformats-officedocument.spreadsheetml.{k}+xml");
    for o in types.all("Override") {
        let Some(p) = o.attr("PartName").map(|p| p.trim_start_matches('/')) else { continue };
        if kinds.contains_key(p) || p == book || gone(p) || p == "xl/workbook.xml" {
            continue;
        }
        o.to_xml(&mut ct);
    }
    let mut named: Vec<_> = kinds.iter().collect();
    named.sort();
    for (p, k) in named {
        let _ = write!(ct, "<Override PartName=\"/{}\" ContentType=\"{}\"/>", esc(&new_name(p)), kind(k));
    }
    let _ = write!(ct, "<Override PartName=\"/xl/workbook.xml\" ContentType=\"{}\"/>", kind("sheet.main"));
    put("[Content_Types].xml", format!("{HEAD}<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">{ct}</Types>").as_bytes())?;
    put("xl/workbook.xml", workbook.as_bytes())?;

    for p in &pkg.order {
        let b = pkg.get(p);
        if p == "[Content_Types].xml" || *p == book || gone(p) || p == "xl/workbook.xml" {
            continue;
        }
        if let Some((dir, file)) = p.rsplit_once("_rels/") {
            let of = format!("{dir}{}", file.strip_suffix(".rels").unwrap_or(file));
            if gone(&of) {
                continue;
            }
            let to = new_name(&of);
            let (d, f) = to.rsplit_once('/').map_or((String::new(), to.as_str()), |(d, f)| (format!("{d}/"), f));
            put(&format!("{d}_rels/{f}.rels"), rels(b, dir, &new_name, &gone).as_bytes())?;
            continue;
        }
        let text = match kinds.get(p.as_str()) {
            Some(&"worksheet" | &"chartsheet") => sheet(b, &links, kinds[p.as_str()] == "chartsheet", &looks.runs),
            Some(&"styles") => looks.xml.clone(),
            Some(&"sharedStrings") => {
                let mut out = format!("{HEAD}<sst xmlns=\"{MAIN}\">");
                records(b).filter(|r| r.0 == 19).for_each(|(_, mut r)| out += &rich(&mut r, "si", &looks.runs));
                out + "</sst>"
            }
            Some(&"comments") => comments(b, &looks.runs),
            Some(&"table") => table(b, &links),
            Some(_) => other_book(b),
            None => {
                put(p, b)?;
                continue;
            }
        };
        put(&new_name(p), text.as_bytes())?;
    }
    z.finish().map(Cursor::into_inner).map_err(|e| e.to_string())
}

/// The links of a part (in directory `dir`) with the new names; links to parts that are gone go too.
fn rels(b: &[u8], dir: &str, new_name: &dyn Fn(&str) -> String, gone: &dyn Fn(&str) -> bool) -> String {
    let mut out = format!("{HEAD}<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">");
    let root = xml::parse(b).unwrap_or_default();
    for r in root.all("Relationship") {
        let mut r = r.clone();
        if r.attr("TargetMode") != Some("External") {
            let to = crate::xlsx::resolve_path(dir.trim_end_matches('/'), r.attr("Target").unwrap_or_default());
            if gone(&to) {
                continue;
            }
            if new_name(&to) != to {
                let to = format!("/{}", new_name(&to));
                r.set_attr("Target", Some(&to));
            }
        }
        r.to_xml(&mut out);
    }
    out + "</Relationships>"
}

/// The sheets of another workbook, and its names.
fn book_names(b: &[u8]) -> (bool, Vec<String>, Vec<String>) {
    let (mut book, mut tabs, mut names) = (false, Vec::new(), Vec::new());
    for (op, mut r) in records(b) {
        match op {
            360 => book = r.u16() == 0,
            359 => {
                let n = r.u32() as usize;
                tabs.extend((0..n.min(r.b.len() / 4)).map(|_| r.text()));
            }
            577 => names.push(r.text()),
            _ => {}
        }
    }
    (book, tabs, names)
}

fn workbook(pkg: &Package, part: &str, tables: Vec<(u32, String, Vec<String>)>) -> (String, Links) {
    let b = pkg.get(part);
    let rels = pkg.rels(part);
    let tabs = records(b).filter(|r| r.0 == 156).map(|(_, mut r)| {
        r.take(8);
        r.maybe();
        r.text()
    });
    let mut links = Links::wide(tabs.collect(), tables);
    // The names first: a formula can name one that comes later.
    let mut books = 0;
    for (op, mut r) in records(b) {
        match op {
            39 => {
                let flags = r.u32();
                r.take(5);
                links.add_name(r.text(), flags & 0x20 != 0);
            }
            355 => {
                books += 1;
                let id = r.text();
                let file = rels.iter().find(|x| x.0 == id).map(|x| x.2.as_str()).unwrap_or_default();
                let (is_book, tabs, names) = book_names(pkg.get(file));
                links.add_supply(false, false, is_book.then_some((books, tabs)), names);
            }
            357 | 358 => links.add_supply(true, false, None, Vec::new()),
            // Functions of an add-in have their names in the names of the workbook.
            667 => links.add_supply(true, true, None, Vec::new()),
            362 => {
                let n = r.u32() as usize;
                for _ in 0..n.min(r.b.len() / 12) {
                    let (supply, a, b) = (r.u32() as usize, r.u32(), r.u32());
                    links.add_sheets(supply, a.try_into().unwrap_or(u16::MAX), b.try_into().unwrap_or(u16::MAX));
                }
            }
            _ => {}
        }
    }
    let mut out = format!("{HEAD}<workbook xmlns=\"{MAIN}\" xmlns:r=\"{REL}\">");
    let mut open = "";
    let mut names = String::new();
    let mut calc = String::new();
    let mut outside = String::new();
    for (op, mut r) in records(b) {
        match op {
            153 => {
                if r.u32() & 1 != 0 {
                    out += "<workbookPr date1904=\"1\"/>";
                }
            }
            534 => {
                let word = r.u16();
                r.u16();
                let how = r.u16();
                out += "<workbookProtection";
                if word != 0 {
                    attr(&mut out, "workbookPassword", format!("{word:04X}"));
                }
                attr(&mut out, "lockStructure", how & 1);
                attr(&mut out, "lockWindows", how >> 1 & 1);
                out += "/>";
            }
            158 => {
                let v = [r.u32() as i32, r.u32() as i32, r.u32() as i32, r.u32() as i32, r.u32() as i32, r.u32() as i32, r.u32() as i32];
                if open.is_empty() {
                    out += "<bookViews>";
                    open = "</bookViews>";
                }
                out += "<workbookView";
                for (k, n) in ["xWindow", "yWindow", "windowWidth", "windowHeight", "tabRatio", "firstSheet", "activeTab"].iter().zip(v) {
                    attr(&mut out, k, n);
                }
                out += "/>";
            }
            143 => {
                out += open;
                open = "x";
                out += "<sheets>";
            }
            156 => {
                let state = r.u32();
                let id = r.u32();
                let (rel, name) = (r.text(), r.text());
                out += "<sheet";
                attr(&mut out, "name", name);
                attr(&mut out, "sheetId", id);
                match state {
                    1 => attr(&mut out, "state", "hidden"),
                    2 => attr(&mut out, "state", "veryHidden"),
                    _ => {}
                }
                attr(&mut out, "r:id", rel);
                out += "/>";
            }
            144 => out += "</sheets>",
            355 => {
                outside += "<externalReference";
                attr(&mut outside, "r:id", r.text());
                outside += "/>";
            }
            39 => {
                let flags = r.u32();
                let key = r.u8();
                let sheet = r.u32();
                let name = r.text();
                let Some(f) = r.formula(&links, (0, 0)) else { continue };
                names += "<definedName";
                attr(&mut names, "name", if flags & 0x20 != 0 && !name.starts_with("_xlnm.") { format!("_xlnm.{name}") } else { name });
                if let Some(c) = r.maybe().filter(|c| !c.is_empty()) {
                    attr(&mut names, "comment", c);
                }
                if sheet != u32::MAX {
                    attr(&mut names, "localSheetId", sheet);
                }
                for (bit, k) in [(0, "hidden"), (1, "function"), (2, "vbProcedure"), (3, "xlm")] {
                    if flags >> bit & 1 != 0 {
                        attr(&mut names, k, 1);
                    }
                }
                if key != 0 && flags & 0xE != 0 {
                    attr(&mut names, "shortcutKey", char::from(key));
                }
                let _ = write!(names, ">{}</definedName>", esc(&f));
            }
            157 => {
                let (id, mode, count, delta) = (r.u32(), r.u32(), r.u32(), r.f64());
                r.u32();
                let flags = r.u16();
                calc += "<calcPr";
                attr(&mut calc, "calcId", id);
                match mode {
                    0 => attr(&mut calc, "calcMode", "manual"),
                    2 => attr(&mut calc, "calcMode", "autoNoTable"),
                    _ => {}
                }
                if flags & 1 != 0 {
                    attr(&mut calc, "fullCalcOnLoad", 1);
                }
                if flags & 2 == 0 {
                    attr(&mut calc, "refMode", "R1C1");
                }
                if flags & 4 != 0 {
                    attr(&mut calc, "iterate", 1);
                }
                attr(&mut calc, "iterateCount", count);
                attr(&mut calc, "iterateDelta", delta);
                if flags & 8 == 0 {
                    attr(&mut calc, "fullPrecision", 0);
                }
                calc += "/>";
            }
            _ => {}
        }
    }
    if !outside.is_empty() {
        let _ = write!(out, "<externalReferences>{outside}</externalReferences>");
    }
    if !names.is_empty() {
        let _ = write!(out, "<definedNames>{names}</definedNames>");
    }
    (out + &calc + "</workbook>", links)
}

/// The number that four bytes hold: a whole number of 30 bits or the first half of a number, in hundredths when bit 0 says so.
fn short_number(v: u32) -> f64 {
    let n = if v & 2 != 0 { f64::from(v as i32 >> 2) } else { f64::from_bits(u64::from(v & !3) << 32) };
    if v & 1 != 0 { n / 100.0 } else { n }
}

fn error(code: u8) -> &'static str {
    crate::legacy::xls_error(code.into()).unwrap_or("#N/A")
}

/// A cell that is not written yet: the record after it can say more of its formula.
#[derive(Default)]
struct Cell {
    at: (u32, u32),
    attrs: String,
    formula: String,
    value: String,
}

impl Cell {
    fn write(self, out: &mut String) {
        if !self.attrs.is_empty() {
            let _ = write!(out, "<c r=\"{}\"{}>{}{}</c>", cell_name(self.at.0, self.at.1), self.attrs, self.formula, self.value);
        }
    }
}

const PANES: [&str; 4] = ["bottomRight", "topRight", "bottomLeft", "topLeft"];
const RULE_OPS: [&str; 9] = ["", "between", "notBetween", "equal", "notEqual", "greaterThan", "lessThan", "greaterThanOrEqual", "lessThanOrEqual"];
const ICONS: [&str; 17] = [
    "3Arrows", "3ArrowsGray", "3Flags", "3TrafficLights1", "3TrafficLights2", "3Signs", "3Symbols", "3Symbols2", "4Arrows", "4ArrowsGray", "4RedToBlack", "4Rating", "4TrafficLights", "5Arrows", "5ArrowsGray",
    "5Rating", "5Quarters",
];

fn sheet(b: &[u8], links: &Links, chart: bool, fonts: &[String]) -> String {
    let root = if chart { "chartsheet" } else { "worksheet" };
    let mut out = format!("{HEAD}<{root} xmlns=\"{MAIN}\" xmlns:r=\"{REL}\">");
    let mut cell = Cell::default();
    let mut row_open = false;
    let (mut row, mut next_col) = (0u32, 0u32);
    let mut meta = 0;
    // Formulas that many cells have together, by their first cell; they come after that cell.
    let mut shared: HashMap<(u32, u32), (usize, &[u8])> = HashMap::new();
    let mut rule_at = (0, 0);
    // Parts of the look of a rule: its limits, then its colours.
    let (mut limits, mut colors) = (String::new(), String::new());
    let mut rule_end = String::new();
    // Parts that newer programs add; nothing in them is read.
    let mut skip = 0;
    for (op, mut r) in records(b) {
        match op {
            // 422 to 425: the views of single persons.
            35 | 422 => skip += 1,
            36 | 425 => skip = i32::max(0, skip - 1),
            _ if skip > 0 => {}
            147 | 651 => {
                let flags = if chart { r.u16().into() } else { u32::from(r.u16()) | u32::from(r.u8()) << 16 };
                let tab = color(&mut r);
                if !chart {
                    r.take(8);
                }
                let code = r.text();
                out += "<sheetPr";
                if !code.is_empty() {
                    attr(&mut out, "codeName", code);
                }
                if !chart && flags >> 16 & 1 != 0 {
                    attr(&mut out, "filterMode", 1);
                }
                out.push('>');
                if let Some(c) = tab {
                    let _ = write!(out, "<tabColor{c}/>");
                }
                if !chart {
                    let _ = write!(out, "<outlinePr summaryBelow=\"{}\" summaryRight=\"{}\"/><pageSetUpPr fitToPage=\"{}\"/>", flags >> 6 & 1, flags >> 7 & 1, flags >> 8 & 1);
                }
                out += "</sheetPr>";
            }
            148 => {
                let _ = write!(out, "<dimension ref=\"{}\"/>", area_name(r.area()));
            }
            133 | 139 => out += "<sheetViews>",
            134 | 140 => out += "</sheetViews>",
            137 => {
                let flags = r.u16();
                let kind = r.u32();
                let (top, left) = (r.u32(), r.u32());
                r.u32();
                let zoom: [u16; 4] = [r.u16(), r.u16(), r.u16(), r.u16()];
                out += "<sheetView";
                for (bit, k, usual) in [(1, "showFormulas", 0), (2, "showGridLines", 1), (3, "showRowColHeaders", 1), (4, "showZeros", 1), (5, "rightToLeft", 0), (6, "tabSelected", 0), (7, "showRuler", 1), (8, "showOutlineSymbols", 1)] {
                    if flags >> bit & 1 != usual {
                        attr(&mut out, k, flags >> bit & 1);
                    }
                }
                match kind {
                    1 => attr(&mut out, "view", "pageBreakPreview"),
                    2 => attr(&mut out, "view", "pageLayout"),
                    _ => {}
                }
                if (top, left) != (0, 0) {
                    attr(&mut out, "topLeftCell", cell_name(top, left));
                }
                for (k, z) in ["zoomScale", "zoomScaleNormal", "zoomScaleSheetLayoutView", "zoomScalePageLayoutView"].iter().zip(zoom).filter(|z| z.1 != 0) {
                    attr(&mut out, k, z);
                }
                attr(&mut out, "workbookViewId", r.u32());
                out.push('>');
            }
            141 => {
                let flags = r.u16();
                let _ = write!(out, "<sheetView tabSelected=\"{}\" zoomScale=\"{}\" workbookViewId=\"{}\">", flags & 1, r.u32().max(10), r.u32());
            }
            138 | 142 => out += "</sheetView>",
            151 => {
                let (x, y, top, left, active, how) = (r.f64(), r.f64(), r.u32(), r.u32(), r.u32(), r.u8());
                out += "<pane";
                attr(&mut out, "xSplit", x);
                attr(&mut out, "ySplit", y);
                attr(&mut out, "topLeftCell", cell_name(top, left));
                attr(&mut out, "activePane", PANES[active.min(3) as usize]);
                match how & 3 {
                    3 => attr(&mut out, "state", "frozenSplit"),
                    1 | 2 => attr(&mut out, "state", "frozen"),
                    _ => {}
                }
                out += "/>";
            }
            152 => {
                let (pane, at, _, areas) = (r.u32(), (r.u32(), r.u32()), r.u32(), r.areas().0);
                let _ = write!(out, "<selection pane=\"{}\" activeCell=\"{}\" sqref=\"{areas}\"/>", PANES[pane.min(3) as usize], cell_name(at.0, at.1));
            }
            485 => {
                let (wide, chars, high, flags, rows, cols) = (r.u32(), r.u16(), r.u16(), r.u16(), r.u8(), r.u8());
                out += "<sheetFormatPr";
                attr(&mut out, "baseColWidth", chars);
                if wide != u32::MAX {
                    attr(&mut out, "defaultColWidth", f64::from(wide) / 256.0);
                }
                attr(&mut out, "defaultRowHeight", f64::from(high) / 20.0);
                for (bit, k) in [(0, "customHeight"), (1, "zeroHeight"), (2, "thickTop"), (3, "thickBottom")] {
                    if flags >> bit & 1 != 0 {
                        attr(&mut out, k, 1);
                    }
                }
                attr(&mut out, "outlineLevelRow", rows);
                attr(&mut out, "outlineLevelCol", cols);
                out += "/>";
            }
            390 => out += "<cols>",
            391 => out += "</cols>",
            60 => {
                let (a, b, wide, look, flags) = (r.u32(), r.u32(), r.u32(), r.u32(), r.u16());
                out += "<col";
                attr(&mut out, "min", a.saturating_add(1));
                attr(&mut out, "max", b.saturating_add(1));
                attr(&mut out, "width", f64::from(wide) / 256.0);
                if look != 0 {
                    attr(&mut out, "style", look);
                }
                for (bit, k) in [(0, "hidden"), (1, "customWidth"), (2, "bestFit"), (12, "collapsed")] {
                    if flags >> bit & 1 != 0 {
                        attr(&mut out, k, 1);
                    }
                }
                if flags >> 8 & 7 != 0 {
                    attr(&mut out, "outlineLevel", flags >> 8 & 7);
                }
                out += "/>";
            }
            145 => out += "<sheetData>",
            146 => {
                std::mem::take(&mut cell).write(&mut out);
                if row_open {
                    out += "</row>";
                }
                out += "</sheetData>";
            }
            0 => {
                std::mem::take(&mut cell).write(&mut out);
                if row_open {
                    out += "</row>";
                }
                row_open = true;
                next_col = 0;
                row = r.u32();
                let (look, high, _, how) = (r.u32(), r.u16(), r.u8(), r.u8());
                out += "<row";
                attr(&mut out, "r", row.saturating_add(1));
                if how & 0x40 != 0 {
                    attr(&mut out, "s", look & 0xFF_FFFF);
                    attr(&mut out, "customFormat", 1);
                }
                attr(&mut out, "ht", f64::from(high) / 20.0);
                for (bit, k) in [(3, "collapsed"), (4, "hidden"), (5, "customHeight")] {
                    if how >> bit & 1 != 0 {
                        attr(&mut out, k, 1);
                    }
                }
                if how & 7 != 0 {
                    attr(&mut out, "outlineLevel", how & 7);
                }
                out.push('>');
            }
            49 => meta = r.u32(),
            1..=18 | 61 | 62 => {
                std::mem::take(&mut cell).write(&mut out);
                // The short forms stand one column after the cell before them.
                let short = matches!(op, 12..=18 | 61);
                let col = if short { next_col } else { r.u32() };
                next_col = col.saturating_add(1);
                let mut attrs = String::new();
                attr(&mut attrs, "s", r.u32() & 0xFF_FFFF);
                if meta != 0 {
                    attr(&mut attrs, "cm", meta);
                    meta = 0;
                }
                let kind = match op {
                    12 => 1,
                    13..=18 => op - 11,
                    61 => 62,
                    o => o,
                };
                // 13 number, 14 error, 15 true or false, 16 long number, 17 text, 18 shared text.
                let mut value = String::new();
                let mut v = |t: &str, s: &dyn std::fmt::Display| {
                    if !t.is_empty() {
                        attr(&mut attrs, "t", t);
                    }
                    let _ = write!(value, "<v>{}</v>", esc(&s.to_string()));
                };
                match kind {
                    2 => v("", &short_number(r.u32())),
                    3 | 11 => v("e", &error(r.u8())),
                    4 | 10 => v("b", &u8::from(r.u8() != 0)),
                    5 | 9 => v("", &r.f64()),
                    6 | 8 => v("str", &r.text()),
                    7 => v("s", &r.u32()),
                    62 => {
                        attr(&mut attrs, "t", "inlineStr");
                        value = rich(&mut r, "is", fonts);
                    }
                    _ => {}
                }
                let mut formula = String::new();
                if matches!(kind, 8..=11) {
                    r.u16();
                    if let Some((len, b)) = r.tokens() {
                        // 1: the formula stands with the first cell of an area.
                        let f = if b.first() == Some(&1) {
                            let first = (crate::escher::i32_at(b, 1).unwrap_or(-1) as u32, crate::escher::i32_at(b, len + 4).unwrap_or(-1) as u32);
                            shared.get(&first).and_then(|(n, b)| links.formula(b, *n, (row, col)))
                        } else {
                            links.formula(b, len, (row, col))
                        };
                        formula = f.map(|f| format!("<f>{}</f>", esc(&f))).unwrap_or_default();
                    }
                }
                cell = Cell { at: (row, col), attrs, formula, value };
            }
            426 => {
                let a = r.area();
                r.u8();
                if let Some(f) = r.formula(links, (a[0], a[2])) {
                    cell.formula = format!("<f t=\"array\" ref=\"{}\">{}</f>", area_name(a), esc(&f));
                }
            }
            427 => {
                let a = r.area();
                if let Some(f) = r.tokens() {
                    shared.insert((a[0], a[2]), f);
                    // The first cell names the first cell of the area, or itself.
                    shared.insert(cell.at, f);
                    if let Some(t) = links.formula(f.1, f.0, cell.at) {
                        cell.formula = format!("<f>{}</f>", esc(&t));
                    }
                }
            }
            428 => {
                let a = r.area();
                let (one, two) = ((r.u32(), r.u32()), (r.u32(), r.u32()));
                let how = r.u8();
                let mut f = String::from("<f t=\"dataTable\"");
                attr(&mut f, "ref", area_name(a));
                attr(&mut f, "dt2D", how >> 1 & 1);
                attr(&mut f, "dtr", how & 1);
                if how & 4 != 0 {
                    attr(&mut f, "del1", 1);
                }
                if how & 8 != 0 {
                    attr(&mut f, "del2", 1);
                }
                attr(&mut f, "r1", cell_name(one.0, one.1));
                if how & 2 != 0 {
                    attr(&mut f, "r2", cell_name(two.0, two.1));
                }
                cell.formula = f + "/>";
            }
            535 => {
                let word = r.u16();
                let mut how = String::new();
                if word != 0 {
                    attr(&mut how, "password", format!("{word:04X}"));
                }
                protection(&mut out, how, &mut r);
            }
            // The form with a long password: turns, locks, salt, the word itself, how it was made.
            678 => {
                let turns = r.u32();
                let mut locks = r.clone();
                r.take(64);
                let mut bytes = || {
                    let n = r.u32() as usize;
                    crate::docs::html::base64_encode(r.take(n))
                };
                // The word itself is the longer one.
                let (a, b) = (bytes(), bytes());
                let (hash, salt) = if a.len() >= b.len() { (a, b) } else { (b, a) };
                let mut how = String::new();
                for (k, v) in [("algorithmName", r.text()), ("hashValue", hash), ("saltValue", salt), ("spinCount", turns.to_string())] {
                    attr(&mut how, k, v);
                }
                protection(&mut out, how, &mut locks);
            }
            669 => {
                let word = r.u16();
                let (content, objects) = (r.u32(), r.u32());
                if content != 0 || objects != 0 {
                    out += "<sheetProtection";
                    if word != 0 {
                        attr(&mut out, "password", format!("{word:04X}"));
                    }
                    let _ = write!(out, " content=\"{}\" objects=\"{}\"/>", u8::from(content != 0), u8::from(objects != 0));
                }
            }
            161 => {
                let _ = write!(out, "<autoFilter ref=\"{}\">", area_name(r.area()));
            }
            162 => out += "</autoFilter>",
            163..=175 => filter(op, &mut r, &mut out),
            177 => out += "<mergeCells>",
            176 => {
                let _ = write!(out, "<mergeCell ref=\"{}\"/>", area_name(r.area()));
            }
            178 => out += "</mergeCells>",
            461 => {
                r.u32();
                let pivot = r.u32();
                let (areas, at) = r.areas();
                rule_at = at;
                let _ = write!(out, "<conditionalFormatting{} sqref=\"{areas}\">", if pivot != 0 { " pivot=\"1\"" } else { "" });
            }
            462 => out += "</conditionalFormatting>",
            463 => {
                rule_end = rule(&mut r, &mut out, links, rule_at);
                (limits, colors) = Default::default();
            }
            464 => {
                out += &rule_end;
                out += "</cfRule>";
            }
            465 => {
                let (set, how) = (r.u32() as usize, r.u16());
                let name = ICONS.get(set).unwrap_or(&ICONS[0]);
                let _ = write!(out, "<iconSet iconSet=\"{name}\" showValue=\"{}\" reverse=\"{}\">", 1 - (how & 1), how >> 2 & 1);
            }
            467 => {
                let _ = write!(out, "<dataBar minLength=\"{}\" maxLength=\"{}\" showValue=\"{}\">", r.u8(), r.u8(), r.u8().min(1));
            }
            469 => out += "<colorScale>",
            471 => {
                let (kind, n, _, at_least) = (r.u32(), r.f64(), r.u32(), r.u32());
                let has = r.u32();
                let f = (has > 0).then(|| r.formula(links, rule_at)).flatten();
                limits += "<cfvo";
                attr(&mut limits, "type", ["", "num", "min", "max", "percent", "percentile", "", "formula"].get(kind as usize).filter(|k| !k.is_empty()).unwrap_or(&"num"));
                match f {
                    Some(f) => attr(&mut limits, "val", f),
                    None if !matches!(kind, 2 | 3) => attr(&mut limits, "val", n),
                    None => {}
                }
                if at_least == 0 {
                    attr(&mut limits, "gte", 0);
                }
                limits += "/>";
            }
            564 => {
                let _ = write!(colors, "<color{}/>", color(&mut r).unwrap_or_else(|| " auto=\"1\"".into()));
            }
            466 | 468 | 470 => {
                out += &std::mem::take(&mut limits);
                out += &std::mem::take(&mut colors);
                out += match op {
                    466 => "</iconSet>",
                    468 => "</dataBar>",
                    _ => "</colorScale>",
                };
            }
            573 => out += "<dataValidations>",
            574 => out += "</dataValidations>",
            64 => validation(&mut r, &mut out, links),
            494 => {
                let a = r.area();
                let (id, place, tip, shown) = (r.text(), r.text(), r.text(), r.text());
                // Many of them follow each other with no mark at the start and at the end.
                let end = "</hyperlinks>";
                if out.ends_with(end) {
                    out.truncate(out.len() - end.len());
                } else {
                    out += "<hyperlinks>";
                }
                out += "<hyperlink";
                attr(&mut out, "ref", area_name(a));
                for (k, v) in [("r:id", id), ("location", place), ("tooltip", tip), ("display", shown)] {
                    if !v.is_empty() {
                        attr(&mut out, k, v);
                    }
                }
                out += "/>";
                out += end;
            }
            477 => {
                let how = r.u16();
                out += "<printOptions";
                for (bit, k) in [(0, "horizontalCentered"), (1, "verticalCentered"), (2, "headings"), (3, "gridLines")] {
                    if how >> bit & 1 != 0 {
                        attr(&mut out, k, 1);
                    }
                }
                out += "/>";
            }
            476 => {
                out += "<pageMargins";
                for k in ["left", "right", "top", "bottom", "header", "footer"] {
                    attr(&mut out, k, r.f64());
                }
                out += "/>";
            }
            478 => page(&mut r, &mut out),
            652 => {
                let (paper, _, _, copies, first, how) = (r.u32(), r.u32(), r.u32(), r.u32(), r.u16(), r.u16());
                out += "<pageSetup";
                attr(&mut out, "paperSize", paper);
                attr(&mut out, "orientation", if how & 1 != 0 { "landscape" } else { "portrait" });
                attr(&mut out, "copies", copies);
                if how & 0x10 != 0 {
                    attr(&mut out, "firstPageNumber", first);
                    attr(&mut out, "useFirstPageNumber", 1);
                }
                out += "/>";
            }
            479 => {
                let how = r.u16();
                out += "<headerFooter";
                for (bit, k, usual) in [(0, "differentOddEven", 0), (1, "differentFirst", 0), (2, "scaleWithDoc", 1), (3, "alignWithMargins", 1)] {
                    if how >> bit & 1 != usual {
                        attr(&mut out, k, how >> bit & 1);
                    }
                }
                out.push('>');
                for k in ["oddHeader", "oddFooter", "evenHeader", "evenFooter", "firstHeader", "firstFooter"] {
                    if let Some(t) = r.maybe().filter(|t| !t.is_empty()) {
                        let _ = write!(out, "<{k}>{}</{k}>", esc(&t));
                    }
                }
                out += "</headerFooter>";
            }
            392 | 394 => {
                let _ = write!(out, "<{} count=\"{}\" manualBreakCount=\"{}\">", if op == 392 { "rowBreaks" } else { "colBreaks" }, r.u32(), r.u32());
            }
            393 => out += "</rowBreaks>",
            395 => out += "</colBreaks>",
            396 => {
                let _ = write!(out, "<brk id=\"{}\" min=\"{}\" max=\"{}\" man=\"{}\"/>", r.u32(), r.u32(), r.u32(), r.u32().min(1));
            }
            550 | 551 | 552 | 562 => {
                let tag = match op {
                    550 => "drawing",
                    551 => "legacyDrawing",
                    552 => "legacyDrawingHF",
                    _ => "picture",
                };
                let _ = write!(out, "<{tag} r:id=\"{}\"/>", esc(&r.text()));
            }
            660 => out += "<tableParts>",
            661 => {
                let _ = write!(out, "<tablePart r:id=\"{}\"/>", esc(&r.text()));
            }
            662 => out += "</tableParts>",
            _ => {}
        }
    }
    let _ = write!(out, "</{root}>");
    out
}

/// What the lock of a sheet closes. The file says what a person may still do; the attributes say what they may not.
fn protection(out: &mut String, how: String, r: &mut Rec) {
    if r.u32() == 0 {
        return;
    }
    let _ = write!(out, "<sheetProtection{how} sheet=\"1\"");
    let words = ["objects", "scenarios", "formatCells", "formatColumns", "formatRows", "insertColumns", "insertRows", "insertHyperlinks", "deleteColumns", "deleteRows", "selectLockedCells", "sort", "autoFilter", "pivotTables", "selectUnlockedCells"];
    for k in words {
        attr(out, k, u8::from(r.u32() == 0));
    }
    out.push_str("/>");
}

fn page(r: &mut Rec, out: &mut String) {
    let (paper, scale, dpi, dpi_down, copies, first, wide, high, how) = (r.u32(), r.u32(), r.u32(), r.u32(), r.u32(), r.u32(), r.u32(), r.u32(), r.u16());
    out.push_str("<pageSetup");
    // 0x04: the printer said nothing, so the paper is not known.
    if how & 4 == 0 {
        attr(out, "paperSize", paper);
        attr(out, "horizontalDpi", dpi);
        attr(out, "verticalDpi", dpi_down);
        attr(out, "copies", copies);
    }
    if scale != 0 {
        attr(out, "scale", scale);
    }
    attr(out, "fitToWidth", wide);
    attr(out, "fitToHeight", high);
    if how & 0x40 == 0 {
        attr(out, "orientation", if how & 2 != 0 { "landscape" } else { "portrait" });
    }
    if how & 1 != 0 {
        attr(out, "pageOrder", "overThenDown");
    }
    for (bit, k) in [(3, "blackAndWhite"), (4, "draft")] {
        if how >> bit & 1 != 0 {
            attr(out, k, 1);
        }
    }
    if how & 0x20 != 0 {
        attr(out, "cellComments", if how & 0x100 != 0 { "atEnd" } else { "asDisplayed" });
    }
    if how & 0x80 != 0 {
        attr(out, "firstPageNumber", first as i32);
        attr(out, "useFirstPageNumber", 1);
    }
    match how >> 9 & 3 {
        1 => attr(out, "errors", "blank"),
        2 => attr(out, "errors", "dash"),
        3 => attr(out, "errors", "NA"),
        _ => {}
    }
    out.push_str("/>");
}

/// A record inside of a filter.
fn filter(op: u16, r: &mut Rec, out: &mut String) {
    match op {
        163 => {
            let (col, how) = (r.u32(), r.u16());
            out.push_str("<filterColumn");
            attr(out, "colId", col);
            if how & 1 != 0 {
                attr(out, "hiddenButton", 1);
            }
            if how & 2 != 0 {
                attr(out, "showButton", 0);
            }
            out.push('>');
        }
        164 => out.push_str("</filterColumn>"),
        165 => {
            let _ = write!(out, "<filters blank=\"{}\">", r.u32().min(1));
        }
        166 => out.push_str("</filters>"),
        167 => {
            let _ = write!(out, "<filter val=\"{}\"/>", esc(&r.text()));
        }
        168 => {
            let (look, cell) = (r.u32(), r.u32());
            let _ = write!(out, "<colorFilter dxfId=\"{look}\" cellColor=\"{}\"/>", cell.min(1));
        }
        169 => {
            let (set, icon) = (r.u32() as usize, r.u32());
            let _ = write!(out, "<iconFilter iconSet=\"{}\"", ICONS.get(set).unwrap_or(&ICONS[0]));
            if icon != u32::MAX {
                attr(out, "iconId", icon);
            }
            out.push_str("/>");
        }
        170 => {
            let (how, n, limit) = (r.u8(), r.f64(), r.f64());
            let _ = write!(out, "<top10 top=\"{}\" percent=\"{}\" val=\"{n}\" filterVal=\"{limit}\"/>", how & 1, how >> 1 & 1);
        }
        171 => {
            const KINDS: [&str; 35] = [
                "null", "aboveAverage", "belowAverage", "", "", "", "", "", "tomorrow", "today", "yesterday", "nextWeek", "thisWeek", "lastWeek", "nextMonth", "thisMonth", "lastMonth", "nextQuarter", "thisQuarter",
                "lastQuarter", "nextYear", "thisYear", "lastYear", "yearToDate", "Q1", "Q2", "Q3", "Q4", "M1", "M2", "M3", "M4", "M5", "M6", "M7",
            ];
            let kind = r.u32() as usize;
            let name = match kind {
                35..=39 => format!("M{}", kind - 27),
                k => KINDS.get(k).unwrap_or(&"null").to_string(),
            };
            let _ = write!(out, "<dynamicFilter type=\"{name}\" val=\"{}\" maxVal=\"{}\"/>", r.f64(), r.f64());
        }
        172 => {
            let _ = write!(out, "<customFilters and=\"{}\">", r.u32().min(1));
        }
        173 => out.push_str("</customFilters>"),
        174 => {
            let (kind, how) = (r.u8(), r.u8());
            let v = match kind {
                4 => r.f64().to_string(),
                6 => {
                    r.take(8);
                    r.text()
                }
                8 => if r.u8() != 0 { "TRUE" } else { "FALSE" }.to_string(),
                _ => String::new(),
            };
            let op = ["", "lessThan", "equal", "lessThanOrEqual", "greaterThan", "notEqual", "greaterThanOrEqual"].get(usize::from(how)).filter(|o| !o.is_empty()).unwrap_or(&"equal");
            let _ = write!(out, "<customFilter operator=\"{op}\" val=\"{}\"/>", esc(&v));
        }
        175 => {
            let v = [r.u16(), r.u16(), r.u32() as u16, r.u16(), r.u16(), r.u16()];
            r.u16();
            let how = r.u32().min(5) as usize;
            out.push_str("<dateGroupItem");
            for (k, v) in ["year", "month", "day", "hour", "minute", "second"].iter().zip(v).take(how + 1) {
                attr(out, k, v);
            }
            attr(out, "dateTimeGrouping", ["year", "month", "day", "hour", "minute", "second"][how]);
            out.push_str("/>");
        }
        _ => {}
    }
}

/// The start of a rule for the look of cells. Gives its formulas, which stand before its end.
fn rule(r: &mut Rec, out: &mut String, links: &Links, at: (u32, u32)) -> String {
    let (kind, sub, look, order, n) = (r.u32(), r.u32(), r.u32(), r.u32(), r.u32());
    r.take(8);
    let how = r.u16();
    let sizes = [r.u32(), r.u32(), r.u32()];
    let text = r.text();
    let mut formulas = String::new();
    for _ in sizes.iter().filter(|s| **s > 0) {
        if let Some(f) = r.formula(links, at) {
            let _ = write!(formulas, "<formula>{}</formula>", esc(&f));
        }
    }
    let name = match (kind, sub) {
        (1, _) => "cellIs",
        (3, _) => "colorScale",
        (4, _) => "dataBar",
        (5, _) => "top10",
        (6, _) => "iconSet",
        (_, 7) => "uniqueValues",
        (_, 8) => ["containsText", "notContainsText", "beginsWith", "endsWith"][n.min(3) as usize],
        (_, 9) => "containsBlanks",
        (_, 10) => "notContainsBlanks",
        (_, 11) => "containsErrors",
        (_, 12) => "notContainsErrors",
        (_, 15..=24) => "timePeriod",
        (_, 25 | 26 | 29 | 30) => "aboveAverage",
        (_, 27) => "duplicateValues",
        _ => "expression",
    };
    out.push_str("<cfRule");
    attr(out, "type", name);
    if look != u32::MAX {
        attr(out, "dxfId", look);
    }
    attr(out, "priority", order);
    if how & 2 != 0 {
        attr(out, "stopIfTrue", 1);
    }
    match (name, sub) {
        ("cellIs", _) => attr(out, "operator", RULE_OPS.get(n as usize).filter(|o| !o.is_empty()).unwrap_or(&"equal")),
        ("top10", _) => {
            attr(out, "rank", n);
            attr(out, "bottom", how >> 3 & 1);
            attr(out, "percent", how >> 4 & 1);
        }
        ("timePeriod", _) => {
            let words = ["today", "tomorrow", "yesterday", "last7Days", "lastMonth", "nextMonth", "thisWeek", "nextWeek", "lastWeek", "thisMonth"];
            attr(out, "timePeriod", words[(sub - 15).min(9) as usize]);
        }
        ("aboveAverage", s) => {
            if matches!(s, 26 | 30) {
                attr(out, "aboveAverage", 0);
            }
            if matches!(s, 29 | 30) {
                attr(out, "equalAverage", 1);
            }
            if n > 0 {
                attr(out, "stdDev", n);
            }
        }
        (_, 8) => {
            attr(out, "operator", ["containsText", "notContains", "beginsWith", "endsWith"][n.min(3) as usize]);
            attr(out, "text", text);
        }
        _ => {}
    }
    out.push('>');
    formulas
}

fn validation(r: &mut Rec, out: &mut String, links: &Links) {
    let flags = r.u32();
    let (areas, at) = r.areas();
    let texts = [r.text(), r.text(), r.text(), r.text()];
    let (one, two) = (r.formula(links, at), r.formula(links, at));
    out.push_str("<dataValidation");
    let word = |list: &[&'static str], shift: u32, bits: u32| list.get((flags >> shift & bits) as usize).copied().unwrap_or("");
    let kind = word(&["none", "whole", "decimal", "list", "date", "time", "textLength", "custom"], 0, 0xF);
    attr(out, "type", kind);
    attr(out, "errorStyle", word(&["stop", "warning", "information"], 4, 7));
    if !matches!(kind, "none" | "list" | "custom") {
        attr(out, "operator", word(&["between", "notBetween", "equal", "notEqual", "greaterThan", "lessThan", "greaterThanOrEqual", "lessThanOrEqual"], 20, 0xF));
    }
    for (bit, k) in [(8, "allowBlank"), (9, "showDropDown"), (18, "showInputMessage"), (19, "showErrorMessage")] {
        if flags >> bit & 1 != 0 {
            attr(out, k, 1);
        }
    }
    for (k, t) in ["errorTitle", "error", "promptTitle", "prompt"].iter().zip(texts).filter(|t| !t.1.is_empty()) {
        attr(out, k, t);
    }
    attr(out, "sqref", areas);
    out.push('>');
    for (k, f) in [("formula1", one), ("formula2", two)] {
        if let Some(f) = f {
            // The words of a list have a zero between them in some files.
            let _ = write!(out, "<{k}>{}</{k}>", esc(&f.replace('\0', ",")));
        }
    }
    out.push_str("</dataValidation>");
}

fn comments(b: &[u8], fonts: &[String]) -> String {
    let mut out = format!("{HEAD}<comments xmlns=\"{MAIN}\">");
    for (op, mut r) in records(b) {
        match op {
            630 => out += "<authors>",
            631 => out += "</authors>",
            632 => {
                let _ = write!(out, "<author>{}</author>", esc(&r.text()));
            }
            633 => out += "<commentList>",
            634 => out += "</commentList>",
            635 => {
                let who = r.u32();
                let a = r.area();
                let _ = write!(out, "<comment ref=\"{}\" authorId=\"{who}\">", cell_name(a[0], a[2]));
            }
            636 => out += "</comment>",
            637 => out += &rich(&mut r, "text", fonts),
            _ => {}
        }
    }
    out + "</comments>"
}

/// The start of a table: area, number, header rows, rows of totals, name.
fn table_head(r: &mut Rec) -> ([u32; 4], u32, u32, u32, String, String) {
    let a = r.area();
    r.u32();
    let (id, head, totals) = (r.u32(), r.u32(), r.u32());
    r.take(4 + 6 * 4 + 4);
    let (name, shown) = (r.text(), r.text());
    (a, id, head, totals, name, shown)
}

/// The name of a column of a table; the record starts at it.
fn table_names(b: &[u8]) -> Option<(u32, String, Vec<String>)> {
    let mut out = None;
    for (op, mut r) in records(b) {
        match (op, &mut out) {
            (343, None) => {
                let (_, id, _, _, name, shown) = table_head(&mut r);
                out = Some((id, if shown.is_empty() { name } else { shown }, Vec::new()));
            }
            (347, Some((_, _, cols))) => {
                r.take(24);
                r.maybe();
                cols.push(r.text());
            }
            _ => {}
        }
    }
    out
}

fn table(b: &[u8], links: &Links) -> String {
    let mut out = String::from(HEAD);
    let mut at = (0, 0);
    for (op, mut r) in records(b) {
        match op {
            343 => {
                let (a, id, head, totals, name, shown) = table_head(&mut r);
                at = (a[0], a[2]);
                let _ = write!(out, "<table xmlns=\"{MAIN}\"");
                attr(&mut out, "id", id);
                attr(&mut out, "name", if name.is_empty() { &shown } else { &name });
                attr(&mut out, "displayName", if shown.is_empty() { &name } else { &shown });
                attr(&mut out, "ref", area_name(a));
                if head != 1 {
                    attr(&mut out, "headerRowCount", head);
                }
                if totals != 0 {
                    attr(&mut out, "totalsRowCount", totals);
                } else {
                    attr(&mut out, "totalsRowShown", 0);
                }
                out.push('>');
            }
            344 => out += "</table>",
            161 => {
                let _ = write!(out, "<autoFilter ref=\"{}\">", area_name(r.area()));
            }
            162 => out += "</autoFilter>",
            163..=175 => filter(op, &mut r, &mut out),
            345 => {
                let _ = write!(out, "<tableColumns count=\"{}\">", r.u32());
            }
            346 => out += "</tableColumns>",
            347 => {
                let (id, sum) = (r.u32(), r.u32());
                let looks = [r.u32(), r.u32(), r.u32()];
                r.u32();
                r.maybe();
                let (name, label) = (r.text(), r.maybe());
                out += "<tableColumn";
                attr(&mut out, "id", id);
                attr(&mut out, "name", name);
                if let Some(w) = ["", "average", "count", "countNums", "max", "min", "sum", "stdDev", "var", "custom"].get(sum as usize).filter(|w| !w.is_empty()) {
                    attr(&mut out, "totalsRowFunction", w);
                }
                if let Some(l) = label.filter(|l| !l.is_empty()) {
                    attr(&mut out, "totalsRowLabel", l);
                }
                for (k, l) in ["headerRowDxfId", "dataDxfId", "totalsRowDxfId"].iter().zip(looks).filter(|l| l.1 != u32::MAX) {
                    attr(&mut out, k, l);
                }
                out.push('>');
            }
            348 => out += "</tableColumn>",
            351 | 352 => {
                let array = r.u8() & 1 != 0;
                if let Some(f) = r.formula(links, at) {
                    let tag = if op == 351 { "calculatedColumnFormula" } else { "totalsRowFormula" };
                    let _ = write!(out, "<{tag}{}>{}</{tag}>", if array { " array=\"1\"" } else { "" }, esc(&f));
                }
            }
            513 => {
                let how = r.u16();
                out += "<tableStyleInfo";
                if let Some(n) = r.maybe().filter(|n| !n.is_empty()) {
                    attr(&mut out, "name", n);
                }
                for (bit, k) in ["showFirstColumn", "showLastColumn", "showRowStripes", "showColumnStripes"].iter().enumerate() {
                    attr(&mut out, k, how >> bit & 1);
                }
                out += "/>";
            }
            _ => {}
        }
    }
    out
}

/// Another workbook that formulas read: its sheets and the values that the file has of them.
fn other_book(b: &[u8]) -> String {
    let mut out = format!("{HEAD}<externalLink xmlns=\"{MAIN}\" xmlns:r=\"{REL}\">");
    let (is_book, tabs, names) = book_names(b);
    if !is_book {
        return out + "</externalLink>";
    }
    let (mut row, mut row_open, mut data) = (0, false, false);
    for (op, mut r) in records(b) {
        match op {
            360 => {
                r.u16();
                let _ = write!(out, "<externalBook r:id=\"{}\"><sheetNames>", esc(&r.text()));
                tabs.iter().for_each(|t| _ = write!(out, "<sheetName val=\"{}\"/>", esc(t)));
                out += "</sheetNames>";
                if !names.is_empty() {
                    out += "<definedNames>";
                    names.iter().for_each(|t| _ = write!(out, "<definedName name=\"{}\"/>", esc(t)));
                    out += "</definedNames>";
                }
            }
            363 => {
                if !data {
                    out += "<sheetDataSet>";
                    data = true;
                }
                let _ = write!(out, "<sheetData sheetId=\"{}\">", r.u32());
            }
            366 | 364 => {
                if row_open {
                    out += "</row>";
                }
                row_open = op == 366;
                if row_open {
                    row = r.u32();
                    let _ = write!(out, "<row r=\"{}\">", row.saturating_add(1));
                } else {
                    out += "</sheetData>";
                }
            }
            367..=371 => {
                let col = r.u32();
                let (kind, v) = match op {
                    368 => ("", r.f64().to_string()),
                    369 => (" t=\"b\"", u8::from(r.u8() != 0).to_string()),
                    370 => (" t=\"e\"", error(r.u8()).to_string()),
                    371 => (" t=\"str\"", r.text()),
                    _ => continue,
                };
                let _ = write!(out, "<cell r=\"{}\"{kind}><v>{}</v></cell>", cell_name(row, col), esc(&v));
            }
            _ => {}
        }
    }
    if data {
        out += "</sheetDataSet>";
    }
    out + "</externalBook></externalLink>"
}
