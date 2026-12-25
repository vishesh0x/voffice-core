//! Settings of an .xlsx workbook that the apps do not change: how each sheet is shown (zoom, selection, page view, split
//! panes), who may change what in a protected sheet, ranges with a permission of their own, warnings that are switched
//! off, and how the workbook calculates. A save writes them again, with the changes that the apps do make.

use crate::refs::{parse_ref, ref_name};
use crate::sheet::{moved_range, Sheet};
use crate::xml::Node;
use std::sync::Arc;

/// What one sheet of the file says.
#[derive(Clone, Debug, Default)]
pub struct Kept(Option<Arc<Parts>>);

#[derive(Clone, Debug, Default)]
struct Parts {
    /// sheetPr without the name for macros, and its tab colour as the reader understood it.
    pr: Node,
    tab_color: u32,
    view: Node,
    format: Node,
    protection: Option<Node>,
    /// Elements that go after the cells, each at its place in the order of the schema.
    after: Vec<Node>,
}

/// What the workbook says.
#[derive(Clone, Debug, Default)]
pub(crate) struct Book {
    pr: Option<Node>,
    protection: Option<Node>,
    sharing: Option<Node>,
    view: Option<Node>,
    calc: Option<Node>,
}

const AFTER: [&str; 5] = ["protectedRanges", "scenarios", "customProperties", "cellWatches", "ignoredErrors"];

fn plain(n: &Node) -> Node {
    let mut n = n.clone();
    n.attrs.retain(|(k, _)| !k.contains(':') && k != "xmlns");
    n.children.retain(|c| !c.name.contains(':') && c.name != "extLst");
    n.children = n.children.iter().map(plain).collect();
    n
}

fn xml(n: &Node) -> String {
    let mut s = String::new();
    n.to_xml(&mut s);
    s
}

fn yes(n: &Node, k: &str) -> bool {
    matches!(n.attr(k), Some("1" | "true"))
}

fn no(n: &Node, k: &str) -> bool {
    matches!(n.attr(k), Some("0" | "false"))
}

/// Frozen rows and columns of a pane element.
fn frozen(pane: Option<&Node>) -> (u32, u32) {
    let Some(p) = pane.filter(|p| matches!(p.attr("state"), Some("frozen" | "frozenSplit"))) else { return (0, 0) };
    let n = |k: &str| p.attr(k).and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.0) as u32;
    (n("ySplit"), n("xSplit"))
}

pub(crate) fn read(doc: &Node, sh: &mut Sheet) {
    let part = |k: &str| doc.child(k).map(plain).unwrap_or_default();
    let mut pr = part("sheetPr");
    pr.set_attr("codeName", None);
    let view = doc.child("sheetViews").and_then(|v| v.child("sheetView")).map(plain).unwrap_or_default();
    sh.hide_zeros = no(&view, "showZeros");
    sh.right_to_left = yes(&view, "rightToLeft");
    let mut format = part("sheetFormatPr");
    format.attrs.retain(|(k, _)| matches!(k.as_str(), "baseColWidth" | "zeroHeight" | "thickTop" | "thickBottom"));
    sh.kept = Kept(Some(Arc::new(Parts {
        pr,
        tab_color: sh.tab_color,
        view,
        format,
        protection: doc.child("sheetProtection").map(plain),
        // A part with a relation of its own does not go back from here.
        after: AFTER.iter().filter(|k| **k != "customProperties").filter_map(|k| doc.child(k)).map(plain).collect(),
    })));
}

impl Kept {
    /// The zoom of the sheet in percent.
    pub fn zoom(&self) -> Option<u32> {
        self.0.as_ref()?.view.attr("zoomScale")?.parse().ok().filter(|z| (10..=400).contains(z))
    }

    /// The cell that was active when the file was saved.
    pub fn active_cell(&self) -> Option<(u32, u32)> {
        let v = &self.0.as_ref()?.view;
        let pane = v.child("pane").and_then(|p| p.attr("activePane")).unwrap_or("topLeft");
        let s = v.kids("selection").find(|s| s.attr("pane").unwrap_or("topLeft") == pane).or_else(|| v.child("selection"))?;
        parse_ref(s.attr("activeCell")?)
    }

    /// Whether the names of rows and columns show.
    pub fn headings(&self) -> bool {
        !self.0.as_ref().is_some_and(|p| no(&p.view, "showRowColHeaders"))
    }

    pub(crate) fn shift(&mut self, by_row: bool, at: u32, insert: bool) {
        let Some(p) = &mut self.0 else { return };
        let p = Arc::make_mut(p);
        let area = |s: &str| -> Option<String> {
            let (a, b) = s.split_once(':').unwrap_or((s, s));
            let (Some(a), Some(b)) = (parse_ref(a), parse_ref(b)) else { return Some(s.to_string()) };
            let n = moved_range(by_row, at, insert, [a.0, a.1, b.0, b.1])?;
            let (x, y) = (ref_name(n[0], n[1]), ref_name(n[2], n[3]));
            Some(if x == y { x } else { format!("{x}:{y}") })
        };
        /// False when no cell is left for the element.
        fn walk(n: &mut Node, area: &dyn Fn(&str) -> Option<String>) -> bool {
            for k in ["sqref", "r"] {
                if let Some(v) = n.attr(k) {
                    let v: Vec<String> = v.split_whitespace().filter_map(area).collect();
                    if v.is_empty() {
                        return false;
                    }
                    n.set_attr(k, Some(&v.join(" ")));
                }
            }
            let had = !n.children.is_empty();
            n.children.retain_mut(|c| walk(c, area));
            !had || !n.children.is_empty()
        }
        p.after.retain_mut(|n| walk(n, &area));
    }
}

/// The elements before the columns: sheetPr, sheetViews and sheetFormatPr. `code`: the name for macros, as an attribute.
pub(crate) fn head(s: &Sheet, code: &str, active: bool) -> String {
    let none = Parts::default();
    let k = s.kept.0.as_deref().unwrap_or(&none);
    let mut out = String::new();

    let mut pr = Node { name: "sheetPr".into(), ..k.pr.clone() };
    if s.tab_color != k.tab_color {
        pr.children.retain(|c| c.name != "tabColor");
        if s.tab_color != 0 {
            pr.children.insert(0, Node::new("tabColor", &[("rgb", &format!("{:08X}", s.tab_color))]));
        }
    }
    match pr.children.iter().position(|c| c.name == "pageSetUpPr") {
        Some(i) => {
            pr.children[i].set_attr("fitToPage", s.print.fit.then_some("1"));
            if pr.children[i].attrs.is_empty() {
                pr.children.remove(i);
            }
        }
        None if s.print.fit => pr.children.push(Node::new("pageSetUpPr", &[("fitToPage", "1")])),
        None => {}
    }
    if !code.is_empty() || !pr.attrs.is_empty() || !pr.children.is_empty() {
        out += &xml(&pr).replacen("<sheetPr", &format!("<sheetPr{code}"), 1);
    }

    let mut v = Node { name: "sheetView".into(), ..k.view.clone() };
    v.set_attr("showGridLines", s.hide_gridlines.then_some("0"));
    v.set_attr("showZeros", s.hide_zeros.then_some("0"));
    v.set_attr("rightToLeft", s.right_to_left.then_some("1"));
    // One tab only: with more, a change in one sheet would go into all of them.
    v.set_attr("tabSelected", active.then_some("1"));
    let (fr, fc) = (s.freeze_rows, s.freeze_cols);
    if (fr, fc) != frozen(v.child("pane")) {
        v.children.clear();
        if fr > 0 || fc > 0 {
            let mut p = Node::new("pane", &[]);
            for (k, n) in [("xSplit", fc), ("ySplit", fr)] {
                p.set_attr(k, (n > 0).then(|| n.to_string()).as_deref());
            }
            p.set_attr("topLeftCell", Some(&ref_name(fr, fc)));
            p.set_attr("activePane", Some(if fr > 0 && fc > 0 { "bottomRight" } else if fr > 0 { "bottomLeft" } else { "topRight" }));
            p.set_attr("state", Some("frozen"));
            v.children.push(p);
        }
    }
    if !v.attrs.is_empty() || !v.children.is_empty() {
        v.set_attr("workbookViewId", Some("0"));
        out += &format!("<sheetViews>{}</sheetViews>", xml(&v));
    }

    // Without the usual height, some programs take a lower one.
    let mut f = Node { name: "sheetFormatPr".into(), ..k.format.clone() };
    f.set_attr("defaultColWidth", s.usual_col.map(|w| w.to_string()).as_deref());
    f.set_attr("defaultRowHeight", Some(&s.usual_row.unwrap_or(15.0).to_string()));
    f.set_attr("customHeight", s.usual_row.is_some().then_some("1"));
    // The room for the marks of the groups.
    for (k, m) in [("outlineLevelRow", &s.row_outline), ("outlineLevelCol", &s.col_outline)] {
        f.set_attr(k, m.values().max().map(|m| m.to_string()).as_deref());
    }
    out + &xml(&f)
}

/// The elements between the cells and the filter: protection, ranges with a permission of their own, scenarios.
pub(crate) fn protection(s: &Sheet) -> String {
    let own = s.kept.0.as_ref().and_then(|k| k.protection.clone());
    let mut out = match own {
        // Protection that is off can hold a choice of what stays allowed.
        Some(mut p) if s.protected || no(&p, "sheet") => {
            if s.protected {
                p.set_attr("sheet", Some("1"));
            }
            xml(&p)
        }
        _ if s.protected => "<sheetProtection sheet=\"1\" objects=\"1\" scenarios=\"1\"/>".into(),
        _ => String::new(),
    };
    out += &after(s, &AFTER[..2]);
    out
}

/// Elements that go before the drawing.
pub(crate) fn before_drawing(s: &Sheet) -> String {
    after(s, &AFTER[3..])
}

fn after(s: &Sheet, names: &[&str]) -> String {
    s.kept.0.iter().flat_map(|k| &k.after).filter(|n| names.contains(&n.name.as_str())).map(xml).collect()
}

pub(crate) fn read_book(wb: &Node) -> Book {
    let part = |k: &str| wb.child(k).map(plain);
    let mut pr = part("workbookPr");
    if let Some(p) = &mut pr {
        // The reader makes the usual dates of these.
        p.set_attr("date1904", None);
    }
    Book { pr, protection: part("workbookProtection"), sharing: part("fileSharing"), view: wb.child("bookViews").and_then(|b| b.child("workbookView")).map(plain), calc: part("calcPr") }
}

impl Book {
    pub(crate) fn rules(&self) -> crate::sheet_calc::CalcRules {
        crate::sheet_calc::CalcRules::of_excel(self.calc.as_ref())
    }

    /// The number of the sheet that shows when the file opens.
    pub fn active(&self) -> usize {
        self.view.as_ref().and_then(|v| v.attr("activeTab")).and_then(|v| v.parse().ok()).unwrap_or(0)
    }

    /// The elements of the workbook part before the list of the sheets.
    pub fn head(&self, active: usize, sheets: usize) -> String {
        let mut v = Node { name: "workbookView".into(), ..self.view.clone().unwrap_or_default() };
        v.set_attr("activeTab", (active > 0).then(|| active.to_string()).as_deref());
        if v.attr("firstSheet").and_then(|f| f.parse::<usize>().ok()).is_some_and(|f| f > active || f >= sheets) {
            v.set_attr("firstSheet", None);
        }
        let mut out: String = self.sharing.iter().chain(&self.pr).filter(|n| !n.attrs.is_empty()).chain(&self.protection).map(xml).collect();
        if !v.attrs.is_empty() {
            out += &format!("<bookViews>{}</bookViews>", xml(&v));
        }
        out
    }

    /// How the workbook calculates. The next program calculates all of it again.
    pub fn calc(&self, rules: &crate::sheet_calc::CalcRules) -> String {
        let mut c = Node { name: "calcPr".into(), ..self.calc.clone().unwrap_or_default() };
        for k in ["calcId", "calcCompleted", "forceFullCalc", "concurrentManualCount"] {
            c.set_attr(k, None);
        }
        c.set_attr("fullCalcOnLoad", Some("1"));
        rules.excel(&mut c);
        xml(&c)
    }
}
