//! Tables. The file gives each row its own cells, by the place of their right edges; the table of the app has one grid. The
//! edges of all rows together are the lines of the grid, and a cell that goes over more than one column is merged.

use super::read::Reader;
use crate::doc::geo::{Rule, TablePlace};
use crate::doc::{rich_text, Edge, Para, Table};
use std::collections::HashMap;
use std::sync::Arc;

/// A shading: the share of the front colour, the front and the back colour.
pub(super) type Shade = (i32, i32, i32);

#[derive(Clone, Debug, Default)]
pub(super) struct Cell {
    right: i32,
    /// `\clmrg` and `\clvmrg`: this cell belongs to the one before it, or over it.
    pub joins: bool,
    pub under: bool,
    pub top: bool,
    pub lines: [Option<Rule>; 4],
    pub shade: Shade,
    pub v_align: i32,
    pub dir: i32,
    pub pads: [Option<f32>; 4],
}

/// The properties of a row.
#[derive(Clone, Debug, Default)]
pub(super) struct Def {
    pub left: i32,
    pub gap: i32,
    pub header: bool,
    pub whole: bool,
    pub height: i32,
    pub align: i32,
    pub pads: [Option<f32>; 4],
    /// Top, left, bottom, right, and the lines inside.
    pub lines: [Option<Rule>; 6],
    pub cells: Vec<Cell>,
    pub cell: Cell,
}

impl Def {
    pub(super) fn cell_at(&mut self, right: i32) {
        let mut c = std::mem::take(&mut self.cell);
        c.right = right;
        if self.cells.len() < 1000 {
            self.cells.push(c);
        }
    }
}

/// A table that is being read: the paragraphs of the cell, the cells of the row, and the rows.
#[derive(Default)]
pub(super) struct Level {
    pub cell: Vec<Para>,
    cells: Vec<Vec<Para>>,
    pub rows: Vec<(Def, Vec<Vec<Para>>)>,
}

/// A cell in the grid: its first column, the column after it, its properties and its paragraphs.
struct Placed {
    from: usize,
    to: usize,
    cell: Cell,
    paras: Vec<Para>,
}

impl Level {
    pub(super) fn end_cell(&mut self) {
        self.cells.push(std::mem::take(&mut self.cell));
    }

    pub(super) fn end_row(&mut self, def: &Def) {
        if self.cell.iter().any(|p| p.is_block() || !p.runs.is_empty()) {
            self.end_cell();
        }
        self.cell.clear();
        if !self.cells.is_empty() {
            self.rows.push((def.clone(), std::mem::take(&mut self.cells)));
        }
    }

    /// The table with its cells on one grid. `width`: that of the text, for a table that gives no edges.
    pub(super) fn table(self, r: &Reader, width: f32) -> Option<Table> {
        if self.rows.is_empty() {
            return None;
        }
        let first = self.rows[0].0.clone();
        let whole: Vec<u32> = (0..self.rows.len()).filter(|k| self.rows[*k].0.whole).map(|k| k as u32).collect();
        let heights = self.rows.iter().enumerate().filter(|(_, (d, _))| d.height != 0).map(|(k, (d, _))| (k as u32, (d.height.unsigned_abs() as f32 / 20.0).min(1500.0), d.height < 0)).collect();
        let row_lines: Vec<[Option<Rule>; 6]> = self.rows.iter().map(|(d, _)| d.lines).collect();
        let (edges, rows) = grid(self.rows);
        let cols = if edges.is_empty() { rows.iter().flatten().map(|c| c.to).max().unwrap_or(1) } else { edges.len() - 1 };
        let n = rows.len();
        let gap = first.gap.max(0) as f32 / 20.0;
        let own = |p: &[Option<f32>; 4], base: [f32; 4]| [0, 1, 2, 3].map(|k| p[k].unwrap_or(base[k]).clamp(0.0, 500.0));
        let pads = own(&first.pads, [0.0, gap, 0.0, gap]);
        let mut place = TablePlace { x: first.left as f32 / 20.0, align: first.align, pads, whole, heights, ..Default::default() };
        let mut t = Table::new(vec![vec![String::new(); cols]; n], false, None);
        if !edges.is_empty() {
            t.widths = edges.windows(2).map(|w| (w[1] - w[0]) as f32).collect();
            place.width = (t.widths.iter().sum::<f32>() / 20.0).min(4000.0);
            place.x = place.x.clamp(-1000.0, 1000.0);
        } else {
            place.width = width;
        }
        t.repeat_header = first.header;
        t.cell_pad = pads[1];
        let mut lines: Vec<((u32, u32), [Option<Edge>; 4])> = Vec::new();
        // The cell over each column that can still grow down.
        let mut tops: HashMap<usize, (usize, usize)> = HashMap::new();
        for (ri, row) in rows.into_iter().enumerate() {
            let count = row.len();
            for (ci, c) in row.into_iter().enumerate() {
                let key = (ri as u32, c.from as u32);
                let text = rich_text(&c.paras);
                let filled = !text.trim().is_empty() || c.paras.iter().any(Para::is_block);
                let over = tops.get(&c.from).filter(|(_, to)| *to == c.to).map(|t| t.0);
                if let (true, Some(top), false) = (c.cell.under, over, filled) {
                    if let Some(s) = t.spans.iter_mut().find(|s| s.0 == (top as u32, c.from as u32)) {
                        s.1 .0 = (ri - top + 1) as u32;
                    }
                } else {
                    tops.retain(|at, (_, to)| *to <= c.from || *at >= c.to);
                    if c.cell.top || c.cell.under {
                        tops.insert(c.from, (ri, c.to));
                    }
                    if c.to - c.from > 1 || c.cell.top || c.cell.under {
                        t.spans.push((key, (1, (c.to - c.from) as u32)));
                    }
                }
                let color = r.mix(c.cell.shade);
                if color != 0 {
                    t.shading.push((key, color));
                }
                if c.cell.dir != 0 {
                    t.text_dir.push((key, c.cell.dir));
                }
                if c.cell.v_align != 0 {
                    t.v_align.push((key, c.cell.v_align));
                }
                let cell_pads = own(&c.cell.pads, pads);
                if cell_pads != pads {
                    place.cell_pads.push((key, cell_pads));
                }
                let all = &row_lines[ri];
                let inside = [if ri == 0 { 0 } else { 4 }, if ci == 0 { 1 } else { 5 }, if ri + 1 == n { 2 } else { 4 }, if ci + 1 == count { 3 } else { 5 }];
                let edge = |k: usize| c.cell.lines[k].or(all[inside[k]]).map(|l| Edge { width: l.each().min(6.0), color: r.color(l.color) }).unwrap_or_default();
                lines.push((key, [0, 1, 2, 3].map(|k| Some(edge(k)))));
                if let Some(cell) = t.rows[ri].get_mut(c.from) {
                    *cell = text;
                }
                if c.paras.len() > 1 || c.paras.iter().any(|p| *p != Para::default()) {
                    t.rich.push((key, c.paras));
                }
            }
        }
        // One line all over is a line of the table. Else each cell has its own.
        let one = lines.first().and_then(|l| l.1[0]).unwrap_or_default();
        if lines.iter().all(|(_, e)| e.iter().all(|e| *e == Some(one))) {
            t.borders = one.width > 0.0;
            if t.borders {
                t.lines = vec![one; 6];
            }
        } else {
            place.edges = lines;
        }
        t.spans.retain(|(_, s)| s.0 > 1 || s.1 > 1);
        t.fit_spans();
        t.place = Some(Arc::new(place));
        Some(t)
    }
}

/// The lines of the grid (none when the rows do not give usable edges), and the cells of each row on it.
fn grid(rows: Vec<(Def, Vec<Vec<Para>>)>) -> (Vec<i64>, Vec<Vec<Placed>>) {
    let rising = |d: &Def, n: usize| {
        let mut at = i64::from(d.left);
        n <= d.cells.len() && d.cells.iter().all(|c| i64::from(c.right) > std::mem::replace(&mut at, i64::from(c.right)))
    };
    let mut edges: Vec<i64> = Vec::new();
    if rows.iter().all(|(d, cells)| rising(d, cells.len()) && d.cells.last().is_some_and(|c| c.right < 200_000)) {
        for (d, _) in &rows {
            edges.push(d.left.into());
            edges.extend(d.cells.iter().map(|c| i64::from(c.right)));
        }
        edges.sort_unstable();
        // Edges closer than a millimetre are one, but never the two edges of one cell.
        let apart: i64 = rows.iter().flat_map(|(d, _)| {
            let mut at = i64::from(d.left);
            d.cells.iter().map(move |c| i64::from(c.right) - std::mem::replace(&mut at, i64::from(c.right))).collect::<Vec<_>>()
        }).min().unwrap_or(1);
        let near = 56.min(apart - 1);
        let mut kept: Vec<i64> = Vec::new();
        for e in edges {
            if kept.last().is_none_or(|k| e - k > near) {
                kept.push(e);
            }
        }
        edges = if kept.len() > 1 && kept.len() <= 200 { kept } else { Vec::new() };
    }
    let at = |e: i64| edges.partition_point(|k| *k <= e).saturating_sub(1);
    let placed = rows
        .into_iter()
        .map(|(d, cells)| {
            let mut out: Vec<Placed> = Vec::new();
            let mut from = if edges.is_empty() { 0 } else { at(d.left.into()) };
            let n = if edges.is_empty() { cells.len() } else { d.cells.len() };
            let mut cells = cells.into_iter();
            for k in 0..n {
                let cell = d.cells.get(k).cloned().unwrap_or_default();
                let mut paras = cells.next().unwrap_or_default();
                let to = if edges.is_empty() { k + 1 } else { at(cell.right.into()) };
                let joins = cell.joins;
                match out.last_mut().filter(|_| joins) {
                    // A cell that is merged into the one before it. Text in it stays, after that of the first.
                    Some(o) => {
                        o.to = to.max(o.to);
                        o.cell.lines[3] = cell.lines[3];
                        paras.retain(|p| p.is_block() || !p.runs.is_empty());
                        o.paras.extend(paras);
                    }
                    None if to > from => out.push(Placed { from, to, cell, paras }),
                    None => {}
                }
                from = from.max(to);
            }
            out
        })
        .collect();
    (edges, placed)
}
