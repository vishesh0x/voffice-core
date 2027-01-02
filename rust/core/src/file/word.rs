//! Word-processor files: the core's reader and writer for each format.

use super::Problem;
use crate::doc::{docx, odt, rtf, Doc};
use crate::docs::{bridge, epub, epub_read, html};
use crate::{detect, legacy, mht, office_logic, office_more, text_doc};

/// True for a flat OpenDocument file (one XML file, not a zip package).
pub(crate) fn is_flat(bytes: &[u8]) -> bool {
    !bytes.starts_with(b"PK") && office_logic::flat_odf_kind(bytes).is_some()
}

/// The zip package of an OpenDocument file, also for a flat one.
pub(crate) fn odf_package(bytes: &[u8]) -> Result<std::borrow::Cow<'_, [u8]>, Problem> {
    if is_flat(bytes) {
        Ok(detect::flat_odf_zip(bytes).map_err(Problem::core)?.into())
    } else {
        Ok(bytes.into())
    }
}

pub fn read(bytes: &[u8], format: &str) -> Result<Doc, Problem> {
    let e = |e: crate::doc::DocError| Problem::core(e.0);
    match office_more::read_doc_kind(format) {
        // Tracked changes stay marked, so that the person decides about them.
        0 => docx::read_whole(bytes, false, true).map_err(e),
        1 => odt::read_whole(&odf_package(bytes)?).map_err(e),
        2 => rtf::read(bytes).map_err(e),
        3 => legacy::read_doc(bytes).map_err(Problem::core),
        4 => Ok(bridge::to_doc(&match mht::mail_parts(bytes) {
            Some(parts) => html::from_mail(parts),
            None => html::from_html(&office_logic::decode_html(bytes)),
        }, None)),
        5 => Ok(text_doc::text_file_to_doc(bytes, true)),
        7 => Ok(bridge::to_doc(&epub_read::read_epub(bytes).map_err(Problem::core)?, None)),
        _ => Ok(text_doc::text_file_to_doc(bytes, false)),
    }
}

/// The bytes of the document in the format that the extension of `name` asks for. `format` and `form` are those of the
/// opened file: a text file keeps its encoding and line ends.
pub fn write(doc: &Doc, format: &str, form: i32, name: &str) -> Result<Vec<u8>, Problem> {
    let plan = office_more::write_doc_plan(name);
    let form = if matches!(format, "md" | "txt") { form } else { 0 };
    let accepted;
    let doc = if plan.accept {
        accepted = doc.accepted();
        accepted.as_ref()
    } else {
        doc
    };
    // Hidden text stays hidden only in a format that knows it.
    let shown;
    let doc = if matches!(plan.action, 0 | 1 | 4 | 5) {
        shown = doc.without_hidden();
        shown.as_ref()
    } else {
        doc
    };
    let flat;
    let doc = if matches!(plan.action, 0 | 1 | 3 | 4 | 5) {
        flat = doc.without_objects(plan.action == 3);
        flat.as_ref()
    } else {
        doc
    };
    Ok(match plan.action {
        0 => text_doc::doc_to_text_file(doc, true, form),
        1 => text_doc::doc_to_text_file(doc, false, form),
        2 => odt::write(doc),
        3 => rtf::write(doc),
        4 => office_more::html_write(doc, &plan.title).into_bytes(),
        5 => {
            let now = super::utc_stamp(std::time::SystemTime::now());
            let id = format!("urn:voffice:{}", super::short_hash(format!("{}{now}", plan.title).as_bytes()));
            epub::write_epub(&bridge::from_doc(doc), &plan.epub_title, "en", &id, &now).map_err(Problem::core)?
        }
        _ => docx::write(doc),
    })
}

/// A new document from one of the core's templates ("blank", "letter", ...), with the date of today.
pub fn template(id: &str) -> Doc {
    office_more::template_doc_on(id, office_more::Day::today())
}
