//! Scanner editing and export: thin wrappers over `documents_core::imaging::edit` and `documents_core::scan_export`.

use crate::{check_rgba, invalid, CoreError, OcrLineRec, ScanPdfBuilder};
use documents_core as core;
use core::imaging::{EditParams, Rgba, ScanFilter};
use core::pdf::{OcrLine, ScanPageSize};

/// The look of a scanned page.
#[derive(uniffi::Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScanLook {
    Original,
    AutoEnhance,
    MagicColor,
    CleanPaper,
    Gray,
    BlackWhite,
    Whiteboard,
    Lighten,
}

impl From<ScanLook> for ScanFilter {
    fn from(l: ScanLook) -> Self {
        match l {
            ScanLook::Original => ScanFilter::Original,
            ScanLook::AutoEnhance => ScanFilter::AutoEnhance,
            ScanLook::MagicColor => ScanFilter::MagicColor,
            ScanLook::CleanPaper => ScanFilter::CleanPaper,
            ScanLook::Gray => ScanFilter::Gray,
            ScanLook::BlackWhite => ScanFilter::BlackWhite,
            ScanLook::Whiteboard => ScanFilter::Whiteboard,
            ScanLook::Lighten => ScanFilter::Lighten,
        }
    }
}

/// All edits of one scanned page. `corners` are TL, TR, BR, BL as x0, y0, x1, y1, ... (0..1) in the turned picture.
#[derive(uniffi::Record, Clone, Debug)]
pub struct ScanEdit {
    pub rotation: i32,
    pub corners: Vec<f32>,
    pub deskew: bool,
    pub remove_shadows: bool,
    pub remove_glare: bool,
    pub look: ScanLook,
    pub brightness: f32,
    pub contrast: f32,
    pub sharpness: f32,
    pub max_side: u32,
}

/// An RGBA picture.
#[derive(uniffi::Record, Clone, Debug)]
pub struct ScanImage {
    pub rgba: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

fn params(e: &ScanEdit) -> Result<EditParams, CoreError> {
    if e.corners.len() != 8 || e.corners.iter().any(|v| !v.is_finite()) {
        return Err(invalid("corners need 8 numbers".into()));
    }
    let c = |i: usize| (e.corners[i * 2].clamp(0.0, 1.0), e.corners[i * 2 + 1].clamp(0.0, 1.0));
    let f = |v: f32, lo: f32, hi: f32| if v.is_finite() { v.clamp(lo, hi) } else { 0.0 };
    Ok(EditParams {
        rotation: e.rotation,
        corners: [c(0), c(1), c(2), c(3)],
        deskew: e.deskew,
        remove_shadows: e.remove_shadows,
        remove_glare: e.remove_glare,
        filter: e.look.into(),
        brightness: f(e.brightness, -1.0, 1.0),
        contrast: f(e.contrast, -1.0, 1.0),
        sharpness: f(e.sharpness, 0.0, 1.0),
        max_side: e.max_side as usize,
    })
}

/// Turns, crops (perspective), straightens and filters one scanned page.
#[uniffi::export]
pub fn scan_edit(rgba: Vec<u8>, width: u32, height: u32, edit: ScanEdit) -> Result<ScanImage, CoreError> {
    let (w, h) = check_rgba(&rgba, width, height)?;
    let p = params(&edit)?;
    let mut data = rgba;
    data.truncate(w * h * 4);
    let out = core::imaging::process(&Rgba::from_vec(w, h, data), &p);
    Ok(ScanImage { width: out.w as u32, height: out.h as u32, rgba: out.data })
}

/// The angle (degrees, clockwise) that levels the text lines of a page; 0 when there is no clear text.
#[uniffi::export]
pub fn scan_deskew_angle(rgba: Vec<u8>, width: u32, height: u32) -> Result<f32, CoreError> {
    let (w, h) = check_rgba(&rgba, width, height)?;
    let mut data = rgba;
    data.truncate(w * h * 4);
    Ok(core::imaging::deskew_angle(&Rgba::from_vec(w, h, data)))
}

/// Sheet size of a scan PDF page.
#[derive(uniffi::Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScanSheet {
    Fit,
    A4,
    Letter,
    Legal,
    A5,
}

impl From<ScanSheet> for ScanPageSize {
    fn from(s: ScanSheet) -> Self {
        match s {
            ScanSheet::Fit => ScanPageSize::Fit,
            ScanSheet::A4 => ScanPageSize::A4,
            ScanSheet::Letter => ScanPageSize::Letter,
            ScanSheet::Legal => ScanPageSize::Legal,
            ScanSheet::A5 => ScanPageSize::A5,
        }
    }
}

/// Pixels (width, height) a page picture needs to fill `sheet` at `dpi`; `aspect` is the picture's width / height.
#[uniffi::export]
pub fn scan_target_pixels(sheet: ScanSheet, dpi: u32, aspect: f32) -> Vec<u32> {
    let (w, h) = core::pdf::scan_target_pixels(sheet.into(), dpi, aspect);
    vec![w, h]
}

fn lines(v: Vec<OcrLineRec>) -> Vec<OcrLine> {
    v.into_iter().map(|l| OcrLine { text: l.text, l: l.l, t: l.t, r: l.r, b: l.b }).collect()
}

fn pages(v: Vec<Vec<OcrLineRec>>) -> Vec<Vec<OcrLine>> {
    v.into_iter().map(lines).collect()
}

/// The text of scanned pages in reading order, paragraphs apart by a blank line.
#[uniffi::export]
pub fn scan_plain_text(pages_lines: Vec<Vec<OcrLineRec>>) -> String {
    core::scan_export::plain_text(&pages(pages_lines))
}

/// The text of scanned pages as a Word document (.docx bytes).
#[uniffi::export]
pub fn scan_docx(pages_lines: Vec<Vec<OcrLineRec>>) -> Result<Vec<u8>, CoreError> {
    core::scan_export::docx(&pages(pages_lines)).map_err(invalid)
}

/// The tables of scanned pages as a workbook (.xlsx bytes), a sheet per page.
#[uniffi::export]
pub fn scan_table_xlsx(pages_lines: Vec<Vec<OcrLineRec>>) -> Result<Vec<u8>, CoreError> {
    core::scan_export::table_xlsx(&pages(pages_lines)).map_err(invalid)
}

/// Receipts (items, tax, total) as a workbook (.xlsx bytes).
#[uniffi::export]
pub fn scan_receipt_xlsx(pages_lines: Vec<Vec<OcrLineRec>>) -> Result<Vec<u8>, CoreError> {
    core::scan_export::receipt_xlsx(&pages(pages_lines)).map_err(invalid)
}

/// One cell of a detected table grid, in page pixels.
#[derive(uniffi::Record, Clone, Debug)]
pub struct ScanTableCell {
    pub l: i32,
    pub t: i32,
    pub r: i32,
    pub b: i32,
}

/// The ruling lines of a table detected on a page: sorted x of the vertical rules, y of the horizontal rules,
/// the cells between them in row-major order (empty when the ruling is partial or absent), how grid-like the
/// result is (0..1), and the tilt of the rules in degrees.
#[derive(uniffi::Record, Clone, Debug)]
pub struct ScanTableGrid {
    pub xs: Vec<i32>,
    pub ys: Vec<i32>,
    pub cells: Vec<ScanTableCell>,
    pub confidence: f32,
    pub angle_deg: f32,
}

/// Detects the ruling lines of a ruled table on one page picture. A borderless page gives empty xs/ys/cells.
#[uniffi::export]
pub fn scan_table_grid(rgba: Vec<u8>, width: u32, height: u32) -> Result<ScanTableGrid, CoreError> {
    let (w, h) = check_rgba(&rgba, width, height)?;
    let grid = core::imaging::detect_table_grid_rgba(&rgba[..w * h * 4], w, h);
    Ok(ScanTableGrid {
        xs: grid.xs,
        ys: grid.ys,
        cells: grid.cells.iter().map(|c| ScanTableCell { l: c.l, t: c.t, r: c.r, b: c.b }).collect(),
        confidence: grid.confidence,
        angle_deg: grid.angle_deg,
    })
}

/// The lines of one page as a grid of cells (rows of cell text, empty cells kept), using the ruling lines
/// detected on the page picture; falls back to column guessing from the line boxes when there is no usable
/// ruling, as a borderless receipt has none.
#[uniffi::export]
pub fn scan_table_from_image(lines_: Vec<OcrLineRec>, rgba: Vec<u8>, width: u32, height: u32) -> Result<Vec<Vec<String>>, CoreError> {
    let (w, h) = check_rgba(&rgba, width, height)?;
    Ok(core::scan_export::table_with_image(&lines(lines_), &rgba[..w * h * 4], w, h))
}

/// One scanned page for table export: its OCR lines and its picture (RGBA).
#[derive(uniffi::Record, Clone, Debug)]
pub struct ScanPageImage {
    pub lines: Vec<OcrLineRec>,
    pub rgba: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

/// The tables of scanned pages as a workbook, assigning lines to cells by the ruling lines detected on each
/// page picture (column guessing when a page has no usable ruling).
#[uniffi::export]
pub fn scan_table_xlsx_from_image(pages: Vec<ScanPageImage>) -> Result<Vec<u8>, CoreError> {
    let mut rows = Vec::new();
    for page in pages {
        let ls = lines(page.lines);
        if page.width == 0 || page.height == 0 {
            rows.push(core::scan_export::table(&ls));
        } else {
            let (w, h) = check_rgba(&page.rgba, page.width, page.height)?;
            rows.push(core::scan_export::table_with_image(&ls, &page.rgba[..w * h * 4], w, h));
        }
    }
    core::scan_export::table_xlsx_rows(&rows).map_err(invalid)
}

#[uniffi::export]
impl ScanPdfBuilder {
    /// Adds a page on a sheet of `sheet` size (Fit: the picture's own size at `dpi`; 0 = 595 pt wide).
    pub fn add_jpeg_page_sized(&self, jpeg: Vec<u8>, sheet: ScanSheet, dpi: u32, lines_: Vec<OcrLineRec>) -> Result<(), CoreError> {
        let ls = lines(lines_);
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        g.as_mut().ok_or_else(|| invalid("the document was already finished".into()))?.add_jpeg_page_sized(&jpeg, sheet.into(), dpi, &ls).map_err(invalid)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn edit() -> ScanEdit {
        ScanEdit {
            rotation: 90,
            corners: vec![0.0, 0.0, 1.0, 0.0, 1.0, 1.0, 0.0, 1.0],
            deskew: false,
            remove_shadows: false,
            remove_glare: false,
            look: ScanLook::Gray,
            brightness: 0.0,
            contrast: 0.0,
            sharpness: 0.0,
            max_side: 0,
        }
    }

    #[test]
    fn edit_turns_and_filters() {
        let rgba: Vec<u8> = (0..6 * 4 * 4).map(|i| if i % 4 == 3 { 255 } else { (i * 7 % 256) as u8 }).collect();
        let out = scan_edit(rgba, 6, 4, edit()).unwrap();
        assert_eq!((out.width, out.height), (4, 6));
        assert!(out.rgba.chunks_exact(4).all(|p| p[0] == p[1] && p[1] == p[2] && p[3] == 255));
        let bad = ScanEdit { corners: vec![0.0; 3], ..edit() };
        assert!(scan_edit(vec![0; 16], 2, 2, bad).is_err());
        assert!(scan_edit(vec![0; 3], 2, 2, edit()).is_err());
    }

    #[test]
    fn exports_and_sizes() {
        let l = |t: &str, y: i32| OcrLineRec { text: t.into(), l: 10, t: y, r: 200, b: y + 20 };
        let pages = vec![vec![l("Hello world", 10), l("Second line", 40)]];
        assert!(scan_plain_text(pages.clone()).contains("Hello world"));
        assert!(scan_docx(pages.clone()).unwrap().starts_with(b"PK"));
        assert!(scan_table_xlsx(pages.clone()).unwrap().starts_with(b"PK"));
        assert!(scan_receipt_xlsx(pages).unwrap().starts_with(b"PK"));
        assert_eq!(scan_target_pixels(ScanSheet::A4, 100, 0.7).len(), 2);
    }

    #[test]
    fn table_grid_from_pixels() {
        // A ruled 2x2 table on a white page; OCR lines inside its cells.
        let (w, h) = (800usize, 500usize);
        let mut rgba = vec![255u8; w * h * 4];
        for &y in &[100usize, 220, 340] {
            for x in 100..=700 {
                for dy in 0..2 {
                    rgba[((y + dy) * w + x) * 4..((y + dy) * w + x) * 4 + 3].fill(20);
                }
            }
        }
        for &x in &[100usize, 400, 700] {
            for y in 100..=340 {
                for dx in 0..2 {
                    rgba[(y * w + x + dx) * 4..(y * w + x + dx) * 4 + 3].fill(20);
                }
            }
        }
        let grid = scan_table_grid(rgba.clone(), w as u32, h as u32).unwrap();
        assert_eq!(grid.xs.len(), 3);
        assert_eq!(grid.ys.len(), 3);
        assert_eq!(grid.cells.len(), 4);
        assert!(grid.confidence > 0.55);
        let l = |t: &str, x: i32, y: i32| OcrLineRec { text: t.into(), l: x, t: y, r: x + 80, b: y + 25 };
        let cells = scan_table_from_image(vec![l("Name", 130, 140), l("Price", 430, 140), l("Apple", 130, 260)], rgba, w as u32, h as u32).unwrap();
        assert_eq!(cells, vec![vec!["Name".to_string(), "Price".into()], vec!["Apple".into(), "".into()]]);
        // A blank page has no grid, and a mismatched buffer is an error.
        let blank = scan_table_grid(vec![255; 40 * 40 * 4], 40, 40).unwrap();
        assert!(blank.xs.is_empty() && blank.ys.is_empty() && blank.cells.is_empty());
        assert!(scan_table_grid(vec![0; 3], 2, 2).is_err());
        assert!(scan_table_from_image(vec![], vec![0; 3], 2, 2).is_err());
    }
}

/// The magnified view of the crop screen, in the pixels of the shown picture: the place of the round view and its diameter, and
/// the whole picture as the view shows it, from the top left of the view.
#[derive(uniffi::Record, Clone, Copy, Debug)]
pub struct ScanLoupe {
    pub left: f32,
    pub top: f32,
    pub size: f32,
    pub picture_left: f32,
    pub picture_top: f32,
    pub picture_width: f32,
    pub picture_height: f32,
}

/// The magnified view for a crop corner at (`x`, `y`), 0 to 1, of a picture shown `width` by `height`. The corner is always under
/// the middle of the view, and the view is not under the finger. See `documents_core::scan_loupe`.
#[allow(clippy::too_many_arguments)]
#[uniffi::export]
pub fn scan_loupe(x: f32, y: f32, width: f32, height: f32, size: f32, margin: f32, finger: f32, zoom: f32) -> ScanLoupe {
    let l = core::scan_loupe::loupe(x, y, width, height, size, margin, finger, zoom);
    ScanLoupe {
        left: l.left,
        top: l.top,
        size: l.size,
        picture_left: l.picture_left,
        picture_top: l.picture_top,
        picture_width: l.picture_width,
        picture_height: l.picture_height,
    }
}
