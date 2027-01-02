//! What is over the cells of a sheet (charts, shapes and pictures), in the order of the file.

use crate::chart_art::ChartArt;
use crate::macros::{press_out, MacroPress};
use crate::slides_deck::{shape_out, DeckShape};
use crate::{BookEngine, ChartInfo, SheetEngine};
use documents_core::sheet::{Place, Sheet};
use documents_core::sheet_grid::{box_place, chart_box, place_cells, Grid};
use documents_core::sheet_objects::{over_cells, Over};
use std::sync::Arc;

/// One thing over the cells. It goes from a place in the cell (`row`, `col`) to a place in the cell (`row2`, `col2`): `x`, `y`, `x2`
/// and `y2` are shares of the cells, so it covers the same cells in an app with other sizes of rows and columns.
#[derive(uniffi::Record, Clone)]
pub struct SheetOver {
    /// 0 a picture of the sheet (`index` is its number, and the app has its place), 1 a chart, 2 an object.
    pub kind: u8,
    pub index: u32,
    pub row: u32,
    pub col: u32,
    pub x: f32,
    pub y: f32,
    pub row2: u32,
    pub col2: u32,
    pub x2: f32,
    pub y2: f32,
    /// None for a chart of a kind that is not drawn: it stays in the file, and `words` is its title.
    pub chart: Option<Arc<ChartArt>>,
    /// The shapes of an object; their boxes are shares of the place. None: a box with `words`.
    pub shapes: Vec<DeckShape>,
    pub words: String,
    /// It does not show on paper.
    pub screen_only: bool,
    /// The macro that a press on it starts, after a yes for the file.
    pub press: Option<MacroPress>,
}

fn at(kind: u8, index: usize, s: &Sheet, p: &Place) -> SheetOver {
    let ([row, col, row2, col2], [y, x, y2, x2]) = place_cells(s, p);
    SheetOver { kind, index: index as u32, row, col, x, y, row2, col2, x2, y2, chart: None, shapes: vec![], words: String::new(), screen_only: false, press: None }
}

#[uniffi::export]
impl SheetEngine {
    /// Whether the file has charts or objects over the cells that only the core knows.
    pub fn has_kept_over(&self) -> bool {
        self.with(|s| !s.kept_charts.is_empty() || !s.objects.is_empty() || s.pictures.iter().any(|p| p.file.as_ref().is_some_and(|f| f.press().is_some())))
    }
}

#[uniffi::export]
impl BookEngine {
    /// What is over the cells of sheet `index`, from the bottom to the top. `charts` are the charts that the sheet has now, and
    /// `pictures` is how many pictures it has now. The charts show the values that the whole workbook has now.
    pub fn over_cells(&self, index: u32, charts: Vec<ChartInfo>, pictures: u32) -> Vec<SheetOver> {
        let i = index as usize;
        self.with(|b| {
            let Some(s) = b.sheets.get_mut(i) else { return vec![] };
            s.put_charts(charts.into_iter().map(Into::into).collect());
            b.deep(|b| {
                let s = &b.sheets[i];
                over_cells(s, pictures as usize)
                    .into_iter()
                    .map(|o| match o {
                        Over::Picture(k) => {
                            let press = s.pictures.get(k).and_then(|p| p.file.as_ref()?.press());
                            SheetOver { press: press.map(|p| press_out(p, &s.code_name, "", String::new())), ..at(0, k, s, &Place::default()) }
                        }
                        Over::Chart(k) => {
                            let own = s.charts.get(k).map_or_else(|| Some(s.kept_charts[k - s.charts.len()].place), |c| c.place);
                            // A chart without a place is on the right of the cells.
                            let out = at(1, k, s, &own.unwrap_or_else(|| {
                                let grid = Grid::plain(s);
                                box_place(&grid, chart_box(&grid, s, k))
                            }));
                            match s.charts.get(k) {
                                Some(c) => SheetOver { chart: Some(ChartArt::of_sheet(c.plot(&b.sheets, i), c.part.is_some())), ..out },
                                None => {
                                    let c = &s.kept_charts[k - s.charts.len()];
                                    SheetOver { chart: c.plot(&b.sheets, i).map(|p| ChartArt::of_sheet(p, true)), words: c.title.clone(), ..out }
                                }
                            }
                        }
                        Over::Object(k) => {
                            let o = &s.objects[k];
                            let words = || o.shapes.iter().flat_map(|s| s.lines.iter().map(|l| l.text.trim())).filter(|t| !t.is_empty()).collect::<Vec<_>>().join("\n");
                            let press = o.press.as_ref().map(|p| press_out(p, &s.code_name, &o.own_name, words()));
                            SheetOver { press, shapes: o.shapes.iter().cloned().map(shape_out).collect(), words: o.name.clone(), screen_only: o.screen_only, ..at(2, k, s, &o.place) }
                        }
                    })
                    .collect()
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chart_art::{ChartFont, ChartLetters};
    use crate::metafile::MetaOp;
    use crate::CellEntry;
    use documents_core::sheet_objects::SheetObject;
    use documents_core::sheet::ChartSpec;

    struct Half;

    impl ChartLetters for Half {
        fn widths(&self, texts: Vec<String>, font: ChartFont) -> Vec<f32> {
            texts.iter().map(|t| t.chars().count() as f32 * font.size / 2.0).collect()
        }

        fn height(&self, font: ChartFont) -> f32 {
            font.size
        }
    }

    fn words(a: &SheetOver) -> Vec<String> {
        let p = a.chart.as_ref().unwrap().play(300.0, 200.0, 0, Box::new(Half));
        p.ops.iter().filter_map(|o| if let MetaOp::Text { words } = o { Some(words.text.clone()) } else { None }).collect()
    }

    fn cell(row: u32, col: u32, raw: &str) -> CellEntry {
        CellEntry { row, col, raw: raw.into() }
    }

    #[test]
    fn a_chart_shows_the_values_of_the_whole_book_after_an_edit() {
        let b = BookEngine::new(false);
        b.reset(vec!["A".into(), "B".into()]);
        let one = SheetEngine::new();
        one.load(vec![cell(0, 0, "North"), cell(0, 1, "=B!A1")]);
        b.put_sheet(0, one);
        b.set_cells(1, vec![cell(0, 0, "3")]);
        let chart = ChartInfo { kind: 3, r1: 0, c1: 0, r2: 0, c2: 1, header: false, title: "Sales".into() };
        let out = b.over_cells(0, vec![chart.clone()], 0);
        assert_eq!(out.len(), 1);
        assert_eq!((out[0].kind, out[0].index), (1, 0));
        let o = &out[0];
        assert_eq!((o.col, o.col2 - o.col, o.row2 - o.row), (3, 6, 14), "a chart without a place is on the right of the cells, 460 x 280 pixels");
        assert!(words(&out[0]).contains(&"Sales".to_string()), "{:?}", words(&out[0]));
        let shapes = |o: &SheetOver| o.chart.as_ref().unwrap().play(300.0, 200.0, 0, Box::new(Half)).ops.len();
        let full = shapes(&out[0]);
        b.set_cells(1, vec![cell(0, 0, "0")]);
        assert_ne!(shapes(&b.over_cells(0, vec![chart], 0)[0]), full, "a part of zero is not drawn");
        assert!(b.over_cells(7, vec![], 3).is_empty(), "no such sheet");
    }

    #[test]
    fn places_shapes_and_pictures_come_in_the_order_of_the_file() {
        let b = BookEngine::new(false);
        b.reset(vec!["A".into()]);
        let one = SheetEngine::new();
        let wide = (Grid::plain(&documents_core::Sheet::default()).cols.size(2) * 9525.0).round() as i64;
        one.with(|s| {
            let mut o = SheetObject::default();
            o.name = "Press".into();
            (o.place.row, o.place.col, o.place.dx, o.place.cx, o.place.cy) = (4, 2, wide / 4, wide * 3 / 2, 25 * 9525);
            o.over = (1, 0);
            o.screen_only = true;
            (o.own_name, o.press) = ("Button 1".into(), Some(documents_core::macros::press::Press::Named("Main".into())));
            s.code_name = "Sheet1".into();
            s.objects.push(o);
            s.charts.push(ChartSpec { r2: 3, c2: 1, place: Some(documents_core::sheet::Place { row: 9, col: 1, dx: 0, dy: 0, cx: 2 * wide, cy: 20 * 9525 }), ..Default::default() });
        });
        let chart = ChartInfo { kind: 0, r1: 0, c1: 0, r2: 3, c2: 1, header: false, title: String::new() };
        b.put_sheet(0, one);
        let out = b.over_cells(0, vec![chart], 2);
        let kinds: Vec<(u8, u32)> = out.iter().map(|o| (o.kind, o.index)).collect();
        assert_eq!(kinds, [(0, 0), (2, 0), (0, 1), (1, 0)]);
        let o = &out[1];
        let near = |a: f32, b: f32| (a - b).abs() < 0.001;
        assert_eq!((o.row, o.col, o.row2, o.col2, o.screen_only), (4, 2, 5, 3, true));
        assert!(near(o.x, 0.25) && near(o.y, 0.0) && near(o.x2, 0.75) && near(o.y2, 0.25), "{} {} {} {}", o.x, o.y, o.x2, o.y2);
        let p = o.press.as_ref().unwrap();
        assert_eq!((p.kind, p.text.as_str(), p.module.as_str(), p.name.as_str()), (crate::macros::MacroPressKind::Named, "Main", "Sheet1", "Button 1"));
        assert!(out[0].press.is_none() && out[3].press.is_none());
        assert_eq!(o.words, "Press", "without shapes of its own a control shows its words in a box");
        let c = &out[3];
        assert_eq!((c.row, c.col, c.row2), (9, 1, 10), "the place of the file");
        assert_eq!((c.col2, c.x2), (3, 0.0), "the end of a column is the start of the next one");
    }
}
