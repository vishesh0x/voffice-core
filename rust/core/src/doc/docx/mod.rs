//! DOCX reader/writer: a port of the Kotlin `Docx` codec (`DocxPart2.kt`, read/write only) and `DocxLooks`
//! (`DocLook.kt`), onto the Rust document model in `super`.
//!
//! Parity notes where the Rust model differs from the Kotlin one:
//! - Pictures are kept as the file holds them. A picture whose header Rust cannot read (EMF, TIFF, damaged)
//!   is kept with empty `ext` and zero size for the platform to re-encode; when it is the only content of
//!   its paragraph a `stand_in` empty paragraph precedes it, which the caller keeps only when none of the
//!   pictures after it can be shown (the outcome the Kotlin reader produced by dropping the picture and
//!   keeping the empty paragraph). Several pictures in one paragraph each become a picture paragraph
//!   (Kotlin kept only the first).
//! - Table rows are grid-indexed: a cell covered by a merge holds "" at its grid position, so spans,
//!   shading, text direction and rich cells all key by grid (row, column). (The Kotlin reader indexed
//!   cells by their `w:tc` position while keying spans by grid column, which lost the text after a
//!   horizontally merged cell on save.)
//! - Custom styles round-trip: a `VofficeCustom_<id>` style in the file reads back as the model's
//!   `VofficeCustom:<name>` (from the style's `w:name`), and a standard-prefixed own style the writer
//!   made (`Heading1_P2`) reads back as `P2`, so write -> read is stable.
//! - Equations (`m:oMath`) keep their XML, which a save writes back, and show as plain text (fractions as `a/b`, scripts with `^`/`_`, roots with `√`);
//!   checkbox content controls read as ☐/☑. The Kotlin reader dropped equation text; checkbox glyphs it
//!   kept only as the literal run text Word writes.

use super::{object, endnotes, endnotes::NoteRef, lists, notes, rich_text, threads, runs, Bookmark, Comment, Control, Doc, DocError, Image, Look, Looks, PStyle, PageSetup, Para, Equation, RevBy, Run, SectionProps, Table, TextBox, Edge, HfArt, DocFont};
use crate::xml::{self, esc, Node};
use std::collections::{HashMap, HashSet};
use std::io::{Cursor, Read, Write};

const TEXT_WIDTH_EMU: f32 = 5_731_510.0; // A4 with 1" margins
const EMU_PER_PT: f32 = 12_700.0;
const CUSTOM_PREFIX: &str = "VofficeCustom:";
const CAPTION_ID: &str = "Caption";

fn on(n: Option<&Node>) -> bool {
    match n {
        None => false,
        Some(n) => match n.attr("w:val") {
            None => true,
            Some(v) => v != "0" && v != "false" && v != "none",
        },
    }
}

fn on_opt(n: Option<&Node>) -> Option<bool> {
    n.map(|n| match n.attr("w:val") {
        None => true,
        Some(v) => v != "0" && v != "false" && v != "none",
    })
}

/// The settings of `n` that the app does not know, as XML for the save.
fn rest(n: Option<&Node>, known: &[&str]) -> Option<std::sync::Arc<str>> {
    fn clean(n: &Node, depth: usize) -> Node {
        let mut m = Node { name: n.name.clone(), text: n.text.clone(), ..Default::default() };
        m.attrs.extend(n.attrs.iter().filter(|(k, _)| k.starts_with("w:")).cloned());
        if depth < 20 {
            m.children.extend(n.children.iter().filter(|c| c.name.starts_with("w:")).map(|c| clean(c, depth + 1)));
        }
        m
    }
    let mut xml = String::new();
    for c in &n?.children {
        if c.name.strip_prefix("w:").is_some_and(|n| !known.contains(&n)) {
            clean(c, 0).to_xml(&mut xml);
        }
    }
    (!xml.is_empty()).then(|| xml.into())
}

/// Settings that were kept, without some of them.
pub(crate) fn without(xml: &str, names: &[&str]) -> Option<std::sync::Arc<str>> {
    let n = xml::parse(format!("<x xmlns:w=\"w\">{xml}</x>").as_bytes()).ok()?;
    rest(Some(&n), names)
}

/// Puts settings in the order that Word wants, which is that of `order`.
fn in_order(xml: String, order: &[&str]) -> String {
    let Ok(mut n) = xml::parse(format!("<x xmlns:w=\"w\" xmlns:r=\"r\">{xml}</x>").as_bytes()) else { return xml };
    n.children.sort_by_key(|c| order.iter().position(|o| c.name.strip_prefix("w:") == Some(o)).unwrap_or(order.len()));
    let mut out = String::new();
    n.children.iter().for_each(|c| c.to_xml(&mut out));
    out
}

const PPR: [&str; 38] = [
    "pStyle", "keepNext", "keepLines", "pageBreakBefore", "framePr", "widowControl", "numPr", "suppressLineNumbers", "pBdr", "shd", "tabs", "suppressAutoHyphens", "kinsoku", "wordWrap", "overflowPunct", "topLinePunct",
    "autoSpaceDE", "autoSpaceDN", "bidi", "adjustRightInd", "snapToGrid", "spacing", "ind", "contextualSpacing", "mirrorIndents", "suppressOverlap", "jc", "textDirection", "textAlignment", "textboxTightWrap", "outlineLvl",
    "divId", "cnfStyle", "rPr", "sectPr", "pPrChange", "ins", "del",
];
const SECT: [&str; 21] = [
    "headerReference", "footerReference", "footnotePr", "endnotePr", "type", "pgSz", "pgMar", "paperSrc", "pgBorders", "lnNumType", "pgNumType", "cols", "formProt", "vAlign", "noEndnote", "titlePg", "textDirection", "bidi",
    "rtlGutter", "docGrid", "printerSettings",
];
const TBLPR: [&str; 17] = [
    "tblStyle", "tblpPr", "tblOverlap", "bidiVisual", "tblStyleRowBandSize", "tblStyleColBandSize", "tblW", "jc", "tblCellSpacing", "tblInd", "tblBorders", "shd", "tblLayout", "tblCellMar", "tblLook", "tblCaption", "tblDescription",
];
const TCPR: [&str; 13] = ["cnfStyle", "tcW", "gridSpan", "hMerge", "vMerge", "tcBorders", "shd", "noWrap", "tcMar", "textDirection", "tcFitText", "vAlign", "hideMark"];

fn f32_of(s: Option<&str>) -> Option<f32> {
    s.and_then(|v| v.parse::<f32>().ok()).filter(|v| v.is_finite())
}

fn i32_of(s: Option<&str>) -> Option<i32> {
    s.and_then(|v| v.parse::<i32>().ok())
}

/// A 6-digit hex colour as ARGB, or 0.
fn hex_color(s: &str) -> i32 {
    if s.len() == 6 && s != "auto" {
        i64::from_str_radix(s, 16).map(|v| (0xFF00_0000i64 | v) as i32).unwrap_or(0)
    } else {
        0
    }
}

fn hex(c: i32) -> String {
    format!("{:06X}", c & 0xFF_FFFF)
}

/// Kotlin `String.trim()` (Unicode whitespace plus U+001C..U+001F).
fn trim(s: &str) -> &str {
    super::kt::trim(s)
}

fn round(v: f32) -> i32 {
    super::kt::round(v)
}

/// An equation as plain text.
pub(crate) fn math_text(n: &crate::xml::Node) -> String {
    read::omml_text(n)
}

mod codes;
mod controls;
mod drawing;
mod fonts;
mod looks;
mod made;
pub(crate) mod objects;
mod place_xml;
mod places;
mod read;
pub(crate) mod splice;
mod units;
mod write;
#[cfg(test)]
mod tests;

use codes::*;
use drawing::*;
use fonts::*;
use looks::*;
use objects::*;
use place_xml::*;
use places::*;
use read::*;
use write::*;
pub(crate) use write::{bullet_mark, image_aspect, now_iso};

pub use read::{read, read_whole};
pub use write::write;
pub(crate) use codes::words;
