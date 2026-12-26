//! The page setup records of an Excel 5 to 2003 workbook (.xls).

use crate::sheet_print::{PageSetup, PAPERS};
use std::collections::HashMap;

const MM: f64 = 72.0 / 25.4;

fn u16_at(b: &[u8], o: usize) -> Option<u32> {
    Some(u32::from(u16::from_le_bytes([*b.get(o)?, *b.get(o + 1)?])))
}

fn f64_at(b: &[u8], o: usize) -> Option<f64> {
    Some(f64::from_le_bytes(b.get(o..o + 8)?.try_into().ok()?)).filter(|v| v.is_finite())
}

/// The page setups of the sheets (by number of the sheet), and the built-in names (by BOUNDSHEET, from 0).
#[derive(Default)]
pub(crate) struct XlsPages {
    setups: HashMap<usize, (PageSetup, bool, (u32, u32))>,
    names: Vec<(usize, bool, Vec<[u32; 4]>)>,
    /// The sheets that say how their paper lies.
    pub lies: std::collections::HashSet<usize>,
}

impl XlsPages {
    /// A record inside a sheet. `text` is the string of a HEADER or FOOTER record.
    pub fn record(&mut self, sheet: usize, op: i32, b: &[u8], biff5: bool, text: impl Fn() -> Option<String>) {
        if !matches!(op, 0x14 | 0x15 | 0x1A | 0x1B | 0x26..=0x2B | 0x81 | 0x83 | 0x84 | 0xA1) {
            return;
        }
        let (p, fit, pages) = self.setups.entry(sheet).or_insert_with(|| {
            // The margins of a sheet that says none, in inches: 0.75 at the sides, 1 at the top and the bottom.
            (PageSetup { margins: [54.0, 54.0, 72.0, 72.0], edges: (36.0, 36.0), ..Default::default() }, false, (1, 1))
        });
        let on = u16_at(b, 0).is_some_and(|v| v != 0);
        let inches = |o: usize| f64_at(b, o).filter(|v| (0.0..=50.0).contains(v)).map(|v| v * 72.0);
        match op {
            0x14 => p.head.odd = text().unwrap_or_default(),
            0x15 => p.foot.odd = text().unwrap_or_default(),
            0x1A | 0x1B => {
                let step = if biff5 { 2 } else { 6 };
                let end = if op == 0x1B { 65_536 } else { 256 };
                let n = u16_at(b, 0).unwrap_or(0) as usize;
                let mut l: Vec<u32> = (0..n).map_while(|k| u16_at(b, 2 + k * step)).filter(|v| (1..end).contains(v)).collect();
                l.sort_unstable();
                l.dedup();
                if op == 0x1B { p.row_breaks = l } else { p.col_breaks = l }
            }
            0x26..=0x29 => {
                if let Some(v) = inches(0) {
                    p.margins[(op - 0x26) as usize] = v;
                    p.said = true;
                }
            }
            0x2A => p.heads = on,
            0x2B => p.lines = on,
            0x81 => *fit = u16_at(b, 0).is_some_and(|v| v & 0x100 != 0),
            0x83 => p.center.0 = on,
            0x84 => p.center.1 = on,
            _ => {
                let v = |k: usize| u16_at(b, k * 2).unwrap_or(0);
                let flags = v(5);
                *pages = (v(3), v(4));
                p.across_first = flags & 1 != 0;
                p.edges = (inches(16).unwrap_or(p.edges.0), inches(24).unwrap_or(p.edges.1));
                if flags & 0x80 != 0 {
                    p.first = Some(v(2));
                }
                p.said = true;
                // The paper, the scale and the side are not set when this mark is there.
                if flags & 4 != 0 {
                    return;
                }
                let code = match v(0) { 0 | 2 | 18 => 1, 10 => 9, 17 => 3, c => c };
                if let Some(k) = PAPERS.iter().find(|k| k.0 == code) {
                    p.size = (k.2 * MM, k.3 * MM);
                }
                if flags & 0x40 == 0 {
                    self.lies.insert(sheet);
                }
                if flags & 0x42 == 0 {
                    p.size = (p.size.1, p.size.0);
                }
                p.scale = f64::from(Some(v(1)).filter(|s| (10..=400).contains(s)).unwrap_or(100)) / 100.0;
            }
        }
    }

    /// A NAME record: the print area and the print titles.
    pub fn name(&mut self, b: &[u8], biff5: bool) {
        let (Some(flags), Some(sheet), Some(cch)) = (u16_at(b, 0), u16_at(b, 8), b.get(3).copied()) else { return };
        if flags & 0x20 == 0 || sheet == 0 || cch != 1 {
            return;
        }
        let at = if biff5 { 14 } else { 15 };
        let titles = match b.get(at) { Some(6) => false, Some(7) => true, _ => return };
        let f = b.get(at + 1..).unwrap_or(&[]);
        let f = &f[..f.len().min(u16_at(b, 4).unwrap_or(0) as usize)];
        let (mut o, mut out) = (0, Vec::new());
        while let Some(t) = f.get(o) {
            let v = |k: usize| u16_at(f, o + k);
            match (t & 0x1F | 0x20, *t, biff5) {
                (_, 0x10, _) => o += 1,
                (0x29, ..) => o += 3,
                (0x26, ..) => o += 7,
                (0x3B, _, false) => {
                    let (Some(r1), Some(r2), Some(c1), Some(c2)) = (v(3), v(5), v(7), v(9)) else { break };
                    out.push([r1, c1 & 0x3FFF, r2, c2 & 0x3FFF]);
                    o += 11;
                }
                (0x3A, _, false) => {
                    let (Some(r), Some(c)) = (v(3), v(5)) else { break };
                    out.push([r, c & 0x3FFF, r, c & 0x3FFF]);
                    o += 7;
                }
                (0x3B, _, true) => {
                    let (Some(r1), Some(r2), Some(c1), Some(c2)) = (v(15), v(17), f.get(o + 19), f.get(o + 20)) else { break };
                    out.push([r1 & 0x3FFF, u32::from(*c1), r2 & 0x3FFF, u32::from(*c2)]);
                    o += 21;
                }
                _ => break,
            }
        }
        out.retain(|a| a[0] <= a[2] && a[1] <= a[3]);
        if !out.is_empty() {
            self.names.push((sheet as usize - 1, titles, out));
        }
    }

    /// Puts the setups in the sheets. `bounds` says which BOUNDSHEET each sheet has.
    pub fn put(self, sheets: &mut [crate::Sheet], bounds: &[Option<usize>]) {
        for (i, s) in sheets.iter_mut().enumerate() {
            let Some((mut p, fit, pages)) = self.setups.get(&i).cloned() else { continue };
            p.fit = fit.then_some(pages);
            for (_, titles, areas) in self.names.iter().filter(|n| Some(n.0) == bounds.get(i).copied().flatten()) {
                for a in areas {
                    // Whole rows have all 256 columns, and whole columns all 65536 rows (16384 in Excel 5).
                    let (rows, cols) = (a[1] == 0 && a[3] == 255, a[0] == 0 && matches!(a[2], 65_535 | 16_383));
                    match (titles, rows, cols) {
                        (true, true, false) => p.rows = Some((a[0], a[2])),
                        (true, false, true) => p.cols = Some((a[1], a[3])),
                        (false, ..) => p.areas.push([a[0], a[1], if cols { crate::sheet_grid::ROWS - 1 } else { a[2] }, if rows { crate::sheet_grid::COLS - 1 } else { a[3] }]),
                        _ => {}
                    }
                }
            }
            p.put(s);
        }
    }
}
