//! ODS (OpenDocument spreadsheet) reading and writing, ported from the Kotlin `Odf.readOds` / `Odf.writeOds`.
//!
//! Compared with the Kotlin codec this one also keeps cell formats (font, alignment incl. wrap/shrink/rotation,
//! borders, cell protection, fill and number formats incl. custom text), sheet state (hidden, tab colour,
//! protection, gridlines), hidden/height/outline rows and columns (row/column groups), comments
//! (office:annotation), workbook named ranges/expressions, conditional formats (cell rules, data bars, colour
//! scales, icon sets, top/bottom/average via calcext), colour filters, writes runs of empty cells and rows as
//! `number-*-repeated`, and leaves `;` and `[...]` inside quoted strings of a formula alone. Charts are read and
//! written as chart sub-documents ("Object N/content.xml") that refer to the sheet's cells, as LibreOffice does.
//! Sparklines have no standard ODF form and are not written to .ods files.

use crate::odf_numfmt;
use crate::refs::{parse_ref, ref_name};
use crate::sheet::{CellFmt, ChartSpec, Sheet};
use crate::value::{parse_number, Value};
use crate::xlsx::Workbook;
use crate::sheet_print::PageSetup;
use crate::xml::{self, esc, Item, Node};
use std::collections::{HashMap, HashSet};
use std::io::{Cursor, Read, Write};

const MAX_PART: u64 = 512 * 1024 * 1024; // guards against zip bombs
/// A run of empty cells with a format is kept cell by cell up to this size. Cells with content are always kept.
const MAX_COL_REPEAT: usize = 64;
const MAX_ROW_REPEAT: usize = 500;
/// The most cells with content that a file may have. Two attributes in a small file can ask for 17 billion cells.
const MAX_FILLED: usize = 3_000_000;
const MIME: &str = "application/vnd.oasis.opendocument.spreadsheet";

// ------------------------------------------------------------------ formulas

/// "of:=SUM([.A1:.B2];[$Sales.B2])" -> "=SUM(A1:B2,Sales!B2)".
pub fn from_odf_formula(f: &str) -> String {
    crate::formula_text::from_odf(f)
}

/// "=SUM(A1:B2,1)+Sales!B2" -> "of:=SUM([.A1:.B2];1)+[$Sales.B2]".
pub fn to_odf_formula(f: &str) -> String {
    crate::formula_text::to_odf(f)
}

// ------------------------------------------------------------------ reading

/// Plain text of a paragraph-like node: keeps spaces and tabs, drops notes.
fn ptext(n: &Node) -> String {
    let mut s = String::new();
    for item in &n.order {
        match item {
            Item::Text(t) => s.push_str(t),
            Item::Child(i) => {
                let c = &n.children[*i];
                match c.name.as_str() {
                    "text:s" => s.push_str(&" ".repeat(c.attr("text:c").and_then(|v| v.parse().ok()).unwrap_or(1usize).min(10_000))),
                    "text:tab" => s.push('\t'),
                    "text:line-break" => s.push('\n'),
                    "text:note" | "office:annotation" => {}
                    _ => s.push_str(&ptext(c)),
                }
            }
        }
    }
    s
}

#[derive(Default, Clone)]
struct StyleDef {
    parent: Option<String>,
    data: Option<String>,
    bold: Option<bool>,
    italic: Option<bool>,
    align: Option<u8>,
    fill: Option<u32>,
    underline: Option<bool>,
    color: Option<u32>,
    valign: Option<u8>,
    wrap: Option<bool>,
    shrink: Option<bool>,
    rotation: Option<i16>,
    unlocked: Option<bool>,
    border: [Option<crate::sheet::Border>; 4],
    /// Font size in half points.
    size: Option<u16>,
    font: Option<String>,
    strike: Option<bool>,
    double: Option<bool>,
    raised: Option<i8>,
    justify: Option<bool>,
    /// The space before the text in points.
    indent: Option<f32>,
    diagonal: [Option<crate::sheet::Border>; 2],
}

/// A data (number/date/time/…) style: the model format code, plus custom text when the code is 16.
#[derive(Clone)]
struct NumStyle {
    code: u8,
    text: Option<String>,
}

/// Every style map the reader needs, gathered from styles.xml and content.xml.
#[derive(Default)]
struct StyleMaps {
    cells: HashMap<String, StyleDef>,
    /// The conditions of cell styles, each with the style that it gives and the cell that it is written for.
    cond: HashMap<String, Vec<(String, String, Option<String>)>>,
    numbers: HashMap<String, NumStyle>,
    /// The family of each font name of the file.
    faces: HashMap<String, String>,
    /// The usual font: its name, its size in half points, and the look of it (see `cell_look::usual`).
    usual: (Option<String>, Option<u16>, u32),
    /// Styles that are looked up already.
    done: std::cell::RefCell<HashMap<String, (CellFmt, Option<String>)>>,
    /// Column style name -> width in points.
    col_widths: HashMap<String, f32>,
    /// Row style name -> height in points.
    row_heights: HashMap<String, f32>,
    /// Table style name -> (hidden sheet, tab colour).
    tables: HashMap<String, (bool, u32)>,
}

fn hex_color(c: &str) -> Option<u32> {
    c.strip_prefix('#').filter(|h| h.len() == 6).and_then(|h| u32::from_str_radix(h, 16).ok()).map(|rgb| 0xFF00_0000 | rgb)
}

/// An ODF border value ("0.75pt solid #ff0000", "none") as a model border.
fn border_of(value: &str) -> Option<crate::sheet::Border> {
    let value = value.trim();
    if value == "none" || value == "hidden" {
        return Some(crate::sheet::Border::default());
    }
    let mut width_pt = 0.75f32;
    let mut style = 1u8;
    let mut color = 0u32;
    for tok in value.split_whitespace() {
        if let Some(c) = hex_color(tok) {
            color = c;
        } else if let Some(w) = length_pt(tok) {
            width_pt = w;
        } else {
            style = match tok {
                "double" => 4,
                "dashed" | "dash-dot" | "dash-dot-dot" | "long-dash" => 5,
                "dotted" | "fine-dashed" => 6,
                "solid" => 0, // by width, below
                _ => style,
            };
        }
    }
    if style == 0 {
        style = if width_pt <= 0.3 {
            7 // hair
        } else if width_pt <= 1.0 {
            1 // thin
        } else if width_pt <= 2.0 {
            2 // medium
        } else {
            3 // thick
        };
    }
    Some(crate::sheet::Border { style, color })
}

fn num_style_of(def: &Node, all: &HashMap<String, &Node>) -> NumStyle {
    let text = odf_numfmt::code_of(def, all);
    if text.is_empty() || text == "General" {
        return NumStyle { code: 0, text: None };
    }
    // Voffice once wrote its fraction format this way.
    if text == "#,##0 ??/??" {
        return NumStyle { code: 10, text: None };
    }
    match (1..=15u8).find(|code| crate::numfmt::code_text(*code) == Some(text.as_str())) {
        Some(code) => NumStyle { code, text: None },
        None => NumStyle { code: 16, text: Some(text) },
    }
}

fn collect_styles(root: &Node, maps: &mut StyleMaps) {
    // Data styles first, with every definition in reach for number:map targets.
    let mut defs: HashMap<String, &Node> = HashMap::new();
    for tag in odf_numfmt::TAGS {
        for d in root.all(tag) {
            if let Some(name) = d.attr("style:name") {
                defs.insert(name.to_string(), d);
            }
        }
    }
    for (name, def) in &defs {
        maps.numbers.insert(name.clone(), num_style_of(def, &defs));
    }
    for f in root.all("style:font-face") {
        if let (Some(n), Some(family)) = (f.attr("style:name"), f.attr("svg:font-family")) {
            maps.faces.insert(n.to_string(), first_family(family));
        }
    }
    for t in root.all("style:default-style").iter().filter(|d| d.attr("style:family") == Some("table-cell")).filter_map(|d| d.child("style:text-properties")) {
        let (font, size) = (font_of(t, maps), half_size(t));
        maps.usual = (font.or(maps.usual.0.take()), size.or(maps.usual.1), 0);
    }
    for st in root.all("style:style") {
        let Some(name) = st.attr("style:name") else { continue };
        match st.attr("style:family") {
            Some("table-column") => {
                if let Some(w) = st.child("style:table-column-properties").and_then(|p| p.attr("style:column-width")).and_then(length_pt) {
                    maps.col_widths.insert(name.to_string(), w);
                }
            }
            Some("table-row") => {
                if let Some(p) = st.child("style:table-row-properties") {
                    if p.attr("style:use-optimal-row-height") != Some("true") {
                        if let Some(h) = p.attr("style:row-height").and_then(length_pt) {
                            maps.row_heights.insert(name.to_string(), h);
                        }
                    }
                }
            }
            Some("table") => {
                if let Some(p) = st.child("style:table-properties") {
                    let hidden = p.attr("table:display") == Some("false");
                    let tab = p.attr("table:tab-color").and_then(hex_color).unwrap_or(0);
                    maps.tables.insert(name.to_string(), (hidden, tab));
                }
            }
            Some("table-cell") => {
                let mut d = StyleDef { parent: st.attr("style:parent-style-name").map(str::to_string), data: st.attr("style:data-style-name").map(str::to_string), ..Default::default() };
                if let Some(t) = st.child("style:text-properties") {
                    d.bold = t.attr("fo:font-weight").map(|w| w == "bold" || w.parse::<u32>().is_ok_and(|n| n >= 600));
                    d.italic = t.attr("fo:font-style").map(|s| s == "italic" || s == "oblique");
                    d.underline = t.attr("style:text-underline-style").map(|u| u != "none");
                    d.color = t.attr("fo:color").and_then(hex_color);
                    d.strike = t.attr("style:text-line-through-style").or(t.attr("style:text-line-through-type")).map(|s| s != "none");
                    d.double = t.attr("style:text-underline-type").map(|s| s == "double");
                    d.raised = t.attr("style:text-position").map(|p| {
                        let p = p.split_whitespace().next().unwrap_or("");
                        if p == "super" { 1 } else if p == "sub" { -1 } else { p.trim_end_matches('%').parse::<f32>().map_or(0, |v| if v > 0.0 { 1 } else { -i8::from(v < 0.0) }) }
                    });
                    // The font of the "Default" style is the workbook's own, and not one of the cell.
                    if name != "Default" {
                        d.size = half_size(t);
                        d.font = font_of(t, maps);
                    } else {
                        let (font, size) = (font_of(t, maps), half_size(t));
                        maps.usual = (font.or(maps.usual.0.take()), size.or(maps.usual.1), 0);
                    }
                }
                if let Some(p) = st.child("style:paragraph-properties") {
                    d.align = p.attr("fo:text-align").map(|a| match a {
                        "start" | "left" => 1,
                        "center" => 2,
                        "end" | "right" => 3,
                        _ => 0,
                    });
                    d.justify = p.attr("fo:text-align").map(|a| a == "justify");
                    d.indent = p.attr("fo:margin-left").map(|m| length_pt(m).unwrap_or(0.0));
                    if let Some(w) = p.attr("fo:wrap-option") {
                        d.wrap = Some(w == "wrap");
                    }
                }
                if let Some(p) = st.child("style:table-cell-properties") {
                    d.fill = p.attr("fo:background-color").map(|c| hex_color(c).unwrap_or(0));
                    d.valign = p.attr("style:vertical-align").map(|v| match v {
                        "top" => 1,
                        "middle" => 2,
                        "bottom" => 3,
                        _ => 0,
                    });
                    if let Some(w) = p.attr("fo:wrap-option") {
                        d.wrap = Some(w == "wrap");
                    }
                    d.shrink = p.attr("style:shrink-to-fit").map(|v| v == "true");
                    if p.attr("style:writing-mode").is_some_and(|m| m.starts_with("tb")) {
                        d.rotation = Some(255); // vertical (stacked) text
                    } else if let Some(angle) = p.attr("style:text-rotation-angle") {
                        if let Ok(mut a) = angle.trim().trim_end_matches("deg").parse::<f32>() {
                            if a > 180.0 {
                                a -= 360.0;
                            }
                            d.rotation = Some(a.round().clamp(-90.0, 90.0) as i16);
                        }
                    }
                    d.unlocked = p.attr("style:cell-protect").map(|v| v == "none");
                    for (i, k) in ["style:diagonal-tl-br", "style:diagonal-bl-tr"].iter().enumerate() {
                        d.diagonal[i] = p.attr(k).map(|b| border_of(b).unwrap_or_default());
                    }
                    if let Some(b) = p.attr("fo:border").and_then(border_of) {
                        d.border = [Some(b); 4];
                    }
                    for (i, side) in ["fo:border-left", "fo:border-right", "fo:border-top", "fo:border-bottom"].iter().enumerate() {
                        if let Some(b) = p.attr(side).and_then(border_of) {
                            d.border[i] = Some(b);
                        }
                    }
                }
                // Conditional formats name their style by its display name ("ConditionalStyle_1" for "ConditionalStyle_5f_1").
                if let Some(dn) = st.attr("style:display-name").filter(|dn| *dn != name) {
                    maps.cells.insert(dn.to_string(), d.clone());
                }
                let cond: Vec<_> = st.kids("style:map").filter_map(|m| Some((m.attr("style:condition")?.to_string(), m.attr("style:apply-style-name")?.to_string(), m.attr("style:base-cell-address").map(str::to_string)))).collect();
                if !cond.is_empty() {
                    maps.cond.insert(name.to_string(), cond);
                }
                maps.cells.insert(name.to_string(), d);
            }
            _ => {}
        }
    }
}

/// The first name of a list of families, without its marks.
fn first_family(t: &str) -> String {
    t.split(',').next().unwrap_or("").trim().trim_matches(['\'', '"']).to_string()
}

fn font_of(t: &Node, maps: &StyleMaps) -> Option<String> {
    let named = t.attr("style:font-name").map(|n| maps.faces.get(n).cloned().unwrap_or_else(|| n.to_string()));
    named.or_else(|| t.attr("fo:font-family").map(first_family)).filter(|f| !f.is_empty())
}

fn half_size(t: &Node) -> Option<u16> {
    let v: f32 = Some(t.attr("fo:font-size")?.trim()).map(|v| v.strip_suffix("pt").unwrap_or(v))?.parse().ok()?;
    Some((v * 2.0).round().clamp(2.0, 818.0) as u16)
}

/// A cell style resolved through its parents: (format, custom number-format text when the code is 16).
fn resolve_fmt(name: &str, maps: &StyleMaps) -> (CellFmt, Option<String>) {
    if let Some(f) = maps.done.borrow().get(name) {
        return f.clone();
    }
    let f = find_fmt(name, maps);
    maps.done.borrow_mut().insert(name.to_string(), f.clone());
    f
}

fn find_fmt(name: &str, maps: &StyleMaps) -> (CellFmt, Option<String>) {
    let mut chain: Vec<&StyleDef> = Vec::new();
    let mut cur = Some(name);
    while let Some(n) = cur {
        let Some(d) = maps.cells.get(n) else { break };
        chain.push(d);
        if chain.len() > 8 {
            break;
        }
        cur = d.parent.as_deref();
    }
    let mut f = CellFmt::default();
    let mut custom = None;
    let mut more = crate::cell_look::More::default();
    let mut double = false;
    // The most distant ancestor first, so nearer styles override it.
    for d in chain.iter().rev() {
        if let Some(b) = d.bold {
            f.bold = b;
        }
        if let Some(z) = d.size {
            f.size = if Some(z) == maps.usual.1 { 0 } else { z };
        }
        if let Some(i) = d.italic {
            f.italic = i;
        }
        if let Some(a) = d.align {
            f.align = a;
        }
        if let Some(c) = d.fill {
            f.fill = c;
        }
        if let Some(u) = d.underline {
            f.underline = u;
        }
        if let Some(c) = d.color {
            f.color = c;
        }
        if let Some(v) = d.valign {
            f.valign = v;
        }
        if let Some(w) = d.wrap {
            f.wrap = w;
        }
        if let Some(w) = d.shrink {
            f.shrink = w;
        }
        if let Some(r) = d.rotation {
            f.rotation = r;
        }
        if let Some(u) = d.unlocked {
            f.unlocked = u;
        }
        for i in 0..4 {
            if let Some(b) = d.border[i] {
                f.border[i] = b;
            }
        }
        if let Some(n) = d.data.as_deref().and_then(|n| maps.numbers.get(n)) {
            f.num = n.code;
            custom = if n.code == 16 { n.text.clone() } else { None };
        }
        if let Some(n) = &d.font {
            more.font = Some(n.clone()).filter(|n| Some(n) != maps.usual.0.as_ref());
        }
        more.strike = d.strike.unwrap_or(more.strike);
        more.raised = d.raised.unwrap_or(more.raised);
        double = d.double.unwrap_or(double);
        if let Some(j) = d.justify {
            more.horizontal = j.then_some("justify");
        }
        if let Some(i) = d.indent {
            more.indent = (i / 10.0).round().clamp(0.0, 250.0) as u32;
        }
        for (i, b) in d.diagonal.iter().enumerate() {
            if let Some(b) = b {
                let (down, up, old) = more.diagonal.unwrap_or_default();
                let on = b.style != 0;
                let (down, up) = if i == 0 { (on, up) } else { (down, on) };
                more.diagonal = (down || up).then_some((down, up, if on { *b } else { old }));
            }
        }
    }
    more.double_underline = double && f.underline;
    (crate::cell_look::with(f, &custom, &more, maps.usual.2), custom)
}

pub(crate) fn attr_count(n: &Node, key: &str) -> usize {
    n.attr(key).and_then(|v| v.parse().ok()).unwrap_or(1usize).max(1)
}

/// The raw text of a cell, and for a formula the value that the saving program calculated (shown when this engine cannot
/// calculate it). Text that would read as a number or a formula gets the mark of text (see [`crate::sheet::text_raw`]).
fn cell_text(cell: &Node) -> (String, Option<Value>) {
    let paragraphs = || cell.kids("text:p").map(ptext).collect::<Vec<_>>().join("\n");
    let number = |n: f64| if n.is_finite() { n.to_string() } else { String::new() };
    if let Some(f) = cell.attr("table:formula") {
        return (from_odf_formula(f), typed_value(cell));
    }
    let raw = match cell.attr("office:value-type") {
        _ if cell.attr("calcext:value-type") == Some("error") && crate::formula_text::ERRORS.contains(&paragraphs().as_str()) => paragraphs(),
        Some("float" | "percentage" | "currency") => cell.attr("office:value").unwrap_or("").trim().to_string(),
        Some("boolean") => (if cell.attr("office:boolean-value") == Some("true") { "TRUE" } else { "FALSE" }).to_string(),
        // Dates become day numbers (shown with the Date format), so formulas can calculate with them. All digits are
        // kept, so a time of day keeps its seconds.
        Some("date") => {
            let d = cell.attr("office:date-value").unwrap_or("");
            crate::numfmt::odf_date_serial(d).map(number).unwrap_or_else(|| crate::sheet::text_raw(d).into_owned())
        }
        // Times are durations ("PT13H30M00S") and become fractions of a day.
        Some("time") => {
            let t = cell.attr("office:time-value").unwrap_or("");
            parse_duration(t).map(number).unwrap_or_else(|| crate::sheet::text_raw(t).into_owned())
        }
        Some("string") => crate::sheet::text_raw(&cell.attr("office:string-value").map(str::to_string).unwrap_or_else(paragraphs)).into_owned(),
        _ => crate::sheet::text_raw(&paragraphs()).into_owned(),
    };
    (raw, None)
}

/// The value that a cell has in the file.
fn typed_value(cell: &Node) -> Option<Value> {
    let paragraphs = || cell.kids("text:p").map(ptext).collect::<Vec<_>>().join("\n");
    match cell.attr("office:value-type") {
        // LibreOffice writes an error as text and says so in an attribute of its own.
        _ if cell.attr("calcext:value-type") == Some("error") => Some(Value::Error(paragraphs())),
        Some("float" | "percentage" | "currency") => cell.attr("office:value").and_then(parse_number).map(Value::Number),
        Some("boolean") => Some(Value::Bool(cell.attr("office:boolean-value") == Some("true"))),
        Some("date") => cell.attr("office:date-value").and_then(crate::numfmt::odf_date_serial).map(Value::Number),
        Some("time") => cell.attr("office:time-value").and_then(parse_duration).map(Value::Number),
        Some("string") => Some(Value::Text(cell.attr("office:string-value").map(str::to_string).unwrap_or_else(paragraphs))),
        _ => None,
    }
}

/// "PT13H30M15S" (an ODF duration) as a fraction of a day.
fn parse_duration(t: &str) -> Option<f64> {
    let (sign, body) = t.strip_prefix('-').map_or((1.0, t), |b| (-1.0, b));
    let body = body.strip_prefix("PT")?;
    let (mut secs, mut num) = (0.0f64, String::new());
    for ch in body.chars() {
        match ch {
            'H' => {
                secs += num.parse::<f64>().ok()? * 3600.0;
                num.clear();
            }
            'M' => {
                secs += num.parse::<f64>().ok()? * 60.0;
                num.clear();
            }
            'S' => {
                secs += num.parse::<f64>().ok()?;
                num.clear();
            }
            c if c.is_ascii_digit() || c == '.' => num.push(c),
            _ => return None,
        }
    }
    Some(sign * secs / 86400.0)
}

/// Rows of a table in order, with their outline depth and whether a collapsed group hides them.
/// Row groups and header rows are transparent containers.
pub(crate) fn collect_rows<'a>(node: &'a Node, depth: u8, group_hidden: bool, out: &mut Vec<(&'a Node, u8, bool)>) {
    for child in &node.children {
        match child.name.as_str() {
            "table:table-row" => out.push((child, depth, group_hidden)),
            "table:table-row-group" => {
                let hidden = group_hidden || matches!(child.attr("table:visibility"), Some("collapse" | "hidden"));
                collect_rows(child, depth.saturating_add(1).min(7), hidden, out);
            }
            "table:table-header-rows" | "table:table-rows" => collect_rows(child, depth, group_hidden, out),
            _ => {}
        }
    }
}

/// Columns of a table in order, like `collect_rows`.
fn collect_cols<'a>(node: &'a Node, depth: u8, group_hidden: bool, out: &mut Vec<(&'a Node, u8, bool)>) {
    for child in &node.children {
        match child.name.as_str() {
            "table:table-column" => out.push((child, depth, group_hidden)),
            "table:table-column-group" => {
                let hidden = group_hidden || matches!(child.attr("table:visibility"), Some("collapse" | "hidden"));
                collect_cols(child, depth.saturating_add(1).min(7), hidden, out);
            }
            "table:table-header-columns" | "table:table-columns" => collect_cols(child, depth, group_hidden, out),
            _ => {}
        }
    }
}

/// Reads an .ods file.
pub fn read(bytes: &[u8]) -> Result<Workbook, String> {
    // With its password, crate::file::protect gives the package back for this reader.
    if crate::odf_crypto::is_encrypted(bytes) {
        return Err(crate::office_crypto::PASSWORD_NEEDED.into());
    }
    // A damaged list of parts at the end of the file: the parts are read from their own headers instead.
    let zip = zip::ZipArchive::new(Cursor::new(bytes)).ok();
    let salvaged: HashMap<String, Vec<u8>> = if zip.is_none() { crate::zip_salvage::salvage(bytes).into_iter().collect() } else { HashMap::new() };
    if zip.is_none() && salvaged.is_empty() {
        return Err("Not an OpenDocument file".into());
    }
    let zip = std::cell::RefCell::new(zip);
    let raw = |name: &str| -> Option<Vec<u8>> {
        Some(match zip.borrow_mut().as_mut() {
            Some(zip) => {
                let f = zip.by_name(name).ok()?;
                let mut v = Vec::new();
                f.take(MAX_PART).read_to_end(&mut v).ok()?;
                v
            }
            None => salvaged.get(name)?.clone(),
        })
    };
    let part = |name: &str| -> Option<Node> { xml::parse(&raw(name)?).ok() };
    let content = part("content.xml").ok_or("Not an OpenDocument file")?;
    let views = part("settings.xml").map(|st| sheet_views(&st)).unwrap_or_default();
    let mut maps = StyleMaps::default();
    let styles = part("styles.xml");
    if let Some(s) = &styles {
        collect_styles(s, &mut maps);
    }
    let pages = crate::ods_page::Pages::new(styles.as_ref(), &content);
    collect_styles(&content, &mut maps);
    if maps.usual.0.is_some() || maps.usual.1.is_some() {
        maps.usual.2 = crate::cell_look::usual(maps.usual.0.as_deref().unwrap_or("Liberation Sans"), maps.usual.1.unwrap_or(20));
    }

    let vdefs: HashMap<String, crate::sheet::Validation> = content.all("table:content-validation").iter().filter_map(|v| Some((v.attr("table:name")?.to_string(), validation_def(v)?))).collect();
    let tables: Vec<&Node> = match content.all("office:spreadsheet").first() {
        Some(sp) => sp.kids("table:table").collect(),
        None => content.all("table:table"),
    };
    let mut sheets: Vec<Sheet> = Vec::new();
    let names = std::sync::Arc::new(read_names(&name_nodes(&content, false)));
    let mut room = MAX_FILLED;
    for t in tables.iter().copied() {
        let mut sh = Sheet::named(t.attr("table:name").unwrap_or(&format!("Sheet{}", sheets.len() + 1)));
        sh.names = names.clone();
        sh.libre = true;
        sh.usual_look = maps.usual.2;
        let char_pt = (crate::sheet_grid::digit_px(&sh) * 0.75) as f32;
        sh.own_names = read_names(&name_nodes(t, true));
        // Sheet state: hidden/tab colour ride on the table style, protection on the table itself.
        if let Some((hidden, tab)) = t.attr("table:style-name").and_then(|n| maps.tables.get(n)) {
            sh.hidden = *hidden;
            sh.tab_color = *tab;
        }
        sh.protected = t.attr("table:protected") == Some("true");
        let mut setup = pages.setup(t);
        // Columns: widths, hidden columns and outline groups.
        let mut col_nodes = Vec::new();
        collect_cols(t, 0, false, &mut col_nodes);
        let mut col = 0u32;
        // The formats that columns give to their cells: (first column, column after the last, format, custom number format).
        // LibreOffice writes no style on a cell that has the style of its column.
        let mut col_fmts: Vec<(usize, usize, CellFmt, Option<String>)> = Vec::new();
        let mut col_maps: Vec<(usize, usize, &str)> = Vec::new();
        for (tc, depth, group_hidden) in col_nodes {
            let n = tc.attr("table:number-columns-repeated").and_then(|v| v.parse::<u32>().ok()).unwrap_or(1);
            let hidden = group_hidden || matches!(tc.attr("table:visibility"), Some("collapse" | "hidden"));
            let width = tc.attr("table:style-name").and_then(|sn| maps.col_widths.get(sn)).copied();
            if col > 0 && col < 16384 && pages.breaks(tc.attr("table:style-name")) {
                setup.get_or_insert_default().col_breaks.push(col);
            }
            if width.is_some() || hidden || depth > 0 {
                for k in 0..n.min(16384u32.saturating_sub(col)) {
                    if let Some(w) = width {
                        sh.set_col_width(col + k, Some(w / char_pt));
                    }
                    if hidden {
                        sh.hidden_cols.insert(col + k);
                    }
                    if depth > 0 {
                        sh.col_outline.insert(col + k, depth);
                    }
                }
            }
            if let Some(name) = tc.attr("table:default-cell-style-name") {
                let (fmt, custom) = resolve_fmt(name, &maps);
                if maps.cond.contains_key(name) {
                    col_maps.push((col as usize, col.saturating_add(n) as usize, name));
                }
                if !fmt.is_plain() {
                    sh.bands.add(false, col, col.saturating_add(n).min(16_384) - 1, fmt, custom.clone());
                    col_fmts.push((col as usize, col.saturating_add(n) as usize, fmt, custom));
                }
            }
            col = col.saturating_add(n);
            if col > 16384 {
                break;
            }
        }
        let mut row_nodes = Vec::new();
        collect_rows(t, 0, false, &mut row_nodes);
        let mut r = 0usize;
        // The array formulas whose cells can still come: first row and column, last row and column.
        let mut arrays: Vec<[u32; 4]> = Vec::new();
        // Cells that carry a validation, as (name, row, last row, column, last column).
        let mut vspans: Vec<(String, u32, u32, u32, u32)> = Vec::new();
        // The same for cells whose style has conditions.
        let mut cspans: Vec<(String, u32, u32, u32, u32)> = Vec::new();
        for (row, depth, group_hidden) in row_nodes {
            let rep = attr_count(row, "table:number-rows-repeated");
            // Row state: visibility (collapse = hidden by hand or group, filter = filtered out),
            // height from the row style, outline depth from the enclosing groups.
            let visibility = row.attr("table:visibility");
            let height = row.attr("table:style-name").and_then(|sn| maps.row_heights.get(sn)).copied();
            if r > 0 && r < 1_048_576 && pages.breaks(row.attr("table:style-name")) {
                setup.get_or_insert_default().row_breaks.push(r as u32);
            }
            if group_hidden || matches!(visibility, Some("collapse" | "hidden")) || height.is_some() || depth > 0 {
                for k in 0..rep.min(16384) {
                    let rr = (r + k) as u32;
                    if r.saturating_add(k) >= 1_048_576 {
                        break;
                    }
                    if group_hidden || matches!(visibility, Some("collapse" | "hidden")) {
                        sh.hidden_rows.insert(rr);
                    }
                    if let Some(h) = height {
                        sh.row_heights.insert(rr, h);
                    }
                    if depth > 0 {
                        sh.row_outline.insert(rr, depth);
                    }
                }
            }
            // A row can give a format to its cells too; it comes before the one of the column.
            let row_fmt = row.attr("table:default-cell-style-name").map(|name| resolve_fmt(name, &maps));
            let mut cells: Vec<(usize, String, CellFmt, Option<String>, Option<Value>)> = Vec::new();
            let mut comments: Vec<(usize, String)> = Vec::new();
            let mut links: Vec<(usize, crate::sheet_extra::Link)> = Vec::new();
            let mut c = 0usize;
            arrays.retain(|a| a[2] >= r as u32);
            let mut array_values: Vec<((u32, u32), Value)> = Vec::new();
            for cell in row.children.iter().filter(|n| n.name == "table:table-cell" || n.name == "table:covered-table-cell") {
                let crep = attr_count(cell, "table:number-columns-repeated");
                if let Some(l) = cell.all("text:a").first().and_then(|a| a.attr("xlink:href")).filter(|_| c < 16_384) {
                    // A place in the file: "#Sheet2.A1".
                    let (address, place) = l.split_once('#').unwrap_or((l, ""));
                    let place = match place.rsplit_once('.') {
                        Some((sheet, cell)) if address.is_empty() && parse_ref(cell).is_some() => format!("{}!{cell}", sheet.trim_start_matches('$')),
                        _ => place.to_string(),
                    };
                    links.push((c, crate::sheet_extra::Link { address: address.to_string(), place, tip: String::new() }));
                }
                if let Some(vn) = cell.attr("table:content-validation-name") {
                    if r < 1_048_576 && c < 16_384 {
                        let (r2, c2) = (r.saturating_add(rep - 1).min(1_048_575) as u32, c.saturating_add(crep - 1).min(16_383) as u32);
                        vspans.push((vn.to_string(), r as u32, r2, c as u32, c2));
                    }
                }
                let (cs, rs) = (attr_count(cell, "table:number-columns-spanned"), attr_count(cell, "table:number-rows-spanned"));
                // A merge is kept inside the sheet, whatever span the file gives.
                if cell.name == "table:table-cell" && (cs > 1 || rs > 1) && r < 1_048_576 && c < 16_384 {
                    let (r2, c2) = ((r.saturating_add(rs - 1)).min(1_048_575), (c.saturating_add(cs - 1)).min(16_383));
                    if r2 > r || c2 > c {
                        sh.merges.push([r as u32, c as u32, r2 as u32, c2 as u32]);
                    }
                }
                // A cell note: office:annotation with its paragraphs.
                if cell.name == "table:table-cell" {
                    if let Some(note) = cell.child("office:annotation") {
                        let text = note.kids("text:p").map(ptext).collect::<Vec<_>>().join("\n");
                        if !text.is_empty() && c < 16_384 {
                            comments.push((c, text));
                        }
                    }
                }
                let (mut text, saved) = cell_text(cell);
                // An array formula and the cells that it fills; the values of those come from the formula again.
                let spans = |k: &str| cell.attr(k).and_then(|v| v.trim().parse::<u32>().ok()).unwrap_or(0);
                let (ar, ac) = (spans("table:number-matrix-rows-spanned"), spans("table:number-matrix-columns-spanned"));
                if text.starts_with('=') && (ar > 0 || ac > 0) && r < 1_048_576 && c < 16_384 {
                    let a = [r as u32, c as u32, (r as u32).saturating_add(ar.max(1) - 1), (c as u32).saturating_add(ac.max(1) - 1)];
                    arrays.push(a);
                } else if !text.is_empty() && !text.starts_with('=') {
                    if let Some(a) = arrays.iter().find(|a| r as u32 >= a[0] && c as u32 >= a[1] && c as u32 <= a[3]) {
                        let v = typed_value(cell).unwrap_or_else(|| Value::Text(text.clone()));
                        for rr in r..r.saturating_add(rep).min(a[2] as usize + 1) {
                            array_values.extend((c..c.saturating_add(crep).min(a[3] as usize + 1)).map(|cc| ((rr as u32, cc as u32), v.clone())));
                        }
                        text.clear();
                    }
                }
                let last = c.saturating_add(crep).min(16_384);
                if !maps.cond.is_empty() && r < 1_048_576 && cspans.len() < 20_000 {
                    let r2 = (r.saturating_add(rep) - 1).min(1_048_575) as u32;
                    let mut span = |name: &str, a: usize, b: usize| {
                        if a < b && maps.cond.contains_key(name) {
                            cspans.push((name.to_string(), r as u32, r2, a as u32, b as u32 - 1));
                        }
                    };
                    match cell.attr("table:style-name").or(row.attr("table:default-cell-style-name")) {
                        Some(name) => span(name, c, last),
                        None => col_maps.iter().for_each(|k| span(k.2, c.max(k.0), last.min(k.1))),
                    }
                }
                if !text.is_empty() {
                    // An equal run is never cut short: the rest of the data would be lost at the next save.
                    let filled = last.saturating_sub(c).saturating_mul(rep.min(1_048_576usize.saturating_sub(r)));
                    room = room.checked_sub(filled).ok_or("This workbook has too many filled cells for Voffice.")?;
                }
                // The format of the cell itself, else the row's, else the columns' (a run can cross columns with different ones).
                let own = cell.attr("table:style-name").map(|n| resolve_fmt(n, &maps)).or_else(|| row_fmt.clone());
                let mut from = c;
                while from < last {
                    let (mut to, mut fmt, mut custom) = (last, CellFmt::default(), None);
                    let mut shared = false;
                    if let Some((f, t)) = &own {
                        (fmt, custom) = (*f, t.clone());
                    } else if let Some(k) = col_fmts.iter().find(|k| k.1 > from) {
                        if k.0 <= from {
                            (to, fmt, custom) = (k.1.min(last), k.2, k.3.clone());
                            shared = true;
                        } else {
                            to = k.0.min(last);
                        }
                    }
                    if fmt.num == 0 {
                        // A typed value with no data style still shows in its own format.
                        match cell.attr("office:value-type") {
                            Some("date") if crate::numfmt::odf_date_serial(cell.attr("office:date-value").unwrap_or("")).is_some() => fmt.num = 5,
                            Some("time") => fmt.num = 8,
                            Some("currency") => {
                                fmt.num = match cell.attr("office:currency") {
                                    Some("USD") => 7,
                                    Some("INR") => 6,
                                    _ => 0,
                                }
                            }
                            _ => {}
                        }
                    }
                    // A styled empty run of more than a screen is a column- or row-wide format, which the engine cannot
                    // represent. From a column, an empty cell takes only what shows there.
                    let over = own.is_some() && fmt.is_plain() && col_fmts.iter().any(|k| k.0 < to && k.1 > from);
                    let empty = (!fmt.is_plain() || over) && crep <= MAX_COL_REPEAT && rep <= MAX_ROW_REPEAT && (!shared || fmt.border != CellFmt::default().border);
                    if !text.is_empty() || empty {
                        for cc in from..to {
                            cells.push((cc, text.clone(), fmt, custom.clone(), saved.clone()));
                        }
                    }
                    from = to;
                }
                c = c.saturating_add(crep);
            }
            for k in 0..rep {
                if r.saturating_add(k) >= 1_048_576 {
                    break;
                }
                for (cc, v, f, custom, saved) in &cells {
                    let at = ((r + k) as u32, *cc as u32);
                    match arrays.iter().find(|a| (a[0], a[1]) == at) {
                        Some(a) if v.starts_with('=') => sh.set_array_formula(at.0, at.1, v, a[2] - a[0] + 1, a[3] - a[1] + 1),
                        None if v.starts_with('=') => sh.set_plain_formula(at.0, at.1, v, true),
                        _ => sh.set(at.0, at.1, v),
                    }
                    if let Some(saved) = saved.clone().filter(|_| v.starts_with('=')) {
                        sh.saved_values.insert(((r + k) as u32, *cc as u32), saved);
                    }
                    sh.put_fmt((r + k) as u32, *cc as u32, *f);
                    if let Some(text) = custom {
                        sh.num_fmt_text.insert(((r + k) as u32, *cc as u32), text.clone());
                    }
                }
                if k == 0 {
                    for (cc, l) in links.drain(..) {
                        sh.extras.entry((r as u32, cc as u32)).or_default().link = Some(std::sync::Arc::new(l));
                    }
                    for (cc, text) in &comments {
                        sh.comments.insert((r as u32, *cc as u32), text.clone());
                    }
                }
                if cells.is_empty() {
                    break;
                }
            }
            sh.saved_values.extend(array_values);
            r = r.saturating_add(rep);
        }
        read_cond(t, &maps, &mut sh);
        if sh.cond.is_empty() {
            mapped_cond(cspans, &maps, &mut sh);
        }
        for (name, rect) in validation_rects(vspans) {
            if let Some(v) = vdefs.get(&name) {
                sh.validations.push(crate::sheet::Validation { r1: rect[0], c1: rect[1], r2: rect[2], c2: rect[3], ..v.clone() });
            }
        }
        if let Some(&(rows, cols, hide_grid)) = views.get(&sh.name) {
            sh.freeze_rows = rows;
            sh.freeze_cols = cols;
            sh.hide_gridlines = hide_grid;
        }
        if let Some(p) = &setup {
            p.put(&mut sh);
        }
        sheets.push(sh);
    }
    crate::ods_objects::read(bytes, &content, styles.as_ref(), &tables, &mut sheets, &mut |obj, sheet, place| {
        let doc = part(&format!("{obj}/content.xml"))?;
        let styles = part(&format!("{obj}/styles.xml"));
        let means = crate::odf_plot::means_of(&styles.iter().collect::<Vec<_>>(), &|href| crate::picture_mean::of(&raw(&format!("{obj}/{}", href.trim_start_matches("./")))?));
        crate::odf_plot::read(&doc, &means).and_then(|p| crate::charts::of_plot(p, sheet, place)).or_else(|| chart_spec(&doc).map(Ok))
    });
    let linked = std::sync::Arc::new(crate::sheet_linked::Linked::from_odf(&mut sheets));
    let rules = std::sync::Arc::new(crate::sheet_calc::CalcRules::of_odf(content.all("table:calculation-settings").first().copied()));
    sheets.iter_mut().for_each(|s| (s.linked, s.rules) = (linked.clone(), rules.clone()));
    // Workbook named ranges / expressions, the same list on every sheet.
    if let Some(sp) = content.all("office:spreadsheet").first() {
        for db in sp.all("table:database-range") {
            read_filter(db, &mut sheets);
        }
    }
    if sheets.is_empty() {
        let mut sh = Sheet::named("Sheet1");
        sh.names = names;
        sheets.push(sh);
    }
    let own: Vec<(String, Vec<String>)> = sheets.iter().filter(|s| !s.own_names.is_empty()).map(|s| (s.name.clone(), s.own_names.iter().map(|n| n.0.clone()).collect())).collect();
    if !own.is_empty() {
        let sheet = |s: &str, name: &str| {
            let l = own.iter().find(|o| o.0.to_lowercase() == s.to_lowercase())?;
            l.1.iter().any(|n| n.eq_ignore_ascii_case(name)).then(|| crate::refs::sheet_ref_name(&l.0))
        };
        sheets.iter_mut().for_each(|s| s.reword(&|f| crate::formula_text::names_of_sheets(f, &sheet)));
    }
    sheets.iter_mut().for_each(Sheet::keep_in_range);
    Ok(Workbook { sheets })
}

/// The ranges and expressions with a name of the workbook, or (`own`) of one table, in document order.
fn name_nodes(content: &Node, own: bool) -> Vec<&Node> {
    fn walk<'a>(n: &'a Node, out: &mut Vec<&'a Node>) {
        for c in &n.children {
            match c.name.as_str() {
                "table:table" => {}
                "table:named-range" | "table:named-expression" => out.push(c),
                // A database range with a name of its own: formulas use it as a name.
                "table:database-range" if c.attr("table:name").is_some_and(|n| !n.starts_with("__")) => out.push(c),
                _ => walk(c, out),
            }
        }
    }
    let mut out = Vec::new();
    if own {
        content.kids("table:named-expressions").for_each(|n| walk(n, &mut out));
    } else {
        walk(content, &mut out);
    }
    out
}

/// Workbook names from table:named-expressions: ranges become "Sheet!$A$1:$B$2", expressions their formula text.
fn read_names(nodes: &[&Node]) -> Vec<(String, String)> {
    let mut names: Vec<(String, String)> = Vec::new();
    let mut push = |name: &str, text: String| {
        if name.starts_with('_') || matches!(name, "Print_Area" | "Print_Titles") {
            return;
        }
        if !names.iter().any(|(n, _)| n.eq_ignore_ascii_case(name)) {
            names.push((name.to_string(), text));
        }
    };
    for node in nodes {
        let (r0, c0) = node.attr("table:base-cell-address").and_then(odf_cell).unwrap_or_default();
        if node.name == "table:database-range" {
            let (Some(name), Some(addr)) = (node.attr("table:name"), node.attr("table:target-range-address")) else { continue };
            let Some((r1, c1, r2, c2)) = odf_range(addr) else { continue };
            let sheet = odf_address_sheet(addr.split(':').next().unwrap_or(addr)).unwrap_or_default();
            let corner = |r: u32, c: u32| format!("${}${}", crate::refs::col_name(c), r + 1);
            push(name, format!("{}!{}:{}", crate::refs::sheet_ref_name(&sheet), corner(r1, c1), corner(r2, c2)));
        } else if node.name == "table:named-range" {
            let (Some(name), Some(addr)) = (node.attr("table:name"), node.attr("table:cell-range-address")) else { continue };
            let Some((r1, c1, r2, c2)) = odf_range(addr) else { continue };
            let sheet = odf_address_sheet(addr.split(':').next().unwrap_or(addr)).unwrap_or_default();
            let abs = |r: u32, c: u32| format!("${}${}", crate::refs::col_name(c), r + 1);
            // A part without "$" is a distance from the base cell.
            let cells = addr.replace(|c| c == '$' || c == '.', "") != addr.replace('.', "") && addr.rsplit('.').next().is_some_and(|c| c.matches('$').count() == 2);
            let on = if sheet.is_empty() { String::new() } else { format!("{}!", crate::refs::sheet_ref_name(&sheet)) };
            let text = if !cells {
                crate::refs::unbased(from_odf_formula(&format!("of:=[{addr}]")).trim_start_matches('='), r0, c0)
            } else if addr.contains(':') {
                format!("{on}{}:{}", abs(r1, c1), abs(r2, c2))
            } else {
                // Without a sheet it is the cell of the sheet that has the formula.
                format!("{on}{}", abs(r1, c1))
            };
            push(name, text);
        } else {
            let (Some(name), Some(expr)) = (node.attr("table:name"), node.attr("table:expression")) else { continue };
            let text = from_odf_formula(expr);
            push(name, crate::refs::unbased(text.strip_prefix('=').unwrap_or(&text), r0, c0));
        }
    }
    names
}

/// One side of an ODF range address ("Rules.$B$4") as (row, column).
fn odf_cell(a: &str) -> Option<(u32, u32)> {
    let cell = a.rsplit_once('.').map(|(_, c)| c).unwrap_or(a);
    parse_ref(&cell.replace('$', ""))
}

/// Splits "a,b" at the first comma outside quotes.
fn split_args(s: &str) -> (String, String) {
    let mut q = false;
    for (i, ch) in s.char_indices() {
        match ch {
            '"' => q = !q,
            ',' | ';' if !q => return (s[..i].to_string(), s[i + 1..].to_string()),
            _ => {}
        }
    }
    (s.to_string(), String::new())
}

/// A condition operand as LibreOffice writes it: "text" in quotes (inner quotes are not doubled), a number, or an expression.
fn odf_operand(v: &str) -> String {
    let v = v.trim();
    if v.len() >= 2 && v.starts_with('"') && v.ends_with('"') {
        v[1..v.len() - 1].replace("\"\"", "\"")
    } else if v.parse::<f64>().is_ok() {
        v.to_string()
    } else {
        from_odf_formula(&format!("of:={v}"))
    }
}

/// The reverse of `odf_operand`.
fn odf_operand_out(v: &str) -> String {
    if v.starts_with('=') {
        let f = to_odf_formula(v);
        f.strip_prefix("of:=").map_or(f.clone(), str::to_string)
    } else if v.trim().parse::<f64>().is_ok() {
        v.trim().to_string()
    } else {
        format!("\"{v}\"")
    }
}

/// LibreOffice's conditional formats of a table (calcext:conditional-format): plain conditions,
/// data bars, colour scales, icon sets and top/bottom/average conditions.
fn read_cond(t: &Node, maps: &StyleMaps, sh: &mut Sheet) {
    for cf in t.all("calcext:conditional-format") {
        read_format(cf, maps, sh);
    }
}

/// The conditions that the styles of cells hold (`style:map`), as other programs write them. `cells`: the cells of each such style.
fn mapped_cond(cells: Vec<(String, u32, u32, u32, u32)>, maps: &StyleMaps, sh: &mut Sheet) {
    for (name, [r1, c1, r2, c2]) in validation_rects(cells) {
        let at = |r, c| format!("S.{}", ref_name(r, c));
        let mut f = Node::new("calcext:conditional-format", &[("calcext:target-range-address", &format!("{}:{}", at(r1, c1), at(r2, c2)))]);
        for (condition, style, base) in maps.cond.get(&name).into_iter().flatten() {
            let v = condition.trim();
            let v = v.split_once(':').filter(|(p, _)| p.chars().all(|c| c.is_ascii_alphanumeric())).map_or(v, |(_, v)| v);
            let v = match v.strip_prefix("cell-content()").or(v.strip_prefix("cell-content-is-")) {
                Some(v) => v.trim().to_string(),
                None => match v.strip_prefix("is-true-formula(") {
                    Some(v) => format!("formula-is({v}"),
                    None => continue,
                },
            };
            f.add(Node::new("calcext:condition", &[("calcext:apply-style-name", style), ("calcext:value", &v), ("calcext:base-cell-address", base.as_deref().unwrap_or(&at(r1, c1)))]));
        }
        read_format(&f, maps, sh);
    }
}

fn read_format(cf: &Node, maps: &StyleMaps, sh: &mut Sheet) {
    {
        let Some(target) = cf.attr("calcext:target-range-address") else { return };
        let ranges: Vec<[u32; 4]> = target
            .split_whitespace()
            .filter_map(|part| {
                let (a, b) = part.split_once(':').map(|(a, b)| (odf_cell(a), odf_cell(b))).unwrap_or((odf_cell(part), odf_cell(part)));
                let (a, b) = (a?, b?);
                Some([a.0.min(b.0), a.1.min(b.1), a.0.max(b.0), a.1.max(b.1)])
            })
            .collect();
        // The formulas are written for one cell; each range has them for its first cell.
        let push = |base: crate::sheet::CondRule, from: Option<(u32, u32)>, sh: &mut Sheet| {
            for r in &ranges {
                let (down, right) = from.map_or((0, 0), |f| (i64::from(r[0]) - i64::from(f.0), i64::from(r[1]) - i64::from(f.1)));
                let moved = |v: &str| if v.starts_with('=') && (down, right) != (0, 0) { crate::refs::offset(v, down, right) } else { v.to_string() };
                sh.cond.push(crate::sheet::CondRule { r1: r[0], c1: r[1], r2: r[2], c2: r[3], v1: moved(&base.v1), v2: moved(&base.v2), ..base.clone() });
            }
        };
        for child in &cf.children {
            match child.name.as_str() {
                "calcext:data-bar" => {
                    let bound = |ty: &str, val: &str| -> String {
                        match child.attr(ty) {
                            Some("value" | "percent" | "percentile" | "formula") => child.attr(val).unwrap_or("").to_string(),
                            _ => String::new(),
                        }
                    };
                    push(
                        crate::sheet::CondRule {
                            kind: 1,
                            v1: bound("calcext:min-type", "calcext:min-value"),
                            v2: bound("calcext:max-type", "calcext:max-value"),
                            fill: child.attr("calcext:positive-color").and_then(hex_color).unwrap_or(0),
                            ..Default::default()
                        },
                        None,
                        sh,
                    );
                }
                "calcext:color-scale" => {
                    let entries: Vec<&Node> = child.kids("calcext:color-scale-entry").collect();
                    let colors: Vec<u32> = entries.iter().map(|e| e.attr("calcext:color").and_then(hex_color).unwrap_or(0)).collect();
                    if colors.len() < 2 {
                        continue;
                    }
                    let mut base = crate::sheet::CondRule { kind: 2, fill: colors[0], ..Default::default() };
                    if colors.len() >= 3 {
                        base.color2 = colors[1];
                        base.color3 = colors[2];
                        base.v1 = entries[1].attr("calcext:value").unwrap_or("50").to_string();
                    } else {
                        base.color3 = colors[1];
                    }
                    push(base, None, sh);
                }
                "calcext:icon-set" => {
                    let name = child.attr("calcext:icon-set-type").unwrap_or("3Arrows");
                    let op = if name.contains("Flag") {
                        2
                    } else if name.contains("Arrow") {
                        0
                    } else {
                        1
                    };
                    let vals: Vec<String> = child.kids("calcext:icon-set-entry").map(|e| e.attr("calcext:value").unwrap_or("0").to_string()).collect();
                    let rest: Vec<&str> = vals.iter().skip(1).map(String::as_str).collect();
                    let is_default = rest == ["33", "67"] || rest == ["25", "50", "75"] || rest == ["20", "40", "60", "80"];
                    push(
                        crate::sheet::CondRule {
                            kind: 3,
                            op,
                            v1: if is_default { String::new() } else { rest.join(",") },
                            ..Default::default()
                        },
                        None,
                        sh,
                    );
                }
                "calcext:date-is" => {
                    let Some(p) = child.attr("calcext:date").and_then(|d| PERIODS.iter().find(|p| p.0 == d)) else { continue };
                    let f = child.attr("calcext:style").map(|n| resolve_fmt(n, maps).0).unwrap_or_default();
                    push(crate::sheet::CondRule { kind: 6, op: 7, v1: p.1.into(), fill: f.fill, color: f.color, bold: f.bold, ..Default::default() }, None, sh);
                }
                "calcext:condition" => {
                    let Some(v) = child.attr("calcext:value") else { continue };
                    let v = v.trim();
                    let mut base = crate::sheet::CondRule::default();
                    // Top/bottom/average conditions carry a style like cell rules do.
                    let top_bottom = |v: &str| -> Option<(u8, String, String)> {
                        for (prefix, op, pct) in [
                            ("top-elements(", 0, ""),
                            ("bottom-elements(", 1, ""),
                            ("top-percent(", 0, "%"),
                            ("bottom-percent(", 1, "%"),
                        ] {
                            if let Some(n) = v.strip_prefix(prefix).and_then(|a| a.strip_suffix(')')) {
                                return Some((op, n.trim().to_string(), pct.to_string()));
                            }
                        }
                        match v {
                            "above-average" | "above-equal-average" => Some((2, String::new(), String::new())),
                            "below-average" | "below-equal-average" => Some((3, String::new(), String::new())),
                            _ => None,
                        }
                    };
                    if let Some((op, v1, v2)) = top_bottom(v) {
                        base.kind = 4;
                        base.op = op;
                        base.v1 = v1;
                        base.v2 = v2;
                    } else if let Some(a) = v.strip_prefix("not-between(").and_then(|a| a.strip_suffix(')')) {
                        let (x, y) = split_args(a);
                        (base.op, base.v1, base.v2) = (7, odf_operand(&x), odf_operand(&y));
                    } else if let Some(a) = v.strip_prefix("between(").and_then(|a| a.strip_suffix(')')) {
                        let (x, y) = split_args(a);
                        (base.op, base.v1, base.v2) = (6, odf_operand(&x), odf_operand(&y));
                    } else if let Some(a) = v.strip_prefix("contains-text(").and_then(|a| a.strip_suffix(')')) {
                        (base.op, base.v1) = (8, odf_operand(a));
                    } else if let Some(f) = v.strip_prefix("formula-is(").and_then(|a| a.strip_suffix(')')) {
                        // The blank rules are formulas too; anything else is a formula rule kept as written.
                        match f.strip_prefix("LEN(TRIM(").and_then(|a| a.rsplit_once("))")) {
                            Some((_, "=0")) => base.op = 9,
                            Some((_, ">0")) => base.op = 10,
                            _ => {
                                base.kind = 5;
                                base.v1 = from_odf_formula(&format!("of:={f}"));
                            }
                        }
                    } else if let Some((op, a)) = [("not-contains-text(", 2), ("begins-with(", 3), ("ends-with(", 4), ("begins-with-text(", 3), ("ends-with-text(", 4)].iter().find_map(|(p, op)| Some((*op, v.strip_prefix(p)?.strip_suffix(')')?))) {
                        (base.kind, base.op, base.v1) = (6, op, odf_operand(a));
                    } else if let Some(op) = ["duplicate", "unique", "", "", "", "is-error", "is-no-error"].iter().position(|t| *t == v) {
                        (base.kind, base.op) = (6, op as u8);
                    } else if v == "is-blank" || v == "is-no-blank" {
                        base.op = if v == "is-blank" { 9 } else { 10 };
                    } else {
                        let ops = [(">=", 2), ("<=", 3), ("!=", 5), ("<>", 5), (">", 0), ("<", 1), ("=", 4)];
                        let Some(&(sym, op)) = ops.iter().find(|(sym, _)| v.starts_with(sym)) else { continue };
                        (base.op, base.v1) = (op, odf_operand(&v[sym.len()..]));
                    }
                    let f = child.attr("calcext:apply-style-name").map(|n| resolve_fmt(n, maps).0).unwrap_or_default();
                    base.fill = f.fill;
                    base.color = f.color;
                    base.bold = f.bold;
                    push(base, child.attr("calcext:base-cell-address").and_then(odf_cell), sh);
                }
                _ => {}
            }
        }
    }
}

/// A validation's rule from its ODF condition (its cells are found from the cells that name it).
fn validation_def(v: &Node) -> Option<crate::sheet::Validation> {
    let cond = v.attr("table:condition")?;
    let cond = cond.split_once(':').filter(|(p, _)| !p.contains('(')).map(|(_, c)| c).unwrap_or(cond).trim();
    let em = v.child("table:error-message");
    let mut out = crate::sheet::Validation {
        allow_blank: v.attr("table:allow-empty-cell") == Some("true"),
        error_title: em.and_then(|e| e.attr("table:title")).unwrap_or("").to_string(),
        error: em.map(|e| e.kids("text:p").map(|p| p.text.as_str()).collect::<Vec<_>>().join("\n")).unwrap_or_default(),
        ..Default::default()
    };
    if let Some(a) = cond.strip_prefix("cell-content-is-in-list(").and_then(|a| a.strip_suffix(')')) {
        out.kind = 0;
        if a.trim_start().starts_with('"') {
            let mut q = false;
            let mut cur = String::new();
            for ch in a.chars() {
                match ch {
                    '"' => q = !q,
                    ';' | ',' if !q => out.items.push(std::mem::take(&mut cur)),
                    _ if q => cur.push(ch),
                    _ => {}
                }
            }
            out.items.push(cur);
            out.items.retain(|i| !i.is_empty());
        } else {
            out.v1 = from_odf_formula(&format!("of:={a}"));
        }
        return Some(out);
    }
    // "<type>() and <test>", or a text-length test on its own.
    let (kind, test) = if let Some(t) = cond.strip_prefix("cell-content-is-whole-number() and ") {
        (1, t)
    } else if let Some(t) = cond.strip_prefix("cell-content-is-decimal-number() and ") {
        (2, t)
    } else if cond.starts_with("cell-content-text-length") {
        (3, cond)
    } else if let Some(t) = cond.strip_prefix("cell-content-is-date() and ") {
        (4, t)
    } else if let Some(t) = cond.strip_prefix("cell-content-is-time() and ") {
        (5, t)
    } else if let Some(f) = cond.strip_prefix("is-true-formula(").and_then(|f| f.strip_suffix(')')) {
        (out.kind, out.v1) = (6, from_odf_formula(&format!("of:={f}")));
        return Some(out);
    } else {
        return None;
    };
    out.kind = kind;
    let test = test.trim_start_matches("cell-content-text-length").trim_start_matches("cell-content").trim_start_matches("()");
    if let Some(a) = test.strip_prefix("-is-not-between(").and_then(|a| a.strip_suffix(')')) {
        let (x, y) = split_args(a);
        (out.op, out.v1, out.v2) = (7, odf_operand(&x), odf_operand(&y));
    } else if let Some(a) = test.strip_prefix("-is-between(").and_then(|a| a.strip_suffix(')')) {
        let (x, y) = split_args(a);
        (out.op, out.v1, out.v2) = (6, odf_operand(&x), odf_operand(&y));
    } else {
        let ops = [(">=", 2), ("<=", 3), ("!=", 5), ("<>", 5), (">", 0), ("<", 1), ("=", 4)];
        let &(sym, op) = ops.iter().find(|(sym, _)| test.starts_with(sym))?;
        (out.op, out.v1) = (op, odf_operand(&test[sym.len()..]));
    }
    Some(out)
}

/// Rectangles covering the cells that name each validation: runs along a row, then equal runs on consecutive rows joined.
fn validation_rects(spans: Vec<(String, u32, u32, u32, u32)>) -> Vec<(String, [u32; 4])> {
    let mut out: Vec<(String, [u32; 4])> = Vec::new();
    for (name, r1, r2, c1, c2) in spans {
        // Join with the rectangle to the left (same rows) or above (same columns, next row).
        if let Some(e) = out.iter_mut().rev().find(|(n, e)| *n == name && ((e[0] == r1 && e[2] == r2 && e[3] + 1 == c1) || (e[1] == c1 && e[3] == c2 && e[2] + 1 == r1))) {
            if e.1[0] == r1 && e.1[2] == r2 && e.1[3] + 1 == c1 { e.1[3] = c2 } else { e.1[2] = r2 }
            continue;
        }
        out.push((name, [r1, c1, r2, c2]));
    }
    // Rows that were joined into runs one row at a time can now join vertically.
    let mut merged: Vec<(String, [u32; 4])> = Vec::new();
    for (n, e) in out {
        if let Some(m) = merged.iter_mut().find(|(mn, m)| *mn == n && m[1] == e[1] && m[3] == e[3] && m[2] + 1 == e[0]) {
            m.1[2] = e[2];
        } else {
            merged.push((n, e));
        }
    }
    merged
}

/// The content-validations element for the workbook; validations are named val1, val2… in sheet order.
fn validations_xml(wb: &Workbook) -> String {
    let mut sb = String::new();
    let mut k = 0;
    for s in &wb.sheets {
        let n = odf_sheet_name(&s.name);
        for v in &s.validations {
            k += 1;
            let num = |x: &str| odf_operand_out(x);
            let test = match v.op {
                6 => format!("-is-between({},{})", num(&v.v1), num(&v.v2)),
                7 => format!("-is-not-between({},{})", num(&v.v1), num(&v.v2)),
                op => format!("(){}{}", [">", "<", ">=", "<=", "=", "!="][(op as usize).min(5)], num(&v.v1)),
            };
            let cond = match v.kind {
                0 if v.v1.starts_with('=') => format!("of:cell-content-is-in-list({})", to_odf_formula(&v.v1).trim_start_matches("of:=")),
                0 => format!("of:cell-content-is-in-list({})", v.items.iter().map(|i| format!("\"{}\"", i.replace('"', "\"\""))).collect::<Vec<_>>().join(";")),
                1 => format!("of:cell-content-is-whole-number() and cell-content{test}"),
                2 => format!("of:cell-content-is-decimal-number() and cell-content{test}"),
                4 => format!("of:cell-content-is-date() and cell-content{test}"),
                5 => format!("of:cell-content-is-time() and cell-content{test}"),
                6 => format!("of:is-true-formula({})", to_odf_formula(&v.v1).trim_start_matches("of:=")),
                7 => String::new(),
                _ => format!("of:cell-content-text-length{test}"),
            };
            sb += &format!(
                "<table:content-validation table:name=\"val{k}\" table:condition=\"{}\" table:allow-empty-cell=\"{}\"{} table:base-cell-address=\"{n}.{}\"><table:error-message table:message-type=\"stop\" table:display=\"true\"{}>{}</table:error-message></table:content-validation>",
                esc(&cond), v.allow_blank, if v.kind == 0 { " table:display-list=\"unsorted\"" } else { "" }, ref_name(v.r1, v.c1),
                if v.error_title.is_empty() { String::new() } else { format!(" table:title=\"{}\"", esc(&v.error_title)) },
                v.error.lines().map(|l| format!("<text:p>{}</text:p>", esc(l))).collect::<String>()
            );
        }
    }
    if sb.is_empty() { sb } else { format!("<table:content-validations>{sb}</table:content-validations>") }
}

/// The periods of a rule for dates, as OpenDocument and Excel files name them.
const PERIODS: [(&str, &str); 10] = [
    ("today", "today"),
    ("yesterday", "yesterday"),
    ("tomorrow", "tomorrow"),
    ("last-7-days", "last7Days"),
    ("this-week", "thisWeek"),
    ("last-week", "lastWeek"),
    ("next-week", "nextWeek"),
    ("this-month", "thisMonth"),
    ("last-month", "lastMonth"),
    ("next-month", "nextMonth"),
];

/// Whether a rule applies a named style (cell and top/bottom rules do; bars/scales/icons carry their colours).
fn cond_styled(cr: &crate::sheet::CondRule) -> bool {
    matches!(cr.kind, 0 | 4 | 5 | 6) && !(cr.kind == 6 && cr.op == 255)
}

/// The conditional formats of sheet [s] as LibreOffice writes them; styled rules use VCond{n},
/// numbered from [base] (styled rules only) across the book.
fn cond_xml(s: &Sheet, base: usize) -> String {
    if s.cond.is_empty() {
        return String::new();
    }
    let n = odf_sheet_name(&s.name);
    let mut sb = String::from("<calcext:conditional-formats>");
    let mut styled = base;
    for cr in &s.cond {
        let tl = ref_name(cr.r1, cr.c1);
        let head = format!("<calcext:conditional-format calcext:target-range-address=\"{n}.{tl}:{n}.{}\">", ref_name(cr.r2, cr.c2));
        match cr.kind {
            6 if cr.op == 255 => {}
            6 if cr.op == 7 => {
                styled += 1;
                let p = PERIODS.iter().find(|p| p.1 == cr.v1).map_or("today", |p| p.0);
                sb += &format!("{head}<calcext:date-is calcext:style=\"VCond{styled}\" calcext:date=\"{p}\"/></calcext:conditional-format>");
            }
            1 => {
                let bound = |v: &str, side: &str| -> String {
                    if v.trim().is_empty() {
                        format!(" calcext:{side}-type=\"automatic\"")
                    } else {
                        format!(" calcext:{side}-type=\"value\" calcext:{side}-value=\"{}\"", esc(v.trim()))
                    }
                };
                let color = if cr.fill != 0 { cr.fill } else { 0xFF63_8EC6 };
                sb += &format!(
                    "{head}<calcext:data-bar{}{} calcext:positive-color=\"#{:06x}\" calcext:negative-color=\"#ff0000\" calcext:gradient=\"true\" calcext:axis-position=\"automatic\"/></calcext:conditional-format>",
                    bound(&cr.v1, "min"),
                    bound(&cr.v2, "max"),
                    color & 0xFF_FFFF
                );
            }
            2 => {
                sb += &format!("{head}<calcext:color-scale>");
                sb += &format!("<calcext:color-scale-entry calcext:type=\"minimum\" calcext:color=\"#{:06x}\"/>", (if cr.fill != 0 { cr.fill } else { 0xFFF8_696B }) & 0xFF_FFFF);
                if cr.color2 != 0 || !cr.v1.trim().is_empty() {
                    let mid = if cr.v1.trim().is_empty() { "50" } else { cr.v1.trim() };
                    sb += &format!(
                        "<calcext:color-scale-entry calcext:type=\"percentile\" calcext:value=\"{}\" calcext:color=\"#{:06x}\"/>",
                        esc(mid),
                        (if cr.color2 != 0 { cr.color2 } else { 0xFFFF_EB84 }) & 0xFF_FFFF
                    );
                }
                sb += &format!(
                    "<calcext:color-scale-entry calcext:type=\"maximum\" calcext:color=\"#{:06x}\"/></calcext:color-scale></calcext:conditional-format>",
                    (if cr.color3 != 0 { cr.color3 } else { 0xFF63_BE7B }) & 0xFF_FFFF
                );
            }
            3 => {
                let name = ["3Arrows", "3TrafficLights1", "3Flags"][(cr.op as usize).min(2)];
                let thresholds: Vec<String> = if cr.v1.trim().is_empty() {
                    vec!["33".to_string(), "67".to_string()]
                } else {
                    cr.v1.split(',').map(|v| v.trim().to_string()).filter(|v| !v.is_empty()).collect()
                };
                sb += &format!("{head}<calcext:icon-set calcext:icon-set-type=\"{name}\"><calcext:icon-set-entry calcext:type=\"percent\" calcext:value=\"0\"/>");
                for t in thresholds {
                    sb += &format!("<calcext:icon-set-entry calcext:type=\"percent\" calcext:value=\"{}\"/>", esc(&t));
                }
                sb += "</calcext:icon-set></calcext:conditional-format>";
            }
            _ => {
                styled += 1;
                let value = if cr.kind == 5 {
                    format!("formula-is({})", to_odf_formula(&cr.v1).strip_prefix("of:=").unwrap_or(&cr.v1))
                } else if cr.kind == 6 {
                    let text = odf_operand_out(&cr.v1);
                    match cr.op {
                        0 => "duplicate".into(),
                        1 => "unique".into(),
                        2 => format!("not-contains-text({text})"),
                        3 => format!("begins-with({text})"),
                        4 => format!("ends-with({text})"),
                        6 => "is-no-error".into(),
                        _ => "is-error".into(),
                    }
                } else if cr.kind == 4 {
                    match cr.op {
                        2 => "above-average".to_string(),
                        3 => "below-average".to_string(),
                        op => {
                            let count = if cr.v1.trim().is_empty() { "10" } else { cr.v1.trim() };
                            let what = match (op, cr.v2.trim() == "%") {
                                (1, true) => "bottom-percent",
                                (1, false) => "bottom-elements",
                                (_, true) => "top-percent",
                                _ => "top-elements",
                            };
                            format!("{what}({count})")
                        }
                    }
                } else {
                    match cr.op {
                        0..=5 => format!("{}{}", [">", "<", ">=", "<=", "=", "!="][cr.op as usize], odf_operand_out(&cr.v1)),
                        6 => format!("between({},{})", odf_operand_out(&cr.v1), odf_operand_out(&cr.v2)),
                        7 => format!("not-between({},{})", odf_operand_out(&cr.v1), odf_operand_out(&cr.v2)),
                        8 => format!("contains-text(\"{}\")", cr.v1),
                        9 => format!("formula-is(LEN(TRIM([.{tl}]))=0)"),
                        _ => format!("formula-is(LEN(TRIM([.{tl}]))>0)"),
                    }
                };
                sb += &format!(
                    "{head}<calcext:condition calcext:apply-style-name=\"VCond{styled}\" calcext:value=\"{}\" calcext:base-cell-address=\"{n}.{tl}\"/></calcext:conditional-format>",
                    esc(&value)
                );
            }
        }
    }
    sb + "</calcext:conditional-formats>"
}

/// The named cell styles that conditional formats apply (office:styles in styles.xml).
fn styles_xml(wb: &Workbook, (layouts, masters): (String, String), (spaces, fonts, common): (&str, &str, &str)) -> Option<String> {
    let rules: Vec<&crate::sheet::CondRule> = wb.sheets.iter().flat_map(|s| s.cond.iter()).filter(|c| cond_styled(c)).collect();
    // The usual font of the workbook.
    let (font, size) = wb.sheets.first()?.usual_font();
    let face = format!("<style:text-properties fo:font-family=\"'{}'\" fo:font-size=\"{}pt\"/>", esc(&font.replace('\'', "")), f32::from(size) / 2.0);
    let mut st = format!("<style:default-style style:family=\"table-cell\">{face}</style:default-style><style:style style:name=\"Default\" style:family=\"table-cell\">{face}</style:style>");
    for (i, cr) in rules.iter().enumerate() {
        st += &format!("<style:style style:name=\"VCond{}\" style:family=\"table-cell\">", i + 1);
        if cr.fill != 0 {
            st += &format!("<style:table-cell-properties fo:background-color=\"#{:06x}\"/>", cr.fill & 0xFF_FFFF);
        }
        if cr.color != 0 || cr.bold {
            st += "<style:text-properties";
            if cr.color != 0 {
                st += &format!(" fo:color=\"#{:06x}\"", cr.color & 0xFF_FFFF);
            }
            if cr.bold {
                st += " fo:font-weight=\"bold\"";
            }
            st += "/>";
        }
        st += "</style:style>";
    }
    Some(format!("{HDR}<office:document-styles {NS}{spaces}>{fonts}<office:styles>{common}{st}</office:styles><office:automatic-styles>{layouts}</office:automatic-styles><office:master-styles>{masters}</office:master-styles></office:document-styles>"))
}

/// Sheet name before the "." of an ODF cell address ("'My data'.A1" gives "My data").
fn odf_address_sheet(a: &str) -> Option<String> {
    let (name, _) = a.rsplit_once('.')?;
    let name = name.trim_start_matches('$');
    Some(match name.strip_prefix('\'').and_then(|n| n.strip_suffix('\'')) {
        Some(q) => q.replace("''", "'"),
        None => name.to_string(),
    })
}

/// An AutoFilter from a database range with filter buttons: "=" conditions (and their filter-set-item lists) per column, as the
/// values left shown, plus cell-color / text-color conditions as colour filters. Conditions with other operators cannot be
/// represented and are dropped, which shows those rows.
fn read_filter(db: &Node, sheets: &mut [Sheet]) {
    if db.attr("table:display-filter-buttons") != Some("true") {
        return;
    }
    let Some(addr) = db.attr("table:target-range-address") else { return };
    let Some((r1, c1, r2, c2)) = odf_range(addr) else { return };
    let first = addr.split(':').next().unwrap_or(addr);
    let Some(sh) = odf_address_sheet(first).and_then(|n| sheets.iter_mut().find(|s| s.name == n)) else { return };
    let mut f = crate::sheet::AutoFilter { row: r1, c1, c2, last: Some(r2), ..Default::default() };
    for cond in db.all("table:filter-condition") {
        let Some(field) = cond.attr("table:field-number").and_then(|v| v.parse::<u32>().ok()) else { continue };
        let col = c1 + field;
        match cond.attr("table:operator").unwrap_or("=") {
            "=" => {
                let items: Vec<String> = cond.kids("table:filter-set-item").filter_map(|i| i.attr("table:value").map(str::to_string)).collect();
                let vals = if items.is_empty() { vec![cond.attr("table:value").unwrap_or("").to_string()] } else { items };
                match f.cols.iter_mut().find(|e| e.0 == col) {
                    Some(e) => e.1.extend(vals.into_iter().filter(|v| !e.1.contains(v)).collect::<Vec<_>>()),
                    None => f.cols.push((col, vals)),
                }
            }
            "cell-color" | "text-color" => {
                if let Some(colour) = cond.attr("table:value").and_then(hex_color) {
                    f.color_cols.push((col, colour, cond.attr("table:operator") == Some("text-color")));
                }
            }
            op => {
                let Some(t) = crate::sheet_filter::from_odf(op, cond.attr("table:value").unwrap_or("")) else { continue };
                use crate::sheet_filter::Test::Custom;
                // Two conditions of one column are one filter. "Or" between them stands around them.
                let any = db.all("table:filter-or").iter().any(|o| o.kids("table:filter-condition").filter(|c| c.attr("table:field-number") == cond.attr("table:field-number")).count() > 1);
                match (f.more.iter_mut().find(|e| e.0 == col).map(|e| std::sync::Arc::make_mut(&mut e.1)), t) {
                    (Some(Custom { all, list }), Custom { list: new, .. }) => {
                        *all = !any;
                        list.extend(new);
                    }
                    (_, t) => f.more.push((col, std::sync::Arc::new(t))),
                }
            }
        }
    }
    f.settle(sh);
    sh.filter = Some(f);
}

/// The database ranges of the sheets that have a filter (LibreOffice's anonymous sheet ranges, one per sheet).
fn database_ranges(wb: &Workbook) -> String {
    let mut sb = String::new();
    for (i, s) in wb.sheets.iter().enumerate() {
        let Some(f) = &s.filter else { continue };
        let last = f.end(s);
        let n = odf_sheet_name(&s.name);
        sb += &format!(
            "<table:database-range table:name=\"__Anonymous_Sheet_DB__{i}\" table:target-range-address=\"{n}.{}:{n}.{}\" table:display-filter-buttons=\"true\">",
            esc(&ref_name(f.row, f.c1)), esc(&ref_name(last, f.c2))
        );
        let more = f.odf();
        let total = f.cols.len() + f.color_cols.len() + more.iter().map(|m| if m.1 { m.2.len() } else { 1 }).sum::<usize>();
        if total > 0 {
            sb += "<table:filter>";
            if total > 1 {
                sb += "<table:filter-and>";
            }
            for (c, vals) in &f.cols {
                let field = c.saturating_sub(f.c1);
                let first = vals.first().map(String::as_str).unwrap_or("");
                sb += &format!("<table:filter-condition table:field-number=\"{field}\" table:value=\"{}\" table:operator=\"=\">", esc(first));
                if vals.len() > 1 {
                    for v in vals {
                        sb += &format!("<table:filter-set-item table:value=\"{}\"/>", esc(v));
                    }
                }
                sb += "</table:filter-condition>";
            }
            for (c, colour, font) in &f.color_cols {
                let field = c.saturating_sub(f.c1);
                sb += &format!(
                    "<table:filter-condition table:field-number=\"{field}\" table:value=\"#{:06x}\" table:operator=\"{}\"/>",
                    colour & 0xFF_FFFF,
                    if *font { "text-color" } else { "cell-color" }
                );
            }
            for (c, all, list) in &more {
                if !all {
                    sb += "<table:filter-or>";
                }
                for (op, v) in list {
                    let number = if v.parse::<f64>().is_ok() { " table:data-type=\"number\"" } else { "" };
                    sb += &format!("<table:filter-condition table:field-number=\"{}\" table:value=\"{}\" table:operator=\"{}\"{number}/>", c.saturating_sub(f.c1), esc(v), esc(op));
                }
                if !all {
                    sb += "</table:filter-or>";
                }
            }
            if total > 1 {
                sb += "</table:filter-and>";
            }
            sb += "</table:filter>";
        }
        sb += "</table:database-range>";
    }
    if sb.is_empty() { sb } else { format!("<table:database-ranges>{sb}</table:database-ranges>") }
}

/// The workbook names as table:named-expressions: a range ("Sheet!$A$1:$B$2") becomes a named range,
/// anything else (a constant, a LAMBDA, …) a named expression. Sparklines have no ODF equivalent
/// and are not written to .ods files.
fn named_expressions(wb: &Workbook) -> String {
    let first = wb.sheets.first().map_or("Sheet1", |s| s.name.as_str());
    named_list(wb.sheets.iter().flat_map(|s| s.names.iter()), first)
}

/// `first_sheet`: the sheet of a range that names none.
fn named_list<'a>(names: impl Iterator<Item = &'a (String, String)>, first_sheet: &str) -> String {
    let mut seen: Vec<String> = Vec::new();
    let mut sb = String::new();
    for (name, text) in names {
        if name.starts_with('_') || seen.iter().any(|x| x.eq_ignore_ascii_case(name)) {
            continue;
        }
        seen.push(name.clone());
        let body = text.trim().strip_prefix('=').unwrap_or(text.trim());
        match parse_named_range(body).filter(|_| !crate::refs::goes_with_cell(body)) {
            Some((sheet, r1, c1, r2, c2)) => {
                let sheet = if sheet.is_empty() { first_sheet.to_string() } else { sheet };
                let sn = odf_sheet_name(&sheet);
                let abs = |r: u32, c: u32| format!("${}${}", crate::refs::col_name(c), r + 1);
                let addr = if (r1, c1) == (r2, c2) && !body.contains(':') {
                    format!("{sn}.{}", abs(r1, c1))
                } else {
                    format!("{sn}.{}:{sn}.{}", abs(r1, c1), abs(r2, c2))
                };
                sb += &format!(
                    "<table:named-range table:name=\"{}\" table:base-cell-address=\"{sn}.A1\" table:cell-range-address=\"{}\"/>",
                    esc(name),
                    esc(&addr)
                );
            }
            None => {
                let sn = odf_sheet_name(first_sheet);
                let (r, c, body) = crate::refs::based(body);
                let base = crate::ref_name(r, c);
                sb += &format!(
                    "<table:named-expression table:name=\"{}\" table:base-cell-address=\"{sn}.{base}\" table:expression=\"{}\"/>",
                    esc(name),
                    esc(&to_odf_formula(&format!("={body}")))
                );
            }
        }
    }
    if sb.is_empty() { sb } else { format!("<table:named-expressions>{sb}</table:named-expressions>") }
}

/// "Sheet!$A$1:$B$2", "'My data'!A1" or "A1:B2" as (sheet, r1, c1, r2, c2); None for other expressions.
fn parse_named_range(body: &str) -> Option<(String, u32, u32, u32, u32)> {
    let (sheet, rest) = if let Some(q) = body.strip_prefix('\'') {
        // 'Sheet name'!rest, with '' for a quote in the name.
        let mut name = String::new();
        let mut chars = q.char_indices();
        let mut end = None;
        while let Some((i, ch)) = chars.next() {
            if ch == '\'' {
                if q[i + 1..].starts_with('\'') {
                    name.push('\'');
                    chars.next();
                } else {
                    end = Some(i + 1);
                    break;
                }
            } else {
                name.push(ch);
            }
        }
        let end = end?;
        (name, q[end..].strip_prefix('!')?)
    } else if let Some((sheet, rest)) = body.split_once('!') {
        if sheet.is_empty() || !sheet.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '.') {
            return None;
        }
        (sheet.to_string(), rest)
    } else {
        (String::new(), body)
    };
    let (a, b) = match rest.split_once(':') {
        Some((a, b)) => (a, b),
        None => (rest, rest),
    };
    // The second end may repeat the sheet ("Sheet!A1:Sheet!B2" is not Excel style, but be lenient).
    let b = b.rsplit('!').next().unwrap_or(b);
    let (r1, c1) = parse_ref(a)?;
    let (r2, c2) = parse_ref(b)?;
    Some((sheet, r1.min(r2), c1.min(c2), r1.max(r2), c1.max(c2)))
}

// ------------------------------------------------------------------ writing

const HDR: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>";
const NS: &str = "xmlns:office=\"urn:oasis:names:tc:opendocument:xmlns:office:1.0\" xmlns:text=\"urn:oasis:names:tc:opendocument:xmlns:text:1.0\" \
xmlns:table=\"urn:oasis:names:tc:opendocument:xmlns:table:1.0\" xmlns:style=\"urn:oasis:names:tc:opendocument:xmlns:style:1.0\" \
xmlns:fo=\"urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0\" xmlns:number=\"urn:oasis:names:tc:opendocument:xmlns:datastyle:1.0\" xmlns:of=\"urn:oasis:names:tc:opendocument:xmlns:of:1.2\" \
xmlns:svg=\"urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0\" xmlns:draw=\"urn:oasis:names:tc:opendocument:xmlns:drawing:1.0\" \
xmlns:xlink=\"http://www.w3.org/1999/xlink\" xmlns:calcext=\"urn:org:documentfoundation:names:experimental:calc:xmlns:calcext:1.0\" \
xmlns:loext=\"urn:org:documentfoundation:names:experimental:office:xmlns:loext:1.0\" office:version=\"1.2\"";

/// Text of one paragraph as ODF: runs of spaces and tabs are written explicitly because ODF collapses white space.
fn paragraph(line: &str) -> String {
    let chars: Vec<char> = line.chars().collect();
    let mut s = String::from("<text:p>");
    let mut i = 0;
    while i < chars.len() {
        match chars[i] {
            ' ' => {
                let n = chars[i..].iter().take_while(|&&c| c == ' ').count();
                let edge = i == 0 || i + n == chars.len();
                if edge {
                    s += &format!("<text:s text:c=\"{n}\"/>");
                } else {
                    s.push(' ');
                    if n > 1 {
                        s += &format!("<text:s text:c=\"{}\"/>", n - 1);
                    }
                }
                i += n;
            }
            '\t' => {
                s += "<text:tab/>";
                i += 1;
            }
            c if c.is_control() && c != '\u{85}' => i += 1, // not allowed in XML 1.0
            c => {
                let mut b = [0u8; 4];
                s += &esc(c.encode_utf8(&mut b));
                i += 1;
            }
        }
    }
    s + "</text:p>"
}

fn paragraphs(text: &str) -> String {
    text.split('\n').map(|l| paragraph(l.strip_suffix('\r').unwrap_or(l))).collect()
}

fn border_value(b: &crate::sheet::Border) -> String {
    let (width, style) = match b.style {
        2 => ("1.5pt", "solid"),
        3 => ("2.5pt", "solid"),
        4 => ("1.5pt", "double"),
        5 => ("0.75pt", "dashed"),
        6 => ("0.75pt", "dotted"),
        7 => ("0.25pt", "solid"),
        _ => ("0.75pt", "solid"),
    };
    if b.color != 0 {
        format!("{width} {style} #{:06x}", b.color & 0xFF_FFFF)
    } else {
        format!("{width} {style}")
    }
}

fn cell_style_xml(name: &str, f: &CellFmt, num_style: Option<&str>) -> String {
    let mut s = format!("<style:style style:name=\"{name}\" style:family=\"table-cell\"");
    if let Some(ns) = num_style {
        s += &format!(" style:data-style-name=\"{ns}\"");
    }
    s.push('>');
    let has_borders = f.border.iter().any(|b| b.style != 0);
    let diagonal = crate::cell_look::look(f.look).and_then(|l| l.diagonal());
    if f.fill != 0 || has_borders || diagonal.is_some() || f.valign != 0 || f.wrap || f.shrink || f.rotation != 0 || f.unlocked {
        s += "<style:table-cell-properties";
        if f.fill != 0 {
            s += &format!(" fo:background-color=\"#{:06X}\"", f.fill & 0x00FF_FFFF);
        }
        if f.valign != 0 {
            s += &format!(" style:vertical-align=\"{}\"", ["", "top", "middle", "bottom"][(f.valign as usize).min(3)]);
        }
        if f.wrap {
            s += " fo:wrap-option=\"wrap\"";
        }
        if f.shrink {
            s += " style:shrink-to-fit=\"true\"";
        }
        if f.rotation == 255 {
            s += " style:text-rotation-angle=\"270\" style:writing-mode=\"tb-lr\"";
        } else if f.rotation != 0 {
            let angle = if f.rotation < 0 { 360 + f.rotation as i32 } else { f.rotation as i32 };
            s += &format!(" style:text-rotation-angle=\"{angle}\"");
        }
        if f.unlocked {
            s += " style:cell-protect=\"none\"";
        }
        if let Some((down, up, b)) = diagonal {
            for (k, on) in [("style:diagonal-tl-br", down), ("style:diagonal-bl-tr", up)] {
                if on {
                    s += &format!(" {k}=\"{}\"", border_value(&b));
                }
            }
        }
        if has_borders {
            if f.border.iter().all(|b| *b == f.border[0]) {
                s += &format!(" fo:border=\"{}\"", border_value(&f.border[0]));
            } else {
                for (side, b) in ["fo:border-left", "fo:border-right", "fo:border-top", "fo:border-bottom"].iter().zip(f.border.iter()) {
                    if b.style != 0 {
                        s += &format!(" {side}=\"{}\"", border_value(b));
                    }
                }
            }
        }
        s += "/>";
    }
    let look = crate::cell_look::look(f.look);
    let justify = f.align == 0 && look.as_ref().is_some_and(|l| matches!(l.horizontal(), Some("justify" | "distributed")));
    let indent = look.as_ref().map_or(0, |l| l.indent());
    if f.align != 0 || justify || indent > 0 {
        s += "<style:paragraph-properties";
        if justify {
            s += " fo:text-align=\"justify\"";
        } else if f.align != 0 {
            s += &format!(" fo:text-align=\"{}\"", ["start", "start", "center", "end"][(f.align as usize).min(3)]);
        }
        if indent > 0 {
            s += &format!(" fo:margin-left=\"{}pt\"", indent * 10);
        }
        s += "/>";
    }
    let mut more = String::new();
    if let Some(l) = &look {
        if let Some(n) = l.font_name() {
            more += &format!(" fo:font-family=\"'{}'\"", esc(&n.replace('\'', "")));
        }
        if l.strike() {
            more += " style:text-line-through-style=\"solid\" style:text-line-through-type=\"single\"";
        }
        if l.raised() != 0 {
            more += if l.raised() > 0 { " style:text-position=\"super 58%\"" } else { " style:text-position=\"sub 58%\"" };
        }
        if f.underline && l.double_underline() {
            more += " style:text-underline-type=\"double\"";
        }
    }
    if f.bold || f.italic || f.underline || f.color != 0 || f.size != 0 || !more.is_empty() {
        s += &format!(
            "<style:text-properties{}{}{}{}{}{more}/>",
            if f.bold { " fo:font-weight=\"bold\"" } else { "" },
            if f.italic { " fo:font-style=\"italic\"" } else { "" },
            if f.underline { " style:text-underline-style=\"solid\" style:text-underline-width=\"auto\" style:text-underline-color=\"font-color\"" } else { "" },
            if f.color != 0 { format!(" fo:color=\"#{:06X}\"", f.color & 0x00FF_FFFF) } else { String::new() },
            if f.size != 0 { format!(" fo:font-size=\"{}pt\"", f.size as f32 / 2.0) } else { String::new() }
        );
    }
    s + "</style:style>"
}

fn repeated(tag: &str, n: u32) -> String {
    match n {
        0 => String::new(),
        1 => format!("<table:{tag}/>"),
        _ => format!("<table:{tag} table:number-{}-repeated=\"{n}\"/>", if tag == "table-cell" { "columns" } else { "rows" }),
    }
}

/// A cell format plus its custom number-format text: the key of a cell style.
type FmtKey = (CellFmt, Option<String>);

/// A day number as "2024-03-05T13:30:00.5": all of its digits that a file can hold.
fn date_time(n: f64) -> String {
    // A thousandth of a second is finer than a day number of our time can hold.
    let ms = (n * 86_400_000.0).round() as i64;
    let (day, rest) = (ms.div_euclid(86_400_000), ms.rem_euclid(86_400_000));
    let date = crate::numfmt::odf_date_text(day as f64).unwrap_or_else(|| "9999-12-31".into());
    let fraction = if rest % 1000 == 0 { String::new() } else { format!(".{:03}", rest % 1000) };
    format!("{date}T{:02}:{:02}:{:02}{fraction}", rest / 3_600_000, rest / 60_000 % 60, rest / 1000 % 60)
}

/// A number of days as an ODF duration: "PT36H30M0S", "-PT1H0M0.25S".
fn duration(n: f64) -> String {
    let us = (n.abs() * 86_400_000_000.0).round() as i128;
    let secs = us / 1_000_000;
    let fraction = if us % 1_000_000 == 0 { String::new() } else { format!(".{:06}", us % 1_000_000).trim_end_matches('0').to_string() };
    format!("{}PT{}H{}M{}{fraction}S", if n < 0.0 { "-" } else { "" }, secs / 3600, secs / 60 % 60, secs % 60)
}

/// `covered`: the cell is empty, and an array shows a value in it.
fn cell_xml(s: &Sheet, book: &[Sheet], r: u32, c: u32, style_of: &HashMap<FmtKey, usize>, covered: bool) -> String {
    let raw = s.raw(r, c);
    let fmt = s.fmt_of(r, c);
    let custom = if fmt.num == 16 { s.num_text(r, c).cloned() } else { None };
    let style = match style_of.get(&(fmt, custom)) {
        Some(i) => format!(" table:style-name=\"ce{i}\""),
        // Without a look of its own, where the column has one.
        None if s.bands.covers(r, c) => " table:style-name=\"Default\"".to_string(),
        None => String::new(),
    };
    let note = match s.comments.get(&(r, c)) {
        Some(text) => format!("<office:annotation>{}</office:annotation>", paragraphs(text)),
        None => String::new(),
    };
    if raw.is_empty() && !covered {
        return if note.is_empty() {
            format!("<table:table-cell{style}/>")
        } else {
            format!("<table:table-cell{style}>{note}</table:table-cell>")
        };
    }
    let formula = if raw.starts_with('=') {
        let (text, size) = match s.stored(r, c, &raw, Some(book), true) {
            crate::sheet::Stored::Plain(p) => (p, None),
            crate::sheet::Stored::Array(size) | crate::sheet::Stored::Spill(size) => (raw.clone(), Some(size)),
        };
        let size = size.map(|(rows, cols)| format!(" table:number-matrix-columns-spanned=\"{cols}\" table:number-matrix-rows-spanned=\"{rows}\"")).unwrap_or_default();
        format!("{size} table:formula=\"{}\"", esc(&to_odf_formula(&text)))
    } else {
        String::new()
    };
    let (attrs, inner) = match s.value_in(r, c, book) {
        Value::Number(n) if n.is_finite() => {
            if fmt.num == 5 || fmt.num == 9 {
                if let Some(d) = crate::numfmt::odf_date_text(n) {
                    // The time of the day stays, also when the format does not show it.
                    let value = if fmt.num == 9 || n.fract() != 0.0 { date_time(n) } else { d.clone() };
                    (format!(" office:value-type=\"date\" office:date-value=\"{value}\""), paragraph(&s.shown_in(r, c, book)))
                } else {
                    (format!(" office:value-type=\"float\" office:value=\"{n}\""), paragraph(&s.shown_in(r, c, book)))
                }
            } else if fmt.num == 8 {
                (
                    format!(" office:value-type=\"time\" office:time-value=\"{}\"", duration(n)),
                    paragraph(&s.shown_in(r, c, book)),
                )
            } else if matches!(fmt.num, 6 | 7 | 14) {
                let currency = if fmt.num == 6 { "INR" } else { "USD" };
                (
                    format!(" office:value-type=\"currency\" office:currency=\"{currency}\" office:value=\"{n}\""),
                    paragraph(&s.shown_in(r, c, book)),
                )
            } else {
                let ty = if matches!(fmt.num, 2 | 13) { "percentage" } else { "float" };
                (format!(" office:value-type=\"{ty}\" office:value=\"{n}\""), paragraph(&s.shown_in(r, c, book)))
            }
        }
        Value::Bool(b) => (
            format!(" office:value-type=\"boolean\" office:boolean-value=\"{b}\""),
            paragraph(if b { "TRUE" } else { "FALSE" }),
        ),
        Value::Text(t) => {
            let link = s.extras.get(&(r, c)).and_then(|e| e.link.as_ref()).filter(|_| !t.contains('\n'));
            let inner = paragraphs(&t);
            let inner = match link.and_then(|l| Some((l, inner.strip_prefix("<text:p>")?.strip_suffix("</text:p>")?))) {
                Some((l, text)) => {
                    let place = if l.place.is_empty() { String::new() } else { format!("#{}", l.place.replacen('!', ".", 1)) };
                    format!("<text:p><text:a xlink:href=\"{}{}\" xlink:type=\"simple\">{text}</text:a></text:p>", esc(&l.address), esc(&place))
                }
                None => inner,
            };
            (" office:value-type=\"string\"".to_string(), inner)
        }
        v => (" office:value-type=\"string\" calcext:value-type=\"error\"".to_string(), paragraphs(&v.display())),
    };
    format!("<table:table-cell{style}{formula}{attrs}>{inner}{note}</table:table-cell>")
}

/// One row/column element (or a repeated run of empty ones) with its outline level.
struct Seg {
    level: u8,
    xml: String,
    hidden: bool,
    /// Each printed page repeats it.
    head: bool,
    /// Merge key for repeated empty runs (same level and attributes).
    empty_key: Option<String>,
    count: u32,
}

/// Emits segments wrapped in nested outline groups; a group whose members are all hidden is collapsed.
fn grouped_xml(segs: &[Seg], group_tag: &str, head_tag: &str) -> String {
    let mut sb = String::new();
    let mut stack = 0u8;
    let mut in_head = false;
    for (i, seg) in segs.iter().enumerate() {
        if in_head && !seg.head {
            sb += &format!("</table:{head_tag}>");
            in_head = false;
        }
        while stack > seg.level {
            sb += &format!("</table:{group_tag}>");
            stack -= 1;
        }
        while stack < seg.level {
            stack += 1;
            // The run this group wraps: following segments at this depth or deeper.
            let all_hidden = segs[i..].iter().take_while(|x| x.level >= stack).all(|x| x.hidden);
            sb += &format!("<table:{group_tag}{}>", if all_hidden { " table:visibility=\"collapse\"" } else { "" });
        }
        if seg.head && !in_head {
            sb += &format!("<table:{head_tag}>");
            in_head = true;
        }
        sb += &seg.xml;
    }
    if in_head {
        sb += &format!("</table:{head_tag}>");
    }
    while stack > 0 {
        sb += &format!("</table:{group_tag}>");
        stack -= 1;
    }
    sb
}

/// Row style name for a height in points, shared by every sheet that uses it.
fn row_style(h: f32) -> String {
    format!("rh{}", (h * 100.0).round() as u32)
}

/// The same for a row that starts a new page.
fn row_break_style(h: Option<f32>) -> String {
    format!("{}page", h.map_or_else(|| "rh".into(), row_style))
}

fn col_break_style(w: Option<f32>) -> String {
    format!("{}page", w.map_or_else(|| "cw".into(), col_style))
}

/// Whether the sheet has a page setup of its own.
fn printed(s: &Sheet) -> bool {
    !s.print.xml.is_empty() || !s.print.names.is_empty() || s.print.fit
}

fn table_xml(
    s: &Sheet,
    book: &[Sheet],
    style_of: &HashMap<FmtKey, usize>,
    first_object: usize,
    drawn: &crate::ods_objects::Drawn,
    cond_base: usize,
    val_base: usize,
    table_style: Option<&str>,
) -> String {
    let setup = printed(s).then(|| PageSetup::of(s)).unwrap_or_default();
    let head = |r: Option<(u32, u32)>, i: u32, levels: &std::collections::HashMap<u32, u8>| r.is_some_and(|(a, b)| (a..=b).contains(&i) && b - a < 1000 && !(a..=b).any(|k| levels.contains_key(&k)));
    let fmt_rows = s.fmt_entries().iter().map(|e| e.0 + 1).max().unwrap_or(0);
    let fmt_cols = s.fmt_entries().iter().map(|e| e.1 + 1).max().unwrap_or(0);
    let mut max_r = s.rows().max(fmt_rows);
    let max_c = s.cols().max(fmt_cols);
    let mut sb = format!("<table:table table:name=\"{}\"", esc(&s.name));
    if let Some(ts) = table_style {
        sb += &format!(" table:style-name=\"{ts}\"");
    }
    if s.protected {
        sb += " table:protected=\"true\"";
    }
    sb += &crate::ods_page::ranges_attr(&setup, &odf_sheet_name(&s.name));
    sb += ">";
    sb += &drawn.forms;
    let shapes = format!("{}{}", drawn.shapes, chart_frames(s, &drawn.charts, first_object, max_c));
    if !shapes.is_empty() {
        sb += &format!("<table:shapes>{shapes}</table:shapes>");
    }
    // Columns up to the last one with a width, hidden flag or outline level, grouped by outline.
    let mut last_col: Option<u32> = None;
    for (c, _) in s.col_width_entries() {
        last_col = Some(last_col.map_or(c, |l: u32| l.max(c)));
    }
    for c in s.hidden_cols.iter().chain(s.col_outline.keys()) {
        last_col = Some(last_col.map_or(*c, |l: u32| l.max(*c)));
    }
    for c in setup.cols.iter().map(|c| c.1.min(16_383)).chain(setup.col_breaks.iter().copied()) {
        last_col = Some(last_col.map_or(c, |l: u32| l.max(c)));
    }
    // The looks of whole columns, with the number of their style.
    let bands: Vec<(u32, u32, usize)> = s.bands.list(false).filter_map(|(a, b, f, t)| Some((a, b, *style_of.get(&(f, t.cloned().filter(|_| f.num == 16)))?))).collect();
    let band = |c: u32| bands.iter().find(|b| b.0 <= c && c <= b.1).copied();
    // A look to the last column takes one element for the rest of them.
    last_col = last_col.max(bands.iter().map(|b| if b.1 >= 16_383 { b.0 } else { b.1 }).max());
    if let Some(last) = last_col {
        let mut segs: Vec<Seg> = Vec::new();
        for c in 0..=last {
            let level = s.col_outline.get(&c).copied().unwrap_or(0);
            let hidden = s.hidden_cols.contains(&c);
            let new_page = setup.col_breaks.binary_search(&c).is_ok();
            let style = if new_page { Some(col_break_style(s.col_width(c))) } else { s.col_width(c).map(col_style) };
            let head = head(setup.cols, c, &s.col_outline);
            let look = band(c).map(|b| b.2);
            let rest = band(c).filter(|b| c == last && b.1 > last).map_or(0, |b| b.1 - last);
            let column_xml = |style: Option<&str>, hidden: bool, n: u32| {
                let x = column_xml(style, hidden, n + rest);
                look.map_or(x.clone(), |i| x.replacen("<table:table-column", &format!("<table:table-column table:default-cell-style-name=\"ce{i}\""), 1))
            };
            let key = format!("{level}|{hidden}|{head}|{look:?}|{}", style.clone().unwrap_or_default());
            if let Some(prev) = segs.last_mut().filter(|p: &&mut Seg| p.empty_key.as_deref() == Some(key.as_str())) {
                prev.count += 1;
                prev.xml = column_xml(style.as_deref(), hidden, prev.count);
                continue;
            }
            segs.push(Seg { level, xml: column_xml(style.as_deref(), hidden, 1), hidden, head, empty_key: Some(key), count: 1 });
        }
        sb += &grouped_xml(&segs, "table-column-group", "table-header-columns");
    }
    max_r = max_r.max(s.merges.iter().map(|m| m[2] + 1).max().unwrap_or(0));
    max_r = max_r.max(s.comments.keys().map(|k| k.0 + 1).max().unwrap_or(0));
    max_r = max_r.max(s.hidden_rows.iter().map(|r| r + 1).max().unwrap_or(0));
    max_r = max_r.max(s.row_heights.keys().map(|r| r + 1).max().unwrap_or(0));
    max_r = max_r.max(s.row_outline.keys().map(|r| r + 1).max().unwrap_or(0));
    max_r = max_r.max(setup.rows.map_or(0, |r| if r.1 - r.0 < 1000 { r.1 + 1 } else { 0 }));
    max_r = max_r.max(setup.row_breaks.last().map_or(0, |r| r + 1));
    max_r = max_r.max(drawn.cells.keys().map(|k| k.0 + 1).max().unwrap_or(0));
    // Validated cells are written even when empty, so each can name its validation. A range far past the data (a whole column, say)
    // is cut 200 rows / 50 columns past it: ODF has no other way to say "this whole column", and a million empty cells helps no one.
    let vals: Vec<(usize, [u32; 4])> = s.validations.iter().enumerate()
        .map(|(i, v)| (val_base + i + 1, [v.r1, v.c1, v.r2.min(max_r.max(v.r1 + 1) + 199), v.c2.min(max_c.max(v.c1 + 1) + 49)]))
        .collect();
    max_r = max_r.max(vals.iter().map(|v| v.1[2] + 1).max().unwrap_or(0));
    let val_at = |r: u32, c: u32| vals.iter().find(|v| r >= v.1[0] && r <= v.1[2] && c >= v.1[1] && c <= v.1[3]).map(|v| v.0);
    let covered = |r: u32, c: u32| s.merges.iter().any(|m| r >= m[0] && r <= m[2] && c >= m[1] && c <= m[3] && (r, c) != (m[0], m[1]));
    let mut used = s.used_cells();
    let arrays = s.array_cells(Some(book));
    for (r, c) in arrays.keys() {
        max_r = max_r.max(r + 1);
        let cols = used.entry(*r).or_default();
        if let Err(at) = cols.binary_search(c) {
            cols.insert(at, *c);
        }
    }
    let mut segs: Vec<Seg> = Vec::new();
    for r in 0..max_r {
        // Last column that holds something (or ends a merged range / carries a note), so empty tails are not written.
        let merged_end = s.merges.iter().filter(|m| r >= m[0] && r <= m[2]).map(|m| m[3])
            .chain(vals.iter().filter(|v| r >= v.1[0] && r <= v.1[2]).map(|v| v.1[3]))
            .chain(s.comments.keys().filter(|k| k.0 == r).map(|k| k.1))
            .chain(drawn.cells.keys().filter(|k| k.0 == r).map(|k| k.1))
            .max();
        let row_cols: &[u32] = used.get(&r).map(|v| v.as_slice()).unwrap_or(&[]);
        let last = row_cols.iter().rev().copied().find(|&c| arrays.contains_key(&(r, c)) || c < max_c && (!s.raw(r, c).is_empty() || !s.fmt_of(r, c).is_plain() || s.bands.covers(r, c))).max(merged_end);
        let level = s.row_outline.get(&r).copied().unwrap_or(0);
        let manual_hidden = s.hidden_rows.contains(&r);
        // Visibility: collapse for a manually hidden row, filter for one the filter hides.
        let visibility = if manual_hidden {
            " table:visibility=\"collapse\""
        } else if !s.row_visible(r) {
            " table:visibility=\"filter\""
        } else {
            ""
        };
        let new_page = setup.row_breaks.binary_search(&r).is_ok();
        let style = if new_page { Some(row_break_style(s.row_heights.get(&r).copied())) } else { s.row_heights.get(&r).map(|h| row_style(*h)) };
        let head = head(setup.rows, r, &s.row_outline);
        let attrs = format!("{}{}", style.as_ref().map(|st| format!(" table:style-name=\"{st}\"")).unwrap_or_default(), visibility);
        let Some(last) = last else {
            // An empty row: merged into a repeated run when its neighbours look the same.
            let key = format!("{level}|{head}|{attrs}");
            if let Some(prev) = segs.last_mut().filter(|p: &&mut Seg| p.empty_key.as_deref() == Some(key.as_str())) {
                prev.count += 1;
                prev.xml = empty_row_xml(&attrs, prev.count);
                continue;
            }
            segs.push(Seg { level, xml: empty_row_xml(&attrs, 1), hidden: manual_hidden, head, empty_key: Some(key), count: 1 });
            continue;
        };
        let mut row = format!("<table:table-row{attrs}>");
        // Only the columns that hold something or belong to a merged range are visited; the runs between them are written as repeats.
        let mut cand: Vec<u32> = row_cols.iter().copied().filter(|&c| c <= last).collect();
        for m in s.merges.iter().filter(|m| r >= m[0] && r <= m[2]) {
            cand.extend(m[1]..=m[3].min(last));
        }
        for v in vals.iter().filter(|v| r >= v.1[0] && r <= v.1[2]) {
            cand.extend(v.1[1]..=v.1[3].min(last));
        }
        cand.extend(s.comments.keys().chain(drawn.cells.keys()).filter(|k| k.0 == r).map(|k| k.1));
        cand.sort_unstable();
        cand.dedup();
        let mut next = 0u32;
        for c in cand {
            let anchor = s.merges.iter().find(|m| (m[0], m[1]) == (r, c));
            let hidden = covered(r, c);
            let val = val_at(r, c);
            if s.raw(r, c).is_empty() && !arrays.contains_key(&(r, c)) && s.fmt_of(r, c).is_plain() && !s.bands.covers(r, c) && anchor.is_none() && !hidden && val.is_none() && !s.comments.contains_key(&(r, c)) && !drawn.cells.contains_key(&(r, c)) {
                continue;
            }
            row += &repeated("table-cell", c - next);
            next = c + 1;
            if hidden {
                row += &with_objects("<table:covered-table-cell/>".into(), drawn.cells.get(&(r, c)), "covered-table-cell");
                continue;
            }
            let mut cell = with_objects(cell_xml(s, book, r, c, style_of, arrays.contains_key(&(r, c))), drawn.cells.get(&(r, c)), "table-cell");
            if let Some(k) = val {
                cell = cell.replacen("<table:table-cell", &format!("<table:table-cell table:content-validation-name=\"val{k}\""), 1);
            }
            match anchor {
                // The anchor of a merged range says how many columns and rows it spans.
                Some(m) => row += &cell.replacen("<table:table-cell", &format!("<table:table-cell table:number-columns-spanned=\"{}\" table:number-rows-spanned=\"{}\"", m[3] - m[1] + 1, m[2] - m[0] + 1), 1),
                None => row += &cell,
            }
        }
        row += "</table:table-row>";
        segs.push(Seg { level, xml: row, hidden: manual_hidden, head, empty_key: None, count: 1 });
    }
    if max_r == 0 {
        segs.push(Seg { level: 0, xml: "<table:table-row><table:table-cell/></table:table-row>".to_string(), hidden: false, head: false, empty_key: None, count: 1 });
    }
    sb += &grouped_xml(&segs, "table-row-group", "table-header-rows");
    sb + &named_list(s.own_names.iter(), &s.name) + &cond_xml(s, cond_base) + "</table:table>"
}

/// A cell with the objects that hang on it.
fn with_objects(cell: String, objects: Option<&String>, tag: &str) -> String {
    let Some(x) = objects else { return cell };
    let close = format!("</table:{tag}>");
    match (cell.strip_suffix(&close), cell.strip_suffix("/>")) {
        (Some(head), _) => format!("{head}{x}{close}"),
        (None, Some(head)) => format!("{head}>{x}{close}"),
        _ => cell,
    }
}

fn column_xml(style: Option<&str>, hidden: bool, count: u32) -> String {
    format!(
        "<table:table-column{}{}{}/>",
        style.map(|st| format!(" table:style-name=\"{st}\"")).unwrap_or_default(),
        if hidden { " table:visibility=\"collapse\"" } else { "" },
        if count > 1 { format!(" table:number-columns-repeated=\"{count}\"") } else { String::new() }
    )
}

fn empty_row_xml(attrs: &str, count: u32) -> String {
    if count > 1 {
        format!("<table:table-row{attrs} table:number-rows-repeated=\"{count}\"><table:table-cell/></table:table-row>")
    } else if attrs.is_empty() {
        "<table:table-row/>".to_string()
    } else {
        format!("<table:table-row{attrs}><table:table-cell/></table:table-row>")
    }
}


/// "Sheet1.$B$2:.$B$4", "'My data'.B2:'My data'.B4" or "C.B1" as (r1, c1, r2, c2); the sheet names are not checked.
fn odf_range(v: &str) -> Option<(u32, u32, u32, u32)> {
    let cell = |part: &str| -> Option<(u32, u32)> {
        let p = part.rsplit('.').next()?.replace('$', "");
        parse_ref(&p)
    };
    let (a, b) = match v.split_once(':') {
        Some((a, b)) => (a, b),
        None => (v, v),
    };
    let (r1, c1) = cell(a)?;
    let (r2, c2) = cell(b)?;
    Some((r1.min(r2), c1.min(c2), r1.max(r2), c1.max(c2)))
}

/// A chart sub-document as a [ChartSpec]: the kind from chart:class (and chart:vertical for bars), the range from the series.
fn chart_spec(doc: &Node) -> Option<ChartSpec> {
    let chart = doc.all("chart:chart").into_iter().next()?;
    let vertical = doc.all("style:chart-properties").iter().any(|p| p.attr("chart:vertical") == Some("true"));
    let kind = match chart.attr("chart:class")? {
        "chart:bar" => if vertical { 3 } else { 0 },
        "chart:line" => 1,
        "chart:circle" => 2,
        "chart:area" => 4,
        "chart:ring" => 5,
        _ => return None,
    };
    let series = chart.all("chart:series");
    let vals: Vec<(u32, u32, u32, u32)> = series.iter().filter_map(|s| s.attr("chart:values-cell-range-address").and_then(odf_range)).collect();
    let first = *vals.first()?;
    let header = series.first().and_then(|s| s.attr("chart:label-cell-address")).is_some();
    let cats = chart.all("chart:categories").first().and_then(|c| c.attr("table:cell-range-address")).and_then(odf_range);
    let title = chart.child("chart:title").map(|t| t.all("text:p").iter().map(|p| ptext(p)).collect::<Vec<_>>().join(" ")).unwrap_or_default();
    Some(ChartSpec {
        kind,
        r1: if header { first.0.saturating_sub(1) } else { first.0 },
        c1: cats.map(|c| c.1).unwrap_or(first.1),
        r2: first.2,
        c2: vals.iter().map(|v| v.3).max().unwrap_or(first.3),
        header,
        title,
        ..Default::default()
    })
}

/// A sheet name as written before "." in an ODF range: quoted when it is not a plain word.
pub(crate) fn odf_sheet_name(name: &str) -> String {
    if !name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || c == '_') {
        name.to_string()
    } else {
        format!("'{}'", name.replace('\'', "''"))
    }
}

/// A chart that the app made, for a save.
pub(crate) fn new_chart(name: &str, ch: &ChartSpec) -> crate::ods_objects::NewChart {
    let sn = odf_sheet_name(name);
    crate::ods_objects::NewChart { place: ch.place, ranges: format!("{sn}.{}:{sn}.{}", ref_name(ch.r1, ch.c1), ref_name(ch.r2, ch.c2)), document: chart_object(name, ch) }
}

/// The chart sub-document of a [ChartSpec] on sheet [name]: ranges only (the office suite reads the numbers from the sheet).
fn chart_object(name: &str, ch: &ChartSpec) -> String {
    let sn = odf_sheet_name(name);
    let rng = |r1: u32, c1: u32, r2: u32, c2: u32| format!("{sn}.{}:{sn}.{}", ref_name(r1, c1), ref_name(r2, c2));
    let first = ch.r1 + u32::from(ch.header);
    let multi = ch.c2 > ch.c1;
    let cols: Vec<u32> = if multi { (ch.c1 + 1..=ch.c2).collect() } else { vec![ch.c1] };
    let one = ch.kind == 2 || ch.kind == 5; // a pie or doughnut shows one series
    let class = match ch.kind { 1 => "chart:line", 2 => "chart:circle", 4 => "chart:area", 5 => "chart:ring", _ => "chart:bar" };
    let mut series = String::new();
    for &c in cols.iter().take(if one { 1 } else { usize::MAX }) {
        let label = if ch.header { format!(" chart:label-cell-address=\"{}\"", rng(ch.r1, c, ch.r1, c)) } else { String::new() };
        // A doughnut's series is a circle inside a ring chart (as LibreOffice writes it; a "ring" series loses its data).
        let sclass = if ch.kind == 5 { "chart:circle" } else { class };
        series += &format!("<chart:series chart:values-cell-range-address=\"{}\"{label} chart:class=\"{sclass}\"/>", rng(first, c, ch.r2, c));
    }
    let cats = if multi { format!("<chart:categories table:cell-range-address=\"{}\"/>", rng(first, ch.c1, ch.r2, ch.c1)) } else { String::new() };
    // The categories ride on the x axis, for pies and doughnuts too (LibreOffice writes it the same way and hides it).
    let axes = format!("<chart:axis chart:dimension=\"x\" chart:name=\"primary-x\">{cats}</chart:axis><chart:axis chart:dimension=\"y\" chart:name=\"primary-y\"/>");
    let title = if ch.title.is_empty() { String::new() } else { format!("<chart:title><text:p>{}</text:p></chart:title>", esc(&ch.title)) };
    let labels = if ch.header { if multi { "both" } else { "row" } } else if multi { "column" } else { "none" };
    format!(
        "{HDR}<office:document-content xmlns:office=\"urn:oasis:names:tc:opendocument:xmlns:office:1.0\" xmlns:chart=\"urn:oasis:names:tc:opendocument:xmlns:chart:1.0\" \
xmlns:table=\"urn:oasis:names:tc:opendocument:xmlns:table:1.0\" xmlns:text=\"urn:oasis:names:tc:opendocument:xmlns:text:1.0\" xmlns:style=\"urn:oasis:names:tc:opendocument:xmlns:style:1.0\" \
xmlns:svg=\"urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0\" xmlns:xlink=\"http://www.w3.org/1999/xlink\" office:version=\"1.2\">\
<office:automatic-styles><style:style style:name=\"pa\" style:family=\"chart\"><style:chart-properties chart:vertical=\"{}\"/></style:style></office:automatic-styles>\
<office:body><office:chart><chart:chart svg:width=\"13cm\" svg:height=\"7.5cm\" chart:class=\"{class}\">{title}<chart:legend chart:legend-position=\"bottom\"/>\
<chart:plot-area chart:style-name=\"pa\" table:cell-range-address=\"{}\" chart:data-source-has-labels=\"{labels}\">{axes}{series}</chart:plot-area></chart:chart></office:chart></office:body></office:document-content>",
        ch.kind == 3,
        rng(ch.r1, ch.c1, ch.r2, ch.c2)
    )
}

fn sum(n: u32, f: impl Fn(u32) -> i64) -> i64 {
    (0..n).map(f).sum()
}

/// The frames of a sheet's charts (objects [first] onwards), side by side to the right of the data, as table:shapes.
fn chart_frames(sheet: &Sheet, charts: &[crate::ods_objects::NewChart], first: usize, data_cols: u32) -> String {
    let x0 = (data_cols as f32 + 1.0) * 2.258;
    let mut s = String::new();
    for (k, ch) in charts.iter().enumerate() {
        let ranges = &ch.ranges;
        let cm = |emu: i64| emu as f32 / 360_000.0;
        let (x, y, w, h) = ch.place.map_or((x0, 0.5 + k as f32 * 8.0, 13.0, 7.5), |p| {
            (cm(sum(p.col, |c| crate::xlsx::col_emu(sheet, c)) + p.dx), cm(sum(p.row, |r| crate::xlsx::row_emu(sheet, r)) + p.dy), cm(p.cx), cm(p.cy))
        });
        s += &format!("<draw:frame draw:name=\"Chart {}\" svg:width=\"{w:.3}cm\" svg:height=\"{h:.3}cm\" svg:x=\"{:.3}cm\" svg:y=\"{:.3}cm\" draw:z-index=\"{k}\">\
<draw:object draw:notify-on-update-of-ranges=\"{ranges}\" xlink:href=\"./Object {}\" xlink:type=\"simple\" xlink:show=\"embed\" xlink:actuate=\"onLoad\"/></draw:frame>",
            first + k, x, y, first + k);
    }
    s
}

/// A length such as "2.258cm", "0.889in", "64pt" or "16mm" in points.
fn length_pt(v: &str) -> Option<f32> {
    let v = v.trim();
    let (num, mul) = if let Some(n) = v.strip_suffix("cm") { (n, 28.3465) } else if let Some(n) = v.strip_suffix("mm") { (n, 2.83465) }
        else if let Some(n) = v.strip_suffix("in") { (n, 72.0) } else if let Some(n) = v.strip_suffix("pt") { (n, 1.0) } else if let Some(n) = v.strip_suffix("pc") { (n, 12.0) } else { return None };
    num.trim().parse::<f32>().ok().map(|x| x * mul).filter(|x| *x > 0.0)
}

/// Column style name for a width in characters ("cw" + hundredths of a character), shared by every sheet that uses it.
fn col_style(w: f32) -> String {
    format!("cw{}", (w * 100.0).round() as u32)
}


/// View settings per sheet name from settings.xml: (frozen rows, frozen columns, gridlines off).
/// Split mode 2 is "frozen", HorizontalSplitPosition counts columns and VerticalSplitPosition rows;
/// ShowGrid is LibreOffice's gridlines switch.
fn sheet_views(settings: &Node) -> HashMap<String, (u32, u32, bool)> {
    let mut out = HashMap::new();
    for map in settings.all("config:config-item-map-named").iter().filter(|m| m.attr("config:name") == Some("Tables")) {
        for entry in map.kids("config:config-item-map-entry") {
            let Some(name) = entry.attr("config:name") else { continue };
            let item = |n: &str| entry.kids("config:config-item").find(|i| i.attr("config:name") == Some(n)).and_then(|i| i.text.trim().parse::<u32>().ok()).unwrap_or(0);
            let cols = if item("HorizontalSplitMode") == 2 { item("HorizontalSplitPosition") } else { 0 };
            let rows = if item("VerticalSplitMode") == 2 { item("VerticalSplitPosition") } else { 0 };
            let hide_grid = entry
                .kids("config:config-item")
                .find(|i| i.attr("config:name") == Some("ShowGrid"))
                .is_some_and(|i| i.text.trim() == "false");
            if rows > 0 || cols > 0 || hide_grid {
                out.insert(name.to_string(), (rows, cols, hide_grid));
            }
        }
    }
    out
}

/// settings.xml with the frozen panes and gridlines switch of every sheet that has them
/// (the view settings LibreOffice reads).
fn settings_xml(wb: &Workbook) -> Option<String> {
    let views: Vec<&Sheet> = wb.sheets.iter().filter(|s| s.freeze_rows > 0 || s.freeze_cols > 0 || s.hide_gridlines).collect();
    if views.is_empty() {
        return None;
    }
    let item = |n: &str, t: &str, v: u32| format!("<config:config-item config:name=\"{n}\" config:type=\"{t}\">{v}</config:config-item>");
    let mut tables = String::new();
    for s in views {
        let (r, c) = (s.freeze_rows, s.freeze_cols);
        tables += &format!("<config:config-item-map-entry config:name=\"{}\">", esc(&s.name));
        tables += &item("HorizontalSplitMode", "short", if c > 0 { 2 } else { 0 });
        tables += &item("VerticalSplitMode", "short", if r > 0 { 2 } else { 0 });
        tables += &item("HorizontalSplitPosition", "int", c);
        tables += &item("VerticalSplitPosition", "int", r);
        tables += &item("ActiveSplitRange", "short", if r > 0 { 2 } else { 3 });
        tables += &item("PositionLeft", "int", 0);
        tables += &item("PositionRight", "int", c);
        tables += &item("PositionTop", "int", 0);
        tables += &item("PositionBottom", "int", r);
        tables += &format!(
            "<config:config-item config:name=\"ShowGrid\" config:type=\"boolean\">{}</config:config-item>",
            if s.hide_gridlines { "false" } else { "true" }
        );
        tables += "</config:config-item-map-entry>";
    }
    Some(format!("{HDR}<office:document-settings xmlns:office=\"urn:oasis:names:tc:opendocument:xmlns:office:1.0\" xmlns:config=\"urn:oasis:names:tc:opendocument:xmlns:config:1.0\" office:version=\"1.2\"><office:settings><config:config-item-set config:name=\"ooo:view-settings\"><config:config-item-map-indexed config:name=\"Views\"><config:config-item-map-entry><config:config-item config:name=\"ViewId\" config:type=\"string\">view1</config:config-item><config:config-item-map-named config:name=\"Tables\">{tables}</config:config-item-map-named></config:config-item-map-entry></config:config-item-map-indexed></config:config-item-set></office:settings></office:document-settings>"))
}


/// Writes an .ods file.
pub fn write(wb: &Workbook) -> Result<Vec<u8>, String> {
    if let Some(sheets) = crate::sheet_linked::fitted(&wb.sheets, false) {
        return write_fitted(&Workbook { sheets });
    }
    write_fitted(wb)
}

fn write_fitted(wb: &Workbook) -> Result<Vec<u8>, String> {
    let mut fmts: Vec<FmtKey> = Vec::new();
    for s in &wb.sheets {
        for (r, c, f) in s.fmt_entries() {
            let custom = if f.num == 16 { s.num_text(r, c).cloned() } else { None };
            if !fmts.contains(&(f, custom.clone())) {
                fmts.push((f, custom));
            }
        }
        for (_, _, f, t) in s.bands.list(false) {
            let key = (f, t.cloned().filter(|_| f.num == 16));
            if !fmts.contains(&key) {
                fmts.push(key);
            }
        }
    }
    let style_of: HashMap<FmtKey, usize> = fmts.iter().enumerate().map(|(i, f)| (f.clone(), i + 1)).collect();
    let mut auto = String::new();
    let mut seen = HashSet::new();
    let char_pt = wb.sheets.first().map_or(5.25, |s| (crate::sheet_grid::digit_px(s) * 0.75) as f32);
    for sh in &wb.sheets {
        for (_, w) in sh.col_width_entries() {
            let name = col_style(w);
            if seen.insert(name.clone()) {
                auto += &format!("<style:style style:name=\"{name}\" style:family=\"table-column\"><style:table-column-properties style:column-width=\"{:.3}pt\"/></style:style>", w * char_pt);
            }
        }
        for h in sh.row_heights.values() {
            let name = row_style(*h);
            if seen.insert(name.clone()) {
                auto += &format!("<style:style style:name=\"{name}\" style:family=\"table-row\"><style:table-row-properties style:row-height=\"{h}pt\"/></style:style>");
            }
        }
    }
    // Page setups: their styles, and the styles of rows and columns that start a page.
    let mut layouts = (String::new(), String::new());
    for (i, sh) in wb.sheets.iter().enumerate().filter(|s| printed(s.1)) {
        let p = PageSetup::of(sh);
        let (a, m) = crate::ods_page::page_xml(&p, &format!("pm{}", i + 1), &format!("Page{}", i + 1));
        layouts.0 += &a;
        layouts.1 += &m;
        for r in &p.row_breaks {
            let h = sh.row_heights.get(r).copied();
            let name = row_break_style(h);
            if seen.insert(name.clone()) {
                auto += &format!("<style:style style:name=\"{name}\" style:family=\"table-row\"><style:table-row-properties fo:break-before=\"page\"{}/></style:style>", h.map_or_else(String::new, |h| format!(" style:row-height=\"{h}pt\"")));
            }
        }
        for c in &p.col_breaks {
            let w = sh.col_width(*c);
            let name = col_break_style(w);
            if seen.insert(name.clone()) {
                auto += &format!("<style:style style:name=\"{name}\" style:family=\"table-column\"><style:table-column-properties fo:break-before=\"page\"{}/></style:style>", w.map_or_else(String::new, |w| format!(" style:column-width=\"{:.3}pt\"", w * char_pt)));
            }
        }
    }
    // Table styles for hidden sheets, tab colours and page setups.
    let mut table_styles: Vec<Option<String>> = Vec::new();
    for (i, sh) in wb.sheets.iter().enumerate() {
        if sh.hidden || sh.tab_color != 0 || printed(sh) {
            let name = format!("ts{}", i + 1);
            let page = if printed(sh) { format!(" style:master-page-name=\"Page{}\"", i + 1) } else { String::new() };
            auto += &format!("<style:style style:name=\"{name}\" style:family=\"table\"{page}><style:table-properties");
            if sh.hidden {
                auto += " table:display=\"false\"";
            }
            if sh.tab_color != 0 {
                auto += &format!(" table:tab-color=\"#{:06x}\"", sh.tab_color & 0xFF_FFFF);
            }
            auto += "/></style:style>";
            table_styles.push(Some(name));
        } else {
            table_styles.push(None);
        }
    }
    for code in 1..=15u8 {
        if fmts.iter().any(|(f, _)| f.num == code) {
            auto += &odf_numfmt::built_in_xml(code);
        }
    }
    // Custom formats, one data style per distinct text.
    let mut custom_names: HashMap<String, String> = HashMap::new();
    for (_, custom) in &fmts {
        if let Some(text) = custom {
            if !custom_names.contains_key(text) {
                let name = format!("NC{}", custom_names.len() + 1);
                auto += &odf_numfmt::style_xml(&name, text);
                custom_names.insert(text.clone(), name);
            }
        }
    }
    for (i, (f, custom)) in fmts.iter().enumerate() {
        let num_style = match f.num {
            0 => None,
            16 => custom.as_ref().and_then(|t| custom_names.get(t)).map(String::as_str),
            code => Some(match code {
                1 => "N1",
                2 => "N2",
                3 => "N3",
                4 => "N4",
                5 => "N5",
                6 => "N6",
                7 => "N7",
                8 => "N8",
                9 => "N9",
                10 => "N10",
                11 => "N11",
                12 => "N12",
                13 => "N13",
                14 => "N14",
                _ => "N15",
            }),
        };
        auto += &cell_style_xml(&format!("ce{}", i + 1), f, num_style);
    }
    let mut body = String::new();
    if wb.sheets.is_empty() {
        body += &table_xml(&Sheet::named("Sheet1"), &[], &style_of, 1, &Default::default(), 0, 0, None);
    }
    // Chart sub-documents, numbered across the workbook ("Object 1", "Object 2"...).
    let mut objects: Vec<String> = Vec::new();
    let mut out = crate::ods_objects::Out::default();
    let mut cond_base = 0;
    let mut val_base = 0;
    for (si, s) in wb.sheets.iter().enumerate() {
        let drawn = crate::ods_objects::write(s, &mut out);
        body += &table_xml(s, &wb.sheets, &style_of, objects.len() + 1, &drawn, cond_base, val_base, table_styles[si].as_deref());
        cond_base += s.cond.iter().filter(|c| cond_styled(c)).count();
        val_base += s.validations.len();
        for ch in &drawn.charts {
            objects.push(ch.document.clone());
        }
    }
    let linked = wb.sheets.first().map(|s| s.linked.odf()).unwrap_or_default();
    if !linked.is_empty() {
        body += &linked;
        auto += "<style:style style:name=\"ta_extref\" style:family=\"table\"><style:table-properties table:display=\"false\"/></style:style>";
    }
    let spaces: String = out.spaces.iter().filter(|(k, _)| !NS.contains(&format!("{k}="))).map(|(k, v)| format!(" {k}=\"{}\"", esc(v))).collect();
    let fonts = if out.fonts.is_empty() { String::new() } else { format!("<office:font-face-decls>{}</office:font-face-decls>", out.fonts) };
    let content = format!(
        "{HDR}<office:document-content {NS}{spaces}>{fonts}<office:automatic-styles>{auto}{}</office:automatic-styles><office:body><office:spreadsheet>{}{}{body}{}{}</office:spreadsheet></office:body></office:document-content>",
        out.auto,
        wb.sheets.first().map(|s| s.rules.odf()).unwrap_or_default(),
        validations_xml(wb),
        named_expressions(wb),
        database_ranges(wb)
    );
    let settings = settings_xml(wb);
    let styles_part = styles_xml(wb, layouts, (&spaces, &fonts, &out.common));
    let manifest = format!(
        "{HDR}<manifest:manifest xmlns:manifest=\"urn:oasis:names:tc:opendocument:xmlns:manifest:1.0\" manifest:version=\"1.2\"><manifest:file-entry manifest:full-path=\"/\" manifest:media-type=\"{MIME}\"/><manifest:file-entry manifest:full-path=\"content.xml\" manifest:media-type=\"text/xml\"/>{}</manifest:manifest>",
        if settings.is_some() { "<manifest:file-entry manifest:full-path=\"settings.xml\" manifest:media-type=\"text/xml\"/>".to_string() } else { String::new() } +
            if styles_part.is_some() { "<manifest:file-entry manifest:full-path=\"styles.xml\" manifest:media-type=\"text/xml\"/>" } else { "" } +
            &(1..=objects.len()).map(|k| format!("<manifest:file-entry manifest:full-path=\"Object {k}/\" manifest:media-type=\"application/vnd.oasis.opendocument.chart\"/><manifest:file-entry manifest:full-path=\"Object {k}/content.xml\" manifest:media-type=\"text/xml\"/>")).collect::<String>() + &out.manifest
    );

    let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let stored = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    let deflated = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    // The mimetype entry comes first and is not compressed, so file(1) and office suites can recognise the package.
    z.start_file("mimetype", stored).map_err(|e| e.to_string())?;
    z.write_all(MIME.as_bytes()).map_err(|e| e.to_string())?;
    z.start_file("META-INF/manifest.xml", deflated).map_err(|e| e.to_string())?;
    z.write_all(manifest.as_bytes()).map_err(|e| e.to_string())?;
    z.start_file("content.xml", deflated).map_err(|e| e.to_string())?;
    z.write_all(content.as_bytes()).map_err(|e| e.to_string())?;
    if let Some(st) = styles_part {
        z.start_file("styles.xml", deflated).map_err(|e| e.to_string())?;
        z.write_all(st.as_bytes()).map_err(|e| e.to_string())?;
    }
    if let Some(st) = settings {
        z.start_file("settings.xml", deflated).map_err(|e| e.to_string())?;
        z.write_all(st.as_bytes()).map_err(|e| e.to_string())?;
    }
    for (k, obj) in objects.iter().enumerate() {
        z.start_file(format!("Object {}/content.xml", k + 1), deflated).map_err(|e| e.to_string())?;
        z.write_all(obj.as_bytes()).map_err(|e| e.to_string())?;
    }
    for (name, b) in &out.files {
        z.start_file(name.as_str(), if name.starts_with("Pictures/") { stored } else { deflated }).map_err(|e| e.to_string())?;
        z.write_all(b).map_err(|e| e.to_string())?;
    }
    Ok(z.finish().map_err(|e| e.to_string())?.into_inner())
}
