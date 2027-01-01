//! Charts as commands: the core says where each line, area and word stands, and the app draws them with the tools of its platform.

use crate::metafile::{op, MetaPicture};
use documents_core::plot::{Kind, Plot};
use documents_core::plot_draw::{play, Font, Measure, Style};
use documents_core::slides::model::SChart;
use std::sync::Arc;

/// The letters of one piece of text. An empty name is the usual font of the app; the size is in points.
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct ChartFont {
    pub name: String,
    pub size: f32,
    pub bold: bool,
    pub italic: bool,
}

/// What the app knows of its letters, in points.
#[uniffi::export(callback_interface)]
pub trait ChartLetters: Send + Sync {
    /// The width of each text in one line.
    fn widths(&self, texts: Vec<String>, font: ChartFont) -> Vec<f32>;
    /// The height of a line.
    fn height(&self, font: ChartFont) -> f32;
}

struct Letters(Box<dyn ChartLetters>);

fn font(f: &Font) -> ChartFont {
    ChartFont { name: f.name.clone(), size: f.size as f32, bold: f.bold, italic: f.italic }
}

impl Measure for Letters {
    fn widths(&self, texts: &[String], f: &Font) -> Vec<f64> {
        self.0.widths(texts.to_vec(), font(f)).into_iter().map(f64::from).collect()
    }

    fn height(&self, f: &Font) -> f64 {
        f64::from(self.0.height(font(f)))
    }
}

/// How a chart looks. It can be drawn in each size.
#[derive(uniffi::Object, Debug, Clone, PartialEq)]
pub struct ChartArt {
    plot: Arc<Plot>,
    /// The size of text that has none of its own. None: it follows the size of the chart.
    size: Option<f64>,
    /// It is over the cells of a sheet: a white area with a thin frame is under it, when the file says nothing else.
    sheet: bool,
}

impl ChartArt {
    /// A chart of a slide or a document. Text without a size has the one of PowerPoint.
    pub(crate) fn of(c: &SChart) -> Arc<ChartArt> {
        Arc::new(match &c.look {
            Some(p) => ChartArt { plot: p.clone(), size: Some(18.0), sheet: false },
            None => simple(c.kind, &c.title, &c.categories, &c.series),
        })
    }

    /// A chart over the cells of a sheet. `filed`: the look is from the file, and text without a size has the one of Excel.
    pub(crate) fn of_sheet(plot: Plot, filed: bool) -> Arc<ChartArt> {
        Arc::new(ChartArt { plot: Arc::new(plot), size: filed.then_some(10.0), sheet: true })
    }
}

fn simple(kind: i32, title: &str, categories: &[String], series: &[(String, Vec<f64>)]) -> ChartArt {
    let kind = match kind {
        1 => Kind::Bar,
        2 => Kind::Line,
        3 => Kind::Pie,
        _ => Kind::Column,
    };
    ChartArt { plot: Arc::new(Plot::simple(kind, 0, title, categories, series, &[])), size: None, sheet: false }
}

#[uniffi::export]
impl ChartArt {
    /// A chart with the usual look. `kind`: 0 columns, 1 bars, 2 lines, 3 pie.
    #[uniffi::constructor]
    pub fn simple(kind: i32, title: String, categories: Vec<String>, series: Vec<crate::slides_deck::DeckSeries>) -> Arc<ChartArt> {
        let series: Vec<(String, Vec<f64>)> = series.into_iter().map(|s| (s.name, s.values)).collect();
        Arc::new(simple(kind, &title, &categories, &series))
    }

    /// The commands that draw the chart in `w` x `h` points. `ink` (ARGB) is the colour of text and lines without their own.
    pub fn play(&self, w: f32, h: f32, ink: i32, letters: Box<dyn ChartLetters>) -> MetaPicture {
        let style = if self.sheet {
            Style { ink: ink as u32, font: Some("Calibri"), size: self.size, back: Some(0xFFFF_FFFF), frame: Some(0xFFC9_C3B6) }
        } else {
            Style { ink: ink as u32, font: None, size: self.size, back: None, frame: None }
        };
        let ops = play(&self.plot, style, (0.0, 0.0, f64::from(w), f64::from(h)), &Letters(letters));
        MetaPicture { w, h, ops: ops.into_iter().map(op).collect() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::metafile::MetaOp;

    struct Half;

    impl ChartLetters for Half {
        fn widths(&self, texts: Vec<String>, font: ChartFont) -> Vec<f32> {
            texts.iter().map(|t| t.chars().count() as f32 * font.size / 2.0).collect()
        }

        fn height(&self, font: ChartFont) -> f32 {
            font.size
        }
    }

    #[test]
    fn a_chart_of_a_slide_goes_out_as_commands() {
        let c = SChart { kind: 3, categories: vec!["x".into(), "y".into()], series: vec![("A".into(), vec![1.0, 3.0])], title: "Parts".into(), look: None };
        let p = ChartArt::of(&c).play(200.0, 100.0, 0xFF12_3456_u32 as i32, Box::new(Half));
        assert_eq!((p.w, p.h), (200.0, 100.0));
        assert!(p.ops.iter().any(|o| matches!(o, MetaOp::Text { words } if words.text == "Parts" && words.color == 0xFF12_3456_u32 as i32)), "{:?}", p.ops);
        assert_eq!(p.ops.iter().filter(|o| matches!(o, MetaOp::Shape { fill: Some(_), .. })).count(), 4, "two parts, and two places in the legend");
    }
}
