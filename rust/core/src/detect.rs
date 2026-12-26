//! Format detection from the whole file in memory: the probes that Formats.kt gathers with its stream opener (zip
//! entries, OLE2 streams, flat ODF, HTML, binary), done here so a platform without a zip or OLE reader of its own
//! (the macOS app) gets the same answer from one call. The decision rules stay in `office_logic::detect_format`.

use std::io::{Cursor, Read, Write};

use crate::legacy::Cfb;
use crate::office_logic::{detect_format, flat_odf_kind, flat_word_kind, is_html_head, looks_binary};
use crate::office_more::{flat_odf_package, format_probes, ole_package_kind, zip_package_kind};

/// The real format of a file ("docx", "xlsx", "pptx", "odt", "ods", "odp", "doc", "xls", "ppt", "rtf", "pdf", "csv",
/// "md", "txt", "html", "epub", "image", "unsupported" ...), from its bytes, with the name only as a hint. Gives the
/// same answer as Formats.detect on Android for the same name and bytes.
pub fn detect_format_bytes(name: &str, data: &[u8]) -> String {
    let head = &data[..data.len().min(16)];
    let probes = format_probes(head);
    let zip = probes & 1 != 0;
    let ole = probes & 2 != 0;
    let known = probes & 4 != 0;
    // A table of a web site with the name of a sheet is a sheet.
    let sheet_name = matches!(crate::office_logic::format_ext(name).as_str(), "xls" | "xlt" | "xlsx" | "xlsm" | "xlsb");
    if !known && sheet_name && crate::html_sheet::is_sheet(data) {
        return "xls".into();
    }
    let html = !known && is_html_head(&data[..data.len().min(1024)]);
    let zip_kind = if zip { zip_kind(data) } else { None };
    let ole_kind = if ole { ole_kind(data) } else { None };
    let flat_kind = if known { None } else { flat_odf_kind(data).or_else(|| flat_word_kind(data)) };
    let binary = !known && looks_binary(&data[..data.len().min(4096)]);
    detect_format(name, head, html, zip_kind, ole_kind, flat_kind, binary)
}

/// The kind a zip package names itself as: its first 40 entries in order, with the text of `mimetype` and
/// `[Content_Types].xml`, the same scan as Formats.zipKind (a naming entry ends it).
fn zip_kind(data: &[u8]) -> Option<&'static str> {
    let mut archive = zip::ZipArchive::new(Cursor::new(data)).ok()?;
    let mut names: Vec<String> = Vec::new();
    let mut contents: Vec<String> = Vec::new();
    for i in 0..archive.len().min(40) {
        let mut entry = archive.by_index(i).ok()?;
        let name = entry.name().ok()?.to_string();
        let cap: u64 = match name.as_str() {
            "mimetype" => 200,
            "[Content_Types].xml" => 2_000_000,
            _ => 0,
        };
        let mut buf = Vec::new();
        if cap > 0 {
            // A damaged entry reads as empty text, as a failed read did in Kotlin.
            let _ = entry.by_ref().take(cap).read_to_end(&mut buf);
        }
        let naming = cap > 0;
        names.push(name);
        contents.push(String::from_utf8_lossy(&buf).into_owned());
        let kind = zip_package_kind(&names, &contents);
        if kind.is_some() || naming {
            return kind;
        }
    }
    None
}

/// The legacy kind of an OLE2 file, probed in the same order as Formats.oleKind.
fn ole_kind(data: &[u8]) -> Option<&'static str> {
    let cfb = Cfb::new(data.to_vec()).ok()?;
    let kinds = ["WordDocument", "PowerPoint Document", "Workbook", "Book"];
    // An old Word document in an Excel workbook has its streams in the same file: the file is what stands at the top.
    if let Some(k) = kinds.iter().find(|n| cfb.has_own(n)) {
        return ole_package_kind(&[k.to_string()]);
    }
    let mut names: Vec<String> = Vec::new();
    if cfb.open("WordDocument").is_some() {
        names.push("WordDocument".into());
    } else if cfb.open("PowerPoint Document").is_some() {
        names.push("PowerPoint Document".into());
    } else if cfb.open("Workbook").is_some() {
        names.push("Workbook".into());
    } else if cfb.open("Book").is_some() {
        names.push("Book".into());
    }
    ole_package_kind(&names)
}

/// A flat OpenDocument file (.fodt/.fods/.fodp, one XML file) as the zipped package the ODF readers take
/// (FlatOdf.toZip on Android): `mimetype` first and stored, the other parts compressed.
pub fn flat_odf_zip(bytes: &[u8]) -> Result<Vec<u8>, String> {
    let entries = flat_odf_package(bytes)?;
    let err = |e: zip::result::ZipError| e.to_string();
    let io = |e: std::io::Error| e.to_string();
    let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let stored = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    let deflated = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    for (name, data) in entries {
        z.start_file(name.as_str(), if name == "mimetype" { stored } else { deflated }).map_err(err)?;
        z.write_all(&data).map_err(io)?;
    }
    let cursor = z.finish().map_err(err)?;
    Ok(cursor.into_inner())
}
