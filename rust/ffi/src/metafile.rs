//! EMF, WMF and SVG pictures for an app that draws them with the tools of its platform.

use documents_core::metafile as m;
use documents_core::slides::geom::PathCmd;
use std::sync::OnceLock;

/// A picture as commands. Its corner is (0, 0) and its size is `w` x `h` points.
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct MetaPicture {
    pub w: f32,
    pub h: f32,
    pub ops: Vec<MetaOp>,
}

/// An outline. `steps`: 0 move, 1 line, 2 cubic, 3 quadratic, 4 close. `points` has the x and y of each step in turn: one pair for 0
/// and 1, three for 2, two for 3 and none for 4.
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct MetaPath {
    pub steps: Vec<u8>,
    pub points: Vec<f32>,
    pub even_odd: bool,
}

/// Colours are ARGB. `at`: x and y of the top left corner of a picture, then the way to its top right corner and to its bottom left one.
#[derive(uniffi::Enum, Debug, Clone, PartialEq)]
pub enum MetaOp {
    Shape { path: MetaPath, fill: Option<MetaFill>, line: Option<MetaLine> },
    /// RGBA pixels.
    Pixels { w: u32, h: u32, rgba: Vec<u8>, at: Vec<f32> },
    /// A PNG or JPEG file.
    File { bytes: Vec<u8>, at: Vec<f32> },
    Text { words: MetaWords },
    /// From here on only the inside of this outline shows. It comes on top of the areas before it.
    Clip { path: MetaPath },
    /// Takes the clip areas away.
    Unclip,
}

#[derive(uniffi::Enum, Debug, Clone, PartialEq)]
pub enum MetaFill {
    Solid { color: i32 },
    /// Lines over a clear ground (0 across, 1 down, 2 and 3 the two slopes, 4 a grid, 5 a sloped grid) and the colour under them.
    Hatch { kind: u8, color: i32, under: Option<i32> },
    Linear { x1: f32, y1: f32, x2: f32, y2: f32, a: i32, b: i32 },
}

#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct MetaLine {
    pub color: i32,
    pub width: f32,
    /// The lengths of lines and gaps; empty for a line without gaps.
    pub dash: Vec<f32>,
    pub round: bool,
}

/// Text that is held at its start, middle or end (`align` 0, 1, 2) and at its base line, top or bottom (`hold` 0, 1, 2).
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct MetaWords {
    pub text: String,
    pub x: f32,
    pub y: f32,
    pub align: u8,
    pub hold: u8,
    /// The em of the font in points, and how much wider than normal the letters are.
    pub size: f32,
    pub stretch: f32,
    /// Degrees, clockwise.
    pub turn: f32,
    pub font: String,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    pub color: i32,
    /// How long the text is in points, where the file says it (0: as the font has it).
    pub length: f32,
}

fn path(cmds: &[PathCmd], even_odd: bool) -> MetaPath {
    let mut out = MetaPath { steps: Vec::with_capacity(cmds.len()), points: Vec::with_capacity(cmds.len() * 2), even_odd };
    for c in cmds {
        let step = match *c {
            PathCmd::Move(x, y) => {
                out.points.extend([x, y]);
                0
            }
            PathCmd::Line(x, y) => {
                out.points.extend([x, y]);
                1
            }
            PathCmd::Cubic(a, b, c, d, x, y) => {
                out.points.extend([a, b, c, d, x, y]);
                2
            }
            PathCmd::Quad(a, b, x, y) => {
                out.points.extend([a, b, x, y]);
                3
            }
            PathCmd::Close => 4,
        };
        out.steps.push(step);
    }
    out
}

fn fill(f: m::Fill) -> MetaFill {
    match f {
        m::Fill::Solid(c) => MetaFill::Solid { color: c as i32 },
        m::Fill::Hatch { kind, color, under } => MetaFill::Hatch { kind, color: color as i32, under: under.map(|c| c as i32) },
        m::Fill::Linear { from, to, a, b } => MetaFill::Linear { x1: from.0, y1: from.1, x2: to.0, y2: to.1, a: a as i32, b: b as i32 },
    }
}

pub(crate) fn op(o: m::Op) -> MetaOp {
    match o {
        m::Op::Shape { path: p, even_odd, fill: f, line } => MetaOp::Shape {
            path: path(&p, even_odd),
            fill: f.map(fill),
            line: line.map(|l| MetaLine { color: l.color as i32, width: l.width, dash: l.dash, round: l.round }),
        },
        m::Op::Bitmap { w, h, rgba, at } => MetaOp::Pixels { w, h, rgba, at: at.to_vec() },
        m::Op::File { bytes, at } => MetaOp::File { bytes, at: at.to_vec() },
        m::Op::Text(t) => MetaOp::Text {
            words: MetaWords {
                length: t.steps.iter().sum(),
                text: t.text, x: t.x, y: t.y, align: t.align, hold: t.hold, size: t.size, stretch: t.stretch, turn: t.turn, font: t.font,
                bold: t.bold, italic: t.italic, underline: t.underline, strike: t.strike, color: t.color as i32,
            },
        },
        m::Op::Clip { path: p, even_odd } => MetaOp::Clip { path: path(&p, even_odd) },
        m::Op::Unclip => MetaOp::Unclip,
    }
}

/// The commands of an EMF, WMF or SVG picture. None: it is no such picture, or it draws nothing.
#[uniffi::export]
pub fn metafile_play(bytes: Vec<u8>) -> Option<MetaPicture> {
    m::play(&bytes).map(|p| MetaPicture { w: p.w, h: p.h, ops: p.ops.into_iter().map(op).collect() })
}

/// What the app does for the core: it draws a picture of these kinds, for a file that cannot hold it.
#[uniffi::export(callback_interface)]
pub trait MetafilePainter: Send + Sync {
    /// The picture as a PNG file, or nothing where it cannot be drawn.
    fn png(&self, bytes: Vec<u8>) -> Option<Vec<u8>>;
}

static PAINTER: OnceLock<Box<dyn MetafilePainter>> = OnceLock::new();

/// Tells the core that the app draws these pictures. Call it once, before a file is read: the readers then keep them as they are.
#[uniffi::export]
pub fn set_metafile_painter(painter: Box<dyn MetafilePainter>) {
    if PAINTER.set(painter).is_ok() {
        m::set_painter(|b| PAINTER.get()?.png(b.to_vec()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_goes_out_as_commands() {
        let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="96" height="48"><rect x="0" y="0" width="48" height="24" fill="#ff0000"/><path d="M0 0 C 8 0 8 8 16 8 Q 24 8 24 16 Z" fill="none" stroke="#0000ff" stroke-width="4"/></svg>"##;
        let p = metafile_play(svg.to_vec()).unwrap();
        assert_eq!((p.w, p.h), (72.0, 36.0));
        let shapes: Vec<_> = p.ops.iter().filter_map(|o| if let MetaOp::Shape { path, fill, line } = o { Some((path, fill, line)) } else { None }).collect();
        assert_eq!(shapes[0].1, &Some(MetaFill::Solid { color: 0xFFFF_0000_u32 as i32 }));
        // Each step has its points.
        for (path, ..) in &shapes {
            let need: usize = path.steps.iter().map(|s| [2, 2, 6, 4, 0][usize::from(*s)]).sum();
            assert_eq!(path.points.len(), need);
        }
        assert_eq!(shapes[1].2.as_ref().map(|l| (l.color, l.width)), Some((0xFF00_00FF_u32 as i32, 3.0)));
        assert!(metafile_play(b"no picture".to_vec()).is_none());
    }
}
