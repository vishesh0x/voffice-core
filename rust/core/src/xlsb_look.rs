//! The looks of cells in a binary Excel file (.xlsb): fonts, fills, borders, number formats and styles, as the XML of an .xlsx file.

use std::fmt::Write as _;

use crate::xlsb::{Rec, attr, color};
use crate::xml::esc;

#[derive(Default)]
pub(crate) struct Looks {
    /// The part "styles.xml".
    pub xml: String,
    /// Each font as the parts of <rPr>, for texts with more than one format.
    pub runs: Vec<String>,
}

fn color_tag(tag: &str, c: Option<String>) -> String {
    c.map(|c| format!("<{tag}{c}/>")).unwrap_or_default()
}

fn underline(n: u16) -> &'static str {
    match n {
        1 => "<u/>",
        2 => "<u val=\"double\"/>",
        0x21 => "<u val=\"singleAccounting\"/>",
        0x22 => "<u val=\"doubleAccounting\"/>",
        _ => "",
    }
}

fn raised(n: u16) -> &'static str {
    match n {
        1 => "<vertAlign val=\"superscript\"/>",
        2 => "<vertAlign val=\"subscript\"/>",
        _ => "",
    }
}

fn scheme(n: u8) -> &'static str {
    match n {
        1 => "<scheme val=\"major\"/>",
        2 => "<scheme val=\"minor\"/>",
        _ => "",
    }
}

/// A font: its parts, and its name.
fn font(r: &mut Rec) -> (String, String) {
    let (size, how, weight, place, line, family, set) = (r.u16(), r.u16(), r.u16(), r.u16(), r.u8(), r.u8(), r.u8());
    r.u8();
    let c = color(r);
    let sch = r.u8();
    let name = r.text();
    let mut out = String::new();
    if weight >= 600 {
        out += "<b/>";
    }
    for (bit, k) in [(1, "i"), (3, "strike"), (6, "condense"), (7, "extend"), (4, "outline"), (5, "shadow")] {
        if how >> bit & 1 != 0 {
            let _ = write!(out, "<{k}/>");
        }
    }
    out += underline(line.into());
    out += raised(place);
    let _ = write!(out, "<sz val=\"{}\"/>", f64::from(size) / 20.0);
    out += &color_tag("color", c);
    if family != 0 {
        let _ = write!(out, "<family val=\"{family}\"/>");
    }
    if set != 0 {
        let _ = write!(out, "<charset val=\"{set}\"/>");
    }
    out += scheme(sch);
    (out, name)
}

const PATTERNS: [&str; 19] = [
    "none", "solid", "mediumGray", "darkGray", "lightGray", "darkHorizontal", "darkVertical", "darkDown", "darkUp", "darkGrid", "darkTrellis", "lightHorizontal", "lightVertical", "lightDown", "lightUp", "lightGrid",
    "lightTrellis", "gray125", "gray0625",
];

fn gradient(r: &mut Rec) -> String {
    let (path, angle) = (r.u32(), r.f64());
    let mut out = String::from("<gradientFill");
    if path == 1 {
        attr(&mut out, "type", "path");
    }
    attr(&mut out, "degree", angle);
    for k in ["left", "right", "top", "bottom"] {
        attr(&mut out, k, r.f64());
    }
    out + ">"
}

fn stop(r: &mut Rec) -> String {
    let c = color(r);
    format!("<stop position=\"{}\">{}</stop>", r.f64(), color_tag("color", c))
}

fn fill(r: &mut Rec) -> String {
    let kind = r.u32();
    let (front, back) = (color(r), color(r));
    let inner = if kind == 40 {
        let mut g = gradient(r);
        let n = r.u32();
        for _ in 0..n.min(256) {
            if r.is_empty() {
                break;
            }
            g += &stop(r);
        }
        g + "</gradientFill>"
    } else {
        format!("<patternFill patternType=\"{}\">{}{}</patternFill>", PATTERNS.get(kind as usize).unwrap_or(&"none"), color_tag("fgColor", front), color_tag("bgColor", back))
    };
    format!("<fill>{inner}</fill>")
}

const LINES: [&str; 14] = ["none", "thin", "medium", "dashed", "dotted", "thick", "double", "hair", "mediumDashed", "dashDot", "mediumDashDot", "dashDotDot", "mediumDashDotDot", "slantDashDot"];

fn side(tag: &str, kind: u16, c: Option<String>) -> String {
    match LINES.get(usize::from(kind)).filter(|_| kind != 0) {
        Some(k) => format!("<{tag} style=\"{k}\">{}</{tag}>", color_tag("color", c)),
        None => format!("<{tag}/>"),
    }
}

fn border(r: &mut Rec) -> String {
    let how = r.u8();
    let mut one = |tag: &str| {
        let kind = r.u8();
        r.u8();
        side(tag, kind.into(), color(r))
    };
    let (top, bottom, left, right, across) = (one("top"), one("bottom"), one("left"), one("right"), one("diagonal"));
    let mut out = String::from("<border");
    if how & 1 != 0 {
        attr(&mut out, "diagonalDown", 1);
    }
    if how & 2 != 0 {
        attr(&mut out, "diagonalUp", 1);
    }
    format!("{out}>{left}{right}{top}{bottom}{across}</border>")
}

const ACROSS: [&str; 8] = ["general", "left", "center", "right", "fill", "justify", "centerContinuous", "distributed"];
const DOWN: [&str; 5] = ["top", "center", "bottom", "justify", "distributed"];

fn cell(r: &mut Rec) -> String {
    let (parent, num, font, fill, border, turn, indent, how, own) = (r.u16(), r.u16(), r.u16(), r.u16(), r.u16(), r.u8(), r.u8(), r.u16(), r.u16());
    let mut out = String::from("<xf");
    for (k, v) in [("numFmtId", num), ("fontId", font), ("fillId", fill), ("borderId", border)] {
        attr(&mut out, k, v);
    }
    if parent != u16::MAX {
        attr(&mut out, "xfId", parent);
    }
    for (bit, k) in [(14, "pivotButton"), (15, "quotePrefix")] {
        if how >> bit & 1 != 0 {
            attr(&mut out, k, 1);
        }
    }
    // In a style the marks say what it does not set.
    let own = if parent == u16::MAX { !own } else { own };
    for (bit, k) in [(0, "applyNumberFormat"), (1, "applyFont"), (2, "applyAlignment"), (3, "applyBorder"), (4, "applyFill"), (5, "applyProtection")] {
        if own >> bit & 1 != 0 {
            attr(&mut out, k, 1);
        }
    }
    let mut align = String::new();
    if how & 7 != 0 {
        attr(&mut align, "horizontal", ACROSS[usize::from(how & 7)]);
    }
    if let Some(d) = DOWN.get(usize::from(how >> 3 & 7)).filter(|d| **d != "bottom") {
        attr(&mut align, "vertical", d);
    }
    for (k, v) in [("textRotation", turn.into()), ("indent", indent.into()), ("wrapText", how >> 6 & 1), ("justifyLastLine", how >> 7 & 1), ("shrinkToFit", how >> 8 & 1), ("readingOrder", how >> 10 & 3)] {
        if v != 0 {
            attr(&mut align, k, v);
        }
    }
    out.push('>');
    if !align.is_empty() {
        let _ = write!(out, "<alignment{align}/>");
    }
    if how >> 12 & 3 != 1 {
        let _ = write!(out, "<protection locked=\"{}\" hidden=\"{}\"/>", how >> 12 & 1, how >> 13 & 1);
    }
    out + "</xf>"
}

/// The text of a number format that has only a number.
fn builtin(id: i32) -> String {
    let (code, text) = crate::xlsx::num_code(id, None);
    text.or_else(|| crate::numfmt::code_text(code).map(str::to_string)).unwrap_or_else(|| "General".into())
}

/// A look that rules and tables put over a cell: a list of parts, each with its number and size.
fn over(r: &mut Rec) -> String {
    r.u32();
    let n = r.u16();
    let (mut font, mut num, mut num_id, mut fill, mut grad, mut colors) = (String::new(), None, None, None, String::new(), [None, None]);
    let mut sides: [Option<String>; 7] = Default::default();
    let (mut align, mut lock, mut across) = (String::new(), String::new(), String::new());
    for _ in 0..n {
        let (kind, size) = (r.u16(), r.u16());
        if size < 4 {
            break;
        }
        let mut v = Rec::of(r.take(usize::from(size) - 4));
        match kind {
            0 => fill = Some(v.u8()),
            1 | 2 => colors[usize::from(kind) - 1] = color(&mut v),
            3 => grad = gradient(&mut v),
            4 => grad += &stop(&mut v),
            5 => font += &color_tag("color", color(&mut v)),
            6..=12 => {
                let c = color(&mut v);
                let tag = ["top", "bottom", "left", "right", "diagonal", "vertical", "horizontal"][usize::from(kind) - 6];
                sides[usize::from(kind) - 6] = Some(side(tag, v.u16(), c));
            }
            13 | 14 => {
                if v.u8() != 0 {
                    attr(&mut across, if kind == 13 { "diagonalUp" } else { "diagonalDown" }, 1);
                }
            }
            15 => attr(&mut align, "horizontal", ACROSS[usize::from(v.u8() & 7)]),
            16 => attr(&mut align, "vertical", DOWN[usize::from(v.u8()).min(4)]),
            17 => attr(&mut align, "wrapText", v.u8() & 1),
            18 => attr(&mut align, "justifyLastLine", v.u8() & 1),
            19 => attr(&mut align, "textRotation", v.u8()),
            20 | 21 => attr(&mut align, if kind == 20 { "indent" } else { "relativeIndent" }, v.u16()),
            22 => attr(&mut align, "readingOrder", v.u8() & 3),
            23 => attr(&mut align, "shrinkToFit", v.u8() & 1),
            24 => {
                let n = v.u16();
                let name = v.letters(n.into());
                let _ = write!(font, "<name val=\"{}\"/>", esc(&name));
            }
            25 => font += if v.u16() >= 600 { "<b/>" } else { "<b val=\"0\"/>" },
            26 => {
                let u = underline(v.u16());
                font += if u.is_empty() { "<u val=\"none\"/>" } else { u };
            }
            27 => font += raised(v.u16()),
            28..=33 => {
                let tag = ["i", "strike", "outline", "shadow", "condense", "extend"][usize::from(kind) - 28];
                let _ = write!(font, "<{tag} val=\"{}\"/>", v.u8().min(1));
            }
            34 => _ = write!(font, "<charset val=\"{}\"/>", v.u8()),
            35 => _ = write!(font, "<family val=\"{}\"/>", v.u8()),
            36 => _ = write!(font, "<sz val=\"{}\"/>", f64::from(v.u32()) / 20.0),
            37 => font += scheme(v.u8()),
            38 => {
                let n = v.u16();
                num = Some(v.letters(n.into()));
            }
            41 => num_id = Some(v.u16()),
            43 | 44 => attr(&mut lock, if kind == 43 { "locked" } else { "hidden" }, v.u8() & 1),
            _ => {}
        }
    }
    let mut out = String::from("<dxf>");
    if !font.is_empty() {
        let _ = write!(out, "<font>{font}</font>");
    }
    if num.is_some() || num_id.is_some() {
        let id = num_id.unwrap_or(0);
        let code = num.unwrap_or_else(|| builtin(id.into()));
        let _ = write!(out, "<numFmt numFmtId=\"{id}\" formatCode=\"{}\"/>", esc(&code));
    }
    if !grad.is_empty() {
        let _ = write!(out, "<fill>{grad}</gradientFill></fill>");
    } else if fill.is_some() || colors.iter().any(Option::is_some) {
        out += "<fill><patternFill";
        if let Some(p) = fill {
            attr(&mut out, "patternType", PATTERNS.get(usize::from(p)).unwrap_or(&"none"));
        }
        let [front, back] = colors;
        let _ = write!(out, ">{}{}</patternFill></fill>", color_tag("fgColor", front), color_tag("bgColor", back));
    }
    if !align.is_empty() {
        let _ = write!(out, "<alignment{align}/>");
    }
    if sides.iter().any(Option::is_some) {
        let _ = write!(out, "<border{across}>");
        for k in [2, 3, 0, 1, 4, 5, 6] {
            out += sides[k].as_deref().unwrap_or_default();
        }
        out += "</border>";
    }
    if !lock.is_empty() {
        let _ = write!(out, "<protection{lock}/>");
    }
    out + "</dxf>"
}

pub(crate) fn read<'a>(records: impl Iterator<Item = (u16, Rec<'a>)>) -> Looks {
    let mut runs = Vec::new();
    let mut out = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<styleSheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\">");
    // The groups and what follows them.
    let groups = [(615, "numFmts"), (611, "fonts"), (603, "fills"), (613, "borders"), (626, "cellStyleXfs"), (617, "cellXfs"), (619, "cellStyles"), (505, "dxfs"), (473, "colors"), (565, "indexedColors"), (569, "mruColors")];
    let mut skip = 0;
    for (op, mut r) in records {
        if let Some((_, tag)) = groups.iter().find(|g| g.0 == op) {
            let _ = write!(out, "<{tag}>");
            continue;
        }
        if let Some((_, tag)) = groups.iter().find(|g| g.0 + 1 == op) {
            let _ = write!(out, "</{tag}>");
            continue;
        }
        match op {
            35 => skip += 1,
            36 => skip = i32::max(0, skip - 1),
            _ if skip > 0 => {}
            44 => {
                let id = r.u16();
                let _ = write!(out, "<numFmt numFmtId=\"{id}\" formatCode=\"{}\"/>", esc(&r.text()));
            }
            43 => {
                let (f, name) = font(&mut r);
                let _ = write!(out, "<font>{f}<name val=\"{}\"/></font>", esc(&name));
                runs.push(format!("{f}<rFont val=\"{}\"/>", esc(&name)));
            }
            45 => out += &fill(&mut r),
            46 => out += &border(&mut r),
            47 => out += &cell(&mut r),
            48 => {
                let (look, how, kind, level) = (r.u32(), r.u16(), r.u8(), r.u8());
                out += "<cellStyle";
                attr(&mut out, "name", r.text());
                attr(&mut out, "xfId", look);
                if how & 1 != 0 {
                    attr(&mut out, "builtinId", kind);
                }
                if matches!(kind, 1 | 2) && how & 1 != 0 {
                    attr(&mut out, "iLevel", level);
                }
                if how & 2 != 0 {
                    attr(&mut out, "hidden", 1);
                }
                if how & 4 != 0 {
                    attr(&mut out, "customBuiltin", 1);
                }
                out += "/>";
            }
            507 => out += &over(&mut r),
            475 => {
                let (red, green, blue) = (r.u8(), r.u8(), r.u8());
                let _ = write!(out, "<rgbColor rgb=\"00{red:02X}{green:02X}{blue:02X}\"/>");
            }
            572 => out += &color_tag("color", color(&mut r)),
            _ => {}
        }
    }
    Looks { xml: out + "</styleSheet>", runs }
}
