//! Round-2 small logic (picture headers, format detection, mail merge, snippets, platform
//! file/zip/font logic): thin wrappers over `documents_core::office_logic` / `platform_logic`.
//! The Kotlin classes keep their exact API and delegate here.

use documents_core::{office_logic as office, platform_logic as platform};
use crate::CoreError;

#[derive(uniffi::Record, Clone, Debug)]
pub struct PictureSizeRec {
    pub width: i32,
    pub height: i32,
}

#[uniffi::export]
pub fn picture_type(bytes: Vec<u8>) -> Option<String> {
    office::picture_type(&bytes).map(|s| s.to_string())
}

#[uniffi::export]
pub fn picture_size(bytes: Vec<u8>) -> Option<PictureSizeRec> {
    office::picture_size(&bytes).map(|(width, height)| PictureSizeRec { width, height })
}

#[uniffi::export]
pub fn format_ext(name: String) -> String {
    office::format_ext(&name)
}

#[uniffi::export]
pub fn format_variant(ext: String) -> Option<String> {
    office::format_variant(&ext).map(|s| s.to_string())
}

#[uniffi::export]
pub fn format_opens_as_copy(name: String, format: String) -> bool {
    office::format_opens_as_copy(&name, &format)
}

#[uniffi::export]
pub fn decode_text(bytes: Vec<u8>) -> String {
    office::decode_text(&bytes)
}

/// How a text file was written (encoding, byte-order mark, line end), for [encode_text] at Save.
#[uniffi::export]
pub fn text_form(bytes: Vec<u8>) -> i32 {
    office::text_form(&bytes)
}

/// Text in the form [text_form] read from the file.
#[uniffi::export]
pub fn encode_text(text: String, form: i32) -> Vec<u8> {
    office::encode_text(&text, form)
}

/// HTML as text, in the charset its <meta> names (else as [decode_text]).
#[uniffi::export]
pub fn decode_html(bytes: Vec<u8>) -> String {
    office::decode_html(&bytes)
}

#[uniffi::export]
pub fn is_html_head(bytes: Vec<u8>) -> bool {
    office::is_html_head(&bytes)
}

#[uniffi::export]
pub fn looks_binary(bytes: Vec<u8>) -> bool {
    office::looks_binary(&bytes)
}

#[uniffi::export]
pub fn flat_odf_kind(bytes: Vec<u8>) -> Option<String> {
    // Also "docx" for a Word document written as one XML file, so the app sends it to the Word reader.
    office::flat_odf_kind(&bytes).or_else(|| office::flat_word_kind(&bytes)).map(|s| s.to_string())
}

#[uniffi::export]
pub fn detect_format(
    name: String,
    head: Vec<u8>,
    html: bool,
    zip_kind: Option<String>,
    ole_kind: Option<String>,
    flat_kind: Option<String>,
    binary: bool,
) -> String {
    office::detect_format(
        &name,
        &head,
        html,
        zip_kind.as_deref(),
        ole_kind.as_deref(),
        flat_kind.as_deref(),
        binary,
    )
}

#[uniffi::export]
pub fn xml_escape(s: String) -> String {
    office::xml_escape(&s)
}

#[uniffi::export]
pub fn merge_field_names(texts: Vec<String>) -> Vec<String> {
    office::merge_field_names(&texts)
}

#[uniffi::export]
pub fn merge_fill(text: String, keys: Vec<String>, values: Vec<String>) -> String {
    office::merge_fill(&text, &keys, &values)
}

#[derive(uniffi::Record, Clone, Debug)]
pub struct MergeRecordsRec {
    pub names: Vec<String>,
    /// One value row per record, aligned to `names`.
    pub rows: Vec<Vec<String>>,
}

#[uniffi::export]
pub fn merge_records(grid: Vec<Vec<String>>) -> MergeRecordsRec {
    let (names, rows) = office::merge_records(&grid);
    MergeRecordsRec { names, rows }
}

#[uniffi::export]
pub fn plain_snippet(text: String, q: String, width: i32) -> Option<String> {
    office::plain_snippet(&text, &q, width.max(0) as usize)
}

// ------------------------------------------------------------------ platform

#[uniffi::export]
pub fn natural_key(s: String) -> String {
    platform::natural_key(&s)
}

#[uniffi::export]
pub fn file_sort_order(names: Vec<String>, sizes: Vec<i64>, times: Vec<i64>, types: Vec<String>, order: i32) -> Vec<i32> {
    platform::file_sort_order(&names, &sizes, &times, &types, order)
}

#[uniffi::export]
pub fn name_matches(name: String, query: String) -> bool {
    platform::name_matches(&name, &query)
}

#[uniffi::export]
pub fn safe_entry_name(raw: String) -> Option<String> {
    platform::safe_entry_name(&raw)
}

#[derive(uniffi::Record, Clone, Debug)]
pub struct ArchiveEntryRec {
    pub name: String,
    pub bytes: Vec<u8>,
}

#[derive(uniffi::Record, Clone, Debug)]
pub struct ZipWriteRec {
    pub bytes: Vec<u8>,
    pub written: i32,
    pub error: Option<String>,
}

#[uniffi::export]
pub fn zip_write(names: Vec<String>, datas: Vec<Vec<u8>>) -> ZipWriteRec {
    match platform::zip_write(&names, &datas) {
        Ok((bytes, written)) => ZipWriteRec { bytes, written, error: None },
        Err(e) => ZipWriteRec { bytes: Vec::new(), written: 0, error: Some(e) },
    }
}

#[derive(uniffi::Record, Clone, Debug)]
pub struct ZipReadRec {
    pub entries: Vec<ArchiveEntryRec>,
    pub error: Option<String>,
}

#[uniffi::export]
pub fn zip_read(bytes: Vec<u8>) -> ZipReadRec {
    match platform::zip_read(&bytes) {
        Ok(entries) => ZipReadRec {
            entries: entries.into_iter().map(|(name, bytes)| ArchiveEntryRec { name, bytes }).collect(),
            error: None,
        },
        Err(e) => ZipReadRec { entries: Vec::new(), error: Some(e) },
    }
}

#[uniffi::export]
pub fn is_zip(name: String, head: Vec<u8>) -> bool {
    platform::is_zip(&name, &head)
}

#[uniffi::export]
pub fn font_is(head: Vec<u8>) -> bool {
    platform::font_is(&head)
}

#[uniffi::export]
pub fn font_extension(head: Vec<u8>, name: String) -> String {
    platform::font_extension(&head, &name).to_string()
}

#[uniffi::export]
pub fn font_family_name(bytes: Vec<u8>) -> Option<String> {
    platform::font_family_name(&bytes)
}

/// The real format of a file from all of its bytes, with the name only as a hint: the zip, OLE2, flat ODF, HTML and
/// binary probes run in the core, so a platform without a zip or OLE2 reader (macOS) needs one call. Same answer as
/// `detect_format` with the probes that Formats.kt gathers.
#[uniffi::export]
pub fn detect_format_bytes(name: String, data: Vec<u8>) -> String {
    documents_core::detect::detect_format_bytes(&name, &data)
}

/// A flat OpenDocument file (one XML file) as the zipped package that `read_ods`, `read_odt` and `odp_read` take.
#[uniffi::export]
pub fn flat_odf_zip(bytes: Vec<u8>) -> Result<Vec<u8>, CoreError> {
    documents_core::detect::flat_odf_zip(&bytes).map_err(CoreError::new)
}
