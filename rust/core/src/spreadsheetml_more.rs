//! What an "XML Spreadsheet 2003" file says besides the values of its cells: styles with parents, names, links, notes, text with
//! formats in it, print setup, filters, conditional formats, validations and the view. The settings of a sheet are put in the
//! form that an .xlsx sheet has, so the same readers take them.

use crate::cell_look::{usual, with, More, Palette};
use crate::sheet::{Border, CellFmt, Sheet};
use crate::spreadsheetml::{attr, kids, num_format, r1c1_to_a1};
use crate::xml::{esc, Item, Node};
use std::collections::HashMap;
use std::sync::Arc;

/// The format of a style and its number-format text.
pub(crate) type Style = (CellFmt, Option<String>);

/// "#RRGGBB" as ARGB; 0 for "Automatic" and for what is no colour.
fn color(t: Option<&str>) -> u32 {
    t.and_then(crate::docs::html::css_colour).unwrap_or(0)
}

fn yes(t: Option<&str>) -> bool {
    t.is_some_and(|t| matches!(t.trim(), "1" | "true" | "True"))
}

/// An element that says "yes" by being there, unless it says "False".
fn has(n: &Node, name: &str) -> bool {
    kids(n, name).next().is_some_and(|e| !e.text.trim().eq_ignore_ascii_case("false"))
}

fn text(n: &Node, name: &str) -> Option<String> {
    kids(n, name).next().map(|e| e.text.trim().to_string()).filter(|t| !t.is_empty())
}

fn half_points(t: Option<&str>) -> Option<u16> {
    t.and_then(|v| v.trim().parse::<f32>().ok()).filter(|v| *v > 0.0).map(|v| (v * 2.0).round().clamp(2.0, 818.0) as u16)
}

fn line(style: &str, weight: Option<&str>) -> u8 {
    let weight = weight.and_then(|w| w.trim().parse::<u8>().ok()).unwrap_or(0);
    match (style, weight) {
        ("None" | "", _) => 0,
        ("Double", _) => 4,
        ("Dot", _) => 6,
        ("Continuous", 0) => 7,
        ("Continuous", 1) => 1,
        ("Continuous", 2) => 2,
        ("Continuous", _) => 3,
        _ => 5,
    }
}

/// The styles of the file by their id, and the look of a cell without one.
pub(crate) fn styles(wb: &Node) -> (HashMap<String, Style>, u32) {
    let all: HashMap<&str, &Node> = kids(wb, "Styles").flat_map(|s| kids(s, "Style")).filter_map(|s| Some((attr(s, "ID")?, s))).collect();
    // A style, then its parents, then the usual style.
    let family = |id: &str| -> Vec<&Node> {
        let mut out: Vec<&Node> = Vec::new();
        let mut at = Some(id);
        while let Some(s) = at.and_then(|i| all.get(i)).filter(|s| !out.iter().any(|o| std::ptr::eq(*o, **s))) {
            out.push(s);
            at = attr(s, "Parent");
        }
        out.extend(all.get("Default").filter(|d| !out.iter().any(|o| std::ptr::eq(*o, **d))));
        out
    };
    let font = |family: &[&Node]| -> (String, u16, Option<Node>) {
        let mut name = "Arial".to_string();
        let mut size = 20;
        let fonts: Vec<&Node> = family.iter().rev().filter_map(|s| kids(s, "Font").next()).collect();
        for f in &fonts {
            name = attr(f, "FontName").filter(|n| !n.trim().is_empty()).map_or(name, str::to_string);
            size = half_points(attr(f, "Size")).unwrap_or(size);
        }
        (name, size, fonts.last().map(|f| (*f).clone()))
    };
    let (base_name, base_size, _) = font(&family("Default"));
    let base = usual(&base_name, base_size);
    let map = all.keys().map(|id| (id.to_string(), style(&family(id), &font(&family(id)), (&base_name, base_size, base)))).collect();
    (map, base)
}

fn style(family: &[&Node], font: &(String, u16, Option<Node>), base: (&str, u16, u32)) -> Style {
    let part = |name: &str| family.iter().find_map(|s| s.children.iter().find(|c| c.name.rsplit(':').next() == Some(name)));
    let mut f = CellFmt::default();
    let mut more = More::default();
    let mut custom = None;
    if let Some(n) = part("NumberFormat") {
        (f.num, custom) = num_format(attr(n, "Format").unwrap_or(""));
    }
    if let Some(n) = &font.2 {
        f.bold = yes(attr(n, "Bold"));
        f.italic = yes(attr(n, "Italic"));
        f.underline = !matches!(attr(n, "Underline"), None | Some("None" | ""));
        f.color = color(attr(n, "Color"));
        if f.color == 0xFF00_0000 {
            f.color = 0;
        }
        more.double_underline = attr(n, "Underline").is_some_and(|u| u.starts_with("Double"));
        more.strike = yes(attr(n, "StrikeThrough"));
        more.raised = match attr(n, "VerticalAlign") {
            Some("Superscript") => 1,
            Some("Subscript") => -1,
            _ => 0,
        };
    }
    if font.1 != base.1 {
        f.size = font.1;
    }
    more.font = Some(font.0.clone()).filter(|n| n != base.0);
    if let Some(a) = part("Alignment") {
        (f.align, more.horizontal) = match attr(a, "Horizontal") {
            Some("Left") => (1, None),
            Some("Center") => (2, None),
            Some("Right") => (3, None),
            Some("Fill") => (0, Some("fill")),
            Some("Justify") => (0, Some("justify")),
            Some("CenterAcrossSelection") => (2, Some("centerContinuous")),
            Some("Distributed" | "JustifyDistributed") => (0, Some("distributed")),
            _ => (0, None),
        };
        f.valign = match attr(a, "Vertical") {
            Some("Top") => 1,
            Some("Center") => 2,
            _ => 0,
        };
        f.wrap = yes(attr(a, "WrapText"));
        f.shrink = yes(attr(a, "ShrinkToFit"));
        more.indent = attr(a, "Indent").and_then(|v| v.trim().parse().ok()).unwrap_or(0);
        f.rotation = if yes(attr(a, "VerticalText")) { 255 } else { attr(a, "Rotate").and_then(|v| v.trim().parse::<f32>().ok()).map_or(0, |v| v.clamp(-90.0, 90.0) as i16) };
    }
    if let Some(i) = part("Interior") {
        let (front, back) = (color(attr(i, "PatternColor")), color(attr(i, "Color")));
        let kind = match attr(i, "Pattern") {
            Some("None") => 0,
            // A program that forgets the pattern means a plain colour.
            None => u8::from(back != 0),
            Some("Solid") => 1,
            Some("Gray50") => 2,
            Some("Gray75") => 3,
            Some("Gray25") => 4,
            Some("Gray125") => 17,
            Some("Gray0625") => 18,
            Some(p) if p.starts_with("Thin") => 11,
            Some(_) => 5,
        };
        f.fill = if kind == 1 { back } else { crate::xls_look::blend(kind, front, back) };
    }
    for b in part("Borders").into_iter().flat_map(|b| kids(b, "Border")) {
        let style = line(attr(b, "LineStyle").unwrap_or(""), attr(b, "Weight"));
        if style == 0 {
            continue;
        }
        let ink = color(attr(b, "Color"));
        let one = Border { style, color: if ink == 0xFF00_0000 { 0 } else { ink } };
        match attr(b, "Position") {
            Some("Left") => f.border[0] = one,
            Some("Right") => f.border[1] = one,
            Some("Top") => f.border[2] = one,
            Some("Bottom") => f.border[3] = one,
            Some("DiagonalLeft") => more.diagonal = Some((true, more.diagonal.is_some_and(|d| d.1), one)),
            Some("DiagonalRight") => more.diagonal = Some((more.diagonal.is_some_and(|d| d.0), true, one)),
            _ => {}
        }
    }
    if let Some(p) = part("Protection") {
        f.unlocked = attr(p, "Protected") == Some("0");
    }
    (with(f, &custom, &more, base.2), custom)
}

/// The named ranges of the workbook or of a sheet: name and formula text, without the ones that a program uses itself.
pub(crate) fn names(n: &Node) -> Vec<(String, String)> {
    let list = kids(n, "Names").flat_map(|n| kids(n, "NamedRange"));
    list.filter_map(|r| {
        let to = r1c1_to_a1(attr(r, "RefersTo")?, 0, 0)?;
        Some((attr(r, "Name")?.trim().to_string(), to.trim_start_matches('=').to_string()))
    })
    .filter(|(n, t)| !n.is_empty() && !t.is_empty())
    .collect()
}

/// The names that only the print setup needs, as .xlsx files call them.
pub(crate) fn print_name(name: &str) -> Option<&'static str> {
    match name.trim_start_matches("_xlnm.") {
        "Print_Area" => Some("_xlnm.Print_Area"),
        "Print_Titles" => Some("_xlnm.Print_Titles"),
        "_FilterDatabase" => Some(""),
        _ => None,
    }
}

/// The text of a cell or a note when it has formats in it, as an .xlsx file has it.
pub(crate) fn rich(data: &Node) -> Option<Node> {
    fn walk(n: &Node, look: &[(String, String)], out: &mut Vec<Node>) {
        for item in &n.order {
            match item {
                Item::Text(t) if !t.is_empty() => out.push(run(t, look)),
                Item::Text(_) => {}
                Item::Child(i) => {
                    let c = &n.children[*i];
                    let mut look = look.to_vec();
                    let mut set = |name: &str, xml: String| {
                        look.retain(|l| l.0 != name);
                        look.push((name.to_string(), xml));
                    };
                    match c.name.rsplit(':').next().unwrap_or("").to_ascii_lowercase().as_str() {
                        "br" => out.push(run("\n", &look)),
                        "b" => set("b", "<b/>".into()),
                        "i" => set("i", "<i/>".into()),
                        "u" => set("u", "<u/>".into()),
                        "s" => set("strike", "<strike/>".into()),
                        "sup" => set("vertAlign", "<vertAlign val=\"superscript\"/>".into()),
                        "sub" => set("vertAlign", "<vertAlign val=\"subscript\"/>".into()),
                        "font" => {
                            if let Some(v) = half_points(attr(c, "Size")) {
                                set("sz", format!("<sz val=\"{}\"/>", f32::from(v) / 2.0));
                            }
                            if let Some(v) = Some(color(attr(c, "Color"))).filter(|v| *v != 0) {
                                set("color", format!("<color rgb=\"{v:08X}\"/>"));
                            }
                            if let Some(v) = attr(c, "Face") {
                                set("rFont", format!("<rFont val=\"{}\"/>", esc(v)));
                            }
                        }
                        _ => {}
                    }
                    walk(c, &look, out);
                }
            }
        }
    }
    fn run(t: &str, look: &[(String, String)]) -> Node {
        const ORDER: [&str; 8] = ["b", "i", "strike", "vertAlign", "u", "sz", "color", "rFont"];
        let inside: String = ORDER.iter().filter_map(|k| look.iter().find(|l| l.0 == *k)).map(|l| l.1.as_str()).collect();
        let look = if inside.is_empty() { inside } else { format!("<rPr>{inside}</rPr>") };
        crate::xml::parse(format!("<r>{look}<t xml:space=\"preserve\">{}</t></r>", esc(t)).as_bytes()).unwrap_or_default()
    }
    if !data.children.iter().any(|c| !c.name.to_ascii_lowercase().ends_with("br")) {
        return None;
    }
    let mut n = Node::new("si", &[]);
    walk(data, &[], &mut n.children);
    n.children.iter().any(|r| r.child("rPr").is_some()).then_some(n)
}

/// The link, the note and the formats in the text of a cell.
pub(crate) fn cell_extras(cell: &Node, at: (u32, u32), sh: &mut Sheet) {
    if let Some(h) = attr(cell, "HRef").map(str::trim).filter(|h| !h.is_empty()) {
        let (address, place) = h.split_once('#').unwrap_or((h, ""));
        let tip = attr(cell, "HRefScreenTip").unwrap_or("").to_string();
        sh.extras.entry(at).or_default().link = Some(Arc::new(crate::sheet_extra::Link { address: address.into(), place: place.into(), tip }));
    }
    if let Some(n) = kids(cell, "Data").next().and_then(rich) {
        if let Some(r) = crate::sheet_extra::Rich::read(&n, &Palette::default()) {
            sh.extras.entry(at).or_default().rich = Some(Arc::new(r));
        }
    }
    if let Some(c) = kids(cell, "Comment").next() {
        let Some(d) = kids(c, "Data").next() else { return };
        let t = crate::spreadsheetml::all_text(d);
        if !t.trim().is_empty() {
            let mut n = rich(d).unwrap_or_default();
            n.name = "text".into();
            let note = Node { children: vec![n], ..Node::new("comment", &[]) };
            sh.extras.entry(at).or_default().note = Some(Arc::new(crate::sheet_extra::NoteText::read(&note, attr(c, "Author").unwrap_or(""), &t)));
            sh.comments.insert(at, t);
        }
    }
}

/// "R1C1:R3C2,R5C1" as "A1:B3 A5"; the first cell too. None when it names no cells.
fn areas(t: &str) -> Option<(String, (u32, u32))> {
    let all: Vec<String> = t.split(',').filter_map(|a| r1c1_to_a1(&format!("={}", a.trim()), 0, 0)).map(|a| a.replace(['=', '$'], "")).filter(|a| !a.is_empty()).collect();
    let first = all.first()?.split(':').next().and_then(crate::refs::parse_ref)?;
    Some((all.join(" "), first))
}

const OPS: [(&str, &str); 8] = [
    ("Between", "between"),
    ("NotBetween", "notBetween"),
    ("Equal", "equal"),
    ("NotEqual", "notEqual"),
    ("Less", "lessThan"),
    ("Greater", "greaterThan"),
    ("LessOrEqual", "lessThanOrEqual"),
    ("GreaterOrEqual", "greaterThanOrEqual"),
];

fn op(t: Option<String>) -> Option<&'static str> {
    OPS.iter().find(|o| Some(o.0) == t.as_deref()).map(|o| o.1)
}

fn formula(t: Option<String>, at: (u32, u32)) -> Option<String> {
    let t = t?;
    r1c1_to_a1(&format!("={}", t.trim_start_matches('=')), at.0, at.1).map(|f| f[1..].to_string())
}

/// The look of a conditional format, from its text ("color:red;font-weight:700;background:yellow").
fn cond_look(css: &str) -> String {
    let (mut font, mut fill, mut border) = (String::new(), String::new(), String::new());
    for (k, v) in css.split(';').filter_map(|p| p.split_once(':')).map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim())) {
        let c = color(Some(v));
        match k.as_str() {
            "font-weight" if v == "bold" || v.parse::<u32>().is_ok_and(|w| w >= 600) => font.insert_str(0, "<b/>"),
            "font-style" if v == "italic" => font += "<i/>",
            "text-line-through" | "text-decoration" if v.contains("single") || v.contains("line-through") => font += "<strike/>",
            "text-underline-style" if v != "none" => font += "<u/>",
            "color" if c != 0 => font += &format!("<color rgb=\"{c:08X}\"/>"),
            "background" | "background-color" if c != 0 => fill = format!("<fill><patternFill><bgColor rgb=\"{c:08X}\"/></patternFill></fill>"),
            "border" if v != "none" => {
                let ink = v.split_whitespace().map(|p| color(Some(p))).find(|c| *c != 0).map_or(String::new(), |c| format!("<color rgb=\"{c:08X}\"/>"));
                border = format!("<border>{}</border>", ["left", "right", "top", "bottom"].map(|s| format!("<{s} style=\"thin\">{ink}</{s}>")).concat());
            }
            _ => {}
        }
    }
    if !font.is_empty() {
        font = format!("<font>{font}</font>");
    }
    format!("<dxf>{font}{fill}{border}</dxf>")
}

/// The settings of a sheet in the form of an .xlsx sheet, and the looks of its conditional formats.
fn as_xlsx(ws: &Node, sh: &Sheet) -> (String, Vec<Node>) {
    let none = Node::default();
    let opts = kids(ws, "WorksheetOptions").next().unwrap_or(&none);
    let mut out = String::from("<worksheet>");
    let mut dxfs = Vec::new();
    let flag = |on: bool, k: &str, v: &str| if on { format!(" {k}=\"{v}\"") } else { String::new() };
    let value = |k: &str, v: Option<String>| v.filter(|v| v.parse::<f64>().is_ok()).map(|v| format!(" {k}=\"{v}\"")).unwrap_or_default();
    out += "<sheetViews><sheetView";
    out += &flag(has(opts, "DoNotDisplayGridlines"), "showGridLines", "0");
    out += &flag(has(opts, "DoNotDisplayHeadings"), "showRowColHeaders", "0");
    out += &flag(has(opts, "DoNotDisplayZeros") || has(opts, "DoNotDisplayZeroes"), "showZeros", "0");
    out += &flag(yes(attr(ws, "RightToLeft")), "rightToLeft", "1");
    out += &value("zoomScale", text(opts, "Zoom"));
    out += " workbookViewId=\"0\">";
    if sh.freeze_rows > 0 || sh.freeze_cols > 0 {
        let pane = match (sh.freeze_rows > 0, sh.freeze_cols > 0) {
            (true, true) => "bottomRight",
            (true, false) => "bottomLeft",
            _ => "topRight",
        };
        let corner = crate::ref_name(sh.freeze_rows, sh.freeze_cols);
        out += &format!("<pane{}{} topLeftCell=\"{corner}\" activePane=\"{pane}\" state=\"frozen\"/>", flag(sh.freeze_cols > 0, "xSplit", &sh.freeze_cols.to_string()), flag(sh.freeze_rows > 0, "ySplit", &sh.freeze_rows.to_string()));
    }
    out += "</sheetView></sheetViews>";
    if yes(attr(ws, "Protected")) {
        out += &format!("<sheetProtection sheet=\"1\"{}{}/>", flag(has(opts, "ProtectObjects"), "objects", "1"), flag(has(opts, "ProtectScenarios"), "scenarios", "1"));
    }
    if let Some((f, (area, _))) = kids(ws, "AutoFilter").next().and_then(|f| Some((f, areas(attr(f, "Range")?)?))) {
        out += &format!("<autoFilter ref=\"{area}\">");
        let mut col = 0u32;
        for c in kids(f, "AutoFilterColumn") {
            col = attr(c, "Index").and_then(|i| i.trim().parse().ok()).unwrap_or(col + 1);
            let inside = filter_column(c);
            if !inside.is_empty() && col > 0 {
                out += &format!("<filterColumn colId=\"{}\">{inside}</filterColumn>", col - 1);
            }
        }
        out += "</autoFilter>";
    }
    let mut prio = 0;
    for cf in kids(ws, "ConditionalFormatting") {
        let Some((at, corner)) = text(cf, "Range").and_then(|r| areas(&r)) else { continue };
        out += &format!("<conditionalFormatting sqref=\"{at}\">");
        for c in kids(cf, "Condition") {
            prio += 1;
            let look = kids(c, "Format").next().and_then(|f| attr(f, "Style")).unwrap_or("");
            dxfs.push(crate::xml::parse(cond_look(look).as_bytes()).unwrap_or_default());
            let kind = op(text(c, "Qualifier")).map_or("type=\"expression\"".to_string(), |o| format!("type=\"cellIs\" operator=\"{o}\""));
            let fs: String = ["Value1", "Value2"].iter().filter_map(|k| formula(text(c, k), corner)).map(|f| format!("<formula>{}</formula>", esc(&f))).collect();
            out += &format!("<cfRule {kind} dxfId=\"{}\" priority=\"{prio}\" stopIfTrue=\"1\">{fs}</cfRule>", dxfs.len() - 1);
        }
        out += "</conditionalFormatting>";
    }
    for v in kids(ws, "DataValidation") {
        out += &validation(v).unwrap_or_default();
    }
    out += &page(opts);
    for (list, item, place, name) in [("RowBreaks", "RowBreak", "Row", "rowBreaks"), ("ColBreaks", "ColBreak", "Column", "colBreaks")] {
        let all: Vec<String> = kids(ws, "PageBreaks").flat_map(|b| kids(b, list)).flat_map(|l| kids(l, item)).filter_map(|b| text(b, place)).filter(|v| v.parse::<u32>().is_ok_and(|v| v > 0)).collect();
        if !all.is_empty() {
            let brks: String = all.iter().map(|v| format!("<brk id=\"{v}\" max=\"16383\" man=\"1\"/>")).collect();
            out += &format!("<{name} count=\"{0}\" manualBreakCount=\"{0}\">{brks}</{name}>", all.len());
        }
    }
    (out + "</worksheet>", dxfs)
}

fn filter_column(c: &Node) -> String {
    let group = kids(c, "AutoFilterAnd").next().map(|g| (g, true)).or_else(|| kids(c, "AutoFilterOr").next().map(|g| (g, false)));
    let count = attr(c, "Value").unwrap_or("10");
    match attr(c, "Type") {
        Some("Blanks") => "<filters blank=\"1\"/>".into(),
        Some("NonBlanks") => "<customFilters><customFilter operator=\"notEqual\" val=\" \"/></customFilters>".into(),
        Some(t @ ("Top" | "TopPercent" | "Bottom" | "BottomPercent")) => {
            format!("<top10 top=\"{}\" percent=\"{}\" val=\"{}\"/>", u8::from(t.starts_with("Top")), u8::from(t.ends_with("Percent")), esc(count))
        }
        Some("Custom") | None => {
            let (list, both) = group.unwrap_or((c, false));
            let tests: Vec<String> = kids(list, "AutoFilterCondition")
                .map(|t| {
                    let op = match attr(t, "Operator") {
                        Some("DoesNotEqual") => " operator=\"notEqual\"",
                        Some("GreaterThan") => " operator=\"greaterThan\"",
                        Some("GreaterThanOrEqual") => " operator=\"greaterThanOrEqual\"",
                        Some("LessThan") => " operator=\"lessThan\"",
                        Some("LessThanOrEqual") => " operator=\"lessThanOrEqual\"",
                        _ => "",
                    };
                    format!("<customFilter{op} val=\"{}\"/>", esc(attr(t, "Value").unwrap_or("")))
                })
                .collect();
            if tests.is_empty() { String::new() } else { format!("<customFilters{}>{}</customFilters>", if both { " and=\"1\"" } else { "" }, tests.concat()) }
        }
        _ => String::new(),
    }
}

fn validation(v: &Node) -> Option<String> {
    let (at, corner) = areas(&text(v, "Range")?)?;
    let kind = match text(v, "Type")?.as_str() {
        "List" => "list",
        "Whole" => "whole",
        "Decimal" => "decimal",
        "Date" => "date",
        "Time" => "time",
        "TextLength" => "textLength",
        "Custom" => "custom",
        _ => return None,
    };
    let mut a = format!("<dataValidation type=\"{kind}\" sqref=\"{at}\"");
    if let Some(o) = op(text(v, "Qualifier")) {
        a += &format!(" operator=\"{o}\"");
    }
    match text(v, "ErrorStyle").as_deref() {
        Some("Warn") => a += " errorStyle=\"warning\"",
        Some("Info") => a += " errorStyle=\"information\"",
        _ => {}
    }
    // The file says only what is not usual: an empty cell is good, and the messages show.
    for (k, usual) in [("allowBlank", !text(v, "UseBlank").is_some_and(|t| t.eq_ignore_ascii_case("false"))), ("showInputMessage", !has(v, "InputHide")), ("showErrorMessage", !has(v, "ErrorHide")), ("showDropDown", has(v, "ComboHide"))] {
        if usual {
            a += &format!(" {k}=\"1\"");
        }
    }
    for (k, from) in [("errorTitle", "ErrorTitle"), ("error", "ErrorMessage"), ("promptTitle", "InputTitle"), ("prompt", "InputMessage")] {
        if let Some(t) = text(v, from) {
            a += &format!(" {k}=\"{}\"", esc(&t));
        }
    }
    let first = formula(text(v, "Min").or_else(|| text(v, "Value")), corner);
    let fs: String = [(first, "formula1"), (formula(text(v, "Max"), corner), "formula2")].into_iter().filter_map(|(f, k)| Some(format!("<{k}>{}</{k}>", esc(&f?)))).collect();
    Some(format!("{a}>{fs}</dataValidation>"))
}

/// Print options, margins, page setup, header and footer.
fn page(opts: &Node) -> String {
    let none = Node::default();
    let setup = kids(opts, "PageSetup").next().unwrap_or(&none);
    let print = kids(opts, "Print").next().unwrap_or(&none);
    let layout = kids(setup, "Layout").next().unwrap_or(&none);
    let mut out = String::new();
    let on = [
        ("headings", has(print, "RowColHeadings")),
        ("gridLines", has(print, "Gridlines")),
        ("horizontalCentered", yes(attr(layout, "CenterHorizontal"))),
        ("verticalCentered", yes(attr(layout, "CenterVertical"))),
    ];
    if on.iter().any(|o| o.1) {
        out += &format!("<printOptions{}/>", on.iter().filter(|o| o.1).map(|o| format!(" {}=\"1\"", o.0)).collect::<String>());
    }
    let number = |n: Option<&Node>, k: &str, usual: f64| n.and_then(|n| attr(n, k)).and_then(|v| v.trim().parse::<f64>().ok()).filter(|v| (0.0..100.0).contains(v)).unwrap_or(usual);
    let (head, foot, sides) = (kids(setup, "Header").next(), kids(setup, "Footer").next(), kids(setup, "PageMargins").next());
    if head.is_some() || foot.is_some() || sides.is_some() {
        out += &format!(
            "<pageMargins left=\"{}\" right=\"{}\" top=\"{}\" bottom=\"{}\" header=\"{}\" footer=\"{}\"/>",
            number(sides, "Left", 0.75),
            number(sides, "Right", 0.75),
            number(sides, "Top", 1.0),
            number(sides, "Bottom", 1.0),
            number(head, "Margin", 0.5),
            number(foot, "Margin", 0.5)
        );
    }
    let mut a = String::new();
    for (k, from) in [("paperSize", "PaperSizeIndex"), ("scale", "Scale"), ("fitToWidth", "FitWidth"), ("fitToHeight", "FitHeight"), ("copies", "NumberofCopies")] {
        if let Some(v) = text(print, from).filter(|v| v.parse::<u32>().is_ok()) {
            a += &format!(" {k}=\"{v}\"");
        }
    }
    if let Some(v) = attr(layout, "StartPageNumber").filter(|v| v.parse::<u32>().is_ok()) {
        a += &format!(" firstPageNumber=\"{v}\" useFirstPageNumber=\"1\"");
    }
    if attr(layout, "Orientation") == Some("Landscape") {
        a += " orientation=\"landscape\"";
    }
    for (k, v, from) in [("pageOrder", "overThenDown", "LeftToRight"), ("blackAndWhite", "1", "BlackAndWhite"), ("draft", "1", "DraftQuality")] {
        if has(print, from) {
            a += &format!(" {k}=\"{v}\"");
        }
    }
    if !a.is_empty() {
        out += &format!("<pageSetup{a}/>");
    }
    let line = |n: Option<&Node>, k: &str| n.and_then(|n| attr(n, "Data")).filter(|t| !t.is_empty()).map(|t| format!("<{k}>{}</{k}>", esc(t))).unwrap_or_default();
    let lines = line(head, "oddHeader") + &line(foot, "oddFooter");
    if !lines.is_empty() {
        out += &format!("<headerFooter>{lines}</headerFooter>");
    }
    out
}

/// Reads the settings of a sheet, after its cells.
pub(crate) fn settings(ws: &Node, sh: &mut Sheet) {
    let (xml, dxfs) = as_xlsx(ws, sh);
    let Ok(doc) = crate::xml::parse(xml.as_bytes()) else { return };
    sh.protected = doc.child("sheetProtection").is_some();
    sh.hide_gridlines = doc.all("sheetView").first().is_some_and(|v| v.attr("showGridLines") == Some("0"));
    let opts = kids(ws, "WorksheetOptions").next();
    sh.print.fit = opts.is_some_and(|o| has(o, "FitToPage"));
    if let Some(i) = opts.and_then(|o| text(o, "TabColorIndex")).and_then(|i| i.parse::<usize>().ok()) {
        sh.tab_color = crate::xls_look::indexed(i);
    }
    for name in crate::save_loss::ORDER {
        if let Some(el) = doc.child(name) {
            el.to_xml(&mut sh.print.xml);
        }
    }
    crate::sheet_kept::read(&doc, sh);
    if let Some(f) = doc.child("autoFilter") {
        let ends = f.attr("ref").and_then(|r| r.split_once(':')).and_then(|(a, b)| Some((crate::refs::parse_ref(a)?, crate::refs::parse_ref(b)?)));
        if let Some((a, b)) = ends {
            let mut filter = crate::sheet::AutoFilter::read(f, [a.0, a.1, b.0, b.1], &|_| None);
            filter.settle(sh);
            // A row that the filter hides is not hidden by hand.
            let by_filter: Vec<u32> = sh.hidden_rows.iter().copied().filter(|r| *r > a.0 && *r <= b.0 && !filter.passes(sh, *r)).collect();
            by_filter.iter().for_each(|r| {
                sh.hidden_rows.remove(r);
            });
            sh.filter = Some(filter);
        }
    }
    crate::sheet_rules::read(&doc, &dxfs, &Palette::default(), sh);
}
