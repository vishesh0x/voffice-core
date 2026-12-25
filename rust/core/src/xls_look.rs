//! How the cells of an Excel 5 to 2003 workbook (.xls) look: the FONT, FORMAT, PALETTE and XF records, and Excel's colour
//! numbers, which .xlsx files use too.

use crate::cell_look::More;
use crate::sheet::{Border, CellFmt};
use std::collections::HashMap;

/// Excel's colours by number, 0xRRGGBB: 0 to 7 the basic ones, from 8 on the palette of the workbook.
pub(crate) const PALETTE: [u32; 64] = [
    0x000000, 0xFFFFFF, 0xFF0000, 0x00FF00, 0x0000FF, 0xFFFF00, 0xFF00FF, 0x00FFFF, 0x000000, 0xFFFFFF, 0xFF0000, 0x00FF00, 0x0000FF, 0xFFFF00, 0xFF00FF,
    0x00FFFF, 0x800000, 0x008000, 0x000080, 0x808000, 0x800080, 0x008080, 0xC0C0C0, 0x808080, 0x9999FF, 0x993366, 0xFFFFCC, 0xCCFFFF, 0x660066, 0xFF8080,
    0x0066CC, 0xCCCCFF, 0x000080, 0xFF00FF, 0xFFFF00, 0x00FFFF, 0x800080, 0x800000, 0x008080, 0x0000FF, 0x00CCFF, 0xCCFFFF, 0xCCFFCC, 0xFFFF99, 0x99CCFF,
    0xFF99CC, 0xCC99FF, 0xFFCC99, 0x3366FF, 0x33CCCC, 0x99CC00, 0xFFCC00, 0xFF9900, 0xFF6600, 0x666699, 0x969696, 0x003366, 0x339966, 0x003300, 0x333300,
    0x993300, 0x993366, 0x333399, 0x333333,
];

/// The colour with this number as ARGB; 0 for "automatic" (64 and up).
pub(crate) fn indexed(i: usize) -> u32 {
    PALETTE.get(i).map_or(0, |c| c | 0xFF00_0000)
}

/// A pattern of two colours as the one colour that it looks like from a distance. `kind` is the pattern number of .xls files.
pub(crate) fn blend(kind: u8, front: u32, back: u32) -> u32 {
    // The part of the cell that the front colour covers, in sixteenths.
    let part = match kind {
        0 => return 0,
        1 => return front,
        2 => 8,       // medium gray
        3 => 12,      // dark gray
        4 => 4,       // light gray
        5..=10 => 8,  // dark stripes, grid and trellis
        11..=16 => 4, // the same with thin lines
        17 => 2,      // 12.5% gray
        _ => 1,       // 6.25% gray
    };
    let (front, back) = (if front == 0 { 0xFF00_0000 } else { front }, if back == 0 { 0xFFFF_FFFF } else { back });
    let mix = |s: u32| ((((front >> s) & 255) * part + ((back >> s) & 255) * (16 - part)) / 16) << s;
    0xFF00_0000 | mix(16) | mix(8) | mix(0)
}

/// The pattern number for a patternType of .xlsx files.
pub(crate) fn pattern_kind(name: &str) -> u8 {
    match name {
        "none" => 0,
        "solid" => 1,
        "mediumGray" => 2,
        "darkGray" => 3,
        "lightGray" => 4,
        "gray125" => 17,
        "gray0625" => 18,
        n if n.starts_with("dark") => 5,
        n if n.starts_with("light") => 11,
        _ => 0,
    }
}

#[derive(Clone, Default)]
struct Font {
    name: String,
    more: More,
    bold: bool,
    italic: bool,
    underline: bool,
    color: usize,
    /// Size in half points.
    size: u16,
}

struct Xf {
    more: More,
    font: usize,
    format: i32,
    fmt: CellFmt,
    /// Fill pattern and its two colours.
    fill: (u8, usize, usize),
    /// Line kind and colour: left, right, top, bottom.
    lines: [(u8, usize); 4],
}

/// The look records of one workbook, gathered as the file is read. Colours are looked up at the end, because the palette can
/// come after the cells' styles.
#[derive(Default)]
pub(crate) struct Looks {
    fonts: Vec<Font>,
    pub(crate) formats: HashMap<i32, String>,
    xfs: Vec<Xf>,
    palette: Vec<u32>,
}

fn u16_at(b: &[u8], o: usize) -> u32 {
    u32::from(b.get(o).copied().unwrap_or(0)) | u32::from(b.get(o + 1).copied().unwrap_or(0)) << 8
}

fn u32_at(b: &[u8], o: usize) -> u32 {
    u16_at(b, o) | u16_at(b, o + 2) << 16
}

fn border_kind(line: u32) -> u8 {
    match line {
        0 => 0,
        1 => 1,
        2 => 2,
        3 | 8..=13 => 5,
        4 => 6,
        5 => 3,
        6 => 4,
        7 => 7,
        _ => 1,
    }
}

impl Looks {
    pub(crate) fn font(&mut self, b: &[u8], biff5: bool) {
        // The bold weight is 700; 400 is normal.
        let flags = u16_at(b, 2);
        let weight = if b.len() >= 8 { u16_at(b, 6) } else { 400 };
        // The name: its length, and in newer files a mark for letters of two bytes.
        let n = usize::from(b.get(14).copied().unwrap_or(0));
        let name: String = if biff5 {
            b.get(15..).unwrap_or(&[]).iter().take(n).map(|c| crate::office_logic::cp1252(*c)).collect()
        } else if b.get(15).is_some_and(|f| f & 1 != 0) {
            char::decode_utf16(b.get(16..).unwrap_or(&[]).chunks_exact(2).take(n).map(|c| u16::from_le_bytes([c[0], c[1]]))).filter_map(Result::ok).collect()
        } else {
            b.get(16..).unwrap_or(&[]).iter().take(n).map(|c| char::from(*c)).collect()
        };
        self.fonts.push(Font {
            name: name.chars().filter(|c| !c.is_control()).collect(),
            more: More {
                strike: flags & 8 != 0,
                raised: match u16_at(b, 8) {
                    1 => 1,
                    2 => -1,
                    _ => 0,
                },
                double_underline: b.get(10).is_some_and(|u| matches!(u, 0x02 | 0x22)),
                ..Default::default()
            },
            bold: weight >= 600 || flags & 1 != 0,
            italic: flags & 2 != 0,
            underline: flags & 4 != 0 || b.get(10).is_some_and(|u| *u != 0),
            color: u16_at(b, 4) as usize,
            size: (u16_at(b, 0) / 10).clamp(0, 818) as u16,
        });
    }

    pub(crate) fn palette(&mut self, b: &[u8]) {
        let n = u16_at(b, 0) as usize;
        self.palette = b.get(2..).unwrap_or(&[]).chunks_exact(4).take(n.min(56)).map(|c| u32::from(c[0]) << 16 | u32::from(c[1]) << 8 | u32::from(c[2])).collect();
    }

    pub(crate) fn xf(&mut self, b: &[u8], biff5: bool) {
        let kind = u16_at(b, 4);
        let align = b.get(6).copied().unwrap_or(0);
        let mut fmt = CellFmt {
            align: match align & 7 {
                1 => 1,
                2 | 6 => 2,
                3 => 3,
                _ => 0,
            },
            wrap: align & 8 != 0,
            valign: match align >> 4 & 7 {
                0 => 1,
                1 => 2,
                _ => 0,
            },
            unlocked: kind & 1 == 0,
            ..CellFmt::default()
        };
        let n = |v: u32| v as usize;
        let (fill, lines) = if biff5 {
            fmt.rotation = match b.get(7).copied().unwrap_or(0) & 3 {
                1 => 255,
                2 => 90,
                3 => -90,
                _ => 0,
            };
            let (a, c) = (u32_at(b, 8), u32_at(b, 12));
            (
                ((a >> 16 & 0x3F) as u8, n(a & 0x7F), n(a >> 7 & 0x7F)),
                [
                    (border_kind(c >> 3 & 7), n(c >> 16 & 0x7F)),
                    (border_kind(c >> 6 & 7), n(c >> 23 & 0x7F)),
                    (border_kind(c & 7), n(c >> 9 & 0x7F)),
                    (border_kind(a >> 22 & 7), n(a >> 25 & 0x7F)),
                ],
            )
        } else {
            fmt.rotation = match i16::from(b.get(7).copied().unwrap_or(0)) {
                255 => 255,
                v @ 0..=90 => v,
                v @ 91..=180 => 90 - v,
                _ => 0,
            };
            fmt.shrink = b.get(8).copied().unwrap_or(0) & 0x10 != 0;
            let (a, c, d) = (u32_at(b, 10), u32_at(b, 14), u16_at(b, 18));
            (
                ((c >> 26 & 0x3F) as u8, n(d & 0x7F), n(d >> 7 & 0x7F)),
                [
                    (border_kind(a & 15), n(a >> 16 & 0x7F)),
                    (border_kind(a >> 4 & 15), n(a >> 23 & 0x7F)),
                    (border_kind(a >> 8 & 15), n(c & 0x7F)),
                    (border_kind(a >> 12 & 15), n(c >> 7 & 0x7F)),
                ],
            )
        };
        let mut more = More {
            horizontal: match align & 7 {
                4 => Some("fill"),
                5 => Some("justify"),
                6 => Some("centerContinuous"),
                7 => Some("distributed"),
                _ => None,
            },
            indent: if biff5 { 0 } else { u32::from(b.get(8).copied().unwrap_or(0) & 15) },
            ..Default::default()
        };
        if !biff5 {
            let (a, c) = (u32_at(b, 10), u32_at(b, 14));
            let style = border_kind(c >> 21 & 15);
            if a >> 30 != 0 && style != 0 {
                more.diagonal = Some((a >> 30 & 1 != 0, a >> 31 != 0, Border { style, color: c >> 14 & 0x7F }));
            }
        }
        self.xfs.push(Xf { more, font: n(u16_at(b, 0)), format: u16_at(b, 2) as i32, fmt, fill, lines });
    }

    /// The font with this number, for text in shapes.
    pub(crate) fn text_font(&self, i: usize) -> crate::sheet_extra::TextLook {
        let f = self.fonts.get(if i > 4 { i - 1 } else { i }).cloned().unwrap_or(Font { size: 20, ..Default::default() });
        let color = if f.color >= 64 { 0 } else { self.color(f.color) };
        crate::sheet_extra::TextLook { font: Some(f.name).filter(|n| !n.is_empty()), size: f.size, bold: f.bold, italic: f.italic, underline: f.underline, strike: f.more.strike, raised: f.more.raised, color }
    }

    pub(crate) fn color(&self, i: usize) -> u32 {
        i.checked_sub(8).and_then(|k| self.palette.get(k)).map_or_else(|| indexed(i), |c| c | 0xFF00_0000)
    }

    /// Every cell style: the look, and the format code when it is a custom one.
    /// And the look of a cell without a format.
    pub(crate) fn resolve(&self) -> (Vec<(CellFmt, Option<String>)>, u32) {
        // Font number 4 does not exist in these files: number 5 is the fifth record.
        let font = |i: usize| self.fonts.get(if i > 4 { i - 1 } else { i }).cloned().unwrap_or_default();
        let normal = font(self.xfs.first().map_or(0, |x| x.font));
        let base = if normal.name.is_empty() { 0 } else { crate::cell_look::usual(&normal.name, normal.size) };
        let all = self
            .xfs
            .iter()
            .map(|x| {
                let f = font(x.font);
                let (num, custom) = crate::xlsx::num_code(x.format, self.formats.get(&x.format).map(String::as_str));
                let mut fmt = CellFmt { num, bold: f.bold, italic: f.italic, underline: f.underline, ..x.fmt };
                if f.color != normal.color {
                    fmt.color = self.color(f.color);
                }
                if f.size != normal.size {
                    fmt.size = f.size;
                }
                fmt.fill = blend(x.fill.0, self.color(x.fill.1), self.color(x.fill.2));
                for (side, (kind, color)) in fmt.border.iter_mut().zip(x.lines) {
                    if kind != 0 {
                        let color = self.color(color);
                        // Black is the automatic colour of a line.
                        *side = Border { style: kind, color: if color == 0xFF00_0000 { 0 } else { color } };
                    }
                }
                let mut more = More { horizontal: x.more.horizontal, indent: x.more.indent, ..f.more.clone() };
                more.diagonal = x.more.diagonal.map(|(d, u, b)| (d, u, Border { color: self.color(b.color as usize), ..b }));
                more.font = Some(f.name).filter(|n| !n.is_empty() && *n != normal.name);
                let fmt = crate::cell_look::with(fmt, &custom, &more, base);
                (fmt, custom)
            })
            .collect();
        (all, base)
    }
}
