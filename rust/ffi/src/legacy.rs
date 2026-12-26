//! Legacy binary Office readers across the boundary (.doc / .xls / .ppt, read-only): the Kotlin `Cfb`, `Legacy`
//! and `PptRead` delegate here. Documents and sheets reuse the records / engines the other codecs return; a .ppt
//! deck is the plain shape records below (the fields the legacy reader fills), copied into the app's deck model.

use crate::doc::{doc_out_kept, DocData};
use crate::{CoreError, SheetEngine};
use documents_core::legacy;
use std::sync::{Arc, Mutex};

fn err(message: String) -> CoreError {
    CoreError::new(message)
}

/// An opened OLE2 / Compound File: streams by name (the Kotlin `Cfb`).
#[derive(uniffi::Object)]
pub struct LegacyCfb {
    inner: Mutex<legacy::Cfb>,
}

#[uniffi::export]
impl LegacyCfb {
    #[uniffi::constructor]
    pub fn new(data: Vec<u8>) -> Result<Arc<Self>, CoreError> {
        Ok(Arc::new(LegacyCfb { inner: Mutex::new(legacy::Cfb::new(data).map_err(err)?) }))
    }

    /// The stream called `name` (without case), or null when the file has no such stream.
    pub fn open(&self, name: String) -> Option<Vec<u8>> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner()).open(&name)
    }
}

/// Reads a Word 97-2003 document (.doc / .wps).
#[uniffi::export]
pub fn read_legacy_doc(data: Vec<u8>) -> Result<DocData, CoreError> {
    legacy::read_doc(&data).map(doc_out_kept).map_err(err)
}

/// Reads an Excel 97-2003 workbook (.xls) into one engine per sheet.
#[uniffi::export]
pub fn read_legacy_xls(data: Vec<u8>) -> Result<Vec<Arc<SheetEngine>>, CoreError> {
    let sheets = legacy::read_xls(&data).map_err(err)?;
    Ok(sheets.into_iter().map(|s| Arc::new(SheetEngine { inner: Mutex::new(s) })).collect())
}

/// BIFF8 formula tokens at `start` (length `cce`) as formula text, or null for anything unsupported.
#[uniffi::export]
pub fn decode_xls_formula(data: Vec<u8>, start: i32, cce: i32) -> Option<String> {
    legacy::decode_xls_formula(&data, start, cce)
}

/// A .xls format id (and its custom code) as a cell number-format code.
#[uniffi::export]
pub fn xls_num_code(id: i32, code: Option<String>) -> i32 {
    legacy::xls_num_code(id, code.as_deref())
}

/// One slide of the .ppt outline reader.
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct LegacyOutlineSlide {
    pub title: String,
    pub body: String,
}

/// Reads a PowerPoint 97-2003 presentation (.ppt) as an outline of titles and bodies.
#[uniffi::export]
pub fn read_legacy_ppt_outline(data: Vec<u8>) -> Result<Vec<LegacyOutlineSlide>, CoreError> {
    let slides = legacy::read_ppt_outline(&data).map_err(err)?;
    Ok(slides.into_iter().map(|s| LegacyOutlineSlide { title: s.title, body: s.body }).collect())
}

#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct LegacyPicture {
    pub bytes: Vec<u8>,
    pub width: i32,
    pub height: i32,
}

#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct LegacyLine {
    pub text: String,
    pub size_pt: f32,
    pub bold: bool,
    pub bullet: bool,
    pub color: Option<i32>,
    pub italic: bool,
    pub align: i32,
    pub level: i32,
    pub bullet_char: String,
    pub underline: bool,
    pub font: Option<String>,
    pub spacing: f32,
}

#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct LegacyShape {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub lines: Vec<LegacyLine>,
    pub fill: Option<i32>,
    pub image: Option<LegacyPicture>,
    pub geom: String,
    pub anchor: i32,
    pub line: Option<i32>,
    pub rotation: f32,
    /// The click on which it appears when presenting; 0 = shown from the start.
    pub build: i32,
    /// How it comes in on its click (the Kotlin `Effects` ids).
    pub effect: i32,
}

#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct LegacySlide {
    pub shapes: Vec<LegacyShape>,
    pub bg: Option<i32>,
    pub notes: String,
    pub transition: i32,
    pub hidden: bool,
}

/// A whole .ppt deck (slide size in points) and the number of pictures that could not be drawn (metafiles).
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct LegacyDeck {
    pub slides: Vec<LegacySlide>,
    pub w_pt: f32,
    pub h_pt: f32,
    pub undrawable: i32,
}

/// Reads a PowerPoint 97-2003 presentation (.ppt / .pps / .pot) as real slides.
#[uniffi::export]
pub fn read_legacy_ppt(data: Vec<u8>) -> Result<LegacyDeck, CoreError> {
    let (deck, undrawable) = legacy::read_ppt(&data).map_err(err)?;
    Ok(LegacyDeck {
        slides: deck
            .slides
            .into_iter()
            .map(|s| LegacySlide {
                shapes: s
                    .shapes
                    .into_iter()
                    .map(|sh| LegacyShape {
                        x: sh.x,
                        y: sh.y,
                        w: sh.w,
                        h: sh.h,
                        lines: sh
                            .lines
                            .into_iter()
                            .map(|l| LegacyLine {
                                text: l.text,
                                size_pt: l.size_pt,
                                bold: l.bold,
                                bullet: l.bullet,
                                color: l.color,
                                italic: l.italic,
                                align: l.align,
                                level: l.level,
                                bullet_char: l.bullet_char,
                                underline: l.underline,
                                font: l.font,
                                spacing: l.spacing,
                            })
                            .collect(),
                        fill: sh.fill,
                        image: sh.image.map(|p| LegacyPicture { bytes: p.bytes, width: p.width, height: p.height }),
                        geom: sh.geom,
                        anchor: sh.anchor,
                        line: sh.line,
                        rotation: sh.rotation,
                        build: sh.build,
                        effect: sh.effect,
                    })
                    .collect(),
                bg: s.bg,
                notes: s.notes,
                transition: s.transition,
                hidden: s.hidden,
            })
            .collect(),
        w_pt: deck.w_pt,
        h_pt: deck.h_pt,
        undrawable,
    })
}
