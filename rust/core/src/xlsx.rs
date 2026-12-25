//! XLSX reading and writing (port of the Kotlin `Xlsx` codec): values, formulas, shared/inline strings, booleans,
//! cell formats (font, alignment incl. wrap/shrink/rotation, borders, protection, number formats incl. custom text,
//! solid fill), sheet state (hidden, tab colour, protection, gridlines), hidden/height/outline rows and columns,
//! comments (legacy comments part + minimal VML), workbook defined names, conditional formats (cell rules, data bars,
//! colour scales, icon sets, top/bottom/average), colour filters, sparklines (x14 extLst) and simple charts.
//! Everything else in a loaded file (other chart kinds, images, threaded comments…) is not kept when saved again.

use crate::formula_text;
use crate::refs::{col_name, parse_ref, ref_name};
use crate::sheet::{Border, CellFmt, ChartSpec, Place, Sheet, SheetPic};
use crate::value::{parse_number, Value};
use crate::xml::{self, esc, Node};
use std::collections::HashMap;
use std::io::{Cursor, Read, Write};

/// An ordered list of sheets.
pub struct Workbook {
    pub sheets: Vec<Sheet>,
}

const MAX_PART: u64 = 512 * 1024 * 1024; // guards against zip bombs
const MAX_ROWS: u32 = 1_048_576;
const MAX_COLS: u32 = 16_384;

/// Some programs (.NET libraries) write every element of a part with a prefix ("x:c"). The readers look for plain
/// names, so the prefix of the SpreadsheetML and package-relationship namespaces is taken off.
pub(crate) fn unprefix(mut doc: Node) -> Node {
    const PLAIN: [&str; 3] = [
        "http://schemas.openxmlformats.org/spreadsheetml/2006/main",
        "http://purl.oclc.org/ooxml/spreadsheetml/main",
        "http://schemas.openxmlformats.org/package/2006/relationships",
    ];
    let prefixes: Vec<String> =
        doc.attrs.iter().filter_map(|(k, v)| k.strip_prefix("xmlns:").filter(|_| PLAIN.contains(&v.as_str())).map(|p| format!("{p}:"))).collect();
    fn walk(n: &mut Node, prefixes: &[String]) {
        if let Some(p) = prefixes.iter().find(|p| n.name.starts_with(p.as_str())) {
            n.name = n.name[p.len()..].to_string();
        }
        n.children.iter_mut().for_each(|k| walk(k, prefixes));
    }
    if !prefixes.is_empty() {
        walk(&mut doc, &prefixes);
    }
    doc
}

/// The rows of a worksheet with their index: a row with no "r" follows the one before it.
fn sheet_rows(doc: &Node) -> Vec<(u32, &Node)> {
    let mut out = Vec::new();
    let mut next = 0u32;
    for row in doc.all("row") {
        let r = row.attr("r").and_then(|v| v.trim().parse::<u32>().ok()).filter(|r| *r >= 1).map(|r| r - 1).unwrap_or(next);
        next = r.saturating_add(1);
        if r < MAX_ROWS {
            out.push((r, row));
        }
    }
    out
}

/// The text of a shared or inline string (<si>/<is>): its <t>, or the <t> of each run <r>. Phonetic guides (<rPh>,
/// furigana over Japanese text) are not part of the text.
fn rich_text(n: Option<&Node>) -> String {
    let Some(n) = n else { return String::new() };
    let mut out = String::new();
    for k in &n.children {
        match k.name.as_str() {
            "t" => out.push_str(&k.text),
            "r" => k.kids("t").for_each(|t| out.push_str(&t.text)),
            _ => {}
        }
    }
    out
}

/// The package's parts: read from the zip when asked, or all at once from their own headers when the list of parts at
/// the end of the file is damaged.
enum Pkg<'a> {
    /// The archive, and the names of its parts as they are written in it by their usual form ([`usual`]).
    Zip(zip::ZipArchive<Cursor<&'a [u8]>>, HashMap<String, String>),
    Salvaged(HashMap<String, Vec<u8>>),
}

/// The name of a part in small letters and without back slashes: some programs write "xl\workbook.xml" or "XL/Workbook.xml".
fn usual(name: &str) -> String {
    name.replace('\\', "/").trim_start_matches('/').to_ascii_lowercase()
}

impl<'a> Pkg<'a> {
    fn open(bytes: &'a [u8]) -> Result<Self, String> {
        match zip::ZipArchive::new(Cursor::new(bytes)) {
            Ok(z) => {
                let names = z.file_names().filter_map(|n| n.ok()).map(|n| (usual(&n), n.to_string())).collect();
                Ok(Pkg::Zip(z, names))
            }
            Err(e) => {
                let parts: HashMap<String, Vec<u8>> = crate::zip_salvage::salvage(bytes).into_iter().collect();
                if parts.is_empty() { Err(e.to_string()) } else { Ok(Pkg::Salvaged(parts)) }
            }
        }
    }

    fn get(&mut self, name: &str) -> Option<Vec<u8>> {
        match self {
            Pkg::Zip(zip, names) => {
                let own = if zip.index_for_name(name).is_some() { name } else { names.get(&usual(name))? };
                let f = zip.by_name(own).ok()?;
                let mut v = Vec::new();
                // Of a part with a bad checksum stays what could be read.
                (f.take(MAX_PART).read_to_end(&mut v).is_ok() || !v.is_empty()).then_some(v)
            }
            Pkg::Salvaged(parts) => parts.get(name).or_else(|| parts.iter().find(|p| usual(p.0) == usual(name)).map(|p| p.1)).cloned(),
        }
    }

    fn xml(&mut self, name: &str) -> Option<Node> {
        self.get(name).and_then(|b| xml::parse(&b).ok()).map(unprefix)
    }
}

// ------------------------------------------------------------------ reading

/// Reads an .xlsx file.
pub fn read(bytes: &[u8]) -> Result<Workbook, String> {
    // A compound (OLE2) file: an .xlsx that Excel encrypted with a password, or an old .xls with the wrong name.
    if bytes.starts_with(&[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1]) {
        let cfb = crate::legacy::Cfb::new(bytes.to_vec())?;
        if cfb.open("EncryptionInfo").is_some() || cfb.open("EncryptedPackage").is_some() {
            // With its password, crate::office_crypto::decrypt gives the package back for this reader.
            return Err(crate::office_crypto::PASSWORD_NEEDED.to_string());
        }
        return crate::legacy::read_xls(bytes).map(|sheets| Workbook { sheets });
    }
    // An XML Spreadsheet 2003 file with an .xlsx name.
    if !bytes.starts_with(b"PK") && crate::spreadsheetml::is_spreadsheet_ml(bytes) {
        return crate::spreadsheetml::read(bytes).map(|sheets| Workbook { sheets });
    }
    let mut pkg = Pkg::open(bytes).map_err(|e| format!("Not an .xlsx file: {e}"))?;
    let wb = pkg.xml("xl/workbook.xml").ok_or("Not an .xlsx file")?;
    let rels: HashMap<String, String> = pkg
        .xml("xl/_rels/workbook.xml.rels")
        .map(|r| r.all("Relationship").iter().filter_map(|n| Some((n.attr("Id")?.to_string(), n.attr("Target")?.to_string()))).collect())
        .unwrap_or_default();
    let shared: Vec<String> = pkg
        .xml("xl/sharedStrings.xml")
        .map(|x| x.all("si").iter().map(|si| rich_text(Some(si))).collect())
        .unwrap_or_default();
    /// The letters that the cells of a workbook can hold together before long texts are cut.
    const MAX_TEXTS: usize = 256 << 20;
    let mut texts = 0usize;
    let xfs = read_styles(&mut pkg);
    let dxfs = read_dxfs(&mut pkg);
    // Defined names (named ranges / constants / LAMBDAs) of the workbook and of single sheets. The built-in
    // _xlnm.* names (print titles, _FilterDatabase, …) are not workbook names in the model; the filter
    // itself is read from the worksheet's autoFilter element.
    let mut names: Vec<(String, String)> = Vec::new();
    let mut print_names: Vec<(usize, String, String)> = Vec::new();
    let mut own_names: Vec<(usize, String, String)> = Vec::new();
    for dn in wb.all("definedName") {
        let Some(name) = dn.attr("name") else { continue };
        if let ("_xlnm.Print_Area" | "_xlnm.Print_Titles", Some(i)) = (name, dn.attr("localSheetId").and_then(|i| i.parse().ok())) {
            print_names.push((i, name.to_string(), dn.text.trim().to_string()));
        }
        if name.to_ascii_lowercase().starts_with("_xlnm.") {
            continue;
        }
        let text = dn.text.trim().to_string();
        if let Some(i) = dn.attr("localSheetId") {
            own_names.extend(i.parse().ok().map(|i| (i, name.to_string(), formula_text::from_xlsx(&text))));
            continue;
        }
        if !names.iter().any(|(n, _)| n.eq_ignore_ascii_case(name)) {
            names.push((name.to_string(), formula_text::from_xlsx(&text)));
        }
    }
    let names = std::sync::Arc::new(names);
    // Old Mac Excel counts dates from 1904-01-01.
    let date1904 = wb.all("workbookPr").first().is_some_and(|p| matches!(p.attr("date1904").map(str::trim), Some("1" | "true")));
    let mut sheets: Vec<Sheet> = Vec::new();
    let mut paths: Vec<Option<String>> = Vec::new();
    for (at, s) in wb.all("sheet").into_iter().enumerate() {
        let Some(target) = s.attr("r:id").and_then(|id| rels.get(id)) else { continue };
        let target = if let Some(t) = target.strip_prefix('/') { t.to_string() } else { format!("xl/{target}") };
        let mut sh = Sheet::named(s.attr("name").unwrap_or(&format!("Sheet{}", sheets.len() + 1)));
        sh.hidden = matches!(s.attr("state"), Some("hidden" | "veryHidden"));
        sh.very_hidden = s.attr("state") == Some("veryHidden");
        sh.names = names.clone();
        if let Some(doc) = pkg.xml(&target) {
            // Sheet properties: tab colour, gridlines, protection.
            let theme = pkg.xml("xl/theme/theme1.xml").map(|t| theme_colors(&t)).unwrap_or_default();
            if let Some(tc) = doc.all("tabColor").first() {
                sh.tab_color = color_of(tc, &theme);
            }
            sh.code_name = doc.all("sheetPr").first().and_then(|p| p.attr("codeName")).unwrap_or_default().to_string();
            sh.print.fit = doc.all("pageSetUpPr").first().is_some_and(|p| matches!(p.attr("fitToPage"), Some("1" | "true")));
            sh.own_names = own_names.iter().filter(|n| n.0 == at).map(|n| (n.1.clone(), n.2.clone())).collect();
            sh.print.names = print_names.iter().filter(|n| n.0 == at).map(|n| (n.1.clone(), n.2.clone())).collect();
            for name in crate::save_loss::ORDER {
                if let Some(el) = doc.children.iter().find(|c| c.name == name) {
                    crate::save_loss::plain(el.clone()).to_xml(&mut sh.print.xml);
                }
            }
            if let Some(sv) = doc.all("sheetView").first() {
                sh.hide_gridlines = matches!(sv.attr("showGridLines"), Some("0" | "false"));
            }
            if let Some(sp) = doc.all("sheetProtection").first() {
                // Excel writes sheet="1" when protection is on; a bare element from some writers means on too.
                sh.protected = !matches!(sp.attr("sheet"), Some("0" | "false"));
            }
            // Shared formulas: the first cell holds the text (with si and ref), the others only si; their formula is the first one
            // moved by the distance between the cells.
            let mut masters: HashMap<String, (u32, u32, String)> = HashMap::new();
            // The array formulas whose cells can still come: first row and column, last row and column, and whether the size is fixed.
            let mut arrays: Vec<([u32; 4], bool)> = Vec::new();
            // Rows and cells may leave out their reference ("r"): then each follows the one before it.
            let rows = sheet_rows(&doc);
            for (r, row) in &rows {
                arrays.retain(|(a, _)| a[2] >= *r);
                let mut next_col = 0u32;
                for c in row.kids("c") {
                    let (r, col) = match c.attr("r") {
                        Some(a) => match parse_ref(a.trim()) {
                            Some(p) => p,
                            None => continue,
                        },
                        None => (*r, next_col),
                    };
                    next_col = col.saturating_add(1);
                    if r >= MAX_ROWS || col >= MAX_COLS {
                        continue;
                    }
                    let t = c.attr("t");
                    let v = c.child("v").map(|n| n.text.as_str()).unwrap_or("");
                    let fnode = c.child("f");
                    let mut f = fnode.map(|n| n.text.clone());
                    if let Some(n) = fnode.filter(|n| n.attr("t") == Some("shared")) {
                        if let Some(si) = n.attr("si") {
                            if !n.text.trim().is_empty() {
                                masters.insert(si.to_string(), (r, col, n.text.clone()));
                            } else if let Some((mr, mc, text)) = masters.get(si) {
                                f = Some(crate::refs::offset(text, r as i64 - *mr as i64, col as i64 - *mc as i64));
                            }
                        }
                    }
                    if let Some((fmt, custom)) = c.attr("s").and_then(|i| i.trim().parse::<usize>().ok()).and_then(|i| xfs.get(i)) {
                        sh.set_fmt(r, col, *fmt);
                        if let Some(text) = custom {
                            sh.num_fmt_text.insert((r, col), text.clone());
                        }
                    }
                    let array = fnode.filter(|n| n.attr("t") == Some("array")).map(|n| {
                        let (a, b) = n.attr("ref").map_or(("", ""), |a| a.split_once(':').unwrap_or((a, a)));
                        match (parse_ref(a), parse_ref(b)) {
                            (Some(a), Some(b)) if a == (r, col) && b.0 >= a.0 && b.1 >= a.1 => [a.0, a.1, b.0, b.1],
                            _ => [r, col, r, col],
                        }
                    });
                    if let Some(a) = array.filter(|a| a[0] != a[2] || a[1] != a[3]) {
                        arrays.push((a, c.attr("cm").is_none()));
                    }
                    // The other cells of an array have only their value; it comes from the formula again.
                    if let (true, Some((_, fixed))) = (f.is_none(), arrays.iter().find(|(a, _)| r >= a[0] && r <= a[2] && col >= a[1] && col <= a[3])) {
                        if !fixed {
                            continue;
                        }
                        let value = match t {
                            Some("s") => v.trim().parse::<usize>().ok().and_then(|i| shared.get(i)).map(|t| Value::Text(t.clone())),
                            Some("inlineStr") => Some(Value::Text(rich_text(c.child("is")))),
                            Some("str") => Some(Value::Text(v.to_string())),
                            Some("b") => Some(Value::Bool(v.trim() == "1")),
                            Some("e") => Some(Value::Error(v.trim().to_string())),
                            _ => parse_number(v).map(Value::Number),
                        };
                        if let Some(value) = value {
                            sh.saved_values.insert((r, col), value);
                        }
                        continue;
                    }
                    match f.as_deref() {
                        Some(f) if !f.trim().is_empty() => {
                            let text = format!("={}", formula_text::from_xlsx(f));
                            match array {
                                // cm: the formula spills by itself. Without it, the array has the size of the file.
                                Some(_) if c.attr("cm").is_some() => sh.set(r, col, &text),
                                Some([r1, c1, r2, c2]) => sh.set_array_formula(r, col, &text, r2 - r1 + 1, c2 - c1 + 1),
                                None => sh.set_plain_formula(r, col, &text),
                            }
                            // The value that the saving program calculated, for formulas this engine cannot calculate.
                            let saved = match t {
                                Some("str" | "inlineStr") => Some(Value::Text(if t == Some("str") { v.to_string() } else { rich_text(c.child("is")) })),
                                Some("b") => Some(Value::Bool(v.trim() == "1" || v.trim().eq_ignore_ascii_case("true"))),
                                Some("e") if !v.trim().is_empty() => Some(Value::Error(v.trim().to_string())),
                                _ => parse_number(v).map(Value::Number),
                            };
                            if let Some(saved) = saved {
                                sh.saved_values.insert((r, col), saved);
                            }
                        }
                        _ => match t {
                            Some("s") => {
                                if let Some(text) = v.trim().parse::<usize>().ok().and_then(|i| shared.get(i)) {
                                    // One long text in very many cells fills the memory. Excel has at most 32,767 letters in a cell.
                                    const LONGEST: usize = 32_767;
                                    texts += text.len();
                                    let text = if texts > MAX_TEXTS && text.len() > LONGEST { &text[..(0..=LONGEST).rev().find(|k| text.is_char_boundary(*k)).unwrap_or(0)] } else { text };
                                    sh.set_text(r, col, text);
                                }
                            }
                            Some("inlineStr") => sh.set_text(r, col, &rich_text(c.child("is"))),
                            Some("str") => sh.set_text(r, col, v),
                            Some("b") => sh.set(r, col, if v.trim() == "1" || v.trim().eq_ignore_ascii_case("true") { "TRUE" } else { "FALSE" }),
                            Some("d") => match crate::numfmt::date_serial(v.trim()) {
                                Some(n) => sh.set(r, col, &n.to_string()),
                                None => sh.set_text(r, col, v),
                            },
                            Some("e") => sh.set(r, col, v.trim()),
                            _ => match parse_number(v) {
                                Some(n) if n.is_finite() => sh.set(r, col, v.trim()),
                                _ => sh.set_text(r, col, v.trim()),
                            },
                        },
                    }
                }
            }
            if let Some(p) = doc.all("sheetFormatPr").first() {
                let size = |k: &str, most: f32| p.attr(k).and_then(|v| v.parse::<f32>().ok()).filter(|v| *v > 0.0 && *v <= most);
                sh.usual_col = size("defaultColWidth", 255.0);
                sh.usual_row = size("defaultRowHeight", 409.0).filter(|h| *h != 15.0);
            }
            // Columns (<cols><col min max width hidden outlineLevel>) and a frozen pane.
            for col in doc.all("col") {
                let (Some(a), Some(b)) = (col.attr("min").and_then(|v| v.parse::<u32>().ok()), col.attr("max").and_then(|v| v.parse::<u32>().ok())) else { continue };
                if a < 1 || b < a || b - a >= 16384 {
                    continue;
                }
                let hidden = matches!(col.attr("hidden"), Some("1" | "true"));
                let outline = col.attr("outlineLevel").and_then(|v| v.parse::<u8>().ok()).unwrap_or(0).min(7);
                // A width only counts as a custom width unless customWidth="0" says it is the default.
                let width = if matches!(col.attr("customWidth"), Some("0" | "false")) {
                    None
                } else {
                    col.attr("width").and_then(|v| v.parse::<f32>().ok())
                };
                for c in a..=b {
                    if let Some(w) = width {
                        sh.set_col_width(c - 1, Some(w));
                    }
                    if hidden {
                        sh.hidden_cols.insert(c - 1);
                    }
                    if outline > 0 {
                        sh.col_outline.insert(c - 1, outline);
                    }
                }
            }
            if let Some(p) = doc.all("pane").first().filter(|p| matches!(p.attr("state"), Some("frozen" | "frozenSplit"))) {
                sh.freeze_rows = p.attr("ySplit").and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.0) as u32;
                sh.freeze_cols = p.attr("xSplit").and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.0) as u32;
            }
            // Row properties: hidden, height (ht with customHeight), outline level. Hidden rows are
            // sorted into manual vs filter-hidden below, once the filter is known.
            let mut hidden_row_attrs: Vec<u32> = Vec::new();
            for (r, row) in &rows {
                let r = *r;
                if matches!(row.attr("hidden"), Some("1" | "true")) {
                    hidden_row_attrs.push(r);
                }
                if !matches!(row.attr("customHeight"), Some("0" | "false")) {
                    if let Some(ht) = row.attr("ht").and_then(|v| v.trim().parse::<f32>().ok()).filter(|h| h.is_finite() && *h > 0.0) {
                        sh.row_heights.insert(r, ht);
                    }
                }
                let outline = row.attr("outlineLevel").and_then(|v| v.parse::<u8>().ok()).unwrap_or(0).min(7);
                if outline > 0 {
                    sh.row_outline.insert(r, outline);
                }
            }
            // Merged cells (<mergeCells><mergeCell ref="B2:H2"/>).
            for m in doc.all("mergeCell") {
                if let Some((a, b)) = m.attr("ref").and_then(|r| r.split_once(':')).and_then(|(a, b)| Some((parse_ref(a)?, parse_ref(b)?))) {
                    let n = [a.0.min(b.0), a.1.min(b.1), a.0.max(b.0), a.1.max(b.1)];
                    if n[0] != n[2] || n[1] != n[3] {
                        sh.merges.push(n);
                    }
                }
            }
            // AutoFilter: its range, per column the values left shown, and colour filters (via dxfs).
            let mut filter_last: Option<u32> = None;
            if let Some(af) = doc.all("autoFilter").first() {
                if let Some((a, b)) = af.attr("ref").and_then(|r| r.split_once(':')).and_then(|(a, b)| Some((parse_ref(a)?, parse_ref(b)?))) {
                    filter_last = Some(a.0.max(b.0));
                    let mut f = crate::sheet::AutoFilter { row: a.0, c1: a.1.min(b.1), c2: a.1.max(b.1), cols: Vec::new(), color_cols: Vec::new() };
                    for fc in af.all("filterColumn") {
                        let Some(id) = fc.attr("colId").and_then(|v| v.parse::<u32>().ok()) else { continue };
                        if let Some(filters) = fc.all("filters").first().copied() {
                            let mut vals: Vec<String> = filters.all("filter").iter().filter_map(|v| v.attr("val").map(str::to_string)).collect();
                            if filters.attr("blank") == Some("1") {
                                vals.push(String::new());
                            }
                            f.cols.push((f.c1 + id, vals));
                        }
                        if let Some(cf) = fc.all("colorFilter").first().copied() {
                            if let Some((fill, color, _)) = cf.attr("dxfId").and_then(|d| d.parse::<usize>().ok()).and_then(|d| dxfs.get(d).copied()) {
                                // cellColor="0" filters by font colour; otherwise by cell fill.
                                if matches!(cf.attr("cellColor"), Some("0" | "false")) {
                                    f.color_cols.push((f.c1 + id, color, true));
                                } else {
                                    f.color_cols.push((f.c1 + id, fill, false));
                                }
                            }
                        }
                    }
                    sh.filter = Some(f);
                }
            }
            // A hidden row that the filter already hides is not a manually hidden row.
            for r in hidden_row_attrs {
                let filter_hides = match (&sh.filter, filter_last) {
                    (Some(f), Some(last)) if r > f.row && r <= last => {
                        !(f.cols.iter().all(|(c, allowed)| allowed.iter().any(|v| *v == sh.shown(r, *c)))
                            && f.color_cols.iter().all(|&(c, colour, font)| {
                                let fmt = sh.fmt_of(r, c);
                                (if font { fmt.color } else { fmt.fill }) == colour
                            }))
                    }
                    _ => false,
                };
                if !filter_hides {
                    sh.hidden_rows.insert(r);
                }
            }
            read_cond(&doc, &dxfs, &theme, &mut sh);
            read_validations(&doc, &mut sh);
            read_comments(&mut pkg, &target, &mut sh);
            read_sparklines(&doc, &theme, &mut sh);
            read_charts(&mut pkg, &target, &theme, &mut sh);
            read_pictures(&mut pkg, &target, &mut sh);
        }
        if date1904 {
            sh.from_1904_dates();
        }
        sh.keep_in_range();
        sheets.push(sh);
        paths.push(Some(target));
    }
    crate::sheet_parts::read(&mut |n| pkg.get(n), &wb, &rels, &paths, &mut sheets);
    if sheets.is_empty() {
        let mut sh = Sheet::named("Sheet1");
        sh.names = names;
        sheets.push(sh);
    }
    Ok(Workbook { sheets })
}

/// Legacy comments of a worksheet, found through its relationships (type …/comments).
fn read_comments(pkg: &mut Pkg, sheet_path: &str, sh: &mut Sheet) {
    // Relationship types are not kept by rels_of, so match on the target name as well as re-reading types.
    let (dir, file) = sheet_path.rsplit_once('/').unwrap_or(("", sheet_path));
    let Some(rels) = pkg.xml(&format!("{dir}/_rels/{file}.rels")) else { return };
    for rel in rels.all("Relationship") {
        let ty = rel.attr("Type").unwrap_or("");
        let Some(target) = rel.attr("Target") else { continue };
        if !ty.ends_with("/comments") && !target.contains("comments") {
            continue;
        }
        let path = resolve_path(dir, target);
        let Some(doc) = pkg.xml(&path) else { continue };
        for comment in doc.all("comment") {
            let Some((r, c)) = comment.attr("ref").and_then(parse_ref) else { continue };
            // The text runs; paragraphs in rich text are separate <r> runs, newlines ride inside <t>.
            let text: String = comment.all("t").iter().map(|t| t.text.as_str()).collect();
            if !text.is_empty() {
                sh.comments.insert((r, c), text);
            }
        }
    }
}

/// Sparklines from the worksheet extLst (x14:sparklineGroups).
fn read_sparklines(doc: &Node, theme: &[u32], sh: &mut Sheet) {
    for group in doc.all_local("sparklineGroup") {
        let kind = match group.attr_local("type") {
            Some("column") => 1,
            Some("stacked") => 2, // win/loss
            _ => 0,
        };
        let markers = matches!(group.attr_local("markers").or(group.attr_local("displayMarkers")), Some("1" | "true"));
        let color = group
            .children
            .iter()
            .find(|n| n.name.rsplit(':').next() == Some("colorSeries"))
            .map(|c| color_of(c, theme))
            .unwrap_or(0);
        for sp in group.all_local("sparkline") {
            let f = sp.all_local("f").first().map(|n| n.text.trim().to_string()).unwrap_or_default();
            let sq = sp.all_local("sqref").first().map(|n| n.text.trim().to_string()).unwrap_or_default();
            let src = f.rsplit('!').next().unwrap_or(&f);
            let (a, b) = match src.split_once(':') {
                Some((a, b)) => (parse_ref(a), parse_ref(b)),
                None => (parse_ref(src), parse_ref(src)),
            };
            let (Some(a), Some(b), Some((r, c))) = (a, b, parse_ref(sq.split_whitespace().next().unwrap_or(""))) else { continue };
            sh.sparklines.push(crate::sheet::Sparkline {
                r,
                c,
                kind,
                r1: a.0.min(b.0),
                c1: a.1.min(b.1),
                r2: a.0.max(b.0),
                c2: a.1.max(b.1),
                color,
                markers,
            });
        }
    }
}

/// The model's number-format code for a format, plus the custom text to keep when the code is 16.
/// Built-in ids that match a model code map to it; other built-in ids and other format strings are
/// preserved as custom text (their canonical Excel format string).
pub(crate) fn num_code(id: i32, code: Option<&str>) -> (u8, Option<String>) {
    if let Some(text) = code.map(str::trim).filter(|t| !t.is_empty()) {
        // A stored format string: an exact model format is that code, anything else is custom.
        for c in 1..=15u8 {
            // Our date (5) is the short date of Excel, which follows the computer; a date that the file spells out stays so.
            if c != 5 && crate::numfmt::code_text(c) == Some(text) {
                return (c, None);
            }
        }
        if text.eq_ignore_ascii_case("general") {
            return (0, None);
        }
        return (16, Some(text.to_string()));
    }
    let (code, canonical): (u8, Option<&str>) = match id {
        0 => (0, None),
        2 => (1, None),
        9 => (2, None),
        3 => (3, None),
        4 => (4, None),
        14 => (5, None),      // the short date: its form follows the computer
        15 => (16, Some("d-mmm-yy")),
        16 => (16, Some("d-mmm")),
        17 => (16, Some("mmm-yy")),
        21 => (16, Some("h:mm:ss")),
        13 => (10, None),     // # ??/??
        11 => (11, None),     // 0.00E+00
        49 => (12, None),     // @
        10 => (13, None),     // 0.00%
        44 => (14, None),     // accounting dollars
        1 => (16, Some("0")),
        12 => (16, Some("# ?/?")),
        18 => (16, Some("h:mm AM/PM")),
        19 => (16, Some("h:mm:ss AM/PM")),
        20 => (16, Some("h:mm")),
        22 => (16, Some("m/d/yy h:mm")),
        37 => (16, Some("#,##0_);(#,##0)")),
        38 => (16, Some("#,##0_);[Red](#,##0)")),
        39 => (16, Some("#,##0.00_);(#,##0.00)")),
        40 => (16, Some("#,##0.00_);[Red](#,##0.00)")),
        45 => (16, Some("mm:ss")),
        46 => (16, Some("[h]:mm:ss")),
        47 => (16, Some("mm:ss.0")),
        48 => (16, Some("##0.0E+0")),
        // Currency and accounting built-ins (US forms; the file stores no text for them).
        5 => (16, Some("$#,##0_);($#,##0)")),
        6 => (16, Some("$#,##0_);[Red]($#,##0)")),
        7 => (16, Some("$#,##0.00_);($#,##0.00)")),
        8 => (16, Some("$#,##0.00_);[Red]($#,##0.00)")),
        41 => (16, Some("_(* #,##0_);_(* (#,##0);_(* \"-\"_);_(@_)")),
        42 => (16, Some("_($* #,##0_);_($* (#,##0);_($* \"-\"_);_(@_)")),
        43 => (16, Some("_(* #,##0.00_);_(* (#,##0.00);_(* \"-\"??_);_(@_)")),
        // East Asian built-ins: their form depends on the language of the program that saved the file. A date in
        // year-month-day order is shown rather than a bare day number.
        27 | 30 | 31 | 36 | 50 | 52 | 57 => (16, Some("yyyy-mm-dd")),
        28 | 29 | 51 | 53 | 54 | 58 => (16, Some("mm-dd")),
        32 | 34 | 55 => (16, Some("h:mm")),
        33 | 35 | 56 => (16, Some("h:mm:ss")),
        59..=62 => (16, Some("#,##0.00")),
        67..=81 => (16, Some("yyyy-mm-dd")),
        _ => (0, None),
    };
    (code, canonical.map(str::to_string))
}

/// A format code without the parts that only OpenDocument has (quarter Q, week WW): Excel calls a file with them damaged.
fn excel_code(code: &str) -> String {
    let c: Vec<char> = code.chars().collect();
    let mut out = String::new();
    let (mut quoted, mut i) = (false, 0);
    while i < c.len() {
        match c[i] {
            '"' => quoted = !quoted,
            '\\' | '_' | '*' if !quoted => {
                out.push(c[i]);
                i += 1;
            }
            '[' if !quoted => {
                while i < c.len() && c[i] != ']' {
                    out.push(c[i]);
                    i += 1;
                }
            }
            x @ ('Q' | 'W') if !quoted => {
                let n = c[i..].iter().take_while(|y| **y == x).count();
                out.push_str(&format!("\"{}\"", x.to_string().repeat(n)));
                i += n;
                continue;
            }
            _ => {}
        }
        if let Some(x) = c.get(i) {
            out.push(*x);
        }
        i += 1;
    }
    out
}

/// A cell with a formula element and its value: `open` is the start tag without its ">".
fn valued(open: &str, f: &str, v: &Value) -> String {
    match v {
        Value::Number(n) if n.is_finite() => format!("{open}>{f}<v>{n}</v></c>"),
        Value::Number(_) => format!("{open} t=\"e\">{f}<v>#NUM!</v></c>"),
        Value::Bool(b) => format!("{open} t=\"b\">{f}<v>{}</v></c>", u8::from(*b)),
        Value::Error(e) => format!("{open} t=\"e\">{f}<v>{}</v></c>", esc(e)),
        Value::Text(v) => format!("{open} t=\"str\">{f}<v>{}</v></c>", esc(v)),
    }
}

/// The part that says which formulas spill by themselves (cells with cm="1"), as Excel 365 writes it.
const METADATA: &str = "<metadata xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\" xmlns:xda=\"http://schemas.microsoft.com/office/spreadsheetml/2017/dynamicarray\">\
<metadataTypes count=\"1\"><metadataType name=\"XLDAPR\" minSupportedVersion=\"120000\" copy=\"1\" pasteAll=\"1\" pasteValues=\"1\" merge=\"1\" splitFirst=\"1\" rowColShift=\"1\" clearFormats=\"1\" clearComments=\"1\" assign=\"1\" coerce=\"1\" cellMeta=\"1\"/></metadataTypes>\
<futureMetadata name=\"XLDAPR\" count=\"1\"><bk><extLst><ext uri=\"{bdbb8cdc-fa1e-496e-a857-3c3f30c029c3}\"><xda:dynamicArrayProperties fDynamic=\"1\" fCollapsed=\"0\"/></ext></extLst></bk></futureMetadata>\
<cellMetadata count=\"1\"><bk><rc t=\"1\" v=\"0\"/></bk></cellMetadata></metadata>";

/// A custom number format that shows a date: a y or d (or an m next to them) outside quoted text, escapes and [..] sections.
#[allow(dead_code)]
fn is_date_code(code: &str) -> bool {
    let mut plain = String::new();
    let (mut quoted, mut bracket, mut esc) = (false, false, false);
    for ch in code.chars() {
        if esc { esc = false; continue; }
        match ch {
            '\\' => esc = true,
            '"' => quoted = !quoted,
            '[' if !quoted => bracket = true,
            ']' if !quoted => bracket = false,
            _ if !quoted && !bracket => plain.push(ch.to_ascii_lowercase()),
            _ => {}
        }
    }
    plain.contains('y') || plain.contains('d')
}

/// Excel border style name for a model style (1 thin, 2 medium, 3 thick, 4 double, 5 dashed, 6 dotted, 7 hair).
fn border_style_name(style: u8) -> Option<&'static str> {
    Some(match style {
        1 => "thin",
        2 => "medium",
        3 => "thick",
        4 => "double",
        5 => "dashed",
        6 => "dotted",
        7 => "hair",
        _ => return None,
    })
}

fn border_style_of(name: Option<&str>) -> u8 {
    match name {
        Some("thin") => 1,
        Some("medium" | "mediumDashed" | "mediumDashDot" | "mediumDashDotDot" | "slantDashDot") => {
            if name == Some("medium") { 2 } else { 5 }
        }
        Some("thick") => 3,
        Some("double") => 4,
        Some("dashed" | "dashDot" | "dashDotDot") => 5,
        Some("dotted") => 6,
        Some("hair") => 7,
        _ => 0,
    }
}

/// The theme's colour scheme as ARGB, in the order cell styles index it: lt1, dk1, lt2, dk2, accent1..6, hlink, folHlink (the file
/// stores dk1 before lt1 and dk2 before lt2).
fn theme_colors(theme: &Node) -> Vec<u32> {
    let Some(scheme) = theme.all_local("clrScheme").first().copied() else { return Vec::new() };
    let mut v: Vec<u32> = scheme
        .children
        .iter()
        .map(|c| {
            c.children
                .iter()
                .find_map(|k| match k.name.rsplit(':').next() {
                    Some("srgbClr") => k.attr("val"),
                    Some("sysClr") => k.attr("lastClr"),
                    _ => None,
                })
                .and_then(|h| u32::from_str_radix(h, 16).ok())
                .map_or(0, |x| x | 0xFF00_0000)
        })
        .collect();
    if v.len() >= 4 {
        v.swap(0, 1);
        v.swap(2, 3);
    }
    v
}

/// An ARGB colour from a <fgColor>/<color> element: rgb, or a theme colour with an optional tint (-1 darker .. 1 lighter). 0 = none.
fn color_of(c: &Node, theme: &[u32]) -> u32 {
    let base = if let Some(rgb) = c.attr("rgb") {
        // Excel ignores the alpha byte of an ARGB colour: "0015140F" (written by some tools) is the opaque near-black, not
        // a clear colour. So every rgb colour is read as opaque.
        u32::from_str_radix(rgb, 16).map(|v| v | 0xFF00_0000).unwrap_or(0)
    } else if let Some(i) = c.attr("theme").and_then(|t| t.parse::<usize>().ok()) {
        theme.get(i).copied().unwrap_or(0)
    } else if let Some(i) = c.attr("indexed").and_then(|t| t.parse::<usize>().ok()) {
        crate::xls_look::indexed(i)
    } else {
        0
    };
    match c.attr("tint").and_then(|t| t.parse::<f64>().ok()) {
        Some(t) if base != 0 && t != 0.0 => tinted(base, t),
        _ => base,
    }
}

/// Excel's tint: moves the HSL lightness toward black (t < 0) or white (t > 0).
fn tinted(argb: u32, t: f64) -> u32 {
    let ch = |s: u32| f64::from((argb >> s) & 0xFF) / 255.0;
    let (r, g, b) = (ch(16), ch(8), ch(0));
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let mut l = (max + min) / 2.0;
    let d = max - min;
    let s = if d == 0.0 { 0.0 } else { d / (1.0 - (2.0 * l - 1.0).abs()) };
    let h = if d == 0.0 {
        0.0
    } else if max == r {
        60.0 * (((g - b) / d).rem_euclid(6.0))
    } else if max == g {
        60.0 * ((b - r) / d + 2.0)
    } else {
        60.0 * ((r - g) / d + 4.0)
    };
    l = if t < 0.0 { l * (1.0 + t) } else { l * (1.0 - t) + t };
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c * (1.0 - ((h / 60.0).rem_euclid(2.0) - 1.0).abs());
    let m = l - c / 2.0;
    let (r1, g1, b1) = match (h / 60.0) as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let to = |v: f64| (((v + m) * 255.0).round().clamp(0.0, 255.0)) as u32;
    (argb & 0xFF00_0000) | (to(r1) << 16) | (to(g1) << 8) | to(b1)
}

/// Differential formats (<dxfs>), used by conditional formats: (fill, text colour, bold).
fn read_dxfs(pkg: &mut Pkg) -> Vec<(u32, u32, bool)> {
    let Some(root) = pkg.xml("xl/styles.xml") else { return Vec::new() };
    let theme = pkg.xml("xl/theme/theme1.xml").map(|t| theme_colors(&t)).unwrap_or_default();
    let Some(dx) = root.all("dxfs").first().copied() else { return Vec::new() };
    dx.kids("dxf")
        .map(|d| {
            // In a dxf the solid fill's colour is bgColor (Excel), though some writers use fgColor.
            let pf = d.child("fill").and_then(|f| f.child("patternFill"));
            let fill = pf.and_then(|p| p.child("bgColor").or(p.child("fgColor"))).map(|c| color_of(c, &theme)).unwrap_or(0);
            let font = d.child("font");
            let color = font.and_then(|f| f.child("color")).map(|c| color_of(c, &theme)).unwrap_or(0);
            let bold = font.and_then(|f| f.child("b")).is_some_and(|b| !matches!(b.attr("val"), Some("0") | Some("false")));
            (fill, color, bold)
        })
        .collect()
}

/// A rule operand from a cfRule formula: a number or a quoted string become the constant; other expressions are kept with a leading '='.
fn cond_operand(f: &str) -> String {
    let f = f.trim();
    if let Some(q) = f.strip_prefix('"').and_then(|q| q.strip_suffix('"')) {
        q.replace("\"\"", "\"")
    } else if f.parse::<f64>().is_ok() {
        f.to_string()
    } else {
        format!("={}", formula_text::from_xlsx(f))
    }
}

/// The formula text for a rule operand (the reverse of `cond_operand`).
fn cond_formula(v: &str) -> String {
    if let Some(e) = v.strip_prefix('=') {
        formula_text::to_xlsx(e)
    } else if v.trim().parse::<f64>().is_ok() {
        v.trim().to_string()
    } else {
        format!("\"{}\"", v.replace('"', "\"\""))
    }
}

/// Conditional formats of a worksheet, in priority order: cellIs / containsText / blanks rules,
/// data bars, colour scales, icon sets and top/bottom/average rules.
fn read_cond(doc: &Node, dxfs: &[(u32, u32, bool)], theme: &[u32], sh: &mut Sheet) {
    let mut found: Vec<(i64, crate::sheet::CondRule)> = Vec::new();
    // A cfvo value: blank for automatic min/max, otherwise its val.
    let cfvo = |n: Option<&Node>| -> String {
        match n {
            Some(n) if matches!(n.attr("type"), Some("num" | "percent" | "percentile" | "formula")) => n.attr("val").unwrap_or("").to_string(),
            _ => String::new(),
        }
    };
    for cf in doc.all("conditionalFormatting") {
        let Some(sq) = cf.attr("sqref") else { continue };
        for rule in cf.kids("cfRule") {
            let fs: Vec<String> = rule.kids("formula").map(|f| cond_operand(&f.text)).collect();
            let (fill, color, bold) = rule.attr("dxfId").and_then(|d| d.parse::<usize>().ok()).and_then(|d| dxfs.get(d).copied()).unwrap_or((0, 0, false));
            let mut base = crate::sheet::CondRule { fill, color, bold, ..Default::default() };
            match rule.attr("type") {
                Some("cellIs") => {
                    base.op = match rule.attr("operator") {
                        Some("greaterThan") => 0,
                        Some("lessThan") => 1,
                        Some("greaterThanOrEqual") => 2,
                        Some("lessThanOrEqual") => 3,
                        Some("equal") => 4,
                        Some("notEqual") => 5,
                        Some("between") => 6,
                        Some("notBetween") => 7,
                        _ => continue,
                    };
                    base.v1 = fs.first().cloned().unwrap_or_default();
                    base.v2 = fs.get(1).cloned().unwrap_or_default();
                }
                Some("containsText") => {
                    base.op = 8;
                    base.v1 = rule.attr("text").unwrap_or("").to_string();
                }
                Some("containsBlanks") => base.op = 9,
                // LibreOffice saves the blank rules as formulas: LEN(TRIM(A10))=0 / >0.
                Some("expression") if fs.len() == 1 && fs[0].starts_with("=LEN(TRIM(") && fs[0].ends_with("))=0") => base.op = 9,
                Some("expression") if fs.len() == 1 && fs[0].starts_with("=LEN(TRIM(") && fs[0].ends_with("))>0") => base.op = 10,
                Some("expression") if fs.len() == 1 => {
                    base.kind = 5;
                    base.v1 = fs[0].clone();
                }
                Some("notContainsBlanks") => base.op = 10,
                Some("dataBar") => {
                    let Some(bar) = rule.child("dataBar") else { continue };
                    let cfvos: Vec<&Node> = bar.kids("cfvo").collect();
                    base.kind = 1;
                    base.v1 = cfvo(cfvos.first().copied());
                    base.v2 = cfvo(cfvos.get(1).copied());
                    base.fill = bar.child("color").map(|c| color_of(c, theme)).unwrap_or(0);
                    base.color = 0;
                    base.bold = false;
                }
                Some("colorScale") => {
                    let Some(scale) = rule.child("colorScale") else { continue };
                    let cfvos: Vec<&Node> = scale.kids("cfvo").collect();
                    let colors: Vec<u32> = scale.kids("color").map(|c| color_of(c, theme)).collect();
                    if colors.len() < 2 {
                        continue;
                    }
                    base.kind = 2;
                    base.fill = colors[0];
                    base.color = 0;
                    base.bold = false;
                    if colors.len() >= 3 {
                        base.color2 = colors[1];
                        base.color3 = colors[2];
                        // The middle cfvo is a percentile (50 by default) in the model.
                        base.v1 = cfvos.get(1).and_then(|n| n.attr("val")).unwrap_or("50").to_string();
                    } else {
                        base.color3 = colors[1];
                    }
                }
                Some("iconSet") => {
                    let Some(set) = rule.child("iconSet") else { continue };
                    base.kind = 3;
                    base.fill = 0;
                    base.color = 0;
                    base.bold = false;
                    base.op = match set.attr("iconSet").unwrap_or("3Arrows") {
                        n if n.contains("Flag") => 2,
                        n if n.contains("Arrow") => 0,
                        _ => 1, // traffic lights, symbols, signs, … are the model's circles
                    };
                    // cfvos hold one threshold per icon, the first usually 0; the model keeps the rest,
                    // blank for the equal-bucket defaults.
                    let vals: Vec<String> = set.kids("cfvo").map(|n| n.attr("val").unwrap_or("0").to_string()).collect();
                    let rest: Vec<&str> = vals.iter().skip(1).map(String::as_str).collect();
                    let is_default = rest == ["33", "67"] || rest == ["25", "50", "75"] || rest == ["20", "40", "60", "80"];
                    base.v1 = if is_default { String::new() } else { rest.join(",") };
                }
                Some("top10") => {
                    base.kind = 4;
                    base.op = if matches!(rule.attr("bottom"), Some("1" | "true")) { 1 } else { 0 };
                    base.v1 = rule.attr("rank").unwrap_or("10").to_string();
                    base.v2 = if matches!(rule.attr("percent"), Some("1" | "true")) { "%".to_string() } else { String::new() };
                }
                Some("aboveAverage") => {
                    base.kind = 4;
                    base.op = if matches!(rule.attr("aboveAverage"), Some("0" | "false")) { 3 } else { 2 };
                }
                _ => continue,
            }
            let prio = rule.attr("priority").and_then(|p| p.parse().ok()).unwrap_or(i64::MAX);
            for part in sq.split_whitespace() {
                let (a, b) = match part.split_once(':') {
                    Some((a, b)) => (parse_ref(a), parse_ref(b)),
                    None => (parse_ref(part), parse_ref(part)),
                };
                let (Some(a), Some(b)) = (a, b) else { continue };
                found.push((prio, crate::sheet::CondRule { r1: a.0.min(b.0), c1: a.1.min(b.1), r2: a.0.max(b.0), c2: a.1.max(b.1), ..base.clone() }));
            }
        }
    }
    found.sort_by_key(|f| f.0);
    sh.cond = found.into_iter().map(|f| f.1).collect();
}

/// Splits a list validation's quoted formula ("Yes,No,\"A, B\"") into its items.
fn list_items(f: &str) -> Vec<String> {
    f.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect()
}

/// Data validations of a worksheet (list, whole, decimal, textLength); other kinds (date, time, custom) are not kept.
fn read_validations(doc: &Node, sh: &mut Sheet) {
    for dv in doc.all("dataValidation") {
        let kind = match dv.attr("type") {
            Some("list") => 0,
            Some("whole") => 1,
            Some("decimal") => 2,
            Some("textLength") => 3,
            _ => continue,
        };
        let f1 = dv.child("formula1").map(|f| f.text.trim().to_string()).unwrap_or_default();
        let f2 = dv.child("formula2").map(|f| f.text.trim().to_string()).unwrap_or_default();
        let (mut v1, mut items) = (String::new(), Vec::new());
        if kind == 0 {
            match f1.strip_prefix('"').and_then(|q| q.strip_suffix('"')) {
                Some(q) => items = list_items(q),
                None => v1 = format!("={}", formula_text::from_xlsx(&f1)),
            }
        } else {
            v1 = cond_operand(&f1);
        }
        let op = match dv.attr("operator").unwrap_or("between") {
            "greaterThan" => 0,
            "lessThan" => 1,
            "greaterThanOrEqual" => 2,
            "lessThanOrEqual" => 3,
            "equal" => 4,
            "notEqual" => 5,
            "notBetween" => 7,
            _ => 6,
        };
        let base = crate::sheet::Validation {
            kind,
            op: if kind == 0 { 0 } else { op },
            v1,
            v2: if kind != 0 && op >= 6 { cond_operand(&f2) } else { String::new() },
            items,
            allow_blank: matches!(dv.attr("allowBlank"), Some("1") | Some("true")),
            error_title: dv.attr("errorTitle").unwrap_or("").to_string(),
            error: dv.attr("error").unwrap_or("").to_string(),
            ..Default::default()
        };
        for part in dv.attr("sqref").unwrap_or("").split_whitespace() {
            let (a, b) = match part.split_once(':') {
                Some((a, b)) => (parse_ref(a), parse_ref(b)),
                None => (parse_ref(part), parse_ref(part)),
            };
            let (Some(a), Some(b)) = (a, b) else { continue };
            sh.validations.push(crate::sheet::Validation { r1: a.0.min(b.0), c1: a.1.min(b.1), r2: a.0.max(b.0), c2: a.1.max(b.1), ..base.clone() });
        }
    }
}

/// cellXfs index -> (appearance, custom number-format text when the format code is 16).
fn read_styles(pkg: &mut Pkg) -> Vec<(CellFmt, Option<String>)> {
    let Some(root) = pkg.xml("xl/styles.xml") else { return Vec::new() };
    let codes: HashMap<i32, String> =
        root.all("numFmt").iter().filter_map(|n| Some((n.attr("numFmtId")?.parse().ok()?, n.attr("formatCode")?.to_string()))).collect();
    let theme = pkg.xml("xl/theme/theme1.xml").map(|t| theme_colors(&t)).unwrap_or_default();
    // A workbook can have its own colours for the colour numbers.
    let own: Vec<u32> = root
        .all("indexedColors")
        .first()
        .map(|l| l.kids("rgbColor").map(|c| c.attr("rgb").and_then(|v| u32::from_str_radix(v, 16).ok()).map_or(0, |v| v | 0xFF00_0000)).collect())
        .unwrap_or_default();
    let color_of = |c: &Node, theme: &[u32]| match c.attr("indexed").and_then(|i| own.get(i.parse::<usize>().ok()?)) {
        Some(v) if c.attr("rgb").is_none() && c.attr("theme").is_none() => *v,
        _ => color_of(c, theme),
    };
    // (bold, italic, underline, colour, size in half points); a b/i/u element with val="0" or "false" turns it off.
    let on = |n: Option<&Node>| n.is_some_and(|e| !matches!(e.attr("val"), Some("0") | Some("false") | Some("none")));
    let half = |n: &Node| -> u16 {
        n.child("sz").and_then(|s| s.attr("val")).and_then(|v| v.parse::<f32>().ok()).map_or(0, |v| (v * 2.0).round().clamp(2.0, 818.0) as u16)
    };
    let fonts: Vec<(bool, bool, bool, u32, u16)> = root
        .all("fonts")
        .first()
        .map(|f| {
            f.kids("font")
                .map(|n| (on(n.child("b")), on(n.child("i")), on(n.child("u")), n.child("color").map(|c| color_of(c, &theme)).unwrap_or(0), half(n)))
                .collect()
        })
        .unwrap_or_default();
    let fills: Vec<u32> = root
        .all("fills")
        .first()
        .map(|f| {
            f.kids("fill")
                .map(|n| {
                    let p = n.child("patternFill");
                    let color = |name: &str| p.and_then(|p| p.child(name)).map_or(0, |c| color_of(c, &theme));
                    let kind = crate::xls_look::pattern_kind(p.and_then(|p| p.attr("patternType")).unwrap_or("none"));
                    match n.child("gradientFill") {
                        // A gradient shows as the colour in its middle.
                        Some(g) => {
                            let stops: Vec<u32> = g.kids("stop").filter_map(|s| s.child("color")).map(|c| color_of(c, &theme)).collect();
                            match (stops.first(), stops.last()) {
                                (Some(a), Some(b)) => crate::xls_look::blend(2, *a, *b),
                                _ => 0,
                            }
                        }
                        None => crate::xls_look::blend(kind, color("fgColor"), color("bgColor")),
                    }
                })
                .collect()
        })
        .unwrap_or_default();
    let borders: Vec<[Border; 4]> = root
        .all("borders")
        .first()
        .map(|bs| {
            bs.kids("border")
                .map(|b| {
                    let side = |name: &str| -> Border {
                        let Some(el) = b.child(name) else { return Border::default() };
                        let style = border_style_of(el.attr("style"));
                        if style == 0 {
                            return Border::default();
                        }
                        Border { style, color: el.child("color").map(|c| color_of(c, &theme)).unwrap_or(0) }
                    };
                    [side("left"), side("right"), side("top"), side("bottom")]
                })
                .collect()
        })
        .unwrap_or_default();
    let Some(xfs) = root.all("cellXfs").first().copied() else { return Vec::new() };
    xfs.kids("xf")
        .map(|xf| {
            let font = fonts.get(xf.attr("fontId").and_then(|v| v.parse().ok()).unwrap_or(0usize)).copied().unwrap_or((false, false, false, 0, 0));
            // The default font's colour (usually theme text, i.e. black) is not a direct colour; nor is its size.
            let base = fonts.first().map(|f| f.3).unwrap_or(0);
            let base_size = fonts.first().map(|f| f.4).unwrap_or(0);
            let id: i32 = xf.attr("numFmtId").and_then(|v| v.parse().ok()).unwrap_or(0);
            let (num, custom) = num_code(id, codes.get(&id).map(String::as_str));
            let al = xf.child("alignment");
            let rotation = match al.and_then(|a| a.attr("textRotation")).and_then(|v| v.parse::<i32>().ok()) {
                Some(255) => 255,
                Some(v) if (0..=90).contains(&v) => v as i16,
                Some(v) if (91..=180).contains(&v) => (90 - v) as i16, // 135 means -45 degrees
                _ => 0,
            };
            let fmt = CellFmt {
                bold: font.0,
                italic: font.1,
                align: match al.and_then(|a| a.attr("horizontal")) {
                    Some("left") => 1,
                    Some("center" | "centerContinuous") => 2,
                    Some("right") => 3,
                    _ => 0,
                },
                num,
                fill: fills.get(xf.attr("fillId").and_then(|v| v.parse().ok()).unwrap_or(0usize)).copied().unwrap_or(0),
                underline: font.2,
                color: if font.3 == base { 0 } else { font.3 },
                valign: match al.and_then(|a| a.attr("vertical")) {
                    Some("top") => 1,
                    Some("center") => 2,
                    Some("bottom") => 3,
                    _ => 0,
                },
                wrap: matches!(al.and_then(|a| a.attr("wrapText")), Some("1" | "true")),
                shrink: matches!(al.and_then(|a| a.attr("shrinkToFit")), Some("1" | "true")),
                rotation,
                unlocked: matches!(xf.child("protection").and_then(|p| p.attr("locked")), Some("0" | "false")),
                border: borders.get(xf.attr("borderId").and_then(|v| v.parse().ok()).unwrap_or(0usize)).copied().unwrap_or_default(),
                size: if font.4 == base_size { 0 } else { font.4 },
            };
            (fmt, custom)
        })
        .collect()
}

pub(crate) fn resolve_path(dir: &str, target: &str) -> String {
    if let Some(t) = target.strip_prefix('/') {
        return t.to_string();
    }
    let mut parts: Vec<&str> = dir.split('/').filter(|p| !p.is_empty()).collect();
    for p in target.split('/') {
        match p {
            ".." => {
                parts.pop();
            }
            "." => {}
            p => parts.push(p),
        }
    }
    parts.join("/")
}

fn rels_of(pkg: &mut Pkg, part: &str) -> HashMap<String, String> {
    let (dir, file) = part.rsplit_once('/').unwrap_or(("", part));
    pkg.xml(&format!("{dir}/_rels/{file}.rels"))
        .map(|r| r.all("Relationship").iter().filter_map(|n| Some((n.attr("Id")?.to_string(), resolve_path(dir, n.attr("Target")?)))).collect())
        .unwrap_or_default()
}

/// Reads the charts of a sheet's drawing, with their places. A chart that has no [`ChartSpec`] is kept as it is.
/// Element names are matched without their namespace prefix, because some writers (for example openpyxl) use a default namespace.
fn read_charts(pkg: &mut Pkg, sheet_path: &str, theme: &[u32], sh: &mut Sheet) {
    let Some(sheet_xml) = pkg.xml(sheet_path) else { return };
    let Some(draw_id) = sheet_xml.all_local("drawing").first().and_then(|d| d.attr_local("id")).map(str::to_string) else { return };
    let Some(draw_path) = rels_of(pkg, sheet_path).get(&draw_id).cloned() else { return };
    let Some(drawing) = pkg.xml(&draw_path) else { return };
    let drels = rels_of(pkg, &draw_path);
    for anchor in &drawing.children {
        for ch in anchor.all_local("chart") {
            let Some(path) = ch.attr_local("id").and_then(|id| drels.get(id)) else { continue };
            let Some(place) = anchor_place(anchor, None, sh) else { continue };
            let (Some(xml), Some(bytes)) = (pkg.xml(path), pkg.get(path)) else { continue };
            match crate::charts::read(&bytes, &xml, &sh.name, theme, place) {
                Some(Ok(c)) => sh.charts.push(c),
                Some(Err(k)) => sh.kept_charts.push(k),
                None => {}
            }
        }
    }
}

/// Column width in EMU (Excel's default column is 8.43 characters, about 64 px).
pub(crate) fn col_emu(sh: &Sheet, c: u32) -> i64 {
    let chars = sh.col_width(c).or(sh.usual_col).unwrap_or(8.43);
    ((chars * 7.0 + 5.0).round() as i64) * 9525
}

/// Row height in EMU (the default row is 15 pt).
pub(crate) fn row_emu(sh: &Sheet, r: u32) -> i64 {
    (sh.row_heights.get(&r).copied().or(sh.usual_row).unwrap_or(15.0) * 12700.0) as i64
}

/// (col, colOff, row, rowOff) of an anchor's `from` or `to` element.
fn anchor_cell(n: &Node) -> (u32, i64, u32, i64) {
    let num = |tag: &str| n.all_local(tag).first().map(|v| v.text.trim().to_string()).unwrap_or_default();
    (num("col").parse().unwrap_or(0), num("colOff").parse().unwrap_or(0), num("row").parse().unwrap_or(0), num("rowOff").parse().unwrap_or(0))
}

/// The cell at a distance from the corner of the sheet, and the rest: (column, dx, row, dy).
pub(crate) fn walk_to(sh: &Sheet, x: i64, y: i64) -> (u32, i64, u32, i64) {
    let (mut c, mut rx) = (0u32, x);
    while c < 16384 && rx >= col_emu(sh, c) {
        rx -= col_emu(sh, c);
        c += 1;
    }
    let (mut r, mut ry) = (0u32, y);
    while r < 1_048_576 && ry >= row_emu(sh, r) {
        ry -= row_emu(sh, r);
        r += 1;
    }
    (c, rx, r, ry)
}

/// Where an anchor puts its object. `xfrm`: the size that the object itself has.
fn anchor_place(anchor: &Node, xfrm: Option<&Node>, sh: &Sheet) -> Option<Place> {
    let local = |n: &Node| n.name.rsplit(':').next().unwrap_or("").to_string();
    let kind = local(anchor);
    if !matches!(kind.as_str(), "oneCellAnchor" | "twoCellAnchor" | "absoluteAnchor") {
        return None;
    }
    let ext_node = anchor.children.iter().find(|c| local(c) == "ext");
    let size = |n: Option<&Node>| n.map(|e| (e.attr("cx").and_then(|v| v.parse().ok()).unwrap_or(0i64), e.attr("cy").and_then(|v| v.parse().ok()).unwrap_or(0i64)));
    let xfrm = size(xfrm).filter(|s| s.0 > 0 && s.1 > 0);
    let from = anchor.children.iter().find(|c| local(c) == "from").map(anchor_cell);
    let (col, dx, row, dy) = match (kind.as_str(), from) {
        ("absoluteAnchor", _) | (_, None) => {
            let pos = anchor.children.iter().find(|c| local(c) == "pos");
            let x: i64 = pos.and_then(|p| p.attr("x")).and_then(|v| v.parse().ok()).unwrap_or(0);
            let y: i64 = pos.and_then(|p| p.attr("y")).and_then(|v| v.parse().ok()).unwrap_or(0);
            walk_to(sh, x, y)
        }
        (_, Some(f)) => f,
    };
    let (cx, cy) = match kind.as_str() {
        "twoCellAnchor" => {
            let to = anchor.children.iter().find(|c| local(c) == "to").map(anchor_cell);
            match (to, xfrm) {
                (Some((c2, dx2, r2, dy2)), _) if c2 >= col && r2 >= row => {
                    let w: i64 = (col..c2.min(16_384)).map(|c| col_emu(sh, c)).sum::<i64>() - dx + dx2;
                    let h: i64 = (row..r2.min(1_048_576)).map(|r| row_emu(sh, r)).sum::<i64>() - dy + dy2;
                    (w.max(1), h.max(1))
                }
                (_, Some(x)) => x,
                _ => return None,
            }
        }
        _ => match size(ext_node).filter(|s| s.0 > 0 && s.1 > 0).or(xfrm) {
            Some(s) => s,
            None => return None,
        },
    };
    Some(Place { row, col, dx, dy, cx, cy })
}

/// Reads the pictures of a sheet's drawing (one-cell, two-cell and absolute anchors). Charts are read by `read_charts`.
fn read_pictures(pkg: &mut Pkg, sheet_path: &str, sh: &mut Sheet) {
    let Some(sheet_xml) = pkg.xml(sheet_path) else { return };
    let Some(draw_id) = sheet_xml.all_local("drawing").first().and_then(|d| d.attr_local("id")).map(str::to_string) else { return };
    let Some(draw_path) = rels_of(pkg, sheet_path).get(&draw_id).cloned() else { return };
    let Some(drawing) = pkg.xml(&draw_path) else { return };
    let drels = rels_of(pkg, &draw_path);
    let local = |n: &Node| n.name.rsplit(':').next().unwrap_or("").to_string();
    for anchor in &drawing.children {
        let Some(pic) = anchor.children.iter().find(|c| local(c) == "pic") else { continue };
        let Some(path) = pic.all_local("blip").first().and_then(|b| b.attr_local("embed")).and_then(|id| drels.get(id)).cloned() else { continue };
        let Some(data) = pkg.get(&path) else { continue };
        let ext = path.rsplit('.').next().unwrap_or("png").to_ascii_lowercase();
        let xfrm = pic.all_local("xfrm").first().and_then(|x| x.all_local("ext").first().copied()).cloned();
        let Some(p) = anchor_place(anchor, xfrm.as_ref(), sh) else { continue };
        sh.pictures.push(SheetPic { row: p.row, col: p.col, dx: p.dx, dy: p.dy, cx: p.cx, cy: p.cy, data, ext });
    }
}

// ------------------------------------------------------------------ writing

const HDR: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>";
const NS_MAIN: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const NS_R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const NS_PKG_REL: &str = "http://schemas.openxmlformats.org/package/2006/relationships";

/// The font of a cell format: bold, italic, underline and colour.
/// Half points as Excel's size text: 40 is "20", 21 is "10.5".
fn kt_half(z: u16) -> String {
    if z % 2 == 0 { (z / 2).to_string() } else { format!("{}.5", z / 2) }
}

fn font_key(f: &CellFmt) -> (bool, bool, bool, u32, u16) {
    (f.bold, f.italic, f.underline, f.color, f.size)
}

/// A cell format plus its custom number-format text (when the code is 16): the key of a cellXfs entry.
type XfKey = (CellFmt, Option<String>);

fn styles_xml(xfs: &[XfKey], fills: &[u32], dxfs: &[(u32, u32, bool)], parts: &crate::sheet_parts::Out) -> String {
    let mut fonts: Vec<(bool, bool, bool, u32, u16)> = vec![(false, false, false, 0, 0)];
    for (f, _) in xfs {
        if !fonts.contains(&font_key(f)) {
            fonts.push(font_key(f));
        }
    }
    // Custom number formats (codes 6, 7, 9, 15 and 16) get numFmts entries from 164 up.
    let custom_text = |f: &CellFmt, custom: &Option<String>| -> Option<String> {
        match f.num {
            6..=9 | 15 => crate::numfmt::code_text(f.num).map(str::to_string),
            16 => Some(custom.as_deref().map_or_else(|| "General".to_string(), excel_code)),
            _ => None,
        }
    };
    let mut num_fmts: Vec<String> = Vec::new();
    for (f, custom) in xfs {
        if let Some(t) = custom_text(f, custom) {
            if !num_fmts.contains(&t) {
                num_fmts.push(t);
            }
        }
    }
    let mut borders: Vec<[Border; 4]> = vec![[Border::default(); 4]];
    for (f, _) in xfs {
        if !borders.contains(&f.border) {
            borders.push(f.border);
        }
    }
    let mut s = format!("<styleSheet xmlns=\"{NS_MAIN}\">");
    if !num_fmts.is_empty() {
        s += &format!("<numFmts count=\"{}\">", num_fmts.len());
        for (i, t) in num_fmts.iter().enumerate() {
            s += &format!("<numFmt numFmtId=\"{}\" formatCode=\"{}\"/>", 164 + i, esc(t));
        }
        s += "</numFmts>";
    }
    s += &format!("<fonts count=\"{}\">", fonts.len());
    for (b, i, u, c, z) in &fonts {
        s += &format!(
            "<font>{}{}{}<sz val=\"{}\"/>{}<name val=\"Calibri\"/></font>",
            if *b { "<b/>" } else { "" },
            if *i { "<i/>" } else { "" },
            if *u { "<u/>" } else { "" },
            if *z == 0 { "11".to_string() } else { kt_half(*z) },
            if *c != 0 { format!("<color rgb=\"{c:08X}\"/>") } else { String::new() }
        );
    }
    s += &format!("</fonts><fills count=\"{}\"><fill><patternFill patternType=\"none\"/></fill><fill><patternFill patternType=\"gray125\"/></fill>", 2 + fills.len());
    for c in fills {
        s += &format!("<fill><patternFill patternType=\"solid\"><fgColor rgb=\"{c:08X}\"/><bgColor indexed=\"64\"/></patternFill></fill>");
    }
    s += &format!("</fills><borders count=\"{}\">", borders.len());
    for border in &borders {
        s += "<border>";
        for (side, b) in ["left", "right", "top", "bottom"].iter().zip(border.iter()) {
            match border_style_name(b.style) {
                Some(style) => {
                    s += &format!("<{side} style=\"{style}\">");
                    if b.color != 0 {
                        s += &format!("<color rgb=\"{:08X}\"/>", b.color);
                    }
                    s += &format!("</{side}>");
                }
                None => s += &format!("<{side}/>"),
            }
        }
        s += "<diagonal/></border>";
    }
    s += &format!("</borders><cellStyleXfs count=\"1\"><xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"0\"/></cellStyleXfs><cellXfs count=\"{}\">", xfs.len());
    for (f, custom) in xfs {
        // Built-in numFmtIds for the model codes that have one; the rest are in numFmts above.
        let num_id = match f.num {
            0 => 0,
            1 => 2,
            2 => 9,
            3 => 3,
            4 => 4,
            5 => 14,
            10 => 13,
            11 => 11,
            12 => 49,
            13 => 10,
            14 => 44,
            _ => custom_text(f, custom).and_then(|t| num_fmts.iter().position(|x| *x == t)).map(|i| 164 + i).unwrap_or(0),
        };
        let font_id = fonts.iter().position(|k| *k == font_key(f)).unwrap_or(0);
        let fill_id = if f.fill == 0 { 0 } else { 2 + fills.iter().position(|&c| c == f.fill).unwrap_or(0) };
        let border_id = borders.iter().position(|b| *b == f.border).unwrap_or(0);
        let has_alignment = f.align != 0 || f.valign != 0 || f.wrap || f.shrink || f.rotation != 0;
        s += &format!(
            "<xf numFmtId=\"{num_id}\" fontId=\"{font_id}\" fillId=\"{fill_id}\" borderId=\"{border_id}\" xfId=\"0\" applyNumberFormat=\"1\" applyFont=\"1\" applyFill=\"1\" applyBorder=\"1\"{}{}>",
            if has_alignment { " applyAlignment=\"1\"" } else { "" },
            if f.unlocked { " applyProtection=\"1\"" } else { "" }
        );
        if has_alignment {
            s += "<alignment";
            if f.align != 0 {
                s += &format!(" horizontal=\"{}\"", ["general", "left", "center", "right"][(f.align as usize).min(3)]);
            }
            if f.valign != 0 {
                s += &format!(" vertical=\"{}\"", ["", "top", "center", "bottom"][(f.valign as usize).min(3)]);
            }
            if f.wrap {
                s += " wrapText=\"1\"";
            }
            if f.shrink {
                s += " shrinkToFit=\"1\"";
            }
            if f.rotation == 255 {
                s += " textRotation=\"255\"";
            } else if f.rotation != 0 {
                // Excel: 0..90 counter-clockwise, 91..180 for -1..-90 degrees.
                let v = if f.rotation > 0 { f.rotation as i32 } else { 90 - f.rotation as i32 };
                s += &format!(" textRotation=\"{v}\"");
            }
            s += "/>";
        }
        if f.unlocked {
            s += "<protection locked=\"0\"/>";
        }
        s += "</xf>";
    }
    s += "</cellXfs><cellStyles count=\"1\"><cellStyle name=\"Normal\" xfId=\"0\" builtinId=\"0\"/></cellStyles>";
    if !dxfs.is_empty() || !parts.dxfs.is_empty() {
        s += &format!("<dxfs count=\"{}\">", dxfs.len() + parts.dxfs.len());
        for (fill, color, bold) in dxfs {
            s += "<dxf>";
            if *bold || *color != 0 {
                s += &format!("<font>{}{}</font>", if *bold { "<b/>" } else { "" }, if *color != 0 { format!("<color rgb=\"{color:08X}\"/>") } else { String::new() });
            }
            if *fill != 0 {
                s += &format!("<fill><patternFill patternType=\"solid\"><bgColor rgb=\"{fill:08X}\"/></patternFill></fill>");
            }
            s += "</dxf>";
        }
        s += &parts.dxfs.concat();
        s += "</dxfs>";
    }
    s + &(parts.table_styles.clone() + "</styleSheet>")
}

fn quote_sheet(name: &str) -> String {
    format!("'{}'", name.replace('\'', "''"))
}

fn abs_ref(r: u32, c: u32) -> String {
    format!("${}${}", col_name(c), r + 1)
}

fn range_ref(sheet: &str, c: u32, r1: u32, r2: u32) -> String {
    format!("{}!{}:{}", quote_sheet(sheet), abs_ref(r1, c), abs_ref(r2, c))
}

/// DrawingML chart part: formulas refer to the cells, so Excel and LibreOffice draw it from the sheet data.
pub fn chart_xml(sheet_name: &str, spec: &ChartSpec) -> String {
    chart_part(sheet_name, spec, None)
}

/// The same, with the values that the cells have now (`book`: all sheets, and the one of the chart), for programs that do not
/// calculate.
fn chart_part(sheet_name: &str, spec: &ChartSpec, book: Option<(&[Sheet], usize)>) -> String {
    let stored = |at: [u32; 4], number: bool| book.map(|(s, i)| crate::charts::stored(s, i, at, number)).unwrap_or_default();
    // Colours are written: a file has no theme here, and some programs then draw nothing.
    let color = |k: usize| {
        const USUAL: [u32; 6] = [0x44_72C4, 0xED_7D31, 0xA5_A5A5, 0xFF_C000, 0x5B_9BD5, 0x70_AD47];
        let c = spec.colors.get(k).copied().filter(|c| *c != 0).unwrap_or(USUAL[k % USUAL.len()]);
        format!("<a:solidFill><a:srgbClr val=\"{:06X}\"/></a:solidFill>", c & 0xFF_FFFF)
    };
    let round = spec.kind == 2 || spec.kind == 5;
    let first = spec.r1 + u32::from(spec.header);
    let multi = spec.c2 > spec.c1;
    let ser_cols: Vec<u32> = if multi { (spec.c1 + 1..=spec.c2).collect() } else { vec![spec.c1] };
    let mut ser = String::new();
    for (k, &c) in ser_cols.iter().enumerate() {
        ser += &format!("<c:ser><c:idx val=\"{k}\"/><c:order val=\"{k}\"/>");
        if spec.header {
            ser += &format!("<c:tx><c:strRef><c:f>{}</c:f>{}</c:strRef></c:tx>", esc(&format!("{}!{}", quote_sheet(sheet_name), abs_ref(spec.r1, c))), stored([spec.r1, c, spec.r1, c], false));
        } else {
            ser += &format!("<c:tx><c:v>Series {}</c:v></c:tx>", k + 1);
        }
        if round {
            for p in 0..spec.r2.saturating_sub(first).min(199) as usize + 1 {
                ser += &format!("<c:dPt><c:idx val=\"{p}\"/><c:bubble3D val=\"0\"/><c:spPr>{}<a:ln w=\"19050\"><a:solidFill><a:srgbClr val=\"FFFFFF\"/></a:solidFill></a:ln></c:spPr></c:dPt>", color(p));
            }
        } else if spec.kind == 1 {
            ser += &format!("<c:spPr><a:ln w=\"28575\" cap=\"rnd\">{}<a:round/></a:ln></c:spPr><c:marker><c:symbol val=\"none\"/></c:marker>", color(k));
        } else {
            ser += &format!("<c:spPr>{}</c:spPr>{}", color(k), if spec.kind == 4 { "" } else { "<c:invertIfNegative val=\"0\"/>" });
        }
        if multi {
            ser += &format!("<c:cat><c:strRef><c:f>{}</c:f>{}</c:strRef></c:cat>", esc(&range_ref(sheet_name, spec.c1, first, spec.r2)), stored([first, spec.c1, spec.r2.max(first), spec.c1], false));
        }
        ser += &format!("<c:val><c:numRef><c:f>{}</c:f>{}</c:numRef></c:val>{}</c:ser>", esc(&range_ref(sheet_name, c, first, spec.r2)), stored([first, c, spec.r2.max(first), c], true), if spec.kind == 1 { "<c:smooth val=\"0\"/>" } else { "" });
        if round {
            break; // a pie or doughnut shows one series
        }
    }
    let axes = "<c:axId val=\"111\"/><c:axId val=\"222\"/>";
    let group = |usual: &'static str| match spec.stack { 1 => "stacked", 2 => "percentStacked", _ => usual };
    let bars = format!("<c:grouping val=\"{}\"/><c:varyColors val=\"0\"/>{ser}<c:gapWidth val=\"60\"/>{}{axes}", group("clustered"), if spec.stack > 0 { "<c:overlap val=\"100\"/>" } else { "" });
    let plot = match spec.kind {
        1 => format!("<c:lineChart><c:grouping val=\"standard\"/><c:varyColors val=\"0\"/>{ser}<c:marker val=\"1\"/>{axes}</c:lineChart>"),
        2 => format!("<c:pieChart><c:varyColors val=\"1\"/>{ser}<c:firstSliceAng val=\"0\"/></c:pieChart>"),
        3 => format!("<c:barChart><c:barDir val=\"bar\"/>{bars}</c:barChart>"),
        4 => format!("<c:areaChart><c:grouping val=\"{}\"/><c:varyColors val=\"0\"/>{ser}{axes}</c:areaChart>", group("standard")),
        5 => format!("<c:doughnutChart><c:varyColors val=\"1\"/>{ser}<c:firstSliceAng val=\"0\"/><c:holeSize val=\"50\"/></c:doughnutChart>"),
        _ => format!("<c:barChart><c:barDir val=\"col\"/>{bars}</c:barChart>"),
    };
    let ax = if round {
        String::new()
    } else {
        // A horizontal bar chart has its categories on the left and its values along the bottom.
        let (cat_pos, val_pos) = if spec.kind == 3 { ("l", "b") } else { ("b", "l") };
        format!("<c:catAx><c:axId val=\"111\"/><c:scaling><c:orientation val=\"minMax\"/></c:scaling><c:delete val=\"0\"/><c:axPos val=\"{cat_pos}\"/><c:crossAx val=\"222\"/></c:catAx><c:valAx><c:axId val=\"222\"/><c:scaling><c:orientation val=\"minMax\"/></c:scaling><c:delete val=\"0\"/><c:axPos val=\"{val_pos}\"/><c:majorGridlines><c:spPr><a:ln w=\"9525\"><a:solidFill><a:srgbClr val=\"D9D9D9\"/></a:solidFill></a:ln></c:spPr></c:majorGridlines><c:crossAx val=\"111\"/></c:valAx>")
    };
    let title = if spec.title.is_empty() {
        "<c:autoTitleDeleted val=\"1\"/>".to_string()
    } else {
        format!("<c:title><c:tx><c:rich><a:bodyPr/><a:p><a:r><a:t>{}</a:t></a:r></a:p></c:rich></c:tx><c:overlay val=\"0\"/></c:title><c:autoTitleDeleted val=\"0\"/>", esc(&spec.title))
    };
    format!("{HDR}<c:chartSpace xmlns:c=\"http://schemas.openxmlformats.org/drawingml/2006/chart\" xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" xmlns:r=\"{NS_R}\"><c:chart>{title}<c:plotArea><c:layout/>{plot}{ax}</c:plotArea><c:legend><c:legendPos val=\"b\"/></c:legend><c:plotVisOnly val=\"1\"/></c:chart></c:chartSpace>")
}

fn drawing_xml(places: &[Option<Place>], first_row: u32, col: u32, pics: &[SheetPic]) -> String {
    let mut s = format!("{HDR}<xdr:wsDr xmlns:xdr=\"http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing\" xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" xmlns:c=\"http://schemas.openxmlformats.org/drawingml/2006/chart\" xmlns:r=\"{NS_R}\">");
    let count = places.len();
    for (k, place) in places.iter().enumerate() {
        let k = k as u32;
        let r0 = first_row + k * 17;
        let end = if let Some(p) = place {
            s += &format!("<xdr:oneCellAnchor><xdr:from><xdr:col>{}</xdr:col><xdr:colOff>{}</xdr:colOff><xdr:row>{}</xdr:row><xdr:rowOff>{}</xdr:rowOff></xdr:from><xdr:ext cx=\"{}\" cy=\"{}\"/>", p.col, p.dx, p.row, p.dy, p.cx, p.cy);
            "oneCellAnchor"
        } else {
            s += &format!("<xdr:twoCellAnchor><xdr:from><xdr:col>{col}</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>{r0}</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:from><xdr:to><xdr:col>{}</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>{}</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:to>", col + 8, r0 + 16);
            "twoCellAnchor"
        };
        s += &format!("<xdr:graphicFrame macro=\"\"><xdr:nvGraphicFramePr><xdr:cNvPr id=\"{}\" name=\"Chart {}\"/><xdr:cNvGraphicFramePr/></xdr:nvGraphicFramePr><xdr:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"0\" cy=\"0\"/></xdr:xfrm>", k + 2, k + 1);
        s += &format!("<a:graphic><a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/chart\"><c:chart r:id=\"rId{}\"/></a:graphicData></a:graphic></xdr:graphicFrame><xdr:clientData/></xdr:{end}>", k + 1);
    }
    // Pictures come after the charts; their relationship ids follow the charts' ids.
    for (k, p) in pics.iter().enumerate() {
        let id = count + k + 1;
        s += &format!("<xdr:oneCellAnchor><xdr:from><xdr:col>{}</xdr:col><xdr:colOff>{}</xdr:colOff><xdr:row>{}</xdr:row><xdr:rowOff>{}</xdr:rowOff></xdr:from><xdr:ext cx=\"{}\" cy=\"{}\"/>", p.col, p.dx, p.row, p.dy, p.cx, p.cy);
        s += &format!("<xdr:pic><xdr:nvPicPr><xdr:cNvPr id=\"{}\" name=\"Picture {}\"/><xdr:cNvPicPr/></xdr:nvPicPr><xdr:blipFill><a:blip r:embed=\"rId{id}\"/><a:stretch><a:fillRect/></a:stretch></xdr:blipFill>", count + k + 2, k + 1);
        s += &format!("<xdr:spPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"{}\" cy=\"{}\"/></a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></xdr:spPr></xdr:pic><xdr:clientData/></xdr:oneCellAnchor>", p.cx, p.cy);
    }
    s + "</xdr:wsDr>"
}

/// The summary row/column after each outline run whose members are all hidden (Excel marks it collapsed).
fn collapsed_after(outline: &std::collections::HashMap<u32, u8>, hidden: &std::collections::BTreeSet<u32>) -> std::collections::BTreeSet<u32> {
    let mut keys: Vec<u32> = outline.keys().copied().collect();
    keys.sort_unstable();
    let mut out = std::collections::BTreeSet::new();
    let mut i = 0;
    while i < keys.len() {
        let start = keys[i];
        let mut end = start;
        while i + 1 < keys.len() && keys[i + 1] == end + 1 {
            i += 1;
            end = keys[i];
        }
        if (start..=end).all(|k| hidden.contains(&k)) {
            out.insert(end + 1);
        }
        i += 1;
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn worksheet_xml(
    s: &Sheet,
    book: &[Sheet],
    xfs: &[XfKey],
    max_c: u32,
    cond_dxfs: &[Option<usize>],
    color_dxfs: &[usize],
    drawing_id: Option<&str>,
    legacy_id: Option<&str>,
    tables: &str,
) -> String {
    let mut sb = format!(
        "{HDR}<worksheet xmlns=\"{NS_MAIN}\" xmlns:r=\"{NS_R}\" xmlns:mc=\"http://schemas.openxmlformats.org/markup-compatibility/2006\" xmlns:x14ac=\"http://schemas.microsoft.com/office/spreadsheetml/2009/9/ac\" mc:Ignorable=\"x14ac\">"
    );
    // Two sheets with one name for macros make a file that Excel repairs, so a copy of a sheet goes out without it.
    let code = if s.code_name.is_empty() || book.iter().take_while(|o| !std::ptr::eq(*o, s)).any(|o| o.code_name.eq_ignore_ascii_case(&s.code_name)) { String::new() } else { format!(" codeName=\"{}\"", esc(&s.code_name)) };
    if s.tab_color != 0 || s.print.fit || !code.is_empty() {
        let color = if s.tab_color != 0 { format!("<tabColor rgb=\"{:08X}\"/>", s.tab_color) } else { String::new() };
        sb += &format!("<sheetPr{code}>{color}{}</sheetPr>", if s.print.fit { "<pageSetUpPr fitToPage=\"1\"/>" } else { "" });
    }
    if s.freeze_rows > 0 || s.freeze_cols > 0 || s.hide_gridlines {
        let (fr, fc) = (s.freeze_rows, s.freeze_cols);
        sb += "<sheetViews><sheetView workbookViewId=\"0\"";
        if s.hide_gridlines {
            sb += " showGridLines=\"0\"";
        }
        sb += ">";
        if fr > 0 || fc > 0 {
            let pane = if fr > 0 && fc > 0 { "bottomRight" } else if fr > 0 { "bottomLeft" } else { "topRight" };
            sb += &format!("<pane{}{} topLeftCell=\"{}\" activePane=\"{pane}\" state=\"frozen\"/>",
                if fc > 0 { format!(" xSplit=\"{fc}\"") } else { String::new() }, if fr > 0 { format!(" ySplit=\"{fr}\"") } else { String::new() }, ref_name(fr, fc));
        }
        sb += "</sheetView></sheetViews>";
    }
    // Without the usual height, some programs take a lower one.
    sb += &format!(
        "<sheetFormatPr{} defaultRowHeight=\"{}\"{}/>",
        s.usual_col.map(|w| format!(" defaultColWidth=\"{w}\"")).unwrap_or_default(),
        s.usual_row.unwrap_or(15.0),
        if s.usual_row.is_some() { " customHeight=\"1\"" } else { "" }
    );
    // Columns: widths, hidden and outline columns, plus collapsed summary columns.
    let collapsed_cols = collapsed_after(&s.col_outline, &s.hidden_cols);
    let mut col_keys: std::collections::BTreeSet<u32> = s.col_width_entries().iter().map(|e| e.0).collect();
    col_keys.extend(s.hidden_cols.iter().copied());
    col_keys.extend(s.col_outline.keys().copied());
    col_keys.extend(collapsed_cols.iter().copied());
    if !col_keys.is_empty() {
        sb += "<cols>";
        for c in col_keys {
            let (width, custom) = match s.col_width(c) {
                Some(w) => (w, 1),
                None => (8.43, 0),
            };
            sb += &format!("<col min=\"{}\" max=\"{}\" width=\"{width}\" customWidth=\"{custom}\"", c + 1, c + 1);
            if s.hidden_cols.contains(&c) {
                sb += " hidden=\"1\"";
            }
            if let Some(level) = s.col_outline.get(&c) {
                sb += &format!(" outlineLevel=\"{level}\"");
            }
            if collapsed_cols.contains(&c) {
                sb += " collapsed=\"1\"";
            }
            sb += "/>";
        }
        sb += "</cols>";
    }
    sb += "<sheetData>";
    let fmt_keys: std::collections::HashSet<(u32, u32)> = s.fmt_entries().iter().map(|e| (e.0, e.1)).collect();
    let mut used = s.used_cells();
    let covered = s.array_cells(Some(book));
    for (r, c) in covered.keys().filter(|k| k.1 < max_c.max(16_384)) {
        let cols = used.entry(*r).or_default();
        if let Err(at) = cols.binary_search(c) {
            cols.insert(at, *c);
        }
    }
    // Rows with cells, plus hidden / sized / outlined / collapsed rows that hold nothing.
    let collapsed_rows = collapsed_after(&s.row_outline, &s.hidden_rows);
    let mut row_keys: std::collections::BTreeSet<u32> = used.keys().copied().collect();
    row_keys.extend(s.hidden_rows.iter().copied());
    row_keys.extend(s.row_heights.keys().copied());
    row_keys.extend(s.row_outline.keys().copied());
    row_keys.extend(collapsed_rows.iter().copied());
    for r in row_keys {
        let cs: Vec<u32> = used
            .get(&r)
            .map(|cols| cols.iter().copied().filter(|&c| covered.contains_key(&(r, c)) || c < max_c && (!s.raw(r, c).is_empty() || fmt_keys.contains(&(r, c)))).collect())
            .unwrap_or_default();
        sb += &format!("<row r=\"{}\"", r + 1);
        if !s.row_visible(r) {
            sb += " hidden=\"1\"";
        }
        if let Some(ht) = s.row_heights.get(&r) {
            sb += &format!(" ht=\"{ht}\" customHeight=\"1\"");
        }
        if let Some(level) = s.row_outline.get(&r) {
            sb += &format!(" outlineLevel=\"{level}\"");
        }
        if collapsed_rows.contains(&r) {
            sb += " collapsed=\"1\"";
        }
        if cs.is_empty() {
            sb += "/>";
            continue;
        }
        sb += ">";
        for c in cs {
            let t = s.raw(r, c);
            let reference = ref_name(r, c);
            let fmt = s.fmt_of(r, c);
            let custom = if fmt.num == 16 { s.num_fmt_text.get(&(r, c)).cloned() } else { None };
            let xi = xfs.iter().position(|k| k.0 == fmt && k.1 == custom).unwrap_or(0);
            let sa = if xi > 0 { format!(" s=\"{xi}\"") } else { String::new() };
            if let (true, Some(v)) = (t.is_empty(), covered.get(&(r, c))) {
                sb += &valued(&format!("<c r=\"{reference}\"{sa}"), "", v);
            } else if t.is_empty() {
                sb += &format!("<c r=\"{reference}\"{sa}/>");
            } else if t.starts_with('=') {
                let whole = |size: (u32, u32)| format!("{reference}:{}", ref_name(r + size.0 - 1, c + size.1 - 1));
                let (cm, f) = match s.stored(r, c, &t, Some(book)) {
                    crate::sheet::Stored::Plain(p) => ("", format!("<f>{}</f>", esc(&formula_text::to_xlsx(&crate::sheet_parts::in_file(s, r, c, &p))))),
                    crate::sheet::Stored::Array(size) => ("", format!("<f t=\"array\" ref=\"{}\">{}</f>", whole(size), esc(&formula_text::to_xlsx(&t)))),
                    crate::sheet::Stored::Spill(size) => (" cm=\"1\"", format!("<f t=\"array\" ref=\"{}\">{}</f>", whole(size), esc(&formula_text::to_xlsx(&t)))),
                };
                sb += &valued(&format!("<c r=\"{reference}\"{sa}{cm}"), &f, &s.value_in(r, c, book));
            } else if let Some(text) = t.strip_prefix('\'') {
                sb += &format!("<c r=\"{reference}\"{sa} t=\"inlineStr\"><is><t xml:space=\"preserve\">{}</t></is></c>", esc(text));
            } else if parse_number(&t).is_some_and(|n| n.is_finite()) {
                sb += &format!("<c r=\"{reference}\"{sa}><v>{}</v></c>", t.trim());
            } else if t.eq_ignore_ascii_case("true") || t.eq_ignore_ascii_case("false") {
                sb += &format!("<c r=\"{reference}\"{sa} t=\"b\"><v>{}</v></c>", u8::from(t.eq_ignore_ascii_case("true")));
            } else {
                sb += &format!("<c r=\"{reference}\"{sa} t=\"inlineStr\"><is><t xml:space=\"preserve\">{}</t></is></c>", esc(&t));
            }
        }
        sb += "</row>";
    }
    sb += "</sheetData>";
    if s.protected {
        sb += "<sheetProtection sheet=\"1\" objects=\"1\" scenarios=\"1\"/>";
    }
    if let Some(f) = &s.filter {
        // The filter covers the header row down to the last used row; hidden rows are marked above, as Excel does.
        let last = s.rows().max(f.row + 1) - 1;
        sb += &format!("<autoFilter ref=\"{}:{}\">", ref_name(f.row, f.c1), ref_name(last, f.c2));
        // One filterColumn per column, holding its value list and/or its colour filter.
        let mut by_col: std::collections::BTreeMap<u32, (Option<&Vec<String>>, Vec<usize>)> = std::collections::BTreeMap::new();
        for (c, vals) in &f.cols {
            by_col.entry(*c).or_default().0 = Some(vals);
        }
        for (i, (c, _, _)) in f.color_cols.iter().enumerate() {
            by_col.entry(*c).or_default().1.push(i);
        }
        for (c, (vals, colors)) in by_col {
            sb += &format!("<filterColumn colId=\"{}\">", c.saturating_sub(f.c1));
            if let Some(vals) = vals {
                let blank = vals.iter().any(|v| v.is_empty());
                sb += &format!("<filters{}>", if blank { " blank=\"1\"" } else { "" });
                for v in vals.iter().filter(|v| !v.is_empty()) {
                    sb += &format!("<filter val=\"{}\"/>", esc(v));
                }
                sb += "</filters>";
            }
            for i in colors {
                let (_, _, font) = f.color_cols[i];
                sb += &format!("<colorFilter dxfId=\"{}\" cellColor=\"{}\"/>", color_dxfs.get(i).copied().unwrap_or(0), if font { 0 } else { 1 });
            }
            sb += "</filterColumn>";
        }
        sb += "</autoFilter>";
    }
    if !s.merges.is_empty() {
        // Schema order: sheetData, sheetProtection, autoFilter, mergeCells, ..., drawing.
        sb += &format!("<mergeCells count=\"{}\">", s.merges.len());
        for m in &s.merges {
            sb += &format!("<mergeCell ref=\"{}:{}\"/>", ref_name(m[0], m[1]), ref_name(m[2], m[3]));
        }
        sb += "</mergeCells>";
    }
    // Schema order: mergeCells, phoneticPr, conditionalFormatting, ...; one element per rule, priority = list order.
    for (i, cr) in s.cond.iter().enumerate() {
        let range = if cr.r1 == cr.r2 && cr.c1 == cr.c2 { ref_name(cr.r1, cr.c1) } else { format!("{}:{}", ref_name(cr.r1, cr.c1), ref_name(cr.r2, cr.c2)) };
        let tl = ref_name(cr.r1, cr.c1);
        sb += &format!("<conditionalFormatting sqref=\"{range}\"><cfRule priority=\"{}\"", i + 1);
        if let Some(dxf) = cond_dxfs.get(i).copied().flatten() {
            sb += &format!(" dxfId=\"{dxf}\"");
        }
        let ops = ["greaterThan", "lessThan", "greaterThanOrEqual", "lessThanOrEqual", "equal", "notEqual", "between", "notBetween"];
        match cr.kind {
            1 => {
                // Data bar: blank bounds are automatic min/max.
                let cfvo = |v: &str, auto: &str| {
                    if v.trim().is_empty() {
                        format!("<cfvo type=\"{auto}\"/>")
                    } else {
                        format!("<cfvo type=\"num\" val=\"{}\"/>", esc(v.trim()))
                    }
                };
                let color = if cr.fill != 0 { cr.fill } else { 0xFF63_8EC6 };
                sb += &format!(" type=\"dataBar\"><dataBar>{}{}<color rgb=\"{color:08X}\"/></dataBar>", cfvo(&cr.v1, "min"), cfvo(&cr.v2, "max"));
            }
            2 => {
                sb += " type=\"colorScale\"><colorScale><cfvo type=\"min\"/>";
                if cr.color2 != 0 || !cr.v1.trim().is_empty() {
                    let mid = if cr.v1.trim().is_empty() { "50" } else { cr.v1.trim() };
                    sb += &format!("<cfvo type=\"percentile\" val=\"{}\"/>", esc(mid));
                }
                sb += "<cfvo type=\"max\"/>";
                sb += &format!("<color rgb=\"{:08X}\"/>", if cr.fill != 0 { cr.fill } else { 0xFFF8_696B });
                if cr.color2 != 0 || !cr.v1.trim().is_empty() {
                    sb += &format!("<color rgb=\"{:08X}\"/>", if cr.color2 != 0 { cr.color2 } else { 0xFFFF_EB84 });
                }
                sb += &format!("<color rgb=\"{:08X}\"/></colorScale>", if cr.color3 != 0 { cr.color3 } else { 0xFF63_BE7B });
            }
            3 => {
                let name = ["3Arrows", "3TrafficLights1", "3Flags"][(cr.op as usize).min(2)];
                let thresholds: Vec<String> = if cr.v1.trim().is_empty() {
                    vec!["33".to_string(), "67".to_string()]
                } else {
                    cr.v1.split(',').map(|v| v.trim().to_string()).filter(|v| !v.is_empty()).collect()
                };
                sb += &format!(" type=\"iconSet\"><iconSet iconSet=\"{name}\"><cfvo type=\"percent\" val=\"0\"/>");
                for t in thresholds {
                    sb += &format!("<cfvo type=\"percent\" val=\"{}\"/>", esc(&t));
                }
                sb += "</iconSet>";
            }
            4 => match cr.op {
                2 => sb += " type=\"aboveAverage\" aboveAverage=\"1\">",
                3 => sb += " type=\"aboveAverage\" aboveAverage=\"0\">",
                op => {
                    let rank = if cr.v1.trim().is_empty() { "10" } else { cr.v1.trim() };
                    sb += &format!(
                        " type=\"top10\" rank=\"{}\"{} {}>",
                        esc(rank),
                        if cr.v2.trim() == "%" { " percent=\"1\"" } else { "" },
                        if op == 1 { "bottom=\"1\"" } else { "bottom=\"0\"" }
                    );
                }
            },
            5 => {
                sb += &format!(" type=\"expression\"><formula>{}</formula>", esc(&formula_text::to_xlsx(&cr.v1)));
            }
            _ => {
                sb += &match cr.op {
                    0..=7 => {
                        let mut x = format!(" type=\"cellIs\" operator=\"{}\"><formula>{}</formula>", ops[cr.op as usize], esc(&cond_formula(&cr.v1)));
                        if cr.op >= 6 {
                            x += &format!("<formula>{}</formula>", esc(&cond_formula(&cr.v2)));
                        }
                        x
                    }
                    8 => format!(" type=\"containsText\" operator=\"containsText\" text=\"{}\"><formula>NOT(ISERROR(SEARCH({},{tl})))</formula>", esc(&cr.v1), esc(&format!("\"{}\"", cr.v1.replace('"', "\"\"")))),
                    9 => format!(" type=\"containsBlanks\"><formula>LEN(TRIM({tl}))=0</formula>"),
                    _ => format!(" type=\"notContainsBlanks\"><formula>LEN(TRIM({tl}))&gt;0</formula>"),
                };
            }
        }
        sb += "</cfRule></conditionalFormatting>";
    }
    // Schema order: conditionalFormatting, dataValidations, hyperlinks, ..., drawing, legacyDrawing, extLst.
    if !s.validations.is_empty() {
        sb += &format!("<dataValidations count=\"{}\">", s.validations.len());
        let ops = ["greaterThan", "lessThan", "greaterThanOrEqual", "lessThanOrEqual", "equal", "notEqual", "between", "notBetween"];
        for v in &s.validations {
            let range = if v.r1 == v.r2 && v.c1 == v.c2 { ref_name(v.r1, v.c1) } else { format!("{}:{}", ref_name(v.r1, v.c1), ref_name(v.r2, v.c2)) };
            let ty = ["list", "whole", "decimal", "textLength"][(v.kind as usize).min(3)];
            sb += &format!("<dataValidation type=\"{ty}\"");
            if v.kind != 0 {
                sb += &format!(" operator=\"{}\"", ops[(v.op as usize).min(7)]);
            }
            sb += &format!(" allowBlank=\"{}\" showErrorMessage=\"1\"", if v.allow_blank { 1 } else { 0 });
            if !v.error_title.is_empty() {
                sb += &format!(" errorTitle=\"{}\"", esc(&v.error_title));
            }
            if !v.error.is_empty() {
                sb += &format!(" error=\"{}\"", esc(&v.error));
            }
            sb += &format!(" sqref=\"{range}\">");
            if v.kind == 0 {
                let f = if let Some(r) = v.v1.strip_prefix('=') { formula_text::to_xlsx(r) } else { format!("\"{}\"", v.items.join(",")) };
                sb += &format!("<formula1>{}</formula1>", esc(&f));
            } else {
                sb += &format!("<formula1>{}</formula1>", esc(&cond_formula(&v.v1)));
                if v.op >= 6 {
                    sb += &format!("<formula2>{}</formula2>", esc(&cond_formula(&v.v2)));
                }
            }
            sb += "</dataValidation>";
        }
        sb += "</dataValidations>";
    }
    sb += &s.print.xml;
    if let Some(id) = drawing_id {
        sb += &format!("<drawing r:id=\"{id}\"/>");
    }
    if let Some(id) = legacy_id {
        sb += &format!("<legacyDrawing r:id=\"{id}\"/>");
    }
    sb += tables;
    if !s.sparklines.is_empty() {
        sb += "<extLst><ext uri=\"{05C9690B-825F-41B8-905F-8C0A5F1F1A9C}\" xmlns:x14=\"http://schemas.microsoft.com/office/spreadsheetml/2009/9/main\">";
        sb += "<x14:sparklineGroups xmlns:xm=\"http://schemas.microsoft.com/office/excel/2006/main\">";
        for sp in &s.sparklines {
            let ty = ["line", "column", "stacked"][(sp.kind as usize).min(2)];
            sb += &format!("<x14:sparklineGroup type=\"{ty}\" displayEmptyCellsAs=\"gap\"{markers} minAxisType=\"individual\" maxAxisType=\"individual\">",
                markers = if sp.markers { " markers=\"1\"" } else { "" });
            let color = if sp.color != 0 { sp.color } else { 0xFF37_64C8 };
            sb += &format!("<x14:colorSeries rgb=\"{color:08X}\"/><x14:sparklines><x14:sparkline>");
            sb += &format!("<xm:f>{}!{}:{}</xm:f><xm:sqref>{}</xm:sqref>",
                esc(&quote_sheet(&sheet_title(&s.name))), abs_ref(sp.r1, sp.c1), abs_ref(sp.r2, sp.c2), ref_name(sp.r, sp.c));
            sb += "</x14:sparkline></x14:sparklines></x14:sparklineGroup>";
        }
        sb += "</x14:sparklineGroups></ext></extLst>";
    }
    sb + "</worksheet>"
}

/// The legacy comments part of a sheet.
fn comments_xml(s: &Sheet, si: usize, threads: &HashMap<(usize, (u32, u32)), (String, String)>) -> String {
    let mut authors = String::from("<author>Author</author>");
    let mut list = String::new();
    let mut n = 0;
    for (at, text) in &s.comments {
        // The author of a comment that stands for a thread names the thread.
        let (author, text) = match threads.get(&(si, *at)) {
            Some((id, legacy)) => {
                authors += &format!("<author>tc={}</author>", esc(id));
                n += 1;
                (n, legacy)
            }
            None => (0, text),
        };
        list += &format!(
            "<comment ref=\"{}\" authorId=\"{author}\"><text><r><t xml:space=\"preserve\">{}</t></r></text></comment>",
            ref_name(at.0, at.1),
            esc(text)
        );
    }
    format!("{HDR}<comments xmlns=\"{NS_MAIN}\"><authors>{authors}</authors><commentList>{list}</commentList></comments>")
}

/// Minimal VML drawing so Excel shows the comment markers (one hidden note shape per comment).
fn vml_xml(s: &Sheet) -> String {
    let mut sb = String::from(
        "<xml xmlns:v=\"urn:schemas-microsoft-com:vml\" xmlns:o=\"urn:schemas-microsoft-com:office:office\" xmlns:x=\"urn:schemas-microsoft-com:office:excel\">\
<o:shapelayout v:ext=\"edit\"><o:idmap v:ext=\"edit\" data=\"1\"/></o:shapelayout>\
<v:shapetype id=\"_x0000_t202\" coordsize=\"21600,21600\" adj=\"10800\" path=\"m,l,21600r21600,l21600,xe\"><v:stroke joinstyle=\"miter\"/><v:path gradientshapeok=\"t\" o:connecttype=\"rect\"/></v:shapetype>",
    );
    for (i, ((r, c), _)) in s.comments.iter().enumerate() {
        sb += &format!(
            "<v:shape id=\"_x0000_s{}\" type=\"#_x0000_t202\" style=\"position:absolute;margin-left:{}pt;margin-top:{}pt;width:108pt;height:59.25pt;z-index:{};visibility:hidden\" fillcolor=\"#ffffe1\" o:insetmode=\"auto\">\
<v:fill color2=\"#ffffe1\"/><v:shadow color=\"black\" obscured=\"t\"/><v:path o:connecttype=\"none\"/>\
<v:textbox style=\"mso-direction-alt:auto\"><div style=\"text-align:left\"/></v:textbox>\
<x:ClientData ObjectType=\"Note\"><x:MoveWithCells/><x:SizeWithCells/><x:Anchor>{}, 15, {}, 2, {}, 31, {}, 16</x:Anchor><x:AutoFill>False</x:AutoFill><x:Row>{r}</x:Row><x:Column>{c}</x:Column></x:ClientData></v:shape>",
            1025 + i,
            (c + 1) * 48,
            r * 15,
            i + 1,
            c + 1,
            r,
            c + 3,
            r + 4
        );
    }
    sb + "</xml>"
}

pub(crate) fn sheet_title(name: &str) -> String {
    name.chars().take(31).collect()
}

/// Writes an .xlsx file.
pub fn write(wb: &Workbook) -> Result<Vec<u8>, String> {
    if let Some(sheets) = crate::sheet_parts::settled(&wb.sheets) {
        return write_settled(&Workbook { sheets });
    }
    write_settled(wb)
}

fn write_settled(wb: &Workbook) -> Result<Vec<u8>, String> {
    let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    let mut put = |name: &str, body: &str| -> Result<(), String> {
        z.start_file(name, opts).map_err(|e| e.to_string())?;
        z.write_all(body.as_bytes()).map_err(|e| e.to_string())
    };
    let n = wb.sheets.len();
    let mut xfs: Vec<XfKey> = vec![(CellFmt::default(), None)];
    for s in &wb.sheets {
        for (r, c, f) in s.fmt_entries() {
            let custom = if f.num == 16 { s.num_fmt_text.get(&(r, c)).cloned() } else { None };
            if !xfs.contains(&(f, custom.clone())) {
                xfs.push((f, custom));
            }
        }
    }
    let mut fills: Vec<u32> = Vec::new();
    for (f, _) in &xfs {
        if f.fill != 0 && !fills.contains(&f.fill) {
            fills.push(f.fill);
        }
    }
    let mut chart_no: HashMap<(usize, usize), usize> = HashMap::new();
    let mut cn = 0;
    for (si, s) in wb.sheets.iter().enumerate() {
        for k in 0..s.chart_count() {
            cn += 1;
            chart_no.insert((si, k), cn);
        }
    }
    // Differential formats: cell/top-bottom conditional rules and colour filters, in sheet order.
    let mut dxfs: Vec<(u32, u32, bool)> = Vec::new();
    let mut cond_dxfs: Vec<Vec<Option<usize>>> = Vec::new();
    let mut color_dxfs: Vec<Vec<usize>> = Vec::new();
    for s in &wb.sheets {
        let mut per_rule = Vec::new();
        for cr in &s.cond {
            if cr.kind == 0 || cr.kind == 4 || cr.kind == 5 {
                per_rule.push(Some(dxfs.len()));
                dxfs.push((cr.fill, cr.color, cr.bold));
            } else {
                per_rule.push(None);
            }
        }
        cond_dxfs.push(per_rule);
        let mut per_color = Vec::new();
        if let Some(f) = &s.filter {
            for (_, colour, font) in &f.color_cols {
                per_color.push(dxfs.len());
                // A fill colour rides in the dxf fill, a font colour in the dxf font.
                dxfs.push(if *font { (0, *colour, false) } else { (*colour, 0, false) });
            }
        }
        color_dxfs.push(per_color);
    }
    let parts = crate::sheet_parts::write(&wb.sheets, dxfs.len());
    let ct = |part: &str, ty: &str| format!("<Override PartName=\"{part}\" ContentType=\"{ty}\"/>");
    let mut types = format!("{HDR}<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/><Default Extension=\"vml\" ContentType=\"application/vnd.openxmlformats-officedocument.vmlDrawing\"/>");
    types += &ct("/xl/workbook.xml", "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml");
    for i in 1..=n {
        types += &ct(&format!("/xl/worksheets/sheet{i}.xml"), "application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml");
    }
    // Does a formula spill by itself in some sheet?
    let spills = wb.sheets.iter().any(|s| s.formula_cells().iter().any(|&(r, c)| matches!(s.stored(r, c, &s.raw(r, c), Some(&wb.sheets)), crate::sheet::Stored::Spill(_))));
    if spills {
        types += &ct("/xl/metadata.xml", "application/vnd.openxmlformats-officedocument.spreadsheetml.sheetMetadata+xml");
    }
    types += &ct("/xl/styles.xml", "application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml");
    for (si, s) in wb.sheets.iter().enumerate() {
        if s.chart_count() > 0 || !s.pictures.is_empty() {
            types += &ct(&format!("/xl/drawings/drawing{}.xml", si + 1), "application/vnd.openxmlformats-officedocument.drawing+xml");
        }
        if !s.comments.is_empty() {
            types += &ct(&format!("/xl/comments{}.xml", si + 1), "application/vnd.openxmlformats-officedocument.spreadsheetml.comments+xml");
        }
    }
    for i in 1..=cn {
        types += &ct(&format!("/xl/charts/chart{i}.xml"), "application/vnd.openxmlformats-officedocument.drawingml.chart+xml");
    }
    let mut pic_exts: Vec<String> = wb.sheets.iter().flat_map(|s| s.pictures.iter().map(|p| pic_ext(&p.ext))).collect();
    pic_exts.sort();
    pic_exts.dedup();
    for e in &pic_exts {
        types += &format!("<Default Extension=\"{e}\" ContentType=\"{}\"/>", pic_mime(e));
    }
    types += &parts.types;
    types += "</Types>";
    put("[Content_Types].xml", &types)?;
    put("_rels/.rels", &format!("{HDR}<Relationships xmlns=\"{NS_PKG_REL}\"><Relationship Id=\"rId1\" Type=\"{NS_R}/officeDocument\" Target=\"xl/workbook.xml\"/></Relationships>"))?;
    let mut book = format!("{HDR}<workbook xmlns=\"{NS_MAIN}\" xmlns:r=\"{NS_R}\"><sheets>");
    for (i, s) in wb.sheets.iter().enumerate() {
        book += &format!(
            "<sheet name=\"{}\" sheetId=\"{}\"{} r:id=\"rId{}\"/>",
            esc(&sheet_title(&s.name)),
            i + 1,
            match (s.hidden, s.very_hidden) { (true, true) => " state=\"veryHidden\"", (true, false) => " state=\"hidden\"", _ => "" },
            i + 1
        );
    }
    // Workbook defined names (the same list on every sheet; union them, first wins), plus each
    // AutoFilter's hidden _FilterDatabase name (Excel and LibreOffice look the filter up by it).
    let mut names = String::new();
    let mut seen_names: Vec<String> = Vec::new();
    for s in &wb.sheets {
        for (name, text) in s.names.iter() {
            if name.to_ascii_lowercase().starts_with("_xlnm.") || seen_names.iter().any(|x| x.eq_ignore_ascii_case(name)) {
                continue;
            }
            seen_names.push(name.clone());
            names += &format!("<definedName name=\"{}\">{}</definedName>", esc(name), esc(&formula_text::to_xlsx(text.trim())));
        }
    }
    for (i, s) in wb.sheets.iter().enumerate() {
        if let Some(f) = &s.filter {
            let last = s.rows().max(f.row + 1) - 1;
            names += &format!("<definedName name=\"_xlnm._FilterDatabase\" localSheetId=\"{i}\" hidden=\"1\">{}!${}${}:${}${}</definedName>",
                esc(&quote_sheet(&sheet_title(&s.name))), col_name(f.c1), f.row + 1, col_name(f.c2), last + 1);
        }
    }
    for (i, s) in wb.sheets.iter().enumerate() {
        for (name, f) in &s.own_names {
            names += &format!("<definedName name=\"{}\" localSheetId=\"{i}\">{}</definedName>", esc(name), esc(&formula_text::to_xlsx(f.trim())));
        }
        for (name, f) in s.print.names.iter().filter(|n| !n.1.contains('#')) {
            names += &format!("<definedName name=\"{}\" localSheetId=\"{i}\">{}</definedName>", esc(name), esc(f));
        }
    }
    let names = if names.is_empty() { names } else { format!("<definedNames>{names}</definedNames>") };
    put("xl/workbook.xml", &(book + "</sheets>" + &names + "<calcPr fullCalcOnLoad=\"1\"/>" + &parts.caches + "</workbook>"))?;
    let mut brels = format!("{HDR}<Relationships xmlns=\"{NS_PKG_REL}\">");
    for i in 1..=n {
        brels += &format!("<Relationship Id=\"rId{i}\" Type=\"{NS_R}/worksheet\" Target=\"worksheets/sheet{i}.xml\"/>");
    }
    if spills {
        brels += &format!("<Relationship Id=\"rIdMetadata\" Type=\"{NS_R}/sheetMetadata\" Target=\"metadata.xml\"/>");
        put("xl/metadata.xml", &format!("{HDR}{METADATA}"))?;
    }
    put("xl/_rels/workbook.xml.rels", &(brels + &format!("<Relationship Id=\"rIdStyles\" Type=\"{NS_R}/styles\" Target=\"styles.xml\"/>{}</Relationships>", parts.book_rels)))?;
    put("xl/styles.xml", &format!("{HDR}{}", styles_xml(&xfs, &fills, &dxfs, &parts)))?;
    for (si, s) in wb.sheets.iter().enumerate() {
        let max_c = s.cols().max(s.fmt_entries().iter().map(|e| e.1 + 1).max().unwrap_or(0));
        let has_drawing = s.chart_count() > 0 || !s.pictures.is_empty();
        let drawing_id = if has_drawing { Some("rId1") } else { None };
        let legacy_id = if s.comments.is_empty() { None } else { Some("rId3") };
        put(
            &format!("xl/worksheets/sheet{}.xml", si + 1),
            &worksheet_xml(s, &wb.sheets, &xfs, max_c, &cond_dxfs[si], &color_dxfs[si], drawing_id, legacy_id, &parts.sheets[si].1),
        )?;
        if has_drawing || !s.comments.is_empty() || !parts.sheets[si].0.is_empty() {
            let mut rels = format!("{HDR}<Relationships xmlns=\"{NS_PKG_REL}\">");
            if has_drawing {
                rels += &format!("<Relationship Id=\"rId1\" Type=\"{NS_R}/drawing\" Target=\"../drawings/drawing{}.xml\"/>", si + 1);
            }
            if !s.comments.is_empty() {
                rels += &format!("<Relationship Id=\"rId2\" Type=\"{NS_R}/comments\" Target=\"../comments{}.xml\"/>", si + 1);
                rels += &format!("<Relationship Id=\"rId3\" Type=\"{NS_R}/vmlDrawing\" Target=\"../drawings/vmlDrawing{}.vml\"/>", si + 1);
            }
            rels += &parts.sheets[si].0;
            put(&format!("xl/worksheets/_rels/sheet{}.xml.rels", si + 1), &(rels + "</Relationships>"))?;
        }
        if !s.comments.is_empty() {
            put(&format!("xl/comments{}.xml", si + 1), &comments_xml(s, si, &parts.threads))?;
            put(&format!("xl/drawings/vmlDrawing{}.vml", si + 1), &vml_xml(s))?;
        }
        if has_drawing {
            let places: Vec<Option<Place>> = s.charts.iter().map(|c| c.place).chain(s.kept_charts.iter().map(|k| Some(k.place))).collect();
            put(&format!("xl/drawings/drawing{}.xml", si + 1), &drawing_xml(&places, 1, max_c + 1, &s.pictures))?;
            let mut drels = format!("{HDR}<Relationships xmlns=\"{NS_PKG_REL}\">");
            for k in 0..s.chart_count() {
                drels += &format!("<Relationship Id=\"rId{}\" Type=\"{NS_R}/chart\" Target=\"../charts/chart{}.xml\"/>", k + 1, chart_no[&(si, k)]);
            }
            for (k, p) in s.pictures.iter().enumerate() {
                drels += &format!("<Relationship Id=\"rId{}\" Type=\"{NS_R}/image\" Target=\"../media/s{}p{}.{}\"/>", s.chart_count() + k + 1, si + 1, k + 1, pic_ext(&p.ext));
            }
            put(&format!("xl/drawings/_rels/drawing{}.xml.rels", si + 1), &(drels + "</Relationships>"))?;
            let same_name = sheet_title(&s.name) == s.name;
            for (k, spec) in s.charts.iter().enumerate() {
                let xml = match spec.own_part().filter(|_| same_name) {
                    Some(p) => crate::charts::fresh(&p.xml, &wb.sheets, si),
                    None => chart_part(&sheet_title(&s.name), spec, Some((&wb.sheets, si))),
                };
                put(&format!("xl/charts/chart{}.xml", chart_no[&(si, k)]), &xml)?;
            }
            for (k, c) in s.kept_charts.iter().enumerate() {
                put(&format!("xl/charts/chart{}.xml", chart_no[&(si, s.charts.len() + k)]), &crate::charts::fresh(&c.xml, &wb.sheets, si))?;
            }
        }
    }
    for (si, s) in wb.sheets.iter().enumerate() {
        for (k, p) in s.pictures.iter().enumerate() {
            z.start_file(format!("xl/media/s{}p{}.{}", si + 1, k + 1, pic_ext(&p.ext)), opts).map_err(|e| e.to_string())?;
            z.write_all(&p.data).map_err(|e| e.to_string())?;
        }
    }
    for (name, bytes) in &parts.files {
        z.start_file(name.as_str(), opts).map_err(|e| e.to_string())?;
        z.write_all(bytes).map_err(|e| e.to_string())?;
    }
    let cur = z.finish().map_err(|e| e.to_string())?;
    Ok(cur.into_inner())
}

/// A safe file extension for a picture part ("jpg" becomes "jpeg"; anything unknown becomes "png").
fn pic_ext(ext: &str) -> String {
    match ext.to_ascii_lowercase().as_str() {
        "jpg" | "jpeg" => "jpeg".into(),
        e @ ("png" | "gif" | "bmp" | "tiff" | "webp" | "emf" | "wmf") => e.into(),
        _ => "png".into(),
    }
}

fn pic_mime(ext: &str) -> String {
    match ext {
        "emf" => "image/x-emf".into(),
        "wmf" => "image/x-wmf".into(),
        e => format!("image/{e}"),
    }
}

#[cfg(test)]
mod theme_tests {
    use super::*;

    #[test]
    fn theme_fills_resolve_with_tints() {
        let theme = xml::parse(
            br#"<a:theme xmlns:a="x"><a:themeElements><a:clrScheme name="t"><a:dk1><a:sysClr val="windowText" lastClr="000000"/></a:dk1><a:lt1><a:sysClr val="window" lastClr="FFFFFF"/></a:lt1><a:dk2><a:srgbClr val="1F497D"/></a:dk2><a:lt2><a:srgbClr val="EEECE1"/></a:lt2><a:accent1><a:srgbClr val="4F81BD"/></a:accent1><a:accent2><a:srgbClr val="0B4A64"/></a:accent2></a:clrScheme></a:themeElements></a:theme>"#,
        )
        .unwrap();
        let t = theme_colors(&theme);
        assert_eq!(&t[..6], &[0xFFFF_FFFF, 0xFF00_0000, 0xFFEE_ECE1, 0xFF1F_497D, 0xFF4F_81BD, 0xFF0B_4A64]);
        let c = |x: &str| color_of(&xml::parse(x.as_bytes()).unwrap(), &t);
        assert_eq!(c(r#"<fgColor theme="5"/>"#), 0xFF0B_4A64);
        assert_eq!(c(r#"<fgColor rgb="FFF3F3F3"/>"#), 0xFFF3_F3F3);
        // A 00 alpha byte is ignored, as Excel does (the Virek invoices write "0015140F" for their dark text and fills).
        assert_eq!(c(r#"<color rgb="0015140F"/>"#), 0xFF15_140F);
        assert_eq!(c(r#"<color rgb="15140F"/>"#), 0xFF15_140F);
        assert_eq!(c(r#"<fgColor theme="1" tint="0.5"/>"#), 0xFF80_8080);
        assert_eq!(c(r#"<fgColor theme="0" tint="-0.25"/>"#), 0xFFBF_BFBF);
        assert_eq!(c(r#"<fgColor indexed="64"/>"#), 0);
    }
}
