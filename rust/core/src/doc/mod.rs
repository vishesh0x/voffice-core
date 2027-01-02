//! Word-processor documents: the model and the readers / writers of .rtf (and later .docx, .odt, .txt and .md).
//!
//! A port of the Kotlin document codecs (`Docx.kt`, `Odf.kt`, `Rtf.kt`, `DocLook.kt`). The model is plain data; the Android app
//! copies it into its editable Compose model. Pictures are kept as the file holds them: the app re-encodes ones it cannot show.

pub mod apart;
pub mod around;
pub mod art;
pub mod asian;
pub mod changes;
pub mod comments;
pub mod docx;
pub mod endnotes;
pub mod fields;
pub mod font_facts;
pub mod geo;
pub mod hf;
pub mod keep;
pub mod kt;
pub mod notes_kept;
pub mod odt;
pub mod threads;
pub mod codepage;
pub mod rtf;
pub mod numerals;
pub mod object;
pub mod paging;
pub mod show;

/// A paragraph style of the app.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum PStyle {
    Body,
    Title,
    Subtitle,
    H1,
    H2,
    H3,
    H4,
    Bullet,
    Number,
    Quote,
    Code,
    // Appended after Code so the indexes of the styles above (sent across the FFI boundary) never change.
    H5,
    H6,
}

impl PStyle {
    pub const ALL: [PStyle; 13] = [
        PStyle::Body, PStyle::Title, PStyle::Subtitle, PStyle::H1, PStyle::H2, PStyle::H3, PStyle::H4, PStyle::Bullet, PStyle::Number,
        PStyle::Quote, PStyle::Code, PStyle::H5, PStyle::H6,
    ];

    pub fn is_heading(self) -> bool {
        matches!(self, PStyle::H1 | PStyle::H2 | PStyle::H3 | PStyle::H4 | PStyle::H5 | PStyle::H6)
    }

    /// Outline level 1-6 for headings, 0 otherwise.
    pub fn outline(self) -> i32 {
        match self {
            PStyle::H1 => 1,
            PStyle::H2 => 2,
            PStyle::H3 => 3,
            PStyle::H4 => 4,
            PStyle::H5 => 5,
            PStyle::H6 => 6,
            _ => 0,
        }
    }

    pub fn index(self) -> u8 {
        PStyle::ALL.iter().position(|&s| s == self).unwrap_or(0) as u8
    }

    pub fn from_index(i: u8) -> PStyle {
        *PStyle::ALL.get(i as usize).unwrap_or(&PStyle::Body)
    }
}

/// A run of text with one format. `size` in points (0 = the style's), colours ARGB (0 = the style's / none), `va` 0 normal,
/// 1 superscript, 2 subscript, `rev` a tracked change (1 inserted, 2 deleted), `u_style` the underline kind when `u`
/// (0 single, 1 double, 2 dotted, 3 wavy, 4 dashed), `spacing` extra character spacing in points (negative condenses).
/// `double_strike`: two lines through the text (Word's double strikethrough); `caps`: shown in capitals (the text stays as typed).
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Run {
    pub text: String,
    pub b: bool,
    pub i: bool,
    pub u: bool,
    pub size: f32,
    pub color: i32,
    pub font: Option<String>,
    pub strike: bool,
    pub hl: i32,
    pub va: i32,
    pub link: Option<String>,
    pub rev: i32,
    pub u_style: i32,
    pub spacing: f32,
    pub small_caps: bool,
    pub double_strike: bool,
    pub caps: bool,
    /// Hidden text of the file: it is in the document and in a save, but does not show and does not print.
    pub hidden: bool,
    /// Who made the tracked change and when, for a run with a `rev`. None: the document's `rev_author`, now.
    pub by: Option<std::sync::Arc<RevBy>>,
    /// The equation of the file that this text stands for. A save writes it back as long as nobody changed the text.
    pub math: Option<std::sync::Arc<Equation>>,
    /// A field of an OpenDocument file (a date, a number of a figure, a document property) that this text is the value of.
    /// A save writes the field back as long as nobody changed the text.
    pub field: Option<std::sync::Arc<Equation>>,
    /// The content control of the file (a form field, a date picker, a list) that the text is in.
    pub control: Option<std::sync::Arc<Control>>,
    /// An object in the line of text as the file has it, for a run of the one character [`object::MARK`].
    pub object: Option<std::sync::Arc<object::Object>>,
    /// What such a run shows: a picture, a shape or a chart. The text of the run is [`art::PIC`], the same character.
    pub art: Option<std::sync::Arc<art::Inline>>,
    /// The field of a Word file that this text is the result of (a table of contents, a reference, a date).
    pub code: Option<std::sync::Arc<Code>>,
    /// The bookmarks of a Word file that the text stands in, also the hidden ones that references and contents use.
    pub marks: Option<std::sync::Arc<Vec<String>>>,
    /// Formats of the paragraph style that this text does not take: [Run::NOT_BOLD], [Run::NOT_ITALIC], [Run::NOT_COLOR].
    pub off: u8,
    /// What a Word file says of the text and the app does not show, for the save.
    pub more: Option<std::sync::Arc<More>>,
}

/// The settings of the text of a Word file that the app keeps and does not show.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct More {
    /// The character style.
    pub style: Option<std::sync::Arc<CharStyle>>,
    /// The other settings: the language, raised letters, a border.
    pub xml: String,
}

/// A character style of a Word file.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct CharStyle {
    pub id: String,
    /// The style and those that it is based on, each with its id.
    pub xml: Vec<(String, String)>,
    /// The format that it gives.
    pub fmt: Run,
}

/// A field of a Word file. Runs next to each other with the same field are its result.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Code {
    /// What the field is to do, as people write it: `PAGEREF _Toc1 \h`.
    pub instr: String,
    /// The start of the field and its instruction, as Word's runs.
    pub xml: String,
    /// The file has no result: this text was made from the instruction.
    pub made: Option<String>,
    /// The field that this one stands in.
    pub parent: Option<std::sync::Arc<Code>>,
    /// The place of small letters over the text, or under it.
    pub align: asian::Align,
    pub below: bool,
}

impl Code {
    /// Small letters over the text of the runs, which say how it is read (ruby text of Japanese and Chinese).
    pub fn ruby(text: &str) -> Code {
        Code { instr: format!("RUBY {text}"), ..Default::default() }
    }

    /// The small letters over the text, for ruby text.
    pub fn ruby_text(&self) -> Option<&str> {
        self.instr.strip_prefix("RUBY ")
    }

    /// The name of the field in capital letters: `TOC`, `REF`.
    pub fn name(&self) -> String {
        self.instr.split_whitespace().next().unwrap_or("").to_uppercase()
    }
}

/// A content control of a Word file. Runs or paragraphs next to each other with the same control are its content.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Control {
    /// Its properties, as Word's XML.
    pub xml: String,
    /// The text that was in it when the file was read.
    pub text: String,
    /// The control that this one stands in.
    pub parent: Option<std::sync::Arc<Control>>,
}

/// Whether two places are in the same control.
pub fn same_control(a: &Option<std::sync::Arc<Control>>, b: &Option<std::sync::Arc<Control>>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => std::sync::Arc::ptr_eq(a, b),
        _ => false,
    }
}

/// An equation as Word's XML (`m:oMath` or `m:oMathPara`), with the plain text that shows for it.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Equation {
    pub text: String,
    pub xml: String,
}

/// The author and the date (ISO 8601, may be empty) of a tracked change.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct RevBy {
    pub author: String,
    pub date: String,
}

impl Run {
    /// It stands for an object and is no text.
    pub fn is_object(&self) -> bool {
        self.object.is_some() || self.art.is_some()
    }

    pub fn plain(text: impl Into<String>) -> Run {
        Run { text: text.into(), ..Default::default() }
    }

    pub const NOT_BOLD: u8 = 1;
    pub const NOT_ITALIC: u8 = 2;
    /// The text has the automatic colour: black, or white on a dark ground.
    pub const NOT_COLOR: u8 = 4;

    /// Whether the text is bold in a paragraph with this look.
    pub fn bold(&self, look: &Look) -> bool {
        self.b || look.bold && self.off & Run::NOT_BOLD == 0
    }

    /// Whether the text is italic in a paragraph with this look.
    pub fn italic(&self, look: &Look) -> bool {
        self.i || look.italic && self.off & Run::NOT_ITALIC == 0
    }

    /// The colour of the text in a paragraph with this look; 0: automatic.
    pub fn ink(&self, look: &Look) -> i32 {
        if self.color != 0 || self.off & Run::NOT_COLOR != 0 { self.color } else { look.color }
    }

    pub fn same_fmt(&self, o: &Run) -> bool {
        self.b == o.b
            && self.i == o.i
            && self.u == o.u
            && self.size == o.size
            && self.color == o.color
            && self.font == o.font
            && self.strike == o.strike
            && self.hl == o.hl
            && self.va == o.va
            && self.link == o.link
            && self.rev == o.rev
            && (self.rev == 0 || self.by == o.by)
            && match (&self.math, &o.math) {
                (None, None) => true,
                // Two parts of one equation join again, two equations next to each other do not.
                (Some(a), Some(b)) => std::sync::Arc::ptr_eq(a, b),
                _ => false,
            }
            && self.u_style == o.u_style
            && self.spacing == o.spacing
            && self.small_caps == o.small_caps
            && self.double_strike == o.double_strike
            && self.caps == o.caps
            && self.hidden == o.hidden
            && same_control(&self.control, &o.control)
            // Two objects next to each other are two runs.
            && !self.is_object()
            && !o.is_object()
            && match (&self.code, &o.code) {
                (None, None) => true,
                (Some(a), Some(b)) => std::sync::Arc::ptr_eq(a, b),
                _ => false,
            }
            && self.marks == o.marks
            && self.off == o.off
            && self.more == o.more
            && match (&self.field, &o.field) {
                (None, None) => true,
                (Some(a), Some(b)) => std::sync::Arc::ptr_eq(a, b),
                _ => false,
            }
    }
}

/// Run lists.
/// The equations (m:oMath) inside a node as plain text; empty when it has none.
pub(crate) fn math_text(n: &crate::xml::Node) -> String {
    n.all("m:oMath").into_iter().map(docx::math_text).collect()
}

pub mod runs {
    use super::Run;

    pub fn plain(l: &[Run]) -> String {
        l.iter().map(|r| r.text.as_str()).collect()
    }

    /// Joins neighbours with the same format and drops empty runs.
    pub fn norm(l: Vec<Run>) -> Vec<Run> {
        let mut out: Vec<Run> = Vec::with_capacity(l.len());
        for r in l {
            if r.text.is_empty() {
                continue;
            }
            match out.last_mut() {
                Some(last) if last.same_fmt(&r) => last.text.push_str(&r.text),
                _ => out.push(r),
            }
        }
        out
    }

    /// The runs with their tracked changes accepted (insertions kept, deletions gone) or rejected.
    pub fn resolve(l: &[Run], accept: bool) -> Vec<Run> {
        let drop = if accept { 2 } else { 1 };
        norm(l.iter().filter(|r| r.rev != drop).map(|r| Run { rev: 0, by: None, ..r.clone() }).collect())
    }
}

/// A picture as the file holds it. `frac`: its width as a share of the text width. `ext` and the size come from the header
/// ("" and 0 when the header is not one the app reads directly).
#[derive(Clone, Debug, PartialEq)]
pub struct Image {
    pub bytes: Vec<u8>,
    pub ext: String,
    pub w: i32,
    pub h: i32,
    pub frac: f32,
    pub crop_l: f32,
    pub crop_t: f32,
    pub crop_r: f32,
    pub crop_b: f32,
    pub rotation: i32,
    pub wrap: i32,
}

impl Image {
    /// A picture read from a file, or None when its header is not a picture the app can show (EMF, WMF, damaged data).
    pub fn from_raw(bytes: Vec<u8>, frac: f32) -> Option<Image> {
        let bytes = crate::metafile::portable(bytes);
        let (w, h) = picture::size_of(&bytes)?;
        let ext = picture::type_of(&bytes).unwrap_or("").to_string();
        Some(Image { bytes, ext, w, h, frac, crop_l: 0.0, crop_t: 0.0, crop_r: 0.0, crop_b: 0.0, rotation: 0, wrap: 0 })
    }

    /// Whether the picture can be shown as it is (PNG or JPEG up to 1600 px). Other pictures need the platform to re-encode
    /// them, and the platform can still fail on damaged data.
    pub fn ready(&self) -> bool {
        (self.ext == "png" || self.ext == "jpeg") && self.w.max(self.h) <= 1600
    }
}

/// Picture headers (`Picture.kt`).
pub mod picture {
    pub fn type_of(b: &[u8]) -> Option<&'static str> {
        if b.len() >= 8 && b[0] == 0x89 && &b[1..4] == b"PNG" {
            Some("png")
        } else if b.len() >= 3 && b[0] == 0xFF && b[1] == 0xD8 {
            Some("jpeg")
        } else if b.len() >= 6 && &b[0..3] == b"GIF" {
            Some("gif")
        } else if b.len() >= 2 && &b[0..2] == b"BM" {
            Some("bmp")
        } else if b.len() >= 12 && &b[0..4] == b"RIFF" && &b[8..12] == b"WEBP" {
            Some("webp")
        } else if crate::office_logic::tiff_size(b).is_some() {
            Some("tiff")
        } else {
            crate::metafile::type_of(b)
        }
    }

    /// A PNG file with the check sums of its parts made right. None: it is no PNG, or they were right.
    pub fn mended_png(b: &[u8]) -> Option<Vec<u8>> {
        if !b.starts_with(&[0x89, b'P', b'N', b'G', 13, 10, 26, 10]) {
            return None;
        }
        let table: Vec<u32> = (0..256u32).map(|n| (0..8).fold(n, |c, _| if c & 1 != 0 { 0xEDB8_8320 ^ c >> 1 } else { c >> 1 })).collect();
        let (mut out, mut at, mut changed) = (b.to_vec(), 8usize, false);
        while let Some(len) = b.get(at..at + 4).and_then(|l| usize::try_from(u32::from_be_bytes(l.try_into().ok()?)).ok()) {
            let end = at.checked_add(8)?.checked_add(len)?;
            let Some(sum) = b.get(end..end + 4) else { break };
            let c = !b[at + 4..end].iter().fold(!0u32, |c, v| table[((c ^ u32::from(*v)) & 0xFF) as usize] ^ c >> 8);
            if c.to_be_bytes() != sum {
                out[end..end + 4].copy_from_slice(&c.to_be_bytes());
                changed = true;
            }
            at = end + 4;
        }
        changed.then_some(out)
    }

    /// A PNG picture whose data stops too early, with the rows that are there and clear or black ones after them.
    pub fn rest_of_png(b: &[u8]) -> Option<Vec<u8>> {
        let word = |at: usize| Some(u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?) as usize);
        let (w, h) = size_of(b).filter(|_| b.starts_with(&[0x89, b'P', b'N', b'G']))?;
        let head = b.get(24..29)?;
        let parts = match head[1] {
            0 | 3 => 1,
            2 => 3,
            4 => 2,
            6 => 4,
            _ => return None,
        };
        // The rows of an interlaced picture stand in another order.
        let row = (usize::try_from(w).ok()?.checked_mul(parts * usize::from(head[0]))?).div_ceil(8) + 1;
        let size = row.checked_mul(usize::try_from(h).ok()?).filter(|n| head[4] == 0 && *n < 400_000_000)?;
        let (mut data, mut keep, mut at) = (Vec::new(), b.get(..8)?.to_vec(), 8usize);
        while let Some(len) = word(at) {
            let kind = b.get(at + 4..at + 8)?;
            let part = b.get(at + 8..(at + 8).saturating_add(len).min(b.len()))?;
            match kind {
                b"IDAT" => data.extend_from_slice(part),
                b"IHDR" | b"PLTE" | b"tRNS" if part.len() == len => keep.extend_from_slice(b.get(at..at + 12 + len)?),
                _ => {}
            }
            at = at.checked_add(12)?.checked_add(len)?;
        }
        let mut rows = match miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(&data, size) {
            Ok(v) => v,
            Err(e) => e.output,
        };
        if rows.is_empty() {
            return None;
        }
        rows.resize(size, 0);
        for (kind, part) in [(b"IDAT", miniz_oxide::deflate::compress_to_vec_zlib(&rows, 1)), (b"IEND", Vec::new())] {
            keep.extend((part.len() as u32).to_be_bytes());
            keep.extend(kind);
            keep.extend(part);
            keep.extend([0; 4]);
        }
        mended_png(&keep)
    }

    /// Width and height in pixels from the header; None for other formats or a damaged header.
    pub fn size_of(b: &[u8]) -> Option<(i32, i32)> {
        let u8_ = |i: usize| -> Option<i32> { b.get(i).map(|&x| x as i32) };
        let be16 = |i: usize| -> Option<i32> { Some((u8_(i)? << 8) | u8_(i + 1)?) };
        let le16 = |i: usize| -> Option<i32> { Some(u8_(i)? | (u8_(i + 1)? << 8)) };
        let be32 = |i: usize| -> Option<i32> { Some((be16(i)? << 16) | be16(i + 2)?) };
        let le32 = |i: usize| -> Option<i32> { Some(le16(i)? | (le16(i + 2)? << 16)) };
        let r = match type_of(b)? {
            "png" => (be32(16)?, be32(20)?),
            "gif" => (le16(6)?, le16(8)?),
            "emf" | "wmf" => crate::metafile::pixels_of(b)?,
            "tiff" => crate::office_logic::tiff_size(b)?,
            "bmp" => (le32(18)?, le32(22)?.wrapping_abs()),
            "webp" => match b.get(12..16)? {
                b"VP8 " => (le16(26)? & 0x3FFF, le16(28)? & 0x3FFF),
                b"VP8L" => {
                    let v = le32(21)?;
                    ((v & 0x3FFF) + 1, ((v >> 14) & 0x3FFF) + 1)
                }
                b"VP8X" => ((u8_(24)? | (u8_(25)? << 8) | (u8_(26)? << 16)) + 1, (u8_(27)? | (u8_(28)? << 8) | (u8_(29)? << 16)) + 1),
                _ => return None,
            },
            "jpeg" => {
                let mut i = 2usize;
                let mut found = None;
                while i + 9 < b.len() {
                    if b[i] != 0xFF {
                        i += 1;
                        continue;
                    }
                    let m = b[i + 1];
                    if m == 0xFF {
                        i += 1;
                        continue;
                    }
                    if m == 0xD8 || m == 0x01 || (0xD0..=0xD7).contains(&m) {
                        i += 2;
                        continue;
                    }
                    if (0xC0..=0xCF).contains(&m) && m != 0xC4 && m != 0xC8 && m != 0xCC {
                        found = Some((be16(i + 7)?, be16(i + 5)?));
                        break;
                    }
                    i += 2 + be16(i + 2)? as usize;
                }
                found?
            }
            _ => return None,
        };
        (r.0 > 0 && r.1 > 0).then_some(r)
    }
}

/// A table of text cells. `rich`: the cells' own paragraphs as the file had them, by (row, column).
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Table {
    pub rows: Vec<Vec<String>>,
    pub borders: bool,
    /// Relative column widths; empty for equal columns.
    pub widths: Vec<f32>,
    pub rich: Vec<((u32, u32), Vec<Para>)>,
    pub spans: Vec<((u32, u32), (u32, u32))>,
    pub shading: Vec<((u32, u32), i32)>,
    pub text_dir: Vec<((u32, u32), i32)>,
    pub cell_pad: f32,
    pub border_style: i32,
    pub repeat_header: bool,
    /// The file's own lines, in the order top, left, bottom, right, inside horizontal, inside vertical. Empty: every line
    /// follows `borders` and `border_style`.
    pub lines: Vec<Edge>,
    /// Where the text of a cell sits from top to bottom: 1 centre, 2 bottom (a cell that is not in the list: top).
    pub v_align: Vec<((u32, u32), i32)>,
    /// The place of the table and the room in its cells as the file says it.
    pub place: Option<std::sync::Arc<geo::TablePlace>>,
}

/// One table line: `width` in points (0 = no line) and `color` ARGB (0 = the text colour).
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Edge {
    pub width: f32,
    pub color: i32,
}

impl Table {
    /// Widths are kept only when there is one per column and all are positive (as `TableData`).
    pub fn new(rows: Vec<Vec<String>>, borders: bool, widths: Option<Vec<f32>>) -> Table {
        let cols = rows.iter().map(|r| r.len()).max().unwrap_or(0);
        let widths = widths.filter(|l| l.len() == cols && l.iter().all(|&w| w > 0.0)).unwrap_or_default();
        Table { rows, borders, widths, rich: Vec::new(), spans: Vec::new(), shading: Vec::new(), text_dir: Vec::new(), cell_pad: 5.0, border_style: 0, repeat_header: false, lines: Vec::new(), v_align: Vec::new(), place: None }
    }

    /// Keeps each merge inside the table: a file can claim a span of 2,000,000,000 cells, or one that starts outside the
    /// table. Spans of one cell are dropped.
    /// A merge also stops before a cell under it that has text: a file can put text there (one with 3 columns merged and a
    /// cell with text in the third), and the merge then hid the text on screen and lost it on save.
    pub fn fit_spans(&mut self) {
        let rows = self.rows.len() as u32;
        let cols = self.col_count() as u32;
        let grid = &self.rows;
        let has_text = |r: u32, c: u32| grid.get(r as usize).and_then(|row| row.get(c as usize)).is_some_and(|t| !t.trim().is_empty());
        self.spans.retain_mut(|((r, c), (rs, cs))| {
            if *r >= rows || *c >= cols {
                return false;
            }
            *rs = (*rs).clamp(1, rows - *r);
            *cs = (*cs).clamp(1, cols - *c);
            'rows: for dr in 0..*rs {
                for dc in 0..*cs {
                    if (dr, dc) != (0, 0) && has_text(*r + dr, *c + dc) {
                        if dr == 0 {
                            *cs = dc;
                        } else {
                            *rs = dr;
                        }
                        break 'rows;
                    }
                }
            }
            *rs > 1 || *cs > 1
        });
    }

    fn has_stand_ins(&self) -> bool {
        self.rich.iter().any(|(_, ps)| seen(ps).contains(&false) || ps.iter().any(|p| p.table.as_ref().is_some_and(Self::has_stand_ins)))
    }

    fn drop_stand_ins(&mut self) {
        for ((r, c), ps) in &mut self.rich {
            let Some(text) = self.rows.get_mut(*r as usize).and_then(|row| row.get_mut(*c as usize)) else { continue };
            // The paragraphs count only as long as the text of the cell is theirs.
            let same = *text == rich_text(ps);
            let mut keep = seen(ps).into_iter();
            ps.retain(|_| keep.next().unwrap_or(true));
            ps.iter_mut().filter_map(|p| p.table.as_mut()).for_each(Self::drop_stand_ins);
            if same {
                *text = rich_text(ps);
            }
        }
    }

    /// Puts the paragraphs of a table in a cell into the cell itself, for an app that shows no tables in cells.
    pub fn flatten_cells(&mut self) {
        for ((r, c), ps) in self.rich.iter_mut().filter(|(_, ps)| ps.iter().any(|p| p.table.is_some())) {
            *ps = Self::without_tables(std::mem::take(ps));
            if let Some(text) = self.rows.get_mut(*r as usize).and_then(|row| row.get_mut(*c as usize)) {
                *text = rich_text(ps);
            }
        }
    }

    /// The paragraphs of a cell, with those in the cells of a table in the place of the table.
    pub fn without_tables(ps: Vec<Para>) -> Vec<Para> {
        fn flat(ps: Vec<Para>, out: &mut Vec<Para>) {
            for mut p in ps {
                let Some(mut t) = p.table.take() else {
                    out.push(p);
                    continue;
                };
                let mut rich: std::collections::HashMap<(u32, u32), Vec<Para>> = std::mem::take(&mut t.rich).into_iter().collect();
                for (r, row) in t.rows.into_iter().enumerate() {
                    for (c, text) in row.into_iter().enumerate() {
                        match rich.remove(&(r as u32, c as u32)) {
                            Some(ps) => flat(ps, out),
                            None if text.is_empty() => {}
                            None => out.push(Para::text_para(PStyle::Body, &text)),
                        }
                    }
                }
            }
        }
        let mut out = Vec::new();
        flat(ps, &mut out);
        out
    }

    pub fn col_count(&self) -> usize {
        self.rows.iter().map(|r| r.len()).max().unwrap_or(0)
    }

    /// Each column's share of the table width.
    pub fn fractions(&self) -> Vec<f32> {
        let n = self.col_count();
        if self.widths.len() != n || n == 0 {
            return vec![1.0 / n.max(1) as f32; n];
        }
        let t: f32 = self.widths.iter().sum();
        self.widths.iter().map(|w| w / t).collect()
    }

    /// The formatted paragraphs of a cell while its text is still the same as theirs.
    pub fn rich_at(&self, r: usize, c: usize) -> Option<&Vec<Para>> {
        // The readers and the app keep `rich` in row order, so a binary search finds a cell; a linear look for each cell made
        // saving a 50,000-row table take 8 s. A short list that is out of order is still searched one by one.
        let key = (r as u32, c as u32);
        let ps = match self.rich.binary_search_by_key(&key, |(k, _)| *k) {
            Ok(i) => &self.rich[i].1,
            Err(_) if self.rich.len() <= 64 => &self.rich.iter().find(|(k, _)| *k == key)?.1,
            Err(_) => return None,
        };
        let cell = self.rows.get(r)?.get(c)?;
        (rich_text(ps) == *cell).then_some(ps)
    }
}

/// A cell's text made from its paragraphs (pictures and tables in cells are not kept).
pub fn rich_text(ps: &[Para]) -> String {
    let text = |p: &Para| p.runs.iter().filter(|r| !r.is_object()).map(|r| r.text.as_str()).collect::<String>();
    ps.iter().filter(|p| p.image.is_none() && p.table.is_none()).map(text).collect::<Vec<_>>().join("\n")
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct TextBox { pub text: String, pub shape: i32, pub fill: i32 }

/// One paragraph: text runs, or a picture or table block.
#[derive(Clone, Debug, PartialEq)]
pub struct Para {
    pub style: PStyle,
    pub style_id: Option<String>,
    pub runs: Vec<Run>,
    pub align: i32,
    pub image: Option<Image>,
    pub table: Option<Table>,
    pub before: Option<f32>,
    pub after: Option<f32>,
    pub line: Option<f32>,
    pub indent: f32,
    pub first_line: f32,
    /// It starts a new page, or with `col_break` a new column.
    pub page_break: bool,
    /// With `page_break`: it starts at the top of the next column (a new page only where no column is left).
    pub col_break: bool,
    pub level: i32,
    /// It goes on with the paragraph before it: a piece of a very long line of a text file, or (with `page_break`) the text after a page
    /// or column break in a paragraph of a Word file. A save makes one line or one paragraph of them again.
    pub joined: bool,
    /// An empty paragraph that stands for the pictures right after it. A reader adds it where a picture may still be left out
    /// later (a picture that only the platform can decode): keep it only when none of those pictures is kept, and drop it otherwise.
    pub stand_in: bool,
    /// Its picture or text box belongs to the paragraph before it, in the app: in the file it is an object of that one.
    pub of_last: bool,
    pub drop_cap: bool,
    pub section_break: bool,
    /// The page of the section that this paragraph ends. None: the page of the document (`Looks::page`), which is that of
    /// the last section.
    pub section_page: Option<std::sync::Arc<PageSetup>>,
    pub text_box: Option<TextBox>,
    /// A small picture in front of the paragraph's text, on the same line (a mark before a label). Its size is `frac`
    /// of the text width, as for a block picture.
    pub mark: Option<Image>,
    /// The number of a numbered item that does not count on from the item before (0: it counts on). A list that starts
    /// again at 1 after another list, a list that starts at 5, or a list that goes on after a paragraph between.
    /// -1: the number 0.
    pub start: i32,
    /// Pagination set on the paragraph itself (None: as its style says, see [`Look`]): on the same page as the next
    /// paragraph, all lines on one page, and no single first or last line alone on a page (widow and orphan control).
    pub keep_next: Option<bool>,
    pub keep_lines: Option<bool>,
    pub widow: Option<bool>,
    /// The lines of this paragraph have no line number and do not count.
    pub no_line_numbers: bool,
    /// The end of the paragraph is hidden text too, so a paragraph with only hidden text takes no place (see [`Para::is_hidden`]).
    pub hidden: bool,
    /// The end of the paragraph is a recorded change: 1 put in, 2 taken out (accepting that joins the next paragraph to this one).
    pub end_rev: i32,
    pub end_by: Option<std::sync::Arc<RevBy>>,
    /// The content control of the file that the paragraph, table or picture stands in.
    pub control: Option<std::sync::Arc<Control>>,
    /// What else the file says about the place of the paragraph: tab stops, lines around it, its list level ([`geo::place`]).
    pub geo: Option<std::sync::Arc<geo::Geo>>,
    /// The object of the file that the picture or text box of this paragraph is, and shapes that float near the paragraph.
    pub objects: Vec<object::Held>,
    /// Settings of a Word file that the app does not show: a frame, the direction, rules for Asian text.
    pub more: Option<std::sync::Arc<str>>,
    /// The section or the index of an OpenDocument text that the paragraph is in.
    pub region: Option<std::sync::Arc<Region>>,
}

/// A section or an index of an OpenDocument text as the file has it. Paragraphs in one section have the same one.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Region {
    /// What stands before and after its paragraphs.
    pub open: String,
    pub close: String,
    /// The name and the text of its style.
    pub style: Option<(String, String)>,
    /// The section around this one.
    pub inside: Option<std::sync::Arc<Region>>,
    /// The columns of its text and the space between them in points. 0: those of the page.
    pub cols: i32,
    pub gap: f32,
}

impl Default for Para {
    fn default() -> Self {
        Para::new(PStyle::Body, Vec::new())
    }
}

impl Para {
    pub fn new(style: PStyle, runs: Vec<Run>) -> Para {
        Para {
            style,
            style_id: None,
            runs,
            align: 0,
            image: None,
            table: None,
            before: None,
            after: None,
            line: None,
            indent: 0.0,
            first_line: 0.0,
            page_break: false,
            col_break: false,
            level: 0,
            joined: false,
            stand_in: false,
            of_last: false,
            drop_cap: false,
            section_break: false,
            section_page: None,
            text_box: None,
            mark: None,
            start: 0,
            keep_next: None,
            keep_lines: None,
            widow: None,
            no_line_numbers: false,
            hidden: false,
            end_rev: 0,
            end_by: None,
            control: None,
            geo: None,
            objects: Vec::new(),
            more: None,
            region: None,
        }
    }

    /// A paragraph of one plain run (none when the text is empty).
    pub fn text_para(style: PStyle, text: &str) -> Para {
        Para::new(style, if text.is_empty() { Vec::new() } else { vec![Run::plain(text)] })
    }

    pub fn text(&self) -> String {
        runs::plain(&self.runs)
    }

    /// Whether nothing of the paragraph shows: its end and all of its text are hidden.
    pub fn is_hidden(&self) -> bool {
        self.hidden && (self.table.is_some() || !self.is_block()) && self.mark.is_none() && self.runs.iter().all(|r| r.hidden || r.text.is_empty())
    }

    /// The text that shows: without the hidden parts.
    pub fn shown_text(&self) -> String {
        self.runs.iter().filter(|r| !r.hidden && !r.is_object()).map(|r| r.text.as_str()).collect()
    }

    pub fn is_block(&self) -> bool {
        self.image.is_some() || self.table.is_some() || self.text_box.is_some()
    }

    /// Sets the line spacing as a multiple, or gives it back to the style. An exact height from the file goes.
    pub fn set_line(&mut self, times: Option<f32>) {
        self.line = times;
        if let Some(g) = self.geo.as_mut().filter(|g| g.line.is_some()) {
            std::sync::Arc::make_mut(g).line = None;
        }
    }

    /// The pagination that applies to the paragraph: its own setting, else its style's (keep with next, keep lines
    /// together, widow and orphan control).
    pub fn keeps(&self, look: &Look) -> (bool, bool, bool) {
        (self.keep_next.unwrap_or(look.keep_next), self.keep_lines.unwrap_or(look.keep_lines), self.widow.unwrap_or(look.widow))
    }
}

/// Multi-level lists: labels and numbers.
pub mod lists {
    use super::{PStyle, Para};

    pub const MAX: i32 = 8;

    pub fn is_list(p: &Para) -> bool {
        !p.is_block() && (p.style == PStyle::Bullet || p.style == PStyle::Number)
    }

    pub fn bullet(level: i32) -> &'static str {
        ["•", "◦", "▪"][level.rem_euclid(3) as usize]
    }

    pub fn number(level: i32, n: i32) -> String {
        match level % 3 {
            0 => format!("{n}."),
            1 => format!("{}.", alpha(n)),
            _ => format!("{}.", roman(n)),
        }
    }

    /// `Para::start` for the number `n`: 0 means that the item counts on, so the number 0 is written as -1.
    pub fn stated(n: i32) -> i32 {
        if n <= 0 { -1 } else { n }
    }

    /// The number of each numbered paragraph (0 for others). A deeper item does not end its parent's list.
    pub fn numbers(ps: &[Para]) -> Vec<i32> {
        let mut out = vec![0; ps.len()];
        let mut counters = [0i32; MAX as usize + 1];
        for (i, p) in ps.iter().enumerate() {
            // An item that does not show has no number, and the next one does not count it.
            if p.is_hidden() {
                continue;
            }
            if !is_list(p) {
                counters = [0; MAX as usize + 1];
                continue;
            }
            let l = p.level.clamp(0, MAX) as usize;
            for c in counters.iter_mut().skip(l + 1) {
                *c = 0;
            }
            if p.style == PStyle::Number {
                counters[l] = if p.start != 0 { p.start.max(0) } else { counters[l] + 1 };
                out[i] = counters[l];
            } else {
                counters[l] = 0;
            }
        }
        out
    }

    /// Takes away each `start` that only says what counting on gives anyway, so that an item put in front of it later
    /// moves the numbers on as expected.
    pub fn drop_needless_starts(ps: &mut [Para]) {
        let mut counters = [0i32; MAX as usize + 1];
        for p in ps.iter_mut() {
            if !is_list(p) {
                counters = [0; MAX as usize + 1];
                continue;
            }
            let l = p.level.clamp(0, MAX) as usize;
            for c in counters.iter_mut().skip(l + 1) {
                *c = 0;
            }
            if p.style == PStyle::Number {
                if p.start == counters[l] + 1 {
                    p.start = 0;
                }
                counters[l] = if p.start != 0 { p.start.max(0) } else { counters[l] + 1 };
            } else {
                p.start = 0;
                counters[l] = 0;
            }
        }
    }

    pub fn alpha(n: i32) -> String {
        let mut x = n;
        let mut s = Vec::new();
        while x > 0 {
            s.push((b'a' + ((x - 1) % 26) as u8) as char);
            x = (x - 1) / 26;
        }
        s.iter().rev().collect()
    }

    pub fn roman(n: i32) -> String {
        let v = [1000, 900, 500, 400, 100, 90, 50, 40, 10, 9, 5, 4, 1];
        let r = ["m", "cm", "d", "cd", "c", "xc", "l", "xl", "x", "ix", "v", "iv", "i"];
        let mut x = n;
        let mut s = String::new();
        for i in 0..v.len() {
            while x >= v[i] {
                s.push_str(r[i]);
                x -= v[i];
            }
        }
        s
    }
}

/// Footnote marks (superscript digits in the text) and page fields.
pub mod notes {
    pub const SUP: [char; 10] = ['⁰', '¹', '²', '³', '⁴', '⁵', '⁶', '⁷', '⁸', '⁹'];
    pub const PAGE: &str = "{PAGE}";
    pub const PAGES: &str = "{PAGES}";

    /// The left, centre and right parts of a header or footer line, as Word puts text at its tab stops:
    /// no tab is all centre, one tab is left and right, two or more are left, centre and right.
    pub fn tab_parts(line: &str) -> [String; 3] {
        let ps: Vec<&str> = line.split('\t').collect();
        match ps.len() {
            1 => [String::new(), ps[0].trim().to_string(), String::new()],
            2 => [ps[0].trim().to_string(), String::new(), ps[1].trim().to_string()],
            _ => [ps[0].trim().to_string(), ps[1].trim().to_string(), ps[2..].join(" ").trim().to_string()],
        }
    }

    pub fn is_sup(c: char) -> bool {
        SUP.contains(&c)
    }

    /// Stands, without a width, between the marks of two notes at one place: "¹²" is the mark of note 12. It is in no file.
    pub const JOIN: char = '\u{2060}';

    /// `mark` after the character `before`: apart from the mark of another note of its kind.
    pub fn beside(before: Option<char>, mark: String) -> String {
        let same = |f: fn(char) -> bool| before.is_some_and(f) && mark.starts_with(f);
        if same(is_sup) || same(super::endnotes::is_mark_char) { format!("{JOIN}{mark}") } else { mark }
    }

    /// The text without the characters that stood between two marks and now do not.
    pub fn tidy(text: &str) -> String {
        if !text.contains(JOIN) {
            return text.to_string();
        }
        let kind = |c: Option<&char>| c.map_or(0, |c| if is_sup(*c) { 1 } else { 2 * u8::from(super::endnotes::is_mark_char(*c)) });
        let mut b: Vec<char> = text.chars().collect();
        b.dedup_by(|a, b| *a == JOIN && *b == JOIN);
        (0..b.len()).filter(|&i| b[i] != JOIN || kind(b.get(i + 1)) == kind(i.checked_sub(1).and_then(|i| b.get(i)))).map(|i| b[i]).collect()
    }

    pub fn sup(n: usize) -> String {
        n.to_string().chars().map(|d| SUP[d as usize - '0' as usize]).collect()
    }

    pub fn number(mark: &str) -> i64 {
        let d: String = mark.chars().map(|c| SUP.iter().position(|&s| s == c).map_or('-', |p| (b'0' + p as u8) as char)).collect();
        d.parse::<i32>().map(|v| v as i64).unwrap_or(0)
    }

    /// Plain pieces and footnote marks of notes 1..count (other superscript digits stay text), as (text, note).
    pub fn split(text: &str, count: usize) -> Vec<(String, usize)> {
        if count == 0 {
            return vec![(text.to_string(), 0)];
        }
        let mut out = Vec::new();
        let mut at = 0;
        let b: Vec<(usize, char)> = text.char_indices().collect();
        let mut i = 0;
        while i < b.len() {
            if !is_sup(b[i].1) {
                i += 1;
                continue;
            }
            let s = i;
            while i < b.len() && is_sup(b[i].1) {
                i += 1;
            }
            let (from, to) = (b[s].0, if i < b.len() { b[i].0 } else { text.len() });
            let n = number(&text[from..to]);
            if n < 1 || n > count as i64 {
                continue;
            }
            if from > at {
                out.push((text[at..from].to_string(), 0));
            }
            out.push((text[from..to].to_string(), n as usize));
            at = to;
        }
        if at < text.len() || out.is_empty() {
            out.push((text[at..].to_string(), 0));
        }
        out
    }
}

/// How a paragraph style looks in a document.
#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    pub font: String,
    pub size_pt: f32,
    pub color: i32,
    pub bold: bool,
    pub italic: bool,
    pub before: f32,
    pub after: f32,
    pub line: f32,
    pub align: i32,
    pub rule_below: i32,
    pub contextual: bool,
    /// The named style behind an automatic style of an OpenDocument file, as a number; 0 where the style has its own name.
    /// `contextual` counts by this one.
    pub kin: u32,
    /// Pagination of the style: keep with the next paragraph, keep the lines together, widow and orphan control.
    pub keep_next: bool,
    pub keep_lines: bool,
    pub widow: bool,
    /// Paragraphs of this style have no line numbers.
    pub no_line_numbers: bool,
    /// Indents, tab stops and lines of the style.
    pub geo: Option<std::sync::Arc<geo::Geo>>,
}

impl Default for Look {
    fn default() -> Self {
        Look {
            font: "Calibri".into(),
            size_pt: 11.0,
            color: 0,
            bold: false,
            italic: false,
            before: 0.0,
            after: 8.0,
            line: 1.08,
            align: -1,
            rule_below: 0,
            contextual: false,
            kin: 0,
            keep_next: false,
            keep_lines: false,
            widow: false,
            no_line_numbers: false,
            geo: None,
        }
    }
}

/// Page size and margins in points (A4 with 1" margins by default), and newspaper columns.
#[derive(Clone, Debug, PartialEq)]
pub struct PageSetup {
    pub w: f32,
    pub h: f32,
    pub left: f32,
    pub right: f32,
    pub top: f32,
    pub bottom: f32,
    pub cols: i32,
    pub col_gap: f32,
    pub line_numbers: bool,
    /// Only each n-th line shows its number (0 and 1: every line).
    pub line_step: i32,
    /// The line numbers start again at 1 on each page.
    pub line_restart: bool,
    /// The colour of the pages, ARGB (0: none, white paper).
    pub color: i32,
    /// From the edge of the paper to the header and to the footer.
    pub head_at: f32,
    pub foot_at: f32,
    /// The space that a header or footer that grows into the text keeps to it (Word keeps none).
    pub head_gap: f32,
    pub foot_gap: f32,
    /// What a Word file says of the section and the app does not show (how it starts, borders, the first page number).
    pub more: Option<std::sync::Arc<str>>,
    /// What the file says of the columns beside `cols` and `col_gap`. It holds while `cols` is the number that it came with.
    pub columns: Option<std::sync::Arc<Columns>>,
    /// The lines around the page.
    pub borders: Option<std::sync::Arc<PageBorders>>,
}

/// The lines around a page.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct PageBorders {
    /// Top, left, bottom, right, as [`geo::Geo::rules`]. A width of 0: no line.
    pub sides: [geo::Rule; 4],
    /// The space of a line is that to the edge of the paper, and not to the text.
    pub of_sheet: bool,
    /// The pages of the section that have them: 0 all, 1 the first, 2 all but the first.
    pub pages: u8,
    /// They lie under the text and its objects, and not over them.
    pub behind: bool,
}

impl PageBorders {
    /// Lines around a page, or nothing where no side has one.
    pub(crate) fn of(sides: [geo::Rule; 4], of_sheet: bool, pages: u8, behind: bool) -> Option<std::sync::Arc<PageBorders>> {
        sides.iter().any(|s| s.width > 0.0).then(|| std::sync::Arc::new(PageBorders { sides, of_sheet, pages: pages.min(2), behind }))
    }
}

/// Columns of text that are not just up to four of one width.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Columns {
    /// How many there are. The app shows and sets at most four (`PageSetup::cols`).
    pub count: u16,
    /// The width of each and the gap after it. Empty: all have one width, with `PageSetup::col_gap` between them.
    pub each: Vec<[f32; 2]>,
    /// A line stands between the columns.
    pub line: bool,
}

impl Columns {
    /// Word has no more columns than this.
    pub const MOST: i32 = 45;

    /// The columns of a file, or nothing where the page says all of it. Widths that are not for all columns are left out.
    pub(crate) fn of(count: i32, each: Vec<[f32; 2]>, line: bool) -> Option<std::sync::Arc<Columns>> {
        let count = count.clamp(1, Columns::MOST);
        let sane = |v: f32, lo: f32| if v.is_finite() { v.clamp(lo, 4320.0) } else { lo };
        let mut each: Vec<[f32; 2]> = if each.len() == count as usize { each.into_iter().map(|[w, gap]| [sane(w, 1.0), sane(gap, 0.0)]).collect() } else { Vec::new() };
        if let Some(last) = each.last_mut() {
            last[1] = 0.0;
        }
        (count > 4 || line || !each.is_empty()).then(|| std::sync::Arc::new(Columns { count: count as u16, each, line }))
    }
}

impl Default for PageSetup {
    fn default() -> Self {
        PageSetup { w: 595.3, h: 841.9, left: 72.0, right: 72.0, top: 72.0, bottom: 72.0, cols: 1, col_gap: 36.0, line_numbers: false, line_step: 1, line_restart: true, color: 0, head_at: 36.0, foot_at: 36.0, head_gap: 0.0, foot_gap: 0.0, more: None, columns: None, borders: None }
    }
}

impl PageSetup {
    /// What the file says of the columns, while the number of them is that of the file.
    pub(crate) fn own_columns(&self) -> Option<&Columns> {
        self.columns.as_deref().filter(|c| i32::from(c.count).clamp(1, 4) == self.cols.clamp(1, 4))
    }

    /// The width of each column of text and the gap after it.
    pub fn columns(&self) -> Vec<[f32; 2]> {
        let own = self.own_columns();
        let n = own.map_or(self.cols.clamp(1, 4), |c| i32::from(c.count).clamp(1, Columns::MOST)) as usize;
        let text = self.text_width();
        if n < 2 {
            return vec![[text, 0.0]];
        }
        if let Some(c) = own.filter(|c| c.each.len() == n) {
            return c.each.clone();
        }
        let gap = self.col_gap.clamp(0.0, PageSetup::widest_gap(text, n as i32));
        let w = (text - gap * (n - 1) as f32) / n as f32;
        (0..n).map(|k| [w, if k + 1 < n { gap } else { 0.0 }]).collect()
    }

    /// The outer corners of the lines around the page: left, top, right, bottom. Where a side has no line, the others end at the text.
    pub fn border_box(&self) -> Option<[f32; 4]> {
        let b = self.borders.as_deref()?;
        let text = [self.top, self.left, self.bottom, self.right];
        // From the edge of the paper to the outer side of the line.
        let far = |k: usize| {
            let (s, lim) = (b.sides[k], if k % 2 == 0 { self.h } else { self.w } / 2.0);
            let v = if s.width <= 0.0 { text[k] } else if b.of_sheet { s.space } else { text[k] - s.space - s.width };
            if v.is_finite() { v.clamp(0.0, lim.max(0.0)) } else { 0.0 }
        };
        Some([far(geo::LEFT), far(geo::TOP), self.w - far(geo::RIGHT), self.h - far(geo::BOTTOM)])
    }

    /// Whether a line stands between the columns.
    pub fn column_line(&self) -> bool {
        self.own_columns().is_some_and(|c| c.line && c.count > 1)
    }

    pub fn text_width(&self) -> f32 {
        (self.w - self.left - self.right).max(72.0)
    }

    /// Where the section starts: 0 on a new page, 1 where the one before it ends, 2 on an even page, 3 on an odd one.
    pub fn starts(&self) -> u8 {
        let kind = self.more.as_deref().and_then(|m| m.split("<w:type").nth(1)).and_then(|t| t.split('>').next()).unwrap_or("");
        if kind.contains("\"continuous\"") { 1 } else if kind.contains("\"evenPage\"") { 2 } else if kind.contains("\"oddPage\"") { 3 } else { 0 }
    }

    /// The height of the lines of the grid that text stands on, in points (0: none).
    pub fn grid(&self) -> f32 {
        let Some(x) = self.more.as_deref().and_then(|m| m.split("<w:docGrid").nth(1)).and_then(|t| t.split('>').next()) else { return 0.0 };
        let attr = |k: &str| x.split(&format!("{k}=\"")).nth(1).and_then(|v| v.split('"').next());
        let high = attr("w:linePitch").and_then(|v| v.parse::<f32>().ok()).filter(|v| *v > 0.0).map_or(0.0, |v| (v / 20.0).clamp(1.0, 500.0));
        if matches!(attr("w:type"), Some("lines" | "linesAndChars" | "snapToChars")) { high } else { 0.0 }
    }

    /// The number of the first page of the section, where the file says it.
    pub fn first_number(&self) -> Option<i32> {
        hf::numbering(self).0
    }

    /// Where the text stands on a page that it does not fill: 0 at the top, 1 in the middle, 2 from the top to the bottom, 3 at the bottom.
    pub fn stands(&self) -> u8 {
        let at = self.more.as_deref().and_then(|m| m.split("<w:vAlign").nth(1)).and_then(|t| t.split('>').next()).unwrap_or("");
        if at.contains("\"center\"") { 1 } else if at.contains("\"both\"") { 2 } else if at.contains("\"bottom\"") { 3 } else { 0 }
    }

    /// The widest gap between `cols` text columns on `text` points: a third of the text, and the columns keep half of it (four
    /// columns with a gap of a third each had no width left).
    pub(crate) fn widest_gap(text: f32, cols: i32) -> f32 {
        (text / 3.0).min(text / 2.0 / (cols - 1).max(1) as f32)
    }
}

/// The looks of a document: by the file's style ids and by app style, and the page.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Looks {
    pub by_style: Vec<(PStyle, Look)>,
    pub by_id: Vec<(String, Look)>,
    /// The names that a Word file gives its styles, by their ids: Word in German has the id "berschrift1" for "heading 1".
    pub names: Vec<(String, String)>,
    pub page: PageSetup,
    /// The file's own bullet mark for each list level ("" where it gives none). Empty: the app's marks.
    pub bullets: Vec<String>,
    /// The space between two paragraphs is that under the first and that over the second together. Without it the larger of the
    /// two counts, as in Word since 2013.
    pub add_space: bool,
    /// The lines in tables stand on the grid of the page too.
    pub grid_cells: bool,
    /// The space under the last paragraph of a cell is left out, as in old text files.
    pub tight_cells: bool,
    /// Only the file says which paragraphs start at the right, not the letters in them.
    pub told_sides: bool,
    /// The endnotes start on a page of their own.
    pub end_page: bool,
    /// The space over a paragraph is left out where a page break puts it at the top of a page, as in Word since 2013.
    pub skip_top: bool,
    /// The first paragraph of a page, a cell or a header has no space over it.
    pub bare_top: bool,
    /// The distance of the tab stops that no paragraph sets, in points (0: half an inch).
    pub tab: f32,
}

impl Looks {
    pub fn style(&self, s: PStyle) -> Option<&Look> {
        self.by_style.iter().find(|(k, _)| *k == s).map(|(_, l)| l)
    }

    pub fn id(&self, id: &str) -> Option<&Look> {
        self.by_id.iter().find(|(k, _)| k == id).map(|(_, l)| l)
    }

    /// The name of a style in the file, where that is not its id.
    pub fn name(&self, id: &str) -> Option<&str> {
        self.names.iter().find(|(k, _)| k == id).map(|(_, n)| n.as_str())
    }

    pub fn body(&self) -> Look {
        self.style(PStyle::Body).cloned().unwrap_or_default()
    }

    pub fn of(&self, p: &Para) -> Look {
        p.style_id.as_deref().and_then(|i| self.id(i)).or_else(|| self.style(p.style)).cloned().unwrap_or_else(|| self.body())
    }

    /// A modern Word document (Calibri 11, blue Calibri Light headings): new, .txt and .md files.
    pub fn default_looks() -> Looks {
        let l = Look::default;
        let light = |size: f32| Look { font: "Calibri Light".into(), size_pt: size, ..l() };
        // Word's heading styles keep with the next paragraph and keep their lines together.
        let head = || Look { keep_next: true, keep_lines: true, ..l() };
        Looks {
            by_style: vec![
                (PStyle::Body, l()),
                (PStyle::Title, Look { after: 0.0, line: 1.0, ..light(28.0) }),
                (PStyle::H1, Look { color: 0xFF2F5496u32 as i32, before: 12.0, after: 0.0, keep_next: true, keep_lines: true, ..light(16.0) }),
                (PStyle::H2, Look { color: 0xFF2F5496u32 as i32, before: 2.0, after: 0.0, keep_next: true, keep_lines: true, ..light(13.0) }),
                (PStyle::H3, Look { color: 0xFF1F3763u32 as i32, before: 2.0, after: 0.0, keep_next: true, keep_lines: true, ..light(12.0) }),
                (PStyle::Subtitle, Look { size_pt: 11.0, color: 0xFF5A5A5Au32 as i32, after: 8.0, ..l() }),
                (PStyle::H4, Look { font: "Calibri Light".into(), italic: true, color: 0xFF2F5496u32 as i32, before: 2.0, after: 0.0, ..head() }),
                (PStyle::Code, Look { font: "Consolas".into(), size_pt: 10.0, after: 0.0, line: 1.0, ..l() }),
                (PStyle::Quote, Look { italic: true, color: 0xFF404040u32 as i32, before: 10.0, after: 8.0, ..l() }),
                (PStyle::Bullet, Look { after: 0.0, ..l() }),
                (PStyle::Number, Look { after: 0.0, ..l() }),
                (PStyle::H5, Look { font: "Calibri Light".into(), italic: true, color: 0xFF2F5496u32 as i32, before: 2.0, after: 0.0, ..head() }),
                (PStyle::H6, Look { font: "Calibri Light".into(), color: 0xFF595959u32 as i32, before: 2.0, after: 0.0, ..head() }),
            ],
            by_id: Vec::new(),
            page: PageSetup::default(),
            bullets: Vec::new(),
            skip_top: true,
            ..Default::default()
        }
    }

    /// The bullet mark for a list level: the file's own mark when it has one, else the app's.
    pub fn bullet(&self, level: i32) -> String {
        let l = level.clamp(0, lists::MAX) as usize;
        match self.bullets.get(l) {
            Some(b) if !b.is_empty() => b.clone(),
            _ => lists::bullet(level).to_string(),
        }
    }
}

/// A comment on a paragraph (by index into `Doc::paras`).
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Comment {
    pub author: String,
    pub date: String,
    pub text: String,
    pub para: Option<usize>,
    pub quote: String,
    /// The comment this one answers (by index into `Doc::comments`); a reply sits on the paragraph of its thread.
    pub parent: Option<usize>,
    /// The comment is resolved (Word's "Resolve", Writer's "Resolved").
    pub done: bool,
    /// Its name in the file. The runs that it is about have it among their marks (`doc::comments`). Empty: a new comment.
    pub key: String,
    /// The comment as the file has it, with its formats.
    pub body: Option<std::sync::Arc<CommentBody>>,
}

/// What a file says of a comment and the app does not show, for the save.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct CommentBody {
    /// The text that the rest belongs to.
    pub text: String,
    pub initials: String,
    /// The paragraphs of a Word file.
    pub xml: String,
}

/// A whole document.
#[derive(Clone, Debug, PartialEq)]
pub struct Doc {
    pub paras: Vec<Para>,
    pub looks: Looks,
    pub header: String,
    pub footer: String,
    pub first_page: bool,
    pub first_header: String,
    pub first_footer: String,
    pub watermark: String,
    pub comments: Vec<Comment>,
    pub tracked_changes: i32,
    pub rev_author: String,
    pub footnotes: Vec<String>,
    /// What the file says of its notes besides their text, in their order.
    pub note_bodies: Vec<std::sync::Arc<notes_kept::NoteBody>>,
    pub bookmarks: Vec<Bookmark>,
    pub sections: Vec<SectionProps>,
    /// The picture and line of the header (the header text alone cannot hold them).
    pub header_art: HfArt,
    /// The picture and line of the footer.
    pub footer_art: HfArt,
    /// The fonts that the file carries inside it, so that the text shows in the font it was made with.
    pub fonts: Vec<DocFont>,
    /// The file was damaged: what is here is what could be read, and some of the document may be missing. The app opens such a
    /// file as a copy, so that a save does not write the part that was read over the whole file.
    pub damaged: bool,
    /// The variables that the fields of an OpenDocument file use, as its XML.
    pub field_decls: String,
    /// Endnote texts; endnote k is marked in the text as `endnotes::sup(k)` (superscript Roman numerals: ⁱ, ⁱⁱ, ⁱⁱⁱ...).
    pub endnotes: Vec<String>,
    /// Different odd and even pages: even pages show `even_header` and `even_footer` (Word's w:evenAndOddHeaders).
    pub even_odd: bool,
    pub even_header: String,
    pub even_footer: String,
    /// The headers and footers with their pictures, tab stops and tables ([`geo::hf_body`]).
    pub hf_bodies: Vec<geo::HfBody>,
    /// The theme of a Word file: charts and shapes that go back as they were take their colours and fonts from it.
    pub theme: Option<std::sync::Arc<object::Part>>,
}

/// A font that a file carries inside it (Word's "embed fonts"): plain TrueType or OpenType bytes,
/// with the obfuscation of the file removed.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct DocFont {
    pub family: String,
    pub bold: bool,
    pub italic: bool,
    pub data: Vec<u8>,
}

/// A picture and a line in a header or footer, for example a logo at the left and a thin line under the header.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct HfArt {
    pub pic: Option<Image>,
    /// The tab place of the picture, as `notes::tab_parts` numbers them: 0 left, 1 centre, 2 right.
    pub slot: i32,
    /// The colour ("RRGGBB") of the line under the header or over the footer; "" for no line.
    pub rule: String,
    /// The font, colour ("RRGGBB") and size in points of the header or footer text; "", "" and 0 for the defaults.
    pub font: String,
    pub color: String,
    pub size: f32,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Bookmark { pub name: String, pub para: Option<usize> }

#[derive(Clone, Debug, PartialEq, Default)]
pub struct SectionProps {
    pub header: String,
    pub footer: String,
    /// The other headers and footers of the section in its file. None: the section goes on with those of the document.
    pub heads: Option<std::sync::Arc<SectionHeads>>,
}

/// What a file says of the headers and footers of one section, after its default ones. Pairs hold the header and the footer.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct SectionHeads {
    /// The first page of the section has a header and footer of its own.
    pub first_page: bool,
    pub first: [String; 2],
    pub even: [String; 2],
}

/// Which paragraphs are not stand-ins of a picture that comes right after them.
fn seen(ps: &[Para]) -> Vec<bool> {
    ps.iter().enumerate().map(|(i, p)| !(p.stand_in && ps.get(i + 1).is_some_and(|q| q.image.is_some()))).collect()
}

impl Doc {
    /// A document with its stand-in paragraphs (for pictures written right after them) taken out and comment /
    /// bookmark paragraph indexes moved onto the picture paragraph, as the app model holds it.
    pub(crate) fn without_stand_ins(&self) -> std::borrow::Cow<'_, Doc> {
        let (doc, keep) = (self, seen(&self.paras));
        let in_cells = |p: &Para| p.table.as_ref().is_some_and(Table::has_stand_ins);
        if keep.iter().all(|k| *k) && !doc.paras.iter().any(in_cells) {
            return std::borrow::Cow::Borrowed(doc);
        }
        let mut out = doc.clone();
        // Old index -> new index; a dropped stand-in points at the picture that follows it.
        let mut map: Vec<Option<usize>> = vec![None; doc.paras.len()];
        let mut next = 0usize;
        for (i, k) in keep.iter().enumerate() {
            if *k {
                map[i] = Some(next);
                next += 1;
            }
        }
        for i in 0..doc.paras.len() {
            if map[i].is_none() {
                map[i] = (i + 1..doc.paras.len()).find_map(|j| map[j]);
            }
        }
        out.paras = doc.paras.iter().zip(&keep).filter(|(_, k)| **k).map(|(p, _)| p.clone()).collect();
        out.paras.iter_mut().filter(|p| in_cells(p)).filter_map(|p| p.table.as_mut()).for_each(Table::drop_stand_ins);
        if out.paras.is_empty() {
            out.paras.push(Para::default());
        }
        for b in &mut out.bookmarks {
            b.para = b.para.and_then(|i| map.get(i).copied().flatten());
        }
        for c in &mut out.comments {
            c.para = c.para.and_then(|i| map.get(i).copied().flatten());
        }
        std::borrow::Cow::Owned(out)
    }

    /// A document of these paragraphs (one empty paragraph when there are none).
    pub fn new(mut paras: Vec<Para>, looks: Looks) -> Doc {
        if paras.is_empty() {
            paras.push(Para::default());
        }
        Doc {
            paras,
            looks,
            header: String::new(),
            footer: String::new(),
            first_page: false,
            first_header: String::new(),
            first_footer: String::new(),
            watermark: String::new(),
            comments: Vec::new(),
            tracked_changes: 0,
            rev_author: "Author".into(),
            footnotes: Vec::new(),
            note_bodies: Vec::new(),
            bookmarks: Vec::new(),
            sections: Vec::new(),
            header_art: HfArt::default(),
            footer_art: HfArt::default(),
            fonts: Vec::new(),
            damaged: false,
            field_decls: String::new(),
            endnotes: Vec::new(),
            even_odd: false,
            even_header: String::new(),
            even_footer: String::new(),
            hf_bodies: Vec::new(),
            theme: None,
        }
    }

    /// The page of each section, in order. The last one is the page of the document.
    pub fn section_pages(&self) -> Vec<PageSetup> {
        let mut out: Vec<PageSetup> = self.paras.iter().filter(|p| p.section_break).map(|p| p.section_page.as_deref().unwrap_or(&self.looks.page).clone()).collect();
        out.push(self.looks.page.clone());
        out
    }

    pub fn has_revisions(&self) -> bool {
        changes::any(&self.paras)
    }

    /// Puts other paragraphs in; bookmarks and comments go to the new place of theirs (`place`).
    fn moved(&mut self, paras: Vec<Para>, place: &[usize]) {
        let last = paras.len().saturating_sub(1);
        let mv = |p: &mut Option<usize>| *p = p.and_then(|i| place.get(i).map(|&k| k.min(last)));
        self.bookmarks.iter_mut().for_each(|b| mv(&mut b.para));
        self.comments.iter_mut().for_each(|c| mv(&mut c.para));
        self.paras = paras;
    }

    /// Accepts or rejects every recorded change.
    pub fn settle_changes(&mut self, accept: bool) {
        if self.has_revisions() {
            let (paras, place) = changes::settle(std::mem::take(&mut self.paras), accept);
            self.moved(paras, &place);
        }
    }

    /// A copy with every tracked change accepted, for formats that cannot hold them.
    pub fn accepted(&self) -> std::borrow::Cow<'_, Doc> {
        if !self.has_revisions() {
            return std::borrow::Cow::Borrowed(self);
        }
        let mut d = self.clone();
        d.settle_changes(true);
        std::borrow::Cow::Owned(d)
    }

    /// The document without its hidden text, for a format that would show it (plain text, Markdown, web page, e-book).
    pub fn without_hidden(&self) -> std::borrow::Cow<'_, Doc> {
        fn any(ps: &[Para]) -> bool {
            ps.iter().any(|p| p.is_hidden() || p.runs.iter().any(|r| r.hidden) || p.table.as_ref().is_some_and(|t| t.rich.iter().any(|(_, c)| any(c))))
        }
        fn clean(ps: &mut Vec<Para>) {
            ps.retain(|p| !p.is_hidden());
            for p in ps {
                p.runs.retain(|r| !r.hidden);
                let Some(t) = &mut p.table else { continue };
                let kept: Vec<bool> = t.rich.iter().map(|((r, c), _)| t.rich_at(*r as usize, *c as usize).is_some()).collect();
                for (((r, c), cell), same) in t.rich.iter_mut().zip(kept) {
                    if same && any(cell) {
                        clean(cell);
                        if let Some(text) = t.rows.get_mut(*r as usize).and_then(|row| row.get_mut(*c as usize)) {
                            *text = rich_text(cell);
                        }
                    }
                }
            }
        }
        if !any(&self.paras) {
            return std::borrow::Cow::Borrowed(self);
        }
        let mut d = self.clone();
        // Bookmarks and comments name a paragraph by its place, so a hidden one leaves an empty place only at the end.
        let mut to = Vec::with_capacity(d.paras.len());
        let mut n = 0;
        for p in &d.paras {
            to.push(n);
            n += usize::from(!p.is_hidden());
        }
        let last = n.saturating_sub(1);
        let mv = |p: &mut Option<usize>| *p = p.and_then(|i| to.get(i).map(|&k| k.min(last)));
        d.bookmarks.iter_mut().for_each(|b| mv(&mut b.para));
        d.comments.iter_mut().for_each(|c| mv(&mut c.para));
        clean(&mut d.paras);
        if d.paras.is_empty() {
            d.paras.push(Para::default());
        }
        std::borrow::Cow::Owned(d)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct DocError(pub String);

impl std::fmt::Display for DocError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heading_5_and_6_indexes_and_outline() {
        // H5/H6 sit after Code: the indexes of the older styles are unchanged.
        assert_eq!(PStyle::Code.index(), 10);
        assert_eq!(PStyle::H5.index(), 11);
        assert_eq!(PStyle::H6.index(), 12);
        assert_eq!(PStyle::from_index(11), PStyle::H5);
        assert_eq!(PStyle::from_index(12), PStyle::H6);
        assert!(PStyle::H5.is_heading() && PStyle::H6.is_heading());
        assert_eq!((PStyle::H5.outline(), PStyle::H6.outline()), (5, 6));
        let looks = Looks::default_looks();
        assert!(looks.style(PStyle::H5).is_some_and(|l| l.italic));
        assert!(looks.style(PStyle::H6).is_some());
    }

    #[test]
    fn run_format_includes_underline_style_spacing_small_caps() {
        let a = Run::plain("x");
        assert_eq!((a.u_style, a.spacing, a.small_caps), (0, 0.0, false));
        assert!(!a.same_fmt(&Run { u: true, u_style: 3, ..a.clone() }));
        assert!(!a.same_fmt(&Run { spacing: 1.5, ..a.clone() }));
        assert!(!a.same_fmt(&Run { small_caps: true, ..a.clone() }));
        // Neighbours differing only in the new fields are not joined.
        let n = runs::norm(vec![Run { u: true, u_style: 1, ..Run::plain("a") }, Run { u: true, u_style: 2, ..Run::plain("b") }]);
        assert_eq!(n.len(), 2);
    }
}
