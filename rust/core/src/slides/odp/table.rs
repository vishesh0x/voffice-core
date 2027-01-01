//! Tables of a slide: sizes, merges, and the look from the cell styles and from the template of the table.

use super::super::model::{SCell, STable};
use super::super::style::{odf_len_pt, Dash, Line};
use super::text::{first, Chain, TextFrom};
use super::*;

/// The most columns, rows and cells that are read, so that a repeated cell cannot take all the memory.
const MAX_COLS: usize = 1000;
const MAX_ROWS: usize = 5000;

fn repeated(n: &Node, a: &str) -> usize {
    n.attr(a).and_then(|v| v.parse::<usize>().ok()).unwrap_or(1).max(1)
}

/// The rows of a table in order, those in groups and headers too.
fn rows_of<'x>(t: &'x Node, at: &[usize], out: &mut Vec<(&'x Node, Vec<usize>)>) {
    for (i, c) in t.children.iter().enumerate() {
        let here = || [at, &[i]].concat();
        match c.name.as_str() {
            "table:table-row" => out.push((c, here())),
            n if is_rows(n) && at.len() < 20 => rows_of(c, &here(), out),
            _ => {}
        }
    }
}

fn is_rows(name: &str) -> bool {
    matches!(name, "table:table-rows" | "table:table-header-rows" | "table:table-row-group")
}
fn is_cell(n: &Node) -> bool {
    n.name == "table:table-cell" || n.name == "table:covered-table-cell"
}

fn columns_of<'x>(t: &'x Node, out: &mut Vec<&'x Node>, depth: usize) {
    for c in &t.children {
        match c.name.as_str() {
            "table:table-column" => out.push(c),
            "table:table-columns" | "table:table-header-columns" | "table:table-column-group" if depth < 20 => columns_of(c, out, depth + 1),
            _ => {}
        }
    }
}

/// A border as "0.5pt solid #000000".
pub(super) fn border(v: &str) -> Option<Line> {
    let mut l = Line { color: Some(0xFF00_0000), width_pt: 0.75, dash: Dash::Solid, head: 0, tail: 0 };
    for w in v.split_whitespace() {
        match w {
            "none" | "hidden" => return Some(Line { color: None, ..l }),
            "dotted" => l.dash = Dash::Dot,
            "dashed" => l.dash = Dash::Dash,
            "dash-dot" | "dash-dot-dot" => l.dash = Dash::DashDot,
            _ => {
                if let Some(c) = color(Some(w)) {
                    l.color = Some(c as u32);
                } else if let Some(p) = odf_len_pt(w) {
                    l.width_pt = p.clamp(0.0, 100.0);
                }
            }
        }
    }
    Some(l)
}

const PARTS: [&str; 5] = ["loext:graphic-properties", "style:graphic-properties", "style:table-cell-properties", "style:paragraph-properties", "loext:table-cell-properties"];

/// A property of a cell, wherever its style writes it.
fn cell_prop<'s>(chain: &[&'s Node], attr: &str) -> Option<&'s str> {
    chain.iter().find_map(|s| PARTS.iter().find_map(|p| s.child(p)?.attr(attr)))
}

impl Reader<'_> {
    /// The styles that the template of a table gives to a cell, the strongest first.
    fn template_of(&self, t: &Node, r: usize, c: usize, rows: usize, cols: usize) -> Vec<&str> {
        let Some(tpl) = t.attr("table:template-name").and_then(|n| self.templates.get(n)) else { return Vec::new() };
        let on = |a: &str| t.attr(a) == Some("true");
        let (head, foot, left, right) = (on("table:use-first-row-styles"), on("table:use-last-row-styles"), on("table:use-first-column-styles"), on("table:use-last-column-styles"));
        let mut names: Vec<&str> = Vec::new();
        for (yes, n) in [(head && r == 0, "table:first-row"), (foot && r + 1 == rows, "table:last-row"), (left && c == 0, "table:first-column"), (right && c + 1 == cols, "table:last-column")] {
            if yes {
                names.push(n);
            }
        }
        if on("table:use-banding-rows-styles") {
            names.push(if (r + usize::from(!head)) % 2 == 1 { "table:odd-rows" } else { "table:even-rows" });
        }
        if on("table:use-banding-columns-styles") {
            names.push(if (c + usize::from(!left)) % 2 == 1 { "table:odd-columns" } else { "table:even-columns" });
        }
        names.push("table:body");
        names.iter().filter_map(|n| tpl.child(n)?.attr("table:style-name").or_else(|| tpl.child(n)?.attr("text:style-name"))).collect()
    }

    /// The table of a frame at `x`, `y` with the size `w` × `h`, as shares of the slide. `path` is where it is in the file.
    pub(super) fn table(&self, t: &Node, b: [f32; 4], path: &Option<Vec<usize>>) -> Option<SShape> {
        let (mut trs, mut tcs) = (Vec::new(), Vec::new());
        rows_of(t, &[], &mut trs);
        columns_of(t, &mut tcs, 0);
        let mut cols: Vec<(f32, Option<&str>)> = Vec::new();
        for c in &tcs {
            let st = self.chain(c.attr("table:style-name"), "table-column");
            let w = first(&st, "style:table-column-properties", "style:column-width").and_then(odf_len_pt).unwrap_or(0.0).clamp(0.0, 10_000.0);
            for _ in 0..repeated(c, "table:number-columns-repeated").min(MAX_COLS - cols.len()) {
                cols.push((w, c.attr("table:default-cell-style-name")));
            }
        }
        // A cell that stands for many has no place of its own: `open_cell` gives it one.
        let cells_of = |r: &Node, at: &[usize], one: bool| -> Vec<(Node, Option<Vec<usize>>)> {
            let mut out = Vec::new();
            for (i, c) in r.children.iter().enumerate().filter(|(_, c)| is_cell(c)) {
                let n = repeated(c, "table:number-columns-repeated");
                let at = path.as_ref().filter(|_| one && n == 1).map(|p| [p, at, &[i]].concat());
                for _ in 0..n.min(MAX_COLS - out.len()) {
                    out.push((c.clone(), at.clone()));
                }
            }
            out
        };
        let mut rows = Vec::new();
        for (r, at) in &trs {
            let n = repeated(r, "table:number-rows-repeated");
            for _ in 0..n.min(MAX_ROWS - rows.len()) {
                rows.push((*r, cells_of(r, at, n == 1)));
            }
        }
        let n_rows = rows.len();
        let n_cols = rows.iter().map(|r| r.1.len()).max().unwrap_or(0);
        if n_rows == 0 || n_cols == 0 {
            return None;
        }
        let known: f32 = cols.iter().map(|c| c.0).sum();
        let rest = (b[2] * self.size.get().0 - known).max(0.0) / n_cols.saturating_sub(cols.iter().filter(|c| c.0 > 0.0).count()).max(1) as f32;
        cols.resize(n_cols, (0.0, None));
        let widths: Vec<f32> = cols.iter().map(|c| if c.0 > 0.0 { c.0 } else { rest.max(1.0) }).collect();
        let mut heights = Vec::with_capacity(n_rows);
        let (mut cells, mut words, mut fills) = (Vec::with_capacity(n_rows), Vec::with_capacity(n_rows), Vec::with_capacity(n_rows));
        for (r, (tr, kids)) in rows.iter().enumerate() {
            let st = self.chain(tr.attr("table:style-name"), "table-row");
            let high = |a: &str| first(&st, "style:table-row-properties", a).and_then(odf_len_pt);
            heights.push(high("style:row-height").or_else(|| high("style:min-row-height")).unwrap_or(0.0).clamp(0.0, 10_000.0));
            let (mut row, mut plain_row, mut colors) = (Vec::new(), Vec::new(), Vec::new());
            for (c, (tc, at)) in kids.iter().enumerate() {
                let mut chain: Chain = Vec::new();
                for name in [tc.attr("table:style-name"), tr.attr("table:default-cell-style-name"), cols[c].1].into_iter().flatten().take(1) {
                    chain.extend(self.chain(Some(name), "table-cell"));
                }
                for name in self.template_of(t, r, c, n_rows, n_cols) {
                    chain.extend(self.chain(Some(name), "table-cell"));
                }
                let covered = tc.name == "table:covered-table-cell";
                let cell = self.cell(tc, covered, chain, at);
                plain_row.push(if covered { String::new() } else { tc.all("text:p").iter().map(|p| plain(p)).collect::<Vec<_>>().join("\n") });
                colors.push(match &cell.fill {
                    Some(Fill::Solid(c)) if c >> 24 != 0 => Some(*c as i32),
                    Some(Fill::Linear { stops, .. } | Fill::Radial { stops, .. }) => stops.first().map(|s| s.1 as i32),
                    _ => None,
                });
                row.push(cell);
            }
            row.resize(n_cols, SCell { span: (1, 1), ..Default::default() });
            cells.push(row);
            words.push(plain_row);
            fills.push(colors);
        }
        // A merge that leaves the table is cut.
        for r in 0..n_rows {
            for c in 0..n_cols {
                let s = &mut cells[r][c].span;
                *s = (s.0.min(n_cols - c), s.1.min(n_rows - r));
            }
        }
        let line = cells.iter().flatten().flat_map(|c| &c.edges).flatten().find_map(|e| e.color).map(|c| c as i32);
        let grid = STable { cols: widths, rows: heights, cells, rtl: false, back: None };
        Some(SShape {
            x: b[0],
            y: b[1],
            w: b[2],
            h: b[3],
            table: Some(words),
            line: line.or(Some(0xFF33_3333_u32 as i32)),
            table_fill: fills.iter().any(|r| r.iter().any(|c| c.is_some())).then_some(fills),
            grid: Some(std::sync::Arc::new(grid)),
            ..Default::default()
        })
    }

    fn cell<'s>(&'s self, tc: &'s Node, covered: bool, mut chain: Chain<'s>, at: &Option<Vec<usize>>) -> SCell {
        let get = |a: &str| cell_prop(&chain, a);
        let mut props: Vec<(String, String)> = Vec::new();
        for s in &chain {
            for p in PARTS.iter().filter_map(|p| s.child(p)) {
                for (k, v) in &p.attrs {
                    if !props.iter().any(|(n, _)| n == k) {
                        props.push((k.clone(), v.clone()));
                    }
                }
            }
        }
        let mut fill = self.style_of_odf(&props).fill;
        let mut image = None;
        if let Some(Fill::Picture { rel_id, .. }) = &fill {
            image = self.fill_images.get(rel_id).and_then(|f| f.attr("xlink:href")).and_then(|h| self.picture(h));
            fill = None;
        }
        if fill.is_none() {
            fill = color(get("fo:background-color")).map(|c| Fill::Solid(c as u32));
        }
        let side = |k: &str| get(&format!("fo:border-{k}")).or_else(|| get("fo:border")).and_then(border).filter(|l| l.color.is_some());
        let pad = |k: &str, usual: f32| get(&format!("fo:padding-{k}")).or_else(|| get("fo:padding")).and_then(odf_len_pt).unwrap_or(usual).clamp(0.0, 1000.0);
        let turn = get("style:rotation-angle").and_then(|v| v.trim_end_matches("deg").parse::<f32>().ok()).filter(|v| v.is_finite()).unwrap_or(0.0);
        let mode = get("style:writing-mode").unwrap_or("");
        let cell = SCell {
            lines: Vec::new(),
            fill,
            image,
            edges: [side("left"), side("right"), side("top"), side("bottom")],
            insets: [pad("left", 7.09), pad("top", 3.54), pad("right", 7.09), pad("bottom", 3.54)],
            anchor: match get("draw:textarea-vertical-align").or_else(|| get("style:vertical-align")) {
                Some("middle") => 1,
                Some("bottom") => 2,
                _ => 0,
            },
            text_turn: if mode.starts_with("tb") { 90.0 } else { (-turn).rem_euclid(360.0) },
            span: if covered { (0, 0) } else { (repeated(tc, "table:number-columns-spanned"), repeated(tc, "table:number-rows-spanned")) },
        };
        if covered {
            return cell;
        }
        chain.extend(self.defaults.get("graphic"));
        let from = TextFrom { base: chain, text_style: tc.attr("draw:text-style-name"), class: None, usual: 18.0 };
        SCell { lines: self.text_lines(tc, at, &from), ..cell }
    }
}

/// The `k`-th of the children that `is` names, where one that is written once with a count is as many as it stands for: it gets
/// a place of its own.
fn single(parent: &mut Node, mut k: usize, count: &str, is: impl Fn(&Node) -> bool) -> Result<usize, usize> {
    for i in 0..parent.children.len() {
        if !is(&parent.children[i]) {
            continue;
        }
        let n = repeated(&parent.children[i], count);
        if k >= n {
            k -= n;
            continue;
        }
        if n == 1 {
            return Ok(i);
        }
        let part = |m: usize| {
            let mut c = parent.children[i].clone();
            c.set_attr(count, (m > 1).then(|| m.to_string()).as_deref());
            (m > 0).then_some(c)
        };
        let new: Vec<Node> = [part(k), part(1), part(n - k - 1)].into_iter().flatten().collect();
        let mut kids = std::mem::take(&mut parent.children);
        kids.splice(i..=i, new);
        set_children(parent, kids);
        return Ok(i + usize::from(k > 0));
    }
    Err(k)
}

/// The `k`-th row of a table or of a group of its rows, or how many more there are to go.
fn row_mut(t: &mut Node, mut k: usize, depth: usize) -> Result<&mut Node, usize> {
    for i in 0..t.children.len() {
        let name = t.children[i].name.clone();
        if is_rows(&name) && depth < 20 {
            // Asked twice: a place that is found cannot be given on from a loop.
            match row_mut(&mut t.children[i], k, depth + 1).map(|_| ()) {
                Ok(()) => return row_mut(&mut t.children[i], k, depth + 1),
                Err(rest) => k = rest,
            }
        } else if name == "table:table-row" {
            let n = repeated(&t.children[i], "table:number-rows-repeated");
            if k < n {
                let before = t.children[..i].iter().filter(|c| c.name == "table:table-row").map(|c| repeated(c, "table:number-rows-repeated")).sum::<usize>();
                let at = single(t, before + k, "table:number-rows-repeated", |c| c.name == "table:table-row")?;
                return Ok(&mut t.children[at]);
            }
            k -= n;
        }
    }
    Err(k)
}

impl OdpDoc {
    /// See `DeckEditor::open_cell`.
    pub(super) fn open_cell_impl(&mut self, slide: i32, id: i32, row: usize, col: usize) -> bool {
        let Some((i, _)) = self.table_of(slide, id) else { return false };
        let Some(t) = self.page_mut(slide).and_then(|p| p.children[i].child_mut("table:table")) else { return false };
        let Ok(tr) = row_mut(t, row, 0) else { return false };
        let Ok(c) = single(tr, col, "table:number-columns-repeated", is_cell) else { return false };
        let tc = &mut tr.children[c];
        let open = tc.name == "table:table-cell";
        if open && tc.all("text:p").is_empty() && tc.all("text:h").is_empty() {
            tc.add(Node::new("text:p", &[]));
        }
        self.bump();
        open
    }

    /// See `DeckEditor::fit_rows`.
    pub(super) fn fit_rows_impl(&mut self, slide: i32, id: i32, heights: &[f32]) -> bool {
        let Some((i, _)) = self.table_of(slide, id) else { return false };
        let sum: f32 = heights.iter().sum();
        let Some(n) = self.page_mut(slide).map(|p| &mut p.children[i]) else { return false };
        // The rows of this format grow by themselves, so the frame is enough.
        if !sum.is_finite() || pt(n.attr("svg:height")).is_some_and(|h| sum < h + 0.1) {
            return false;
        }
        n.set_attr("svg:height", Some(&cm(sum.min(10_000.0))));
        self.bump();
        true
    }
}
