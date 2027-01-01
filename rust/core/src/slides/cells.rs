//! Where the rows and cells of a table of a slide are. Only the app knows how high a text is, so it says that for each cell.
//! Places are points from the corner of the table.

use super::model::STable;

impl STable {
    /// The heights of the rows: what the file says, and more where the text of a cell needs it. `need` is the height of a cell
    /// with its text and its edges. A cell over more rows makes the last one of them higher, as in PowerPoint.
    pub fn heights(&self, need: impl Fn(usize, usize) -> f32) -> Vec<f32> {
        let mut out = self.rows.clone();
        out.resize(self.cells.len(), 0.0);
        let mut tall: Vec<(usize, usize, usize)> = Vec::new();
        for (r, row) in self.cells.iter().enumerate() {
            for (c, cell) in row.iter().enumerate() {
                match cell.span.1 {
                    0 => {}
                    1 => out[r] = out[r].max(need(r, c)),
                    n => tall.push(((r + n).min(out.len()) - 1, r, c)),
                }
            }
        }
        tall.sort_unstable();
        for (last, r, c) in tall {
            let more = need(r, c) - out[r..=last].iter().sum::<f32>();
            if more > 0.0 {
                out[last] += more;
            }
        }
        out
    }

    /// The box of a cell with all that it covers: left, top, width, height.
    pub fn cell_box(&self, heights: &[f32], row: usize, col: usize) -> [f32; 4] {
        let (w, h) = self.cells.get(row).and_then(|r| r.get(col)).map_or((1, 1), |c| (c.span.0.max(1), c.span.1.max(1)));
        let sum = |l: &[f32], from: usize, n: usize| l.iter().skip(from).take(n).sum::<f32>();
        let (x, wide) = (sum(&self.cols, 0, col), sum(&self.cols, col, w));
        let x = if self.rtl { self.cols.iter().sum::<f32>() - x - wide } else { x };
        [x, sum(heights, 0, row), wide, sum(heights, row, h)]
    }

    /// The cell at a point, for a merged one the cell that has the text. None beside the table.
    pub fn cell_at(&self, heights: &[f32], x: f32, y: f32) -> Option<(usize, usize)> {
        let x = if self.rtl { self.cols.iter().sum::<f32>() - x } else { x };
        let find = |l: &[f32], at: f32| {
            let mut end = 0.0;
            (at >= 0.0).then(|| l.iter().position(|v| { end += v; at < end }))?
        };
        self.owner(find(heights, y)?, find(&self.cols, x)?)
    }

    /// The cell that has the text of this place.
    fn owner(&self, row: usize, col: usize) -> Option<(usize, usize)> {
        if self.cells.get(row)?.get(col)?.span.0 > 0 {
            return Some((row, col));
        }
        (0..=row).rev().flat_map(|r| (0..=col).rev().map(move |c| (r, c))).find(|&(r, c)| {
            let (w, h) = self.cells[r][c].span;
            r + h > row && c + w > col
        })
    }

    /// The next cell with a text of its own, or the one before, row by row. None at the ends.
    pub fn beside(&self, row: usize, col: usize, forward: bool) -> Option<(usize, usize)> {
        let all = || self.cells.iter().enumerate().flat_map(|(r, l)| l.iter().enumerate().filter(|(_, c)| c.span.0 > 0).map(move |(c, _)| (r, c)));
        if forward { all().find(|p| *p > (row, col)) } else { all().take_while(|p| *p < (row, col)).last() }
    }
}
