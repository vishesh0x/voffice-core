//! Tables: sizes, cells, merges and the look from the table style, the built-in ones of PowerPoint included.

use super::super::model::{SCell, STable};
use super::text::{theme_font, vertical, TextFrom};
use super::*;

/// The look that a table style gives to a part of a table, or that the parts together give to one cell.
#[derive(Clone, Default, Debug)]
struct Part {
    fill: Option<Fill>,
    /// left, right, top, bottom, and the lines between columns and between rows. `Some` with no colour: no line.
    edges: [Option<StyleLine>; 6],
    color: Option<i32>,
    bold: Option<bool>,
    italic: Option<bool>,
    font: Option<String>,
}

/// A table style and the parts of it that the table turns on.
#[derive(Default)]
pub(super) struct Style {
    parts: HashMap<String, Part>,
    flags: HashSet<String>,
    back: Option<Fill>,
}

const LEFT: usize = 0;
const RIGHT: usize = 1;
const TOP: usize = 2;
const BOTTOM: usize = 3;
const BETWEEN_COLS: usize = 4;
const BETWEEN_ROWS: usize = 5;

const EDGE_TAGS: [&str; 6] = ["a:left", "a:right", "a:top", "a:bottom", "a:insideV", "a:insideH"];

fn line_of(ln: &Node, th: &ThemeInfo) -> StyleLine {
    let mut l = style::line_of(&mapped(ln, th), &th.color_scheme());
    if attr_f(ln, "w").is_none() {
        l.width_pt = 1.0;
    }
    l
}

impl Style {
    /// The parts of a style, weakest first, that hold for a cell.
    fn on(&self, r: usize, c: usize, rows: usize, cols: usize) -> Vec<&Part> {
        let on = |f: &str| self.flags.contains(f);
        let (first_row, last_row, first_col, last_col) =
            (on("firstRow") && r == 0, on("lastRow") && r + 1 == rows, on("firstCol") && c == 0, on("lastCol") && c + 1 == cols);
        let mut names = vec!["wholeTbl"];
        let band = |on: bool, i: usize, head: bool, edge: bool| (on && !edge).then(|| (i - usize::from(head)) % 2 == 0);
        if let Some(odd) = band(on("bandCol"), c, on("firstCol"), first_col || last_col) {
            names.push(if odd { "band1V" } else { "band2V" });
        }
        if let Some(odd) = band(on("bandRow"), r, on("firstRow"), first_row || last_row) {
            names.push(if odd { "band1H" } else { "band2H" });
        }
        for (yes, name) in [(last_col, "lastCol"), (first_col, "firstCol"), (last_row, "lastRow"), (first_row, "firstRow")] {
            if yes {
                names.push(name);
            }
        }
        for (yes, name) in [(last_row && last_col, "seCell"), (last_row && first_col, "swCell"), (first_row && last_col, "neCell"), (first_row && first_col, "nwCell")] {
            if yes {
                names.push(name);
            }
        }
        names.iter().filter_map(|n| self.parts.get(*n)).collect()
    }

    /// What the style says for one cell. Its edges are the ones at the four sides of this cell.
    fn cell(&self, r: usize, c: usize, rows: usize, cols: usize) -> Part {
        let on = |f: &str| self.flags.contains(f);
        let mut out = Part::default();
        for p in self.on(r, c, rows, cols) {
            if p.fill.is_some() {
                out.fill = p.fill.clone();
            }
            out.color = p.color.or(out.color);
            out.bold = p.bold.or(out.bold);
            out.italic = p.italic.or(out.italic);
            out.font = p.font.clone().or(out.font.take());
        }
        // A part has its outer lines at its own sides, and the lines between the cells inside it.
        let whole = |i: usize, n: usize| (i == 0, i + 1 == n);
        for (name, inside) in [
            ("wholeTbl", (whole(c, cols), whole(r, rows))),
            ("band1H", (whole(c, cols), (true, true))),
            ("band2H", (whole(c, cols), (true, true))),
            ("band1V", ((true, true), whole(r, rows))),
            ("band2V", ((true, true), whole(r, rows))),
            ("lastCol", ((true, true), whole(r, rows))),
            ("firstCol", ((true, true), whole(r, rows))),
            ("lastRow", (whole(c, cols), (true, true))),
            ("firstRow", (whole(c, cols), (true, true))),
        ] {
            let here = match name {
                "wholeTbl" => true,
                "firstRow" => on(name) && r == 0,
                "lastRow" => on(name) && r + 1 == rows,
                "firstCol" => on(name) && c == 0,
                "lastCol" => on(name) && c + 1 == cols,
                _ => false,
            } || (name.starts_with("band") && self.on(r, c, rows, cols).iter().any(|p| self.parts.get(name).is_some_and(|q| std::ptr::eq(*p, q))));
            let Some(p) = self.parts.get(name).filter(|_| here) else { continue };
            let ((l, rr), (t, b)) = inside;
            for (side, outer, own, between) in [(LEFT, l, LEFT, BETWEEN_COLS), (RIGHT, rr, RIGHT, BETWEEN_COLS), (TOP, t, TOP, BETWEEN_ROWS), (BOTTOM, b, BOTTOM, BETWEEN_ROWS)] {
                if let Some(e) = &p.edges[if outer { own } else { between }] {
                    out.edges[side] = Some(e.clone());
                }
            }
        }
        out
    }
}

impl Reader<'_> {
    /// The style that a table names, from the file or from the ones that PowerPoint has built in.
    fn style_of(&mut self, tbl: &Node, th: &ThemeInfo) -> Style {
        let none = Node::new("a:tblPr", &[]);
        let pr = tbl.child("a:tblPr").unwrap_or(&none);
        let flags: HashSet<String> =
            ["firstRow", "lastRow", "firstCol", "lastCol", "bandRow", "bandCol"].iter().filter(|f| matches!(pr.attr(f), Some("1" | "true"))).map(|f| f.to_string()).collect();
        let own = pr.child("a:tableStyle").cloned();
        let id = pr.child("a:tableStyleId").map(|n| n.text.trim().to_string()).unwrap_or_default();
        let node = own.or_else(|| {
            let lst = self.xml(Some("ppt/tableStyles.xml"))?;
            let st = lst.kids("a:tblStyle").find(|s| s.attr("styleId").is_some_and(|i| i.eq_ignore_ascii_case(&id)))?;
            Some(st.clone())
        });
        let mut out = match node {
            Some(n) if !n.children.is_empty() => read_style(&n, th),
            // A table that names no style has thin dark lines.
            _ => built_in(if id.is_empty() { "5940675A-B579-460E-94D1-54222C63F5DA" } else { &id }, th).unwrap_or_default(),
        };
        out.flags = flags;
        out
    }

    /// The table `tbl` of `frame`, in a box of `b` (shares of the slide).
    pub(super) fn table(&mut self, tbl: &Node, part: &str, th: &ThemeInfo, b: [f32; 5], frame: &Node) -> Option<SShape> {
        // The words of a table on a layout are not for editing.
        let at = self.ptr_map.contains_key(&(frame as *const Node as usize)).then_some(frame);
        let trs: Vec<&Node> = tbl.kids("a:tr").collect();
        let (mut cols, n_rows) = (grid_of(tbl), trs.len());
        let n_cols = trs.iter().map(|tr| tr.kids("a:tc").count()).max().unwrap_or(0);
        if n_rows == 0 || n_cols == 0 {
            return None;
        }
        // A file with too few columns in its grid has the rest as wide as the others.
        let usual = if cols.is_empty() { (b[2] * self.w_e / EMU / n_cols as f32).max(1.0) } else { cols.iter().sum::<f32>() / cols.len() as f32 };
        cols.resize(n_cols, usual);
        // The frame says the size; the columns say the shares of it when they differ (a table in a scaled group).
        let (wide, sum) = (b[2] * self.w_e / EMU, cols.iter().sum::<f32>());
        let k = if sum > 0.0 && wide > 1.0 { (wide / sum).clamp(0.05, 20.0) } else { 1.0 };
        let k = if (k - 1.0).abs() < 0.02 || tbl.child("a:tblGrid").is_some() { 1.0 } else { k };
        cols.iter_mut().for_each(|c| *c *= k);
        let rows: Vec<f32> = trs.iter().map(|tr| (attr_f(tr, "h").unwrap_or(0.0) / EMU).clamp(0.0, 10_000.0)).collect();
        let style = self.style_of(tbl, th);
        let has_style = !style.parts.is_empty();
        let mut cells: Vec<Vec<SCell>> = Vec::with_capacity(n_rows);
        let mut words: Vec<Vec<String>> = Vec::with_capacity(n_rows);
        let mut fills: Vec<Vec<Option<i32>>> = Vec::with_capacity(n_rows);
        for (r, tr) in trs.iter().enumerate() {
            let mut row = Vec::with_capacity(n_cols);
            let mut plain = Vec::with_capacity(n_cols);
            let mut colors = Vec::with_capacity(n_cols);
            for (c, tc) in tr.kids("a:tc").enumerate() {
                let from = style.cell(r, c, n_rows, n_cols);
                self.cell = Some((r, c));
                let cell = self.cell(tc, part, th, &from, at);
                self.cell = None;
                plain.push(tc.child("a:txBody").map_or(String::new(), |t| t.kids("a:p").map(|p| p.all("a:t").iter().map(|t| t.text.as_str()).collect::<String>()).collect::<Vec<_>>().join("\n")));
                colors.push(match &cell.fill {
                    Some(Fill::Solid(c)) if c >> 24 != 0 => Some(*c as i32),
                    Some(Fill::Linear { stops, .. } | Fill::Radial { stops, .. }) => stops.first().map(|s| s.1 as i32),
                    _ => None,
                });
                row.push(cell);
            }
            row.resize(n_cols, SCell { span: (1, 1), ..Default::default() });
            cells.push(row);
            words.push(plain);
            fills.push(colors);
        }
        // A merge that leaves the table is cut.
        for r in 0..n_rows {
            for c in 0..n_cols {
                let s = &mut cells[r][c].span;
                *s = (s.0.min(n_cols - c), s.1.min(n_rows - r));
            }
        }
        let dark = th.scheme.get("dk1").copied().unwrap_or(0xFF00_0000u32 as i32);
        let line = cells.iter().flatten().flat_map(|c| &c.edges).flatten().find_map(|e| e.color).map(|c| c as i32);
        // The own fill of the table is behind its cells, in place of the one of the style.
        let pr = tbl.child("a:tblPr");
        let back = pr.and_then(|p| fill_of_holder(p, th)).or_else(|| style.back.clone());
        let table = STable { cols, rows, cells, rtl: pr.and_then(|p| p.attr("rtl")).is_some_and(|v| v == "1" || v == "true"), back };
        Some(SShape {
            x: b[0],
            y: b[1],
            w: b[2],
            h: b[3],
            table: Some(words),
            line: line.or((!has_style).then_some(dark)),
            table_fill: fills.iter().any(|r| r.iter().any(|f| f.is_some())).then_some(fills),
            grid: Some(std::sync::Arc::new(table)),
            ..Default::default()
        })
    }

    fn cell(&mut self, tc: &Node, part: &str, th: &ThemeInfo, from: &Part, at: Option<&Node>) -> SCell {
        let covered = |a: &str| matches!(tc.attr(a), Some("1" | "true"));
        let span = if covered("hMerge") || covered("vMerge") {
            (0, 0)
        } else {
            let n = |a: &str| attr_i(tc, a).unwrap_or(1).clamp(1, 10_000) as usize;
            (n("gridSpan"), n("rowSpan"))
        };
        let pr = tc.child("a:tcPr");
        let measure = |a: &str, or: f32| (pr.and_then(|p| attr_f(p, a)).unwrap_or(or) / EMU).clamp(0.0, 1000.0);
        let fill = if has_fill_spec(pr) { pr.and_then(|p| fill_of_holder(p, th)) } else { from.fill.clone() };
        let image = pr.and_then(|p| self.pic_fill_of(p, part, th)).map(|p| p.pic);
        let mut edges: [Option<StyleLine>; 4] = std::array::from_fn(|i| from.edges[i].clone());
        for (i, tag) in ["a:lnL", "a:lnR", "a:lnT", "a:lnB"].iter().enumerate() {
            if let Some(ln) = pr.and_then(|p| p.child(tag)) {
                edges[i] = if has_fill_spec(Some(ln)) { Some(line_of(ln, th)) } else { edges[i].take() };
            }
        }
        let lines = match tc.child("a:txBody") {
            Some(body) if span != (0, 0) => {
                let default = self.default_text();
                let from = TextFrom {
                    th,
                    bodies: vec![body],
                    parts: &[part.to_string()],
                    styles: default.iter().collect(),
                    is_title: false,
                    is_ph: false,
                    artwork: true,
                    color: from.color,
                    font: from.font.clone(),
                    bold: from.bold,
                    italic: from.italic,
                    scale: 1.0,
                    less: 0.0,
                };
                // Also empty paragraphs take their place in a cell.
                let keep = std::mem::replace(&mut self.exact, true);
                let lines = self.paras(&TextFrom { artwork: false, ..from }, at);
                self.exact = keep;
                lines
            }
            _ => Vec::new(),
        };
        SCell {
            lines,
            fill: fill.filter(|f| !matches!(f, Fill::Picture { .. })),
            image,
            edges: edges.map(|e| e.filter(|e| e.color.is_some_and(|c| c >> 24 != 0) && e.width_pt > 0.0)),
            insets: [measure("marL", 91_440.0), measure("marT", 45_720.0), measure("marR", 91_440.0), measure("marB", 45_720.0)],
            anchor: match pr.and_then(|p| p.attr("anchor")) {
                Some("ctr") => 1,
                Some("b") => 2,
                _ => 0,
            },
            text_turn: vertical(pr.and_then(|p| p.attr("vert"))),
            span,
        }
    }
}

fn grid_of(tbl: &Node) -> Vec<f32> {
    tbl.child("a:tblGrid").map_or(Vec::new(), |g| g.kids("a:gridCol").take(10_000).map(|c| (attr_f(c, "w").unwrap_or(0.0) / EMU).clamp(0.0, 10_000.0)).collect())
}

fn read_style(st: &Node, th: &ThemeInfo) -> Style {
    let mut out = Style::default();
    for p in &st.children {
        let name = p.name.strip_prefix("a:").unwrap_or(&p.name).to_string();
        if name == "tblBg" {
            out.back = p.child("a:fill").and_then(|f| fill_of_holder(f, th)).or_else(|| p.child("a:fillRef").and_then(|r| th.fill_ref(r)).and_then(|f| {
                let mut n = Node::new("a:fill", &[]);
                n.add(f);
                fill_of_holder(&n, th)
            }));
            continue;
        }
        let mut part = Part::default();
        if let Some(t) = p.child("a:tcStyle") {
            part.fill = t.child("a:fill").and_then(|f| fill_of_holder(f, th)).or_else(|| {
                let mut n = Node::new("a:fill", &[]);
                n.add(th.fill_ref(t.child("a:fillRef")?)?);
                fill_of_holder(&n, th)
            });
            if let Some(b) = t.child("a:tcBdr") {
                for (i, tag) in EDGE_TAGS.iter().enumerate() {
                    let Some(e) = b.child(tag) else { continue };
                    part.edges[i] = match (e.child("a:ln"), e.child("a:lnRef")) {
                        (Some(ln), _) => Some(line_of(ln, th)),
                        (None, Some(r)) => {
                            let mut s = Node::new("p:style", &[]);
                            s.add(Node { name: "a:lnRef".into(), ..r.clone() });
                            th.with_style(None, Some(&s)).and_then(|p| p.child("a:ln").map(|l| line_of(l, th)))
                        }
                        _ => None,
                    };
                }
            }
        }
        if let Some(t) = p.child("a:tcTxStyle") {
            let on = |a: &str| t.attr(a).filter(|v| *v != "def").map(|v| v == "on" || v == "1" || v == "true");
            part.bold = on("b");
            part.italic = on("i");
            let is_color = |c: &&Node| matches!(c.name.as_str(), "a:srgbClr" | "a:schemeClr" | "a:prstClr" | "a:sysClr" | "a:scrgbClr" | "a:hslClr");
            part.color = t.children.iter().find(is_color).and_then(|c| color_el(c, th, None)).or_else(|| t.child("a:fontRef").and_then(|f| f.children.first()).and_then(|c| color_el(c, th, None)));
            part.font = match t.child("a:fontRef").and_then(|f| f.attr("idx")) {
                Some("major") => th.fonts[0].clone(),
                Some("minor") => th.fonts[1].clone(),
                _ => t.child("a:font").and_then(|f| f.child("a:latin")).and_then(|l| theme_font(l.attr("typeface")?, th)),
            };
        }
        out.parts.insert(name, part);
    }
    out
}

/// The styles that PowerPoint knows without a definition in the file: the identifier, the family and the accent colour
/// (0: the dark text colour).
const BUILT_IN: [(&str, u8, u8); 74] = [
    ("2D5ABB26-0587-4C30-8999-92F81FD0307C", NONE, 0),
    ("5940675A-B579-460E-94D1-54222C63F5DA", GRID, 0),
    ("3C2FFA5D-87B4-456A-9821-1D502468CF0F", THEMED1, 1),
    ("284E427A-3D55-4303-BF80-6455036E1DE7", THEMED1, 2),
    ("69C7853C-536D-4A76-A0AE-DD22124D55A5", THEMED1, 3),
    ("775DCB02-9BB8-47FD-8907-85C794F793BA", THEMED1, 4),
    ("35758FB7-9AC5-4552-8A53-C91805E547FA", THEMED1, 5),
    ("08FB837D-C827-4EFA-A057-4D05807E0F7C", THEMED1, 6),
    ("D113A9D2-9D6B-4929-AA2D-F23B5EE8CBE7", THEMED2, 1),
    ("18603FDC-E32A-4AB5-989C-0864C3EAD2B8", THEMED2, 2),
    ("306799F8-075E-4A3A-A7F6-7FBC6576F1A4", THEMED2, 3),
    ("E269D01E-BC32-4049-B463-5C60D7B0CCD2", THEMED2, 4),
    ("327F97BB-C833-4FB7-BDE5-3F7075034690", THEMED2, 5),
    ("638B1855-1B75-4FBE-930C-398BA8C253C6", THEMED2, 6),
    ("9D7B26C5-4107-4FEC-AEDC-1716B250A1EF", LIGHT1, 0),
    ("3B4B98B0-60AC-42C2-AFA5-B58CD77FA1E5", LIGHT1, 1),
    ("0E3FDE45-AF77-4B5C-9715-49D594BDF05E", LIGHT1, 2),
    ("C083E6E3-FA7D-4D7B-A595-EF9225AFEA82", LIGHT1, 3),
    ("D27102A9-8310-4765-A935-A1911B00CA55", LIGHT1, 4),
    ("5FD0F851-EC5A-4D38-B0AD-8093EC10F338", LIGHT1, 5),
    ("68D230F3-CF80-4859-8CE7-A43EE81993B5", LIGHT1, 6),
    ("7E9639D4-E3E2-4D34-9284-5A2195B3D0D7", LIGHT2, 0),
    ("69012ECD-51FC-41F1-AA8D-1B2483CD663E", LIGHT2, 1),
    ("72833802-FEF1-4C79-8D5D-14CF1EAF98D9", LIGHT2, 2),
    ("F2DE63D5-997A-4646-A377-4702673A728D", LIGHT2, 3),
    ("17292A2E-F333-43FB-9621-5CBBE7FDCDCB", LIGHT2, 4),
    ("5A111915-BE36-4E01-A7E5-04B1672EAD32", LIGHT2, 5),
    ("912C8C85-51F0-491E-9774-3900AFEF0FD7", LIGHT2, 6),
    ("616DA210-FB5B-4158-B5E0-FEB733F419BA", LIGHT3, 0),
    ("BC89EF96-8CEA-46FF-86C4-4CE0E7609802", LIGHT3, 1),
    ("5DA37D80-6434-44D0-A028-1B22A696006F", LIGHT3, 2),
    ("8799B23B-EC83-4686-B30A-512413B5E67A", LIGHT3, 3),
    ("ED083AE6-46FA-4A59-8FB0-9F97EB10719F", LIGHT3, 4),
    ("BDBED569-4797-4DF1-A0F4-6AAB3CD982D8", LIGHT3, 5),
    ("E8B1032C-EA38-4F05-BA0D-38AFFFC7BED3", LIGHT3, 6),
    ("793D81CF-94F2-401A-BA57-92F5A7B2D0C5", MEDIUM1, 0),
    ("B301B821-A1FF-4177-AEE7-76D212191A09", MEDIUM1, 1),
    ("9DCAF9ED-07DC-4A11-8D7F-57B35C25682E", MEDIUM1, 2),
    ("1FECB4D8-DB02-4DC6-A0A2-4F2EBAE1DC90", MEDIUM1, 3),
    ("1E171933-4619-4E11-9A3F-F7608DF75F80", MEDIUM1, 4),
    ("FABFCF23-3B69-468F-B69F-88F6DE6A72F2", MEDIUM1, 5),
    ("10A1B5D5-9B99-4C35-A422-299274C87663", MEDIUM1, 6),
    ("073A0DAA-6AF3-43AB-8588-CEC1D06C72B9", MEDIUM2, 0),
    ("5C22544A-7EE6-4342-B048-85BDC9FD1C3A", MEDIUM2, 1),
    ("21E4AEA4-8DFA-4A89-87EB-49C32662AFE0", MEDIUM2, 2),
    ("F5AB1C69-6EDB-4FF4-983F-18BD219EF322", MEDIUM2, 3),
    ("00A15C55-8517-42AA-B614-E9B94910E393", MEDIUM2, 4),
    ("7DF18680-E054-41AD-8BC1-D1AEF772440D", MEDIUM2, 5),
    ("93296810-A885-4BE3-A3E7-6D5BEEA58F35", MEDIUM2, 6),
    ("8EC20E35-A176-4012-BC5E-935CFFF8708E", MEDIUM3, 0),
    ("6E25E649-3F16-4E02-A733-19D2CDBF48F0", MEDIUM3, 1),
    ("85BE263C-DBD7-4A20-BB59-AAB30ACAA65A", MEDIUM3, 2),
    ("EB344D84-9AFB-497E-A393-DC336BA19D2E", MEDIUM3, 3),
    ("EB9631B5-78F2-41C9-869B-9F39066F8104", MEDIUM3, 4),
    ("74C1A8A3-306A-4EB7-A6B1-4F7E0EB9C5D6", MEDIUM3, 5),
    ("2A488322-F2BA-4B5B-9748-0D474271808F", MEDIUM3, 6),
    ("D7AC3CCA-C797-4891-BE02-D94E43425B78", MEDIUM4, 0),
    ("69CF1AB2-1976-4502-BF36-3FF5EA218861", MEDIUM4, 1),
    ("8A107856-5554-42FB-B03E-39F5DBC370BA", MEDIUM4, 2),
    ("0505E3EF-67EA-436B-97B2-0124C06EBD24", MEDIUM4, 3),
    ("C4B1156A-380E-4F78-BDF5-A606A8083BF9", MEDIUM4, 4),
    ("22838BEF-8BB2-4498-84A7-C5851F593DF1", MEDIUM4, 5),
    ("16D9F66E-5EB9-4882-86FB-DCBF35E3C3E4", MEDIUM4, 6),
    ("E8034E78-7F5D-4C2E-B375-FC64B27BC917", DARK1, 0),
    ("125E5076-3810-47DD-B79F-674D7AD40C01", DARK1, 1),
    ("37CE84F3-28C3-443E-9E96-99CF82512B78", DARK1, 2),
    ("D03447BB-5D67-496B-8E87-E561075AD55C", DARK1, 3),
    ("E929F9F4-4A8F-4326-A1B4-22849713DDAB", DARK1, 4),
    ("8FD4443E-F989-4FC4-A0C8-D5A2AF1F390B", DARK1, 5),
    ("AF606853-7671-496A-8E4F-DF71F8EC918B", DARK1, 6),
    ("5202B0CA-FC54-4496-8BCA-5EF66A818D29", DARK2, 0),
    ("0660B408-B3CF-4A94-85FC-2B1E0A45F4A2", DARK2, 1),
    ("91EBBBCC-DAD2-459C-BE2E-F6DE35CF9A28", DARK2, 3),
    ("46F890A9-2807-4EBB-B81D-B2AA78EC7F39", DARK2, 5),
];
const NONE: u8 = 0;
const GRID: u8 = 1;
const THEMED1: u8 = 2;
const THEMED2: u8 = 3;
const LIGHT1: u8 = 4;
const LIGHT2: u8 = 5;
const LIGHT3: u8 = 6;
const MEDIUM1: u8 = 7;
const MEDIUM2: u8 = 8;
const MEDIUM3: u8 = 9;
const MEDIUM4: u8 = 10;
const DARK1: u8 = 11;
const DARK2: u8 = 12;

fn built_in(id: &str, th: &ThemeInfo) -> Option<Style> {
    let id = id.trim_matches(|c| c == '{' || c == '}').to_ascii_uppercase();
    let &(_, family, accent) = BUILT_IN.iter().find(|x| x.0 == id)?;
    let get = |n: &str| th.scheme.get(th.map.get(n).map_or(n, |s| s.as_str())).map_or(0xFF00_0000, |c| *c as u32);
    let (dark, light) = (get("tx1"), get("bg1"));
    let main = if accent == 0 { dark } else { get(&format!("accent{accent}")) };
    let tint = |c: u32, t: i32| theme::adjust(c, None, None, Some(t * 1000), None, None);
    let shade = |c: u32, t: i32| theme::adjust(c, None, None, None, Some(t * 1000), None);
    let line = |c: u32, w: f32| Some(StyleLine { color: Some(c), width_pt: w, ..Default::default() });
    let solid = |c: u32| Some(Fill::Solid(c));
    let all = |c: u32, w: f32| std::array::from_fn(|_| line(c, w));
    let text = |c: u32| Some(c as i32);
    let mut out = Style::default();
    let mut put = |names: &[&str], p: Part| {
        for n in names {
            out.parts.insert(n.to_string(), p.clone());
        }
    };
    let bands = ["band1H", "band1V"];
    let plain = Part { color: text(dark), ..Default::default() };
    let strong = |c: u32| Part { color: text(c), bold: Some(true), ..Default::default() };
    let edge = |mut p: Part, at: usize, c: u32, w: f32| {
        p.edges[at] = line(c, w);
        p
    };
    match family {
        NONE => put(&["wholeTbl"], plain),
        GRID => put(&["wholeTbl"], Part { edges: all(dark, 1.0), ..plain }),
        THEMED1 => {
            put(&["wholeTbl"], Part { edges: all(main, 1.0), ..plain });
            put(&bands, Part { fill: solid(theme::adjust(main, None, None, None, None, Some(40_000))), ..Default::default() });
            put(&["firstRow"], Part { fill: solid(main), ..strong(light) });
            put(&["firstCol", "lastCol"], strong(dark));
            put(&["lastRow"], strong(dark));
        }
        THEMED2 => {
            let whole = Part { color: text(light), ..Default::default() };
            put(&["wholeTbl"], whole);
            put(&bands, Part { fill: solid(light & 0xFF_FFFF | 0x3300_0000), ..Default::default() });
            put(&["firstRow"], edge(strong(light), BOTTOM, light, 1.0));
            put(&["lastRow"], edge(strong(light), TOP, light, 1.0));
            put(&["firstCol"], edge(strong(light), RIGHT, light, 1.0));
            put(&["lastCol"], edge(strong(light), LEFT, light, 1.0));
        }
        LIGHT1 => {
            put(&["wholeTbl"], edge(edge(plain, TOP, main, 1.0), BOTTOM, main, 1.0));
            put(&bands, Part { fill: solid(main & 0xFF_FFFF | 0x3300_0000), ..Default::default() });
            put(&["firstRow"], edge(strong(dark), BOTTOM, main, 1.0));
            put(&["lastRow"], edge(strong(dark), TOP, main, 1.0));
            put(&["firstCol", "lastCol"], strong(dark));
        }
        LIGHT2 => {
            let mut p = plain;
            (LEFT..=BOTTOM).for_each(|i| p.edges[i] = line(main, 1.0));
            put(&["wholeTbl"], p);
            put(&["band1H"], edge(edge(Part::default(), TOP, main, 1.0), BOTTOM, main, 1.0));
            put(&["band1V"], edge(edge(Part::default(), LEFT, main, 1.0), RIGHT, main, 1.0));
            put(&["firstRow"], Part { fill: solid(main), ..strong(light) });
            put(&["lastRow"], edge(strong(dark), TOP, main, 4.0));
            put(&["firstCol", "lastCol"], strong(dark));
        }
        LIGHT3 => {
            put(&["wholeTbl"], Part { edges: all(main, 1.0), color: text(main), ..Default::default() });
            put(&bands, Part { fill: solid(main & 0xFF_FFFF | 0x3300_0000), ..Default::default() });
            put(&["firstRow"], edge(strong(main), BOTTOM, main, 2.0));
            put(&["lastRow"], edge(strong(main), TOP, main, 4.0));
            put(&["firstCol", "lastCol"], strong(main));
        }
        MEDIUM1 => {
            let mut p = Part { fill: solid(light), edges: all(main, 1.0), ..plain };
            p.edges[BETWEEN_COLS] = None;
            put(&["wholeTbl"], p);
            put(&bands, Part { fill: solid(tint(main, 20)), ..Default::default() });
            put(&["firstRow"], Part { fill: solid(main), ..strong(light) });
            put(&["lastRow"], Part { fill: solid(light), ..edge(strong(dark), TOP, main, 4.0) });
            put(&["firstCol", "lastCol"], strong(dark));
        }
        MEDIUM2 => {
            put(&["wholeTbl"], Part { fill: solid(tint(main, 20)), edges: all(light, 1.0), ..plain });
            put(&bands, Part { fill: solid(tint(main, 40)), ..Default::default() });
            put(&["firstRow"], Part { fill: solid(main), ..edge(strong(light), BOTTOM, light, 3.0) });
            put(&["lastRow"], Part { fill: solid(main), ..edge(strong(light), TOP, light, 3.0) });
            put(&["firstCol", "lastCol"], Part { fill: solid(main), ..strong(light) });
        }
        MEDIUM3 => {
            put(&["wholeTbl"], Part { fill: solid(light), ..edge(edge(plain, TOP, dark, 2.0), BOTTOM, dark, 2.0) });
            put(&bands, Part { fill: solid(tint(dark, 20)), ..Default::default() });
            put(&["firstRow"], Part { fill: solid(main), ..edge(strong(light), BOTTOM, dark, 2.0) });
            put(&["lastRow"], Part { fill: solid(light), ..edge(strong(dark), TOP, dark, 4.0) });
            put(&["firstCol", "lastCol"], Part { fill: solid(main), ..strong(light) });
        }
        MEDIUM4 => {
            put(&["wholeTbl"], Part { fill: solid(tint(main, 20)), edges: all(main, 1.0), ..plain });
            put(&bands, Part { fill: solid(tint(main, 40)), ..Default::default() });
            put(&["firstRow"], Part { fill: solid(tint(main, 20)), ..strong(main) });
            put(&["lastRow"], Part { fill: solid(tint(main, 20)), ..edge(strong(dark), TOP, main, 2.0) });
            put(&["firstCol", "lastCol"], strong(dark));
        }
        DARK1 => {
            let base = if accent == 0 { tint(dark, 20) } else { main };
            let deep = |p: i32| if accent == 0 { tint(dark, p) } else { shade(main, p) };
            put(&["wholeTbl"], Part { fill: solid(base), color: text(if accent == 0 { dark } else { light }), ..Default::default() });
            put(&bands, Part { fill: solid(deep(60)), ..Default::default() });
            put(&["firstRow"], Part { fill: solid(dark), ..edge(strong(light), BOTTOM, light, 2.0) });
            put(&["lastRow"], Part { fill: solid(deep(40)), ..edge(strong(light), TOP, light, 2.0) });
            put(&["firstCol"], Part { fill: solid(deep(60)), ..edge(strong(light), RIGHT, light, 2.0) });
            put(&["lastCol"], Part { fill: solid(deep(60)), ..edge(strong(light), LEFT, light, 2.0) });
        }
        _ => {
            let head = if accent == 0 { dark } else { get(&format!("accent{}", accent + 1)) };
            put(&["wholeTbl"], Part { fill: solid(tint(main, 20)), ..plain });
            put(&bands, Part { fill: solid(tint(main, 40)), ..Default::default() });
            put(&["firstRow"], Part { fill: solid(head), ..strong(light) });
            put(&["lastRow"], Part { fill: solid(tint(main, 20)), ..edge(strong(dark), TOP, dark, 4.0) });
            put(&["firstCol", "lastCol"], strong(dark));
        }
    }
    if family == THEMED2 {
        out.back = solid(main);
    }
    Some(out)
}
