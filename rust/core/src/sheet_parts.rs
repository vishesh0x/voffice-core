//! Parts of an .xlsx file that the grid does not edit but that belong to its cells: Excel Tables, pivot tables with the
//! data that they are made from, and comment threads. They are in the model of the sheet, so they move with their cells
//! and with their sheet, are copied with it, and go away with it. The writer makes their parts new from here.

use crate::refs::{parse_ref, ref_name, rename_sheet_refs};
use crate::sheet::{moved_range, Sheet};
use crate::value::Value;
use crate::xlsx::{resolve_path, sheet_title, unprefix};
use crate::xml::{self, esc, Node};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

pub(crate) type Area = [u32; 4];

const HDR: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n";
const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const REL_PKG: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
const REL_THREADS: &str = "http://schemas.microsoft.com/office/2017/10/relationships/threadedComment";
const REL_PERSON: &str = "http://schemas.microsoft.com/office/2017/10/relationships/person";
const TYPE: &str = "application/vnd.openxmlformats-officedocument.spreadsheetml";

/// The attributes that name a format in the list of differential formats of the styles part.
const DXF_ATTRS: [&str; 7] = ["dxfId", "dataDxfId", "headerRowDxfId", "totalsRowDxfId", "headerRowBorderDxfId", "tableBorderDxfId", "totalsRowBorderDxfId"];

/// What a sheet carries of these parts.
#[derive(Clone, Debug, Default)]
pub struct SheetParts {
    pub tables: Vec<Table>,
    pivots: Vec<Pivot>,
    /// The cells of this sheet that the data of a pivot table comes from, by the number of that data in the book.
    sources: Vec<(usize, Area)>,
    threads: Vec<Thread>,
    /// Query tables that are not in an Excel Table: the part as it was.
    queries: Vec<Arc<Vec<u8>>>,
    book: Option<Arc<BookParts>>,
}

/// An Excel Table: a range with a name, a header row and a look of its own.
#[derive(Clone, Debug)]
pub struct Table {
    /// The part, without its columns, its filter and its order.
    xml: Arc<Node>,
    pub area: Area,
    pub header: bool,
    pub totals: bool,
    columns: Vec<Column>,
    filter: Option<Node>,
    order: Option<Node>,
    query: Option<Arc<Vec<u8>>>,
}

#[derive(Clone, Debug, Default)]
struct Column {
    /// None for a column that came in after the file was read.
    node: Option<Node>,
    filter: Option<Node>,
}

#[derive(Clone, Debug)]
struct Pivot {
    xml: Arc<Node>,
    area: Area,
    cache: usize,
}

#[derive(Clone, Debug)]
struct Thread {
    at: (u32, u32),
    /// The text of the plain comment that stands for the thread in old programs.
    legacy: String,
    /// The thread as the app shows it.
    shown: String,
    notes: Vec<Node>,
}

/// What the sheets of a file share.
#[derive(Debug, Default)]
struct BookParts {
    dxfs: Vec<Node>,
    table_styles: Option<Node>,
    caches: Vec<Cache>,
    persons: Option<Node>,
    /// The names of all tables of the file, in small letters.
    tables: HashSet<String>,
    looks: crate::cell_look::BookLooks,
    settings: crate::sheet_kept::Book,
}

/// The settings of the workbook.
pub(crate) fn settings(sheets: &[Sheet]) -> crate::sheet_kept::Book {
    sheets.iter().find_map(|s| s.parts.book.as_ref()).map(|b| b.settings.clone()).unwrap_or_default()
}

/// What the styles part of the workbook needs besides the formats of the cells.
pub(crate) fn looks(sheets: &[Sheet]) -> Option<&crate::cell_look::BookLooks> {
    sheets.iter().find_map(|s| s.parts.book.as_ref()).map(|b| &b.looks)
}

#[derive(Debug)]
struct Cache {
    id: String,
    xml: Node,
    /// (id, type, target, outside) of each relation; the target of the records is a part of the package.
    rels: Vec<(String, String, String, bool)>,
    records: Option<Vec<u8>>,
}

type Get<'a> = &'a mut dyn FnMut(&str) -> Option<Vec<u8>>;

fn part(get: Get, name: &str) -> Option<Node> {
    get(name).and_then(|b| xml::parse(&b).ok()).map(unprefix)
}

/// The relations of a part: (id, type, target inside the package or address, outside).
fn rels(get: Get, of: &str) -> Vec<(String, String, String, bool)> {
    let (dir, file) = of.rsplit_once('/').unwrap_or(("", of));
    let Some(x) = part(get, &format!("{dir}/_rels/{file}.rels")) else { return Vec::new() };
    x.all("Relationship")
        .iter()
        .filter_map(|r| {
            let out = r.attr("TargetMode") == Some("External");
            let t = r.attr("Target")?;
            Some((r.attr("Id")?.to_string(), r.attr("Type")?.to_string(), if out { t.to_string() } else { resolve_path(dir, t) }, out))
        })
        .collect()
}

pub(crate) fn area_of(s: &str) -> Option<Area> {
    let s = s.replace('$', "");
    let (a, b) = s.split_once(':').unwrap_or((&s, &s));
    let (a, b) = (parse_ref(a)?, parse_ref(b)?);
    Some([a.0.min(b.0), a.1.min(b.1), a.0.max(b.0), a.1.max(b.1)])
}

fn area_name(a: Area) -> String {
    let (x, y) = (ref_name(a[0], a[1]), ref_name(a[2], a[3]));
    if x == y { x } else { format!("{x}:{y}") }
}

// -------------------------------------------------------------------- reading

/// Reads what the sheets share. `wb` is the workbook part and `targets` its relations.
fn read_book(get: Get, wb: &Node, targets: &HashMap<String, String>) -> BookParts {
    /// Only what the main schema has: the names of newer ones are not declared where the element goes.
    fn plain(mut n: Node) -> Node {
        n.attrs.retain(|(k, _)| !k.contains(':') && k != "xmlns");
        n.children = n.children.into_iter().filter(|c| !c.name.contains(':') && c.name != "extLst").map(plain).collect();
        n
    }
    let styles = part(get, "xl/styles.xml").unwrap_or_default();
    let caches = wb
        .all_local("pivotCache")
        .into_iter()
        .filter_map(|c| {
            let path = resolve_path("xl", targets.get(c.attr_local("id").filter(|_| c.attrs.iter().any(|(k, _)| k.ends_with(":id")))?)?);
            let rels = rels(get, &path);
            let records = rels.iter().find(|r| r.1.ends_with("/pivotCacheRecords")).and_then(|r| get(&r.2));
            Some(Cache { id: c.attr("cacheId")?.to_string(), xml: part(get, &path)?, rels, records })
        })
        .collect();
    let persons = targets.values().find(|t| t.contains("persons/")).and_then(|t| part(get, &resolve_path("xl", t))).or_else(|| part(get, "xl/persons/person.xml"));
    BookParts {
        dxfs: styles.child("dxfs").map(|d| d.kids("dxf").cloned().map(plain).collect()).unwrap_or_default(),
        table_styles: styles.child("tableStyles").cloned().map(plain).filter(|t| !t.children.is_empty()),
        caches,
        persons,
        tables: HashSet::new(),
        looks: Default::default(),
        settings: Default::default(),
    }
}

/// Reads the parts of all sheets. `paths` has the part of each sheet.
pub(crate) fn read(get: Get, wb: &Node, targets: &HashMap<String, String>, paths: &[Option<String>], looks: crate::cell_look::BookLooks, settings: crate::sheet_kept::Book, sheets: &mut [Sheet]) {
    let mut book = read_book(get, wb, targets);
    book.looks = looks;
    book.settings = settings;
    for (path, sh) in paths.iter().zip(sheets.iter_mut()) {
        let Some(path) = path else { continue };
        for (_, kind, target, out) in rels(get, path) {
            if out {
                continue;
            }
            if kind.ends_with("/table") {
                sh.parts.tables.extend(read_table(get, &target));
            } else if kind.ends_with("/pivotTable") {
                sh.parts.pivots.extend(read_pivot(get, &target, &book, targets, wb));
            } else if kind.ends_with("/threadedComment") {
                read_threads(get, &target, &book, sh);
            } else if kind.ends_with("/queryTable") {
                sh.parts.queries.extend(get(&target).map(Arc::new));
            }
        }
        book.tables.extend(sh.parts.tables.iter().map(|t| t.name().to_lowercase()));
    }
    for (i, c) in book.caches.iter().enumerate() {
        let Some(s) = c.xml.child("cacheSource").and_then(|s| s.child("worksheetSource")) else { continue };
        // A source in another file has a relation.
        if s.attrs.iter().any(|(k, _)| k.ends_with(":id")) {
            continue;
        }
        if let (Some(name), Some(area)) = (s.attr("sheet"), s.attr("ref").and_then(area_of)) {
            if let Some(sh) = sheets.iter_mut().find(|x| x.name == name) {
                sh.parts.sources.push((i, area));
            }
        }
    }
    let book = Arc::new(book);
    for sh in sheets.iter_mut() {
        sh.parts.book = Some(book.clone());
    }
}

fn read_table(get: Get, path: &str) -> Option<Table> {
    let mut x = part(get, path)?;
    let area = x.attr("ref").and_then(area_of)?;
    let count = |k: &str, usual: bool| x.attr(k).map_or(usual, |v| v != "0");
    let (header, totals) = (count("headerRowCount", true), count("totalsRowCount", false));
    let mut columns: Vec<Column> = x.child("tableColumns")?.kids("tableColumn").map(|n| Column { node: Some(n.clone()), filter: None }).collect();
    // A table that does not agree with itself would make the saved file one that Excel repairs.
    if columns.len() != (area[3] - area[1] + 1) as usize || area[2] - area[0] < u32::from(header) + u32::from(totals) {
        return None;
    }
    let mut filter = x.child("autoFilter").cloned();
    if let Some(f) = &mut filter {
        for c in std::mem::take(&mut f.children) {
            if let Some(col) = c.attr("colId").and_then(|v| v.parse::<usize>().ok()).and_then(|i| columns.get_mut(i)) {
                col.filter = Some(c);
            }
        }
    }
    let order = x.child("sortState").cloned();
    let query = rels(get, path).iter().find(|r| r.1.ends_with("/queryTable")).and_then(|r| get(&r.2)).map(Arc::new);
    x.children.retain(|c| !matches!(c.name.as_str(), "tableColumns" | "autoFilter" | "sortState"));
    Some(Table { xml: Arc::new(x), area, header, totals, columns, filter, order, query })
}

fn read_pivot(get: Get, path: &str, book: &BookParts, targets: &HashMap<String, String>, wb: &Node) -> Option<Pivot> {
    let x = part(get, path)?;
    let area = x.child("location").and_then(|l| l.attr("ref")).and_then(area_of)?;
    let def = rels(get, path).into_iter().find(|r| r.1.ends_with("/pivotCacheDefinition"))?.2;
    let id = wb.all_local("pivotCache").into_iter().find_map(|c| {
        let rid = c.attrs.iter().find(|(k, _)| k.ends_with(":id"))?;
        (resolve_path("xl", targets.get(&rid.1)?) == def).then(|| c.attr("cacheId").map(str::to_string))?
    })?;
    let cache = book.caches.iter().position(|c| c.id == id)?;
    Some(Pivot { xml: Arc::new(x), area, cache })
}

fn read_threads(get: Get, path: &str, book: &BookParts, sh: &mut Sheet) {
    let Some(x) = part(get, path) else { return };
    let mut by_cell: BTreeMap<(u32, u32), Vec<Node>> = BTreeMap::new();
    for n in x.all_local("threadedComment") {
        if let Some(at) = n.attr("ref").and_then(parse_ref) {
            by_cell.entry(at).or_default().push(n.clone());
        }
    }
    let who = |n: &Node| -> Option<String> {
        let id = n.attr("personId")?;
        book.persons.as_ref()?.all_local("person").into_iter().find(|p| p.attr("id") == Some(id))?.attr("displayName").map(str::to_string)
    };
    for (at, notes) in by_cell {
        let line = |n: &Node| {
            let text: String = n.all_local("text").iter().map(|t| t.text.as_str()).collect();
            who(n).filter(|w| !w.is_empty()).map_or(text.clone(), |w| format!("{w}: {text}"))
        };
        let shown = notes.iter().map(line).collect::<Vec<_>>().join("\n");
        // The plain comment of such a cell tells old programs how to see the thread. The app shows the thread itself.
        let legacy = sh.comments.insert(at, shown.clone()).unwrap_or_else(|| shown.clone());
        sh.parts.threads.push(Thread { at, legacy, shown, notes });
    }
}

// -------------------------------------------------------------------- changes of the sheet

impl Table {
    pub fn name(&self) -> &str {
        self.xml.attr("displayName").or(self.xml.attr("name")).unwrap_or("")
    }

    /// The cells that a reference to this table means. `row`: that of the formula, when it is on this sheet.
    fn cells(&self, s: &Sheet, spec: &crate::table_formula::Spec, row: Option<u32>) -> Result<Area, &'static str> {
        let a = self.area;
        let (r1, r2) = spec.rows(a[0], a[2], self.header, self.totals, row)?;
        let Some((first, last)) = &spec.cols else { return Ok([r1, a[1], r2, a[3]]) };
        let names: Vec<String> = names_of(s, self).iter().map(|n| column_name(n).to_lowercase()).collect();
        let at = |c: &str| {
            let c = column_name(c).to_lowercase();
            names.iter().position(|n| *n == c).or_else(|| names.iter().position(|n| n.trim() == c.trim())).map(|k| a[1] + k as u32).ok_or("#REF!")
        };
        let (x, y) = (at(first)?, at(last)?);
        Ok([r1, x.min(y), r2, x.max(y)])
    }

    fn formulas(&mut self, fix: &dyn Fn(&str) -> String) {
        for n in self.columns.iter_mut().filter_map(|c| c.node.as_mut()).flat_map(|n| n.children.iter_mut()).filter(|n| n.name.ends_with("Formula")) {
            n.text = fix(&n.text);
        }
    }

    /// Moves the table for a row or column that comes in or goes at `at`; false when no table is left.
    fn shift(&mut self, by_row: bool, at: u32, insert: bool) -> bool {
        let a = self.area;
        if by_row && !insert {
            if self.header && at == a[0] {
                return false;
            }
            if self.totals && at == a[2] {
                self.totals = false;
            }
        }
        let Some(n) = moved_range(by_row, at, insert, a) else { return false };
        let inside = if by_row { at > a[0] && at <= a[2] } else { at > a[1] && at <= a[3] } || (!insert && at == if by_row { a[0] } else { a[1] });
        if !by_row {
            if insert && inside {
                self.columns.insert((at - a[1]) as usize, Column::default());
            } else if !insert && at >= a[1] && at <= a[3] {
                self.columns.remove((at - a[1]) as usize);
            }
            if inside {
                // The fields of a query name the columns of the table one by one.
                self.query = None;
            }
        }
        if inside && !by_row {
            self.order = None;
        }
        if let Some(o) = &mut self.order {
            let mut whole = true;
            fn walk(n: &mut Node, f: &dyn Fn(Area) -> Option<Area>, whole: &mut bool) {
                if let Some(r) = n.attr("ref").and_then(area_of) {
                    match f(r) {
                        Some(r) => n.set_attr("ref", Some(&area_name(r))),
                        None => *whole = false,
                    }
                }
                n.children.iter_mut().for_each(|c| walk(c, f, whole));
            }
            walk(o, &|r| moved_range(by_row, at, insert, r), &mut whole);
            if !whole {
                self.order = None;
            }
        }
        self.area = n;
        n[2] - n[0] >= u32::from(self.header) + u32::from(self.totals)
    }
}

impl SheetParts {
    pub(crate) fn shift(&mut self, by_row: bool, at: u32, insert: bool, fix: &dyn Fn(&str) -> String) {
        self.tables.retain_mut(|t| t.shift(by_row, at, insert));
        self.tables.iter_mut().for_each(|t| t.formulas(fix));
        for p in &mut self.pivots {
            // A pivot table keeps its size: the program that opens the file makes it new.
            let (a, b) = if by_row { (0, 2) } else { (1, 3) };
            if insert && p.area[a] >= at {
                p.area[a] += 1;
                p.area[b] += 1;
            } else if !insert && p.area[a] > at {
                p.area[a] -= 1;
                p.area[b] -= 1;
            }
        }
        self.sources = std::mem::take(&mut self.sources).into_iter().filter_map(|(i, a)| Some((i, moved_range(by_row, at, insert, a)?))).collect();
    }

    /// Changes the references to other sheets.
    pub(crate) fn formulas(&mut self, fix: &dyn Fn(&str) -> String) {
        self.tables.iter_mut().for_each(|t| t.formulas(fix));
    }

    pub(crate) fn rename(&mut self, old: &str, new: &str) {
        self.formulas(&|f| rename_sheet_refs(f, old, new));
    }

    /// Makes the parts right for a copy of the sheet: the data of the pivot tables still comes from the first sheet.
    pub(crate) fn copied(&mut self) {
        self.sources.clear();
    }
}

// -------------------------------------------------------------------- writing

/// The parts of these kinds for a package.
#[derive(Default)]
pub(crate) struct Out {
    /// For each sheet: its relations, and the element that lists its tables.
    pub sheets: Vec<(String, String)>,
    pub files: Vec<(String, Vec<u8>)>,
    pub types: String,
    pub book_rels: String,
    /// The element of the workbook part that lists the data of pivot tables.
    pub caches: String,
    /// More differential formats, and the table styles of the file, for the styles part.
    pub dxfs: Vec<String>,
    pub table_styles: String,
    /// For the cell of a thread: the id of its first note and the text of its plain comment.
    pub threads: HashMap<(usize, (u32, u32)), (String, String)>,
}

fn text_of(n: &Node) -> String {
    let mut s = String::new();
    n.to_xml(&mut s);
    s
}

/// Moves the numbers of the formats in `n` by `by`; a number that is not in the list goes.
fn dxf_shift(n: &mut Node, by: usize, len: usize) {
    n.attrs.retain_mut(|(k, v)| {
        if !DXF_ATTRS.contains(&k.as_str()) {
            return true;
        }
        match v.trim().parse::<usize>() {
            Ok(i) if i < len => {
                *v = (i + by).to_string();
                true
            }
            _ => false,
        }
    });
    n.children.iter_mut().for_each(|c| dxf_shift(c, by, len));
}

/// A column name as the part has it: a line break is written as a code.
fn column_name(s: &str) -> String {
    s.replace('\r', "").replace('\n', "_x000a_").replace('\t', "_x0009_")
}

/// The name of a column in the file.
fn name_in_file(c: &Column) -> Option<String> {
    c.node.as_ref()?.attr("name").map(|n| n.replace('\n', "_x000a_"))
}

/// An id of the same form as `{8A7B...}` that is made from another one.
fn new_id(old: &str, n: usize) -> String {
    let mut h = [0xcbf2_9ce4_8422_2325u64 ^ n as u64, 0x9e37_79b9_7f4a_7c15];
    for (i, b) in old.bytes().enumerate() {
        h[i & 1] = (h[i & 1] ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3);
        h[1 - (i & 1)] ^= h[i & 1].rotate_left(29);
    }
    let x = format!("{:016X}{:016X}", h[0], h[1]);
    format!("{{{}-{}-{}-{}-{}}}", &x[0..8], &x[8..12], &x[12..16], &x[16..20], &x[20..32])
}

/// Changes the references to columns of Excel Tables in a formula ("Sales[Price]"). `f` gets the name of the table and
/// what is in the brackets, and gives the new text of the brackets, or None when the cells are gone.
fn table_refs(formula: &str, f: &dyn Fn(&str, &str) -> Option<String>) -> String {
    let b = formula.as_bytes();
    let (mut out, mut i, mut done) = (String::with_capacity(formula.len()), 0, 0);
    while i < b.len() {
        match b[i] {
            q @ (b'"' | b'\'') => {
                i += 1;
                while i < b.len() && b[i] != q {
                    i += 1;
                }
                i += 1;
            }
            b'[' => {
                let word = |c: char| c.is_alphanumeric() || matches!(c, '_' | '.' | '\\');
                let start = formula[done..i].char_indices().rev().take_while(|(_, c)| word(*c)).last().map_or(i, |(k, _)| done + k);
                let (mut depth, mut end) = (0i32, i);
                while end < b.len() {
                    match b[end] {
                        // An apostrophe in front of a bracket makes it a plain letter.
                        b'\'' => end += 1,
                        b'[' => depth += 1,
                        b']' => depth -= 1,
                        _ => {}
                    }
                    end += 1;
                    if depth == 0 {
                        break;
                    }
                }
                let end = end.min(b.len());
                if start < i && depth == 0 {
                    out.push_str(&formula[done..start]);
                    match f(&formula[start..i], &formula[i + 1..end - 1]) {
                        Some(t) => out.push_str(&format!("{}[{t}]", &formula[start..i])),
                        None => out.push_str("#REF!"),
                    }
                    done = end;
                }
                i = end;
            }
            _ => i += 1,
        }
    }
    out.push_str(&formula[done..]);
    out
}

/// The sheets as they must be for their tables: Excel accepts a table only when each header cell has a text of its own that
/// is the name of the column. None when they are already right, which is the usual case.
pub(crate) fn settled(sheets: &[Sheet]) -> Option<Vec<Sheet>> {
    let mut out: Option<Vec<Sheet>> = None;
    // Old and new name of the columns that changed, and the columns there are now, by table (in small letters).
    let mut renamed: HashMap<String, Vec<(String, String)>> = HashMap::new();
    let mut now: HashMap<String, Vec<String>> = HashMap::new();
    let mut known: HashSet<String> = HashSet::new();
    for (i, s) in sheets.iter().enumerate() {
        known.extend(s.parts.book.iter().flat_map(|b| b.tables.iter().cloned()));
        for t in &s.parts.tables {
            let key = t.name().to_lowercase();
            let names = names_of(s, t);
            for (k, c) in t.columns.iter().enumerate() {
                let (r, col) = (t.area[0], t.area[1] + k as u32);
                if t.header && !(matches!(s.value(r, col), Value::Text(x) if x == names[k]) && !s.raw(r, col).starts_with('=')) {
                    out.get_or_insert_with(|| sheets.to_vec())[i].set_text(r, col, &names[k]);
                }
                if let Some(old) = name_in_file(c).filter(|o| *o != column_name(&names[k])) {
                    renamed.entry(key.clone()).or_default().push((old, column_name(&names[k])));
                }
            }
            now.entry(key).or_insert_with(|| names.iter().map(|n| column_name(n)).collect());
        }
    }
    let gone = known.iter().any(|t| !now.contains_key(t));
    let fewer = sheets.iter().flat_map(|s| &s.parts.tables).any(|t| t.xml.attr("ref").and_then(area_of).is_some_and(|a| a[3] - a[1] + 1 != t.columns.len() as u32));
    if renamed.is_empty() && !gone && !fewer {
        return out;
    }
    let plain = |c: &str| c.trim_start_matches('@').to_string();
    let one = |table: &str, c: &str| -> Option<String> {
        let key = table.to_lowercase();
        let c = renamed.get(&key).and_then(|l| l.iter().find(|(o, _)| o.eq_ignore_ascii_case(c))).map_or(c, |x| x.1.as_str());
        now.get(&key)?.iter().any(|n| n.eq_ignore_ascii_case(c)).then(|| c.to_string())
    };
    let fix = |table: &str, inner: &str| -> Option<String> {
        if !known.contains(&table.to_lowercase()) {
            return Some(inner.to_string());
        }
        if !now.contains_key(&table.to_lowercase()) {
            return None;
        }
        if inner.is_empty() || inner.starts_with('#') {
            return Some(inner.to_string());
        }
        if !inner.starts_with('[') {
            return one(table, &plain(inner));
        }
        // [[#This Row],[Price]:[Tax]]: each name in its own brackets.
        let mut out = String::new();
        let mut rest = inner;
        while let Some(a) = rest.find('[') {
            let e = a + rest[a..].find(']')?;
            let name = &rest[a + 1..e];
            out.push_str(&rest[..=a]);
            out.push_str(&if name.starts_with('#') { name.to_string() } else { one(table, name)? });
            out.push(']');
            rest = &rest[e + 1..];
        }
        Some(out + rest)
    };
    let list = out.get_or_insert_with(|| sheets.to_vec());
    for s in list.iter_mut() {
        for (r, c, raw) in s.entries() {
            if raw.starts_with('=') && raw.contains('[') {
                let new = table_refs(&raw, &fix);
                if new != raw {
                    s.set(r, c, &new);
                }
            }
        }
        s.parts.formulas(&|f| table_refs(f, &fix));
    }
    out
}

/// The sheet and the cells of a reference to the table `name`; with an empty name, to the table around the cell (`row`, `col`) of
/// `own`. None: there is no such table.
pub(crate) fn table_cells<'a>(sheets: &'a [Sheet], own: &'a Sheet, (row, col): (u32, u32), name: &str, spec: &crate::table_formula::Spec) -> Option<Result<(&'a Sheet, Area), &'static str>> {
    let here = |s: &Sheet| std::ptr::eq(s, own) || s.name == own.name;
    let (s, t) = if name.is_empty() {
        (own, own.parts.tables.iter().find(|t| (t.area[0]..=t.area[2]).contains(&row) && (t.area[1]..=t.area[3]).contains(&col))?)
    } else {
        std::iter::once(own).chain(sheets).find_map(|s| s.parts.tables.iter().find(|t| t.name().eq_ignore_ascii_case(name)).map(|t| (s, t)))?
    };
    Some(t.cells(s, spec, here(s).then_some(row)).map(|a| (s, a)))
}

/// A formula of a cell in a table as the file has it: `[@Price]` with the name of the table.
pub(crate) fn in_file(s: &Sheet, r: u32, c: u32, formula: &str) -> String {
    if !formula.contains('[') {
        return formula.to_string();
    }
    let around = s.parts.tables.iter().find(|t| (t.area[0]..=t.area[2]).contains(&r) && (t.area[1]..=t.area[3]).contains(&c));
    crate::table_formula::with_table(formula, around.map(Table::name))
}

/// The names of the columns of a table: the texts of its header row, made different where two are the same.
fn names_of(s: &Sheet, t: &Table) -> Vec<String> {
    let mut used: HashSet<String> = HashSet::new();
    t.columns
        .iter()
        .enumerate()
        .map(|(k, c)| {
            let own = if t.header { s.shown(t.area[0], t.area[1] + k as u32) } else { name_in_file(c).unwrap_or_default().replace("_x000a_", "\n") };
            let own = if own.trim().is_empty() { format!("Column{}", k + 1) } else { own };
            let mut name = own.clone();
            let mut n = 2;
            while !used.insert(name.to_lowercase()) {
                name = format!("{own}{n}");
                n += 1;
            }
            name
        })
        .collect()
}

/// Makes the parts. `sheets` are settled, and `first_dxf` is the number of differential formats before the ones from here.
pub(crate) fn write(sheets: &[Sheet], first_dxf: usize) -> Out {
    let mut o = Out { sheets: vec![Default::default(); sheets.len()], ..Default::default() };
    let Some(book) = sheets.iter().find_map(|s| s.parts.book.clone()) else { return o };
    if let Some(t) = &book.looks.theme {
        o.files.push(("xl/theme/theme1.xml".into(), t.to_vec()));
        o.types += "<Override PartName=\"/xl/theme/theme1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.theme+xml\"/>";
        o.book_rels += &format!("<Relationship Id=\"rIdTheme\" Type=\"{REL}/theme\" Target=\"theme/theme1.xml\"/>");
    }
    if sheets.iter().any(|s| !s.parts.tables.is_empty() || !s.parts.pivots.is_empty()) {
        o.dxfs = book.dxfs.iter().map(text_of).collect();
        if let Some(mut t) = book.table_styles.clone() {
            dxf_shift(&mut t, first_dxf, book.dxfs.len());
            o.table_styles = text_of(&t);
        }
    }
    let mut used: BTreeSet<usize> = BTreeSet::new();
    let (mut tables, mut pivots, mut queries) = (0, 0, 0);
    let mut table_names: HashSet<String> = HashSet::new();
    let over = |o: &mut Out, name: &str, kind: &str| o.types += &format!("<Override PartName=\"/{name}\" ContentType=\"{kind}\"/>");
    for (si, s) in sheets.iter().enumerate() {
        let mut list = String::new();
        let mut rid = 0;
        let mut rel = |o: &mut Out, kind: &str, target: &str| {
            rid += 1;
            o.sheets[si].0 += &format!("<Relationship Id=\"rIdP{rid}\" Type=\"{kind}\" Target=\"{target}\"/>");
            format!("rIdP{rid}")
        };
        let mut query = |o: &mut Out, q: &[u8]| {
            queries += 1;
            let name = format!("xl/queryTables/queryTable{queries}.xml");
            over(o, &name, &format!("{TYPE}.queryTable+xml"));
            o.files.push((name, q.to_vec()));
            queries
        };
        for t in &s.parts.tables {
            tables += 1;
            let own = t.name().to_string();
            let mut name = own.clone();
            let mut n = 2;
            while !table_names.insert(name.to_lowercase()) {
                name = format!("{own}_{n}");
                n += 1;
            }
            let path = format!("xl/tables/table{tables}.xml");
            if let Some(q) = &t.query {
                let n = query(&mut o, q);
                o.files.push((
                    format!("xl/tables/_rels/table{tables}.xml.rels"),
                    format!("{HDR}<Relationships xmlns=\"{REL_PKG}\"><Relationship Id=\"rId1\" Type=\"{REL}/queryTable\" Target=\"../queryTables/queryTable{n}.xml\"/></Relationships>").into_bytes(),
                ));
            }
            let mut x = table_node(s, t, tables, &name);
            dxf_shift(&mut x, first_dxf, book.dxfs.len());
            o.files.push((path.clone(), format!("{HDR}{}", text_of(&x)).into_bytes()));
            over(&mut o, &path, &format!("{TYPE}.table+xml"));
            let id = rel(&mut o, &format!("{REL}/table"), &format!("../tables/table{tables}.xml"));
            list += &format!("<tablePart r:id=\"{id}\"/>");
        }
        if !list.is_empty() {
            o.sheets[si].1 = format!("<tableParts count=\"{}\">{list}</tableParts>", s.parts.tables.len());
        }
        for q in &s.parts.queries {
            let n = query(&mut o, q);
            rel(&mut o, &format!("{REL}/queryTable"), &format!("../queryTables/queryTable{n}.xml"));
        }
        for p in s.parts.pivots.iter().filter(|p| p.cache < book.caches.len()) {
            used.insert(p.cache);
            pivots += 1;
            let mut x = (*p.xml).clone();
            if let Some(l) = x.child_mut("location") {
                l.set_attr("ref", Some(&area_name(p.area)));
            }
            dxf_shift(&mut x, first_dxf, book.dxfs.len());
            let path = format!("xl/pivotTables/pivotTable{pivots}.xml");
            over(&mut o, &path, &format!("{TYPE}.pivotTable+xml"));
            o.files.push((path, format!("{HDR}{}", text_of(&x)).into_bytes()));
            o.files.push((
                format!("xl/pivotTables/_rels/pivotTable{pivots}.xml.rels"),
                format!("{HDR}<Relationships xmlns=\"{REL_PKG}\"><Relationship Id=\"rId1\" Type=\"{REL}/pivotCacheDefinition\" Target=\"../pivotCache/pivotCacheDefinition{}.xml\"/></Relationships>", p.cache + 1).into_bytes(),
            ));
            rel(&mut o, &format!("{REL}/pivotTable"), &format!("../pivotTables/pivotTable{pivots}.xml"));
        }
    }
    write_threads(sheets, &book, &mut o);
    let mut list = String::new();
    for i in used {
        let c = &book.caches[i];
        let n = i + 1;
        let mut x = c.xml.clone();
        let source = sheets.iter().find_map(|s| s.parts.sources.iter().find(|x| x.0 == i).map(|x| (sheet_title(&s.name), x.1)));
        let from_cells = x.child("cacheSource").and_then(|s| s.child("worksheetSource")).is_some_and(|w| w.attr("sheet").is_some() && !w.attrs.iter().any(|(k, _)| k.ends_with(":id")));
        if let (Some((name, area)), Some(w)) = (&source, x.child_mut("cacheSource").and_then(|s| s.child_mut("worksheetSource"))) {
            w.set_attr("sheet", Some(name));
            w.set_attr("ref", Some(&area_name(*area)));
        }
        // The cells may have other values now: the next program makes the data new, when the cells are still there.
        if source.is_some() || !from_cells {
            x.set_attr("refreshOnLoad", Some("1"));
        } else {
            x.set_attr("refreshOnLoad", None);
        }
        let def = format!("xl/pivotCache/pivotCacheDefinition{n}.xml");
        over(&mut o, &def, &format!("{TYPE}.pivotCacheDefinition+xml"));
        o.files.push((def, format!("{HDR}{}", text_of(&x)).into_bytes()));
        let mut rels = String::new();
        for (id, kind, target, out) in &c.rels {
            if *out {
                rels += &format!("<Relationship Id=\"{}\" Type=\"{}\" Target=\"{}\" TargetMode=\"External\"/>", esc(id), esc(kind), esc(target));
            } else if let Some(r) = c.records.as_ref().filter(|_| kind.ends_with("/pivotCacheRecords")) {
                let name = format!("xl/pivotCache/pivotCacheRecords{n}.xml");
                over(&mut o, &name, &format!("{TYPE}.pivotCacheRecords+xml"));
                o.files.push((name, r.clone()));
                rels += &format!("<Relationship Id=\"{}\" Type=\"{}\" Target=\"pivotCacheRecords{n}.xml\"/>", esc(id), esc(kind));
            }
        }
        if !rels.is_empty() {
            o.files.push((format!("xl/pivotCache/_rels/pivotCacheDefinition{n}.xml.rels"), format!("{HDR}<Relationships xmlns=\"{REL_PKG}\">{rels}</Relationships>").into_bytes()));
        }
        o.book_rels += &format!("<Relationship Id=\"rIdCache{n}\" Type=\"{REL}/pivotCacheDefinition\" Target=\"pivotCache/pivotCacheDefinition{n}.xml\"/>");
        list += &format!("<pivotCache cacheId=\"{}\" r:id=\"rIdCache{n}\"/>", esc(&c.id));
    }
    if !list.is_empty() {
        o.caches = format!("<pivotCaches>{list}</pivotCaches>");
    }
    o
}

/// The part of a table, in the order that the schema asks for.
fn table_node(s: &Sheet, t: &Table, id: usize, name: &str) -> Node {
    let mut x = (*t.xml).clone();
    x.set_attr("id", Some(&id.to_string()));
    x.set_attr("name", Some(name));
    x.set_attr("displayName", Some(name));
    x.set_attr("ref", Some(&area_name(t.area)));
    x.set_attr("headerRowCount", (!t.header).then_some("0"));
    x.set_attr("totalsRowCount", t.totals.then_some("1"));
    if t.query.is_none() {
        x.set_attr("tableType", None);
        x.set_attr("connectionId", None);
    }
    let rest = std::mem::take(&mut x.children);
    let mut children: Vec<Node> = Vec::new();
    if let Some(f) = t.filter.as_ref().filter(|_| t.header) {
        let mut f = f.clone();
        f.set_attr("ref", Some(&area_name([t.area[0], t.area[1], t.area[2] - u32::from(t.totals), t.area[3]])));
        f.children = t
            .columns
            .iter()
            .enumerate()
            .filter_map(|(k, c)| {
                let mut n = c.filter.clone()?;
                n.set_attr("colId", Some(&k.to_string()));
                Some(n)
            })
            .collect();
        children.push(f);
    }
    children.extend(t.order.clone());
    let mut cols = Node::new("tableColumns", &[("count", &t.columns.len().to_string())]);
    let mut next = t.columns.iter().filter_map(|c| c.node.as_ref()?.attr("id")?.parse::<u32>().ok()).max().unwrap_or(0) + 1;
    for (c, name) in t.columns.iter().zip(names_of(s, t)) {
        let mut n = c.node.clone().unwrap_or_else(|| {
            next += 1;
            Node::new("tableColumn", &[("id", &(next - 1).to_string())])
        });
        n.set_attr("name", Some(&column_name(&name)));
        if !t.totals {
            for a in ["totalsRowFunction", "totalsRowLabel"] {
                n.set_attr(a, None);
            }
            n.children.retain(|c| c.name != "totalsRowFormula");
        }
        if t.query.is_none() {
            n.set_attr("queryTableFieldId", None);
        }
        cols.children.push(n);
    }
    children.push(cols);
    children.extend(rest);
    x.children = children;
    x
}

fn write_threads(sheets: &[Sheet], book: &BookParts, o: &mut Out) {
    let mut ids: HashSet<String> = HashSet::new();
    let mut people: BTreeSet<String> = BTreeSet::new();
    let mut parts = 0;
    for (si, s) in sheets.iter().enumerate() {
        // A thread is where its comment is now. A comment that the person changed or removed has no thread.
        let mut at: BTreeMap<(u32, u32), &Thread> = BTreeMap::new();
        let here = |t: &Thread| s.comments.get(&t.at) == Some(&t.shown);
        s.parts.threads.iter().filter(|t| here(t)).for_each(|t| {
            at.insert(t.at, t);
        });
        for t in s.parts.threads.iter().filter(|t| !here(t)) {
            if let Some((k, _)) = s.comments.iter().find(|(k, v)| **v == t.shown && !at.contains_key(*k)) {
                at.insert(*k, t);
            }
        }
        if at.is_empty() {
            continue;
        }
        let mut body = String::new();
        for (cell, t) in at {
            // Each note has an id of its own in the whole file; a copied sheet needs new ones.
            let mut map: HashMap<String, String> = HashMap::new();
            for n in &t.notes {
                let old = n.attr("id").unwrap_or("").to_string();
                let mut id = if old.is_empty() { new_id("note", ids.len()) } else { old.clone() };
                while !ids.insert(id.clone()) {
                    id = new_id(&id, ids.len());
                }
                map.insert(old, id);
            }
            for (k, n) in t.notes.iter().enumerate() {
                let mut n = n.clone();
                n.set_attr("ref", Some(&ref_name(cell.0, cell.1)));
                let id = map.get(n.attr("id").unwrap_or("")).cloned().unwrap_or_default();
                if k == 0 {
                    o.threads.insert((si, cell), (id.clone(), t.legacy.clone()));
                }
                n.set_attr("id", Some(&id));
                if let Some(p) = n.attr("parentId").map(|p| map.get(p).cloned().unwrap_or_else(|| p.to_string())) {
                    n.set_attr("parentId", Some(&p));
                }
                people.extend(n.attr("personId").map(str::to_string));
                people.extend(n.all_local("mention").iter().filter_map(|m| m.attr("mentionpersonId").map(str::to_string)));
                body += &text_of(&n);
            }
        }
        parts += 1;
        let path = format!("xl/threadedComments/threadedComment{parts}.xml");
        o.types += &format!("<Override PartName=\"/{path}\" ContentType=\"application/vnd.ms-excel.threadedcomments+xml\"/>");
        o.files.push((
            path,
            format!("{HDR}<ThreadedComments xmlns=\"http://schemas.microsoft.com/office/spreadsheetml/2018/threadedcomments\" xmlns:x=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\">{body}</ThreadedComments>").into_bytes(),
        ));
        o.sheets[si].0 += &format!("<Relationship Id=\"rIdThreads\" Type=\"{REL_THREADS}\" Target=\"../threadedComments/threadedComment{parts}.xml\"/>");
    }
    // Only the people of the threads that are left.
    if let Some(mut p) = book.persons.clone().filter(|_| parts > 0) {
        p.children.retain(|c| c.attr("id").is_some_and(|i| people.contains(i)));
        o.types += "<Override PartName=\"/xl/persons/person.xml\" ContentType=\"application/vnd.ms-excel.person+xml\"/>";
        o.files.push(("xl/persons/person.xml".into(), format!("{HDR}{}", text_of(&p)).into_bytes()));
        o.book_rels += &format!("<Relationship Id=\"rIdPeople\" Type=\"{REL_PERSON}\" Target=\"persons/person.xml\"/>");
    }
}
