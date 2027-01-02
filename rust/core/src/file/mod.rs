//! Files as the apps see them: which editor a format belongs to, opening from bytes, what a save must know about the
//! file that was opened, what a save drops, and the formats that Save As offers. Reading and writing on the disk is the
//! part of the app, because each system has its own way (paths, permissions, content providers, sandboxes).

pub mod convert;
pub mod deck;
pub mod lock;
pub mod pdf;
pub mod protect;
pub mod word;
pub mod workbook;

use crate::error::{kind_of, ErrorKind};
use crate::{detect, office_logic, save_loss};
use protect::Protection;
use sha2::{Digest, Sha256};
use std::time::{SystemTime, UNIX_EPOCH};

/// The kinds of window that Voffice has. Each kind has its own editor and its own colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Family {
    Word,
    Sheet,
    Slides,
    Pdf,
    Picture,
}

impl Family {
    /// The family of a format name that the core gives ("docx", "xlsx", ...).
    pub fn of(format: &str) -> Option<Family> {
        Some(match format {
            "docx" | "odt" | "rtf" | "doc" | "md" | "txt" | "html" | "epub" => Family::Word,
            "xlsx" | "ods" | "csv" | "xls" => Family::Sheet,
            "pptx" | "odp" | "ppt" => Family::Slides,
            "pdf" => Family::Pdf,
            "image" => Family::Picture,
            _ => return None,
        })
    }

    /// The family that a file name points to, without a look at the file (for lists).
    pub fn of_name(name: &str) -> Option<Family> {
        let ext = office_logic::format_ext(name);
        let base = office_logic::format_variant(&ext).unwrap_or(&ext);
        Family::of(base).or(match base {
            "png" | "jpg" | "jpeg" | "gif" | "bmp" | "webp" | "tif" | "tiff" => Some(Family::Picture),
            _ => None,
        })
    }
}

/// Every extension that the Open dialog and the desktop file list.
pub const READABLE: &[&str] = &[
    "docx", "docm", "dotx", "dotm", "doc", "dot", "wps", "odt", "ott", "fodt", "sxw", "stw", "rtf", "md", "markdown", "txt", "html", "htm", "xhtml", "mht", "mhtml", "epub",
    "xlsx", "xlsm", "xltx", "xltm", "xlsb", "xls", "xlt", "ods", "ots", "fods", "sxc", "stc", "csv", "tsv", "slk", "dif",
    "pptx", "pptm", "potx", "potm", "ppsx", "ppsm", "ppt", "pps", "pot", "odp", "otp", "fodp", "sxi", "sti",
    "pdf", "png", "jpg", "jpeg", "gif", "bmp", "webp", "tif", "tiff",
];

/// Why a file did not open or save. The text is for the person who reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Problem {
    /// The file has a password and none was given.
    PasswordNeeded,
    WrongPassword,
    Message(String),
}

impl Problem {
    pub fn new(m: impl Into<String>) -> Problem {
        Problem::Message(m.into())
    }

    /// A core error text as a problem. The core gives readable sentences, so they are shown as they are.
    pub fn core(m: String) -> Problem {
        match kind_of(&m) {
            ErrorKind::PasswordRequired if !m.contains("DRM") => Problem::PasswordNeeded,
            ErrorKind::WrongPassword => Problem::WrongPassword,
            _ => Problem::Message(m),
        }
    }
}

impl std::fmt::Display for Problem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Problem::PasswordNeeded => "This file is protected with a password.",
            Problem::WrongPassword => "That password does not open this file.",
            Problem::Message(m) => m,
        })
    }
}

impl std::error::Error for Problem {}

/// Whole-file reads have a limit, as on Android, so that a very large file gives a message and does not fill the memory.
pub const MAX_BYTES: u64 = 1_000_000_000;

/// The content of an open file, in the core's own models.
pub enum Content {
    Word(Box<crate::doc::Doc>),
    Sheet(workbook::Workbook),
    Slides(deck::DeckFile),
    /// The (unlocked) bytes of the PDF; every PDF tool of the core takes bytes and gives bytes.
    Pdf(Vec<u8>),
    Picture(Vec<u8>),
}

impl Content {
    /// The fonts that the file carries. A program that draws the file makes them ready first.
    pub fn fonts(&self) -> &[crate::doc::DocFont] {
        match self {
            Content::Word(d) => &d.fonts,
            Content::Sheet(w) => &w.fonts,
            Content::Slides(d) => &d.fonts,
            Content::Pdf(_) | Content::Picture(_) => &[],
        }
    }

    pub fn family(&self) -> Family {
        match self {
            Content::Word(_) => Family::Word,
            Content::Sheet(_) => Family::Sheet,
            Content::Slides(_) => Family::Slides,
            Content::Pdf(_) => Family::Pdf,
            Content::Picture(_) => Family::Picture,
        }
    }
}

/// What a save must know about the file that was opened.
#[derive(Clone, Default)]
pub struct Origin {
    /// The format as the core named it ("docx", "md", ...).
    pub format: String,
    /// The file as it was opened, without its password (for the check of what a save drops).
    pub original: std::sync::Arc<Vec<u8>>,
    /// The password that opened the file. A save in the same format protects the file with it again.
    pub password: Option<String>,
    /// A protected OpenDocument file in the form of LibreOffice 24.8 and later. A save keeps the form.
    pub wholesome: bool,
    /// Encoding, byte-order mark and line ends of a text file.
    pub text_form: i32,
    /// Save must ask for a new name: an old format, a template, or a damaged file of which only a part was read.
    pub as_copy: bool,
    /// The file was damaged and the content is what could be read.
    pub damaged: bool,
    /// The macros after the person changed them. A save puts them into the file.
    pub macros: Option<std::sync::Arc<crate::macros::Project>>,
}

impl Origin {
    pub fn new_file(format: &str) -> Origin {
        Origin { format: format.into(), ..Default::default() }
    }
}

/// The package that the readers open, for a file of an older or a binary kind: OpenOffice 1 as OpenDocument, .xlsb as .xlsx,
/// .ppt as .pptx with its masters and effects. None: the file goes to its reader as it is. For apps that call the readers
/// themselves; [`open_bytes`] does this too.
pub fn modern(bytes: &[u8]) -> Option<Vec<u8>> {
    if bytes.starts_with(b"PK") {
        return crate::ooo1::to_opendocument(bytes).or_else(|| crate::xlsb::from_binary(bytes));
    }
    if bytes.starts_with(&[0xD0, 0xCF, 0x11, 0xE0]) {
        return crate::legacy::ppt_package(bytes).ok().flatten().filter(|p| crate::slides::pptx::PptxDoc::from_bytes(p).is_ok());
    }
    None
}

/// Reads a file from its bytes; `name` is only a hint for the format.
pub fn open_bytes(name: &str, bytes: Vec<u8>, password: Option<&str>) -> Result<(Content, Origin), Problem> {
    // An empty text file or table is a file without words. Every other format has something in it.
    if bytes.is_empty() && !is_plain_text(&office_logic::format_ext(name)) {
        return Err(Problem::new("This file is empty."));
    }
    let mut used = None;
    let mut wholesome = false;
    let kind = Protection::of(&bytes);
    let free = kind.filter(|_| password.is_none_or(str::is_empty)).and_then(|k| k.open_free(&bytes));
    let bytes = if let Some(b) = free {
        b
    } else if let Some(kind) = kind {
        let p = password.filter(|p| !p.is_empty()).ok_or(Problem::PasswordNeeded)?;
        used = Some(p.to_string());
        wholesome = kind == Protection::OpenDocumentWhole;
        kind.open(&bytes, p).map_err(Problem::core)?
    } else {
        bytes
    };
    // A file of OpenOffice 1 goes on as the OpenDocument file that says the same.
    let bytes = crate::ooo1::to_opendocument(&bytes).unwrap_or(bytes);
    let format = detect::detect_format_bytes(name, &bytes);
    // A binary Excel file goes on as the .xlsx package that says the same.
    let bytes = if format == "xlsx" { crate::xlsb::from_binary(&bytes).unwrap_or(bytes) } else { bytes };
    let unsupported = || Problem::new("Voffice cannot open this type of file.");
    let family = Family::of(&format).ok_or_else(unsupported)?;
    // A file with macros keeps its own format, so a save goes back into it with the macros.
    let own = office_logic::format_ext(name);
    let own = matches!((own.as_str(), format.as_str()), ("docm", "docx") | ("xlsm", "xlsx") | ("pptm", "pptx")).then_some(own);
    let mut origin = Origin {
        as_copy: office_logic::format_opens_as_copy(name, &format) && !matches!(family, Family::Pdf | Family::Picture),
        format,
        wholesome,
        ..Default::default()
    };
    let content = match family {
        Family::Word => {
            let doc = word::read(&bytes, &origin.format)?;
            origin.damaged = doc.damaged;
            if matches!(origin.format.as_str(), "txt" | "md") {
                origin.text_form = office_logic::text_form(&bytes);
            }
            Content::Word(Box::new(doc))
        }
        Family::Sheet => Content::Sheet(workbook::Workbook::read(&bytes, &origin.format)?),
        Family::Slides => Content::Slides(deck::DeckFile::read(&bytes, &origin.format)?),
        Family::Pdf => {
            let (plain, pw) = pdf::unlock(&bytes, password)?;
            used = pw;
            origin.original = std::sync::Arc::new(plain.clone());
            origin.password = used;
            return Ok((Content::Pdf(plain), origin));
        }
        Family::Picture => Content::Picture(bytes.clone()),
    };
    origin.damaged |= bytes.starts_with(b"PK\x03\x04") && crate::zip_salvage::is_damaged(&bytes);
    origin.as_copy |= origin.damaged;
    if let Some(own) = own {
        origin.format = own;
    }
    origin.original = std::sync::Arc::new(bytes);
    origin.password = used;
    Ok((content, origin))
}

/// The formats whose file can be empty.
fn is_plain_text(ext: &str) -> bool {
    matches!(ext, "txt" | "md" | "csv")
}

/// The bytes for a save, and what they do not keep from the file that was opened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Prepared {
    pub bytes: Vec<u8>,
    /// The file without its password, when `bytes` has one.
    pub plain: Option<Vec<u8>>,
    pub losses: Vec<save_loss::Loss>,
}

/// The content in the format that `name` asks for, checked against the original file. Writes nothing.
///
/// A save in the same package format goes through the core's save-loss report, which also puts parts back that the
/// writer does not know. A file that was opened with a password is protected again when its new format can hold one.
pub fn prepare(content: &mut Content, origin: &Origin, name: &str) -> Result<Prepared, Problem> {
    let ext = office_logic::format_ext(name);
    let saved = match content {
        Content::Word(d) => word::write(d, &origin.format, origin.text_form, name)?,
        Content::Sheet(w) => w.write(name)?,
        Content::Slides(d) => d.write(name)?,
        Content::Pdf(b) => match &origin.password {
            Some(p) => {
                let bytes = crate::pdf::protect(b, p).map_err(Problem::core)?;
                return Ok(Prepared { bytes, plain: Some(b.clone()), losses: Vec::new() });
            }
            None => b.clone(),
        },
        Content::Picture(b) => b.clone(),
    };
    if saved.is_empty() && !is_plain_text(&ext) {
        // A writer that fails gives no bytes. An empty file must never go over a good one.
        return Err(Problem::new("Voffice could not make the file. Your changes are still open and nothing was written."));
    }
    let mut out = Prepared { bytes: saved, plain: None, losses: Vec::new() };
    let kind = save_loss::PkgKind::from_name(name);
    let same = kind.is_some() && kind == save_loss::PkgKind::from_name(&origin.format);
    if kind.is_some() {
        let first: &[u8] = if same { &origin.original } else { &[] };
        let r = save_loss::report(name, first, out.bytes);
        out = Prepared { bytes: r.bytes, plain: None, losses: r.losses };
    }
    if ext == "rtf" && origin.format == "rtf" {
        (out.bytes, out.losses) = rtf_save(&origin.original, out.bytes);
    } else if !same {
        out.losses = save_loss::losses_in_format(&origin.format, &origin.original, name, &out.bytes);
        if let (Content::Sheet(w), "csv") = (&*content, ext.as_str()) {
            let before = w.book.sheets.len() as u32;
            if before > 1 {
                out.losses.push(save_loss::Loss { id: "sheets", before, after: 1 });
            }
        }
    }
    let wrong = |r| {
        Problem::new(match r {
            crate::macros::store::Refusal::Locked => "The macros of this file have a password. Voffice cannot change them.".to_string(),
            crate::macros::store::Refusal::Letter(c) => format!("The macros of this file cannot hold the letter “{c}”. Take it out of the macros and save again."),
            crate::macros::store::Refusal::Damaged => "The macros of this file are damaged. Voffice cannot change them.".to_string(),
        })
    };
    if let Some(b) = crate::macros::store::finish(&out.bytes, name, &origin.original, origin.macros.as_deref()).map_err(wrong)? {
        out.bytes = b;
        out.losses.retain(|l| l.id != "macros");
    } else if let Some(n) = origin.macros.as_ref().map(|p| p.modules.len() as u32).filter(|n| *n > 0) {
        // This kind of file holds no macros, or not those of this language.
        if !out.losses.iter().any(|l| l.id == "macros") {
            out.losses.push(save_loss::Loss { id: "macros", before: n, after: 0 });
        }
    }
    let kind = match ext.as_str() {
        "odt" | "ods" | "odp" if origin.wholesome => Some(Protection::OpenDocumentWhole),
        "odt" | "ods" | "odp" => Some(Protection::OpenDocument),
        e if holds_office_password(e) => Some(Protection::Office),
        _ => None,
    };
    if let (Some(p), Some(kind)) = (&origin.password, kind) {
        let locked = kind.close(&out.bytes, p).map_err(Problem::core)?;
        out.plain = Some(std::mem::replace(&mut out.bytes, locked));
    }
    Ok(out)
}

/// A save over an RTF file: the bytes with the title and author of the file, and what is not in them any more.
pub fn rtf_save(original: &[u8], saved: Vec<u8>) -> (Vec<u8>, Vec<save_loss::Loss>) {
    let bytes = crate::doc::rtf::keep_info(original, saved);
    let losses = crate::doc::rtf::lost(original, &bytes).into_iter().map(|(id, before, after)| save_loss::Loss { id, before, after }).collect();
    (bytes, losses)
}

/// The Office formats that can have a password.
fn holds_office_password(ext: &str) -> bool {
    matches!(ext, "docx" | "docm" | "xlsx" | "xlsm" | "pptx" | "pptm")
}

/// Whether a save under this name would drop the password that the file has now.
pub fn drops_password(origin: &Origin, name: &str) -> bool {
    let ext = office_logic::format_ext(name);
    origin.password.is_some() && !holds_office_password(&ext) && !matches!(ext.as_str(), "odt" | "ods" | "odp" | "pdf")
}

/// The words for one kind of content that a save drops. The names are the same as in the Android and Mac apps.
pub fn loss_name(id: &str) -> String {
    match id {
        "macros" => "Macros",
        "custom_xml" => "Custom XML data",
        "custom_properties" | "document_properties" => "Document properties",
        "embedded_objects" => "Embedded objects",
        "smartart" => "SmartArt graphics",
        "charts" => "Charts that Voffice cannot show",
        "form_controls" | "forms" => "Form controls",
        "digital_signatures" => "Digital signatures",
        "pivot_tables" => "Pivot tables",
        "excel_tables" => "Excel tables",
        "threaded_comments" => "Comment replies",
        "external_links" => "Links to other workbooks",
        "slicers" => "Slicers and timelines",
        "data_connections" => "Data connections and queries",
        "print_setup" => "Print settings",
        "shapes" | "text_boxes" => "Shapes and text boxes",
        "glossary" => "Building blocks",
        "equations" => "Equations (they stay as text)",
        "content_controls" => "Content controls",
        "fields" => "Fields",
        "headers_footers" => "Headers and footers for first or even pages",
        "format_changes" => "Recorded changes of formats, table rows, notes and text boxes",
        "database_ranges" => "Database ranges",
        "sections" => "Sections",
        "sheets" => "Other sheets",
        "indexes" => "Indexes and bibliographies",
        other => return other.replace('_', " "),
    }
    .into()
}

/// The list for the save dialog: at most `limit` lines, then "and 3 more".
pub fn loss_lines(losses: &[save_loss::Loss], limit: usize) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    let mut lines: Vec<String> = Vec::new();
    for l in losses {
        let name = loss_name(l.id);
        if names.contains(&name) {
            continue;
        }
        let lost = l.before.saturating_sub(l.after);
        lines.push(if l.before > 1 { format!("{name} ({lost})") } else { name.clone() });
        names.push(name);
    }
    if lines.len() > limit {
        let rest = lines.len() - limit;
        lines.truncate(limit);
        lines.push(format!("and {rest} more"));
    }
    lines
}

/// The formats that Save As offers for a family: (extension, name).
pub fn writable(family: Family) -> &'static [(&'static str, &'static str)] {
    match family {
        Family::Word => &[
            ("docx", "Word document"),
            ("docm", "Word document with macros"),
            ("odt", "OpenDocument text"),
            ("rtf", "Rich text"),
            ("md", "Markdown"),
            ("txt", "Plain text"),
            ("html", "Web page"),
            ("epub", "EPUB book"),
        ],
        Family::Sheet => &[("xlsx", "Excel workbook"), ("xlsm", "Excel workbook with macros"), ("ods", "OpenDocument spreadsheet"), ("csv", "CSV, the current sheet only")],
        Family::Slides => &[("pptx", "PowerPoint presentation"), ("pptm", "PowerPoint presentation with macros"), ("odp", "OpenDocument presentation")],
        Family::Pdf => &[("pdf", "PDF document")],
        Family::Picture => &[],
    }
}

/// The extension for a save of this file when the user gives none: the file's own when Voffice can write it, else the
/// main one of its family.
pub fn default_ext(family: Family, format: &str) -> &'static str {
    let all = writable(family);
    all.iter().find(|(e, _)| *e == format && *e != "epub").or(all.first()).map_or("", |(e, _)| e)
}

/// Sixteen hex digits that name a piece of data.
pub fn short_hash(data: &[u8]) -> String {
    Sha256::digest(data).iter().take(8).map(|b| format!("{b:02x}")).collect()
}

/// "2026-12-24T16:57:20Z".
pub fn utc_stamp(t: SystemTime) -> String {
    let secs = t.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
    let (days, s) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    // Days to a calendar date (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (d, m) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", s / 3600, s / 60 % 60, s % 60)
}
