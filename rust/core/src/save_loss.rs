//! What a save keeps and what it drops.
//!
//! The DOCX, XLSX, ODT and ODS writers make a new package from the model, so content that the model does not hold
//! (macros, custom data, external links, SmartArt ...) is not in the saved file. This
//! module does two things after the writer:
//!
//! 1. [`keep`] copies the parts that can go back unchanged from the original package into the saved one: custom XML
//!    data and custom document properties (OOXML), external links and data connections (XLSX), the glossary (DOCX),
//!    macros, document metadata and settings (OpenDocument), each with the references that make it reachable.
//! 2. [`losses`] counts the content of each kind in the original and in the saved package. Each kind that has fewer
//!    items after the save is a loss, so the app can warn before it writes over the original file.
//!
//! [`report`] does both: the bytes to write and the list of losses.

use crate::platform_logic::zip_read;
use crate::xml::{self, Node};
use std::collections::{BTreeMap, HashSet};

/// The package formats that this module knows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PkgKind {
    Docx,
    Xlsx,
    Pptx,
    Odt,
    Ods,
    Odp,
}

impl PkgKind {
    /// The kind for a file name or extension ("report.docx", "xlsm", ".ods").
    pub fn from_name(name: &str) -> Option<PkgKind> {
        let ext = name.rsplit('.').next().unwrap_or(name).to_ascii_lowercase();
        Some(match ext.as_str() {
            "docx" | "docm" | "dotx" | "dotm" => PkgKind::Docx,
            "xlsx" | "xlsm" | "xltx" | "xltm" => PkgKind::Xlsx,
            "pptx" | "pptm" | "potx" | "potm" | "ppsx" | "ppsm" => PkgKind::Pptx,
            "odt" | "ott" => PkgKind::Odt,
            "ods" | "ots" => PkgKind::Ods,
            "odp" | "otp" => PkgKind::Odp,
            _ => return None,
        })
    }

    pub(crate) fn ooxml(self) -> bool {
        matches!(self, PkgKind::Docx | PkgKind::Xlsx | PkgKind::Pptx)
    }
}

/// One kind of content that the saved file has less of than the original.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Loss {
    /// A stable name for the kind ("pivot_tables", "macros" ...): the app shows a translated text for it.
    pub id: &'static str,
    /// How many items of this kind the original has.
    pub before: u32,
    /// How many are left in the saved file.
    pub after: u32,
}

/// The result of [`report`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveReport {
    /// The saved package, with the parts that [`keep`] could put back.
    pub bytes: Vec<u8>,
    /// What the saved package still drops.
    pub losses: Vec<Loss>,
    /// The kinds of content that [`keep`] put back.
    pub kept: Vec<&'static str>,
}

pub(crate) type Entries = Vec<(String, Vec<u8>)>;

pub(crate) fn text(b: &[u8]) -> std::borrow::Cow<'_, str> {
    String::from_utf8_lossy(b)
}

pub(crate) fn lower(name: &str) -> String {
    name.to_ascii_lowercase()
}

fn count_parts(e: &Entries, f: impl Fn(&str) -> bool) -> u32 {
    e.iter().filter(|(n, _)| f(&lower(n))).count() as u32
}

/// Occurrences of any of `needles` in the parts that `part` selects.
fn count_in(e: &Entries, part: impl Fn(&str) -> bool, needles: &[&str]) -> u32 {
    e.iter()
        .filter(|(n, _)| part(&lower(n)))
        .map(|(_, b)| {
            let t = text(b);
            needles
                .iter()
                .map(|n| t.matches(n).count() as u32)
                .sum::<u32>()
        })
        .sum()
}

/// Parts in which at least one of `needles` is found.
fn parts_with(e: &Entries, part: impl Fn(&str) -> bool, needles: &[&str]) -> u32 {
    e.iter()
        .filter(|(n, b)| part(&lower(n)) && needles.iter().any(|x| text(b).contains(x)))
        .count() as u32
}

fn is_xml_in(n: &str, dir: &str, stem: &str) -> bool {
    n.starts_with(dir)
        && n[dir.len()..].starts_with(stem)
        && n.ends_with(".xml")
        && !n[dir.len()..].contains('/')
}

/// Rows of tables that are put in or taken out as a recorded change.
fn changed_rows(e: &Entries) -> u32 {
    let Some(b) = get(e, "word/document.xml") else { return 0 };
    let x = text(b);
    x.split("<w:trPr>").skip(1).filter(|t| t.split("</w:trPr>").next().is_some_and(|t| t.contains("<w:ins ") || t.contains("<w:del "))).count() as u32
}

/// Recorded changes of text in text boxes, notes, headers and footers: these are read with their changes accepted.
fn changed_boxes(e: &Entries) -> u32 {
    let count = |x: &str| (x.matches("<w:ins ").count() + x.matches("<w:del ").count()) as u32;
    let parts = e.iter().filter(|(n, _)| {
        let n = lower(n);
        matches!(n.as_str(), "word/footnotes.xml" | "word/endnotes.xml") || is_xml_in(&n, "word/", "header") || is_xml_in(&n, "word/", "footer")
    });
    let mut all: u32 = parts.map(|(_, b)| count(&text(b))).sum();
    if let Some(b) = get(e, "word/document.xml") {
        // Word writes a box two times: the older form in mc:Fallback is the same text.
        let x = text(b);
        for part in x.split("<mc:Fallback").enumerate().map(|(i, p)| if i == 0 { p } else { p.split_once("</mc:Fallback>").map_or("", |t| t.1) }) {
            all += part.split("<w:txbxContent>").skip(1).map(|b| count(b.split("</w:txbxContent>").next().unwrap_or(""))).sum::<u32>();
        }
    }
    all
}

/// The amount of each kind of content that some writers drop.
pub fn features(kind: PkgKind, e: &Entries) -> BTreeMap<&'static str, u32> {
    let mut f: BTreeMap<&'static str, u32> = BTreeMap::new();
    let mut put = |id: &'static str, n: u32| {
        if n > 0 {
            *f.entry(id).or_insert(0) += n;
        }
    };
    if kind.ooxml() {
        put("macros", count_parts(e, |n| n.ends_with("vbaproject.bin") || n.starts_with("xl/macrosheets/sheet")));
        put(
            "custom_xml",
            count_parts(e, |n| {
                n.starts_with("customxml/item")
                    && !n.starts_with("customxml/itemprops")
                    && n.ends_with(".xml")
            }),
        );
        put(
            "custom_properties",
            count_parts(e, |n| n == "docprops/custom.xml"),
        );
        put(
            "embedded_objects",
            count_parts(e, |n| n.contains("/embeddings/")),
        );
        put(
            "smartart",
            count_parts(e, |n| n.contains("/diagrams/data") && n.ends_with(".xml")),
        );
        put(
            "charts",
            count_parts(e, |n| n.contains("/charts/chart") && n.ends_with(".xml")),
        );
        put(
            "form_controls",
            count_parts(e, |n| {
                (n.contains("/activex/") || n.starts_with("xl/ctrlprops/")) && n.ends_with(".xml")
            }),
        );
        put(
            "digital_signatures",
            count_parts(e, |n| {
                n.starts_with("_xmlsignatures/sig") && n.ends_with(".xml")
            }),
        );
    }
    match kind {
        PkgKind::Xlsx => {
            // The list of changes of a shared workbook.
            put("change_history", count_parts(e, |n| is_xml_in(n, "xl/revisions/", "revisionlog")));
            put(
                "pivot_tables",
                count_parts(e, |n| is_xml_in(n, "xl/pivottables/", "pivottable")),
            );
            put(
                "excel_tables",
                count_parts(e, |n| is_xml_in(n, "xl/tables/", "table")),
            );
            put(
                "threaded_comments",
                count_in(
                    e,
                    |n| n.starts_with("xl/threadedcomments/") && n.ends_with(".xml"),
                    &["<threadedComment "],
                ),
            );
            put(
                "external_links",
                count_parts(e, |n| is_xml_in(n, "xl/externallinks/", "externallink")),
            );
            put(
                "slicers",
                count_parts(e, |n| {
                    (n.starts_with("xl/slicers/") || n.starts_with("xl/timelines/"))
                        && n.ends_with(".xml")
                }),
            );
            put(
                "data_connections",
                count_parts(e, |n| {
                    n == "xl/connections.xml"
                        || (n.starts_with("xl/querytables/") && n.ends_with(".xml"))
                        || n.starts_with("xl/model/")
                }),
            );
            let sheet = |n: &str| {
                n.starts_with("xl/worksheets/") && n.ends_with(".xml") && !n.contains("/_rels/")
            };
            put(
                "print_setup",
                parts_with(
                    e,
                    sheet,
                    &[
                        "pageSetup ",
                        "pageSetup>",
                        "<printOptions",
                        "<headerFooter",
                        "<rowBreaks",
                        "<colBreaks",
                        ":pageSetup ",
                        ":headerFooter",
                    ],
                ),
            );
            put(
                "shapes",
                count_in(
                    e,
                    |n| n.starts_with("xl/drawings/drawing") && n.ends_with(".xml"),
                    &["<xdr:sp>", "<xdr:sp ", "<xdr:cxnSp"],
                ),
            );
        }
        PkgKind::Docx => {
            let doc = |n: &str| n == "word/document.xml";
            put(
                "threaded_comments",
                count_in(e, |n| n == "word/commentsextended.xml", &["paraIdParent="]),
            );
            put(
                "glossary",
                count_parts(e, |n| n == "word/glossary/document.xml"),
            );
            put("equations", count_in(e, doc, &["<m:oMath>", "<m:oMath "]));
            put(
                "content_controls",
                count_in(e, doc, &["<w:sdt>", "<w:sdt "]),
            );
            put(
                "shapes",
                count_in(
                    e,
                    doc,
                    &[
                        "<wps:wsp>",
                        "<wps:wsp ",
                        "<v:shape ",
                        "<v:rect ",
                        "<v:oval ",
                    ],
                ),
            );
            put(
                "fields",
                count_in(e, doc, &["w:fldCharType=\"begin\"", "<w:fldSimple "]),
            );
            // Changes of a format, of the borders of a table or of whole rows and cells; changes of text are kept.
            put(
                "format_changes",
                count_in(e, doc, &["PrChange ", "<w:cellIns ", "<w:cellDel ", "<w:cellMerge "]) + changed_rows(e) + changed_boxes(e),
            );
            put(
                "headers_footers",
                // An empty one shows nothing.
                parts_with(
                    e,
                    |n| is_xml_in(n, "word/", "header") || is_xml_in(n, "word/", "footer"),
                    &["<w:t>", "<w:t ", "<w:instrText", "<w:fldSimple", "<w:drawing", "<w:pict", "<w:object", "<w:pgNum"],
                ),
            );
        }
        PkgKind::Odt | PkgKind::Ods | PkgKind::Odp => {
            let content = |n: &str| n == "content.xml";
            put("digital_signatures", count_in(e, |n| matches!(n, "meta-inf/documentsignatures.xml" | "meta-inf/macrosignatures.xml"), &["<Signature ", "<Signature>", ":Signature ", ":Signature>"]));
            put("change_history", count_in(e, content, &["<table:cell-content-change ", "<table:insertion ", "<table:deletion ", "<table:movement "]));
            put(
                "macros",
                count_parts(e, |n| {
                    n.starts_with("basic/")
                        || n.starts_with("scripts/")
                        || n.starts_with("dialogs/")
                }),
            );
            put("document_properties", count_parts(e, |n| n == "meta.xml"));
            put(
                "embedded_objects",
                count_parts(e, |n| {
                    n.starts_with("object ") && n.ends_with("/content.xml")
                }),
            );
            put("forms", count_in(e, content, &["<form:form "]));
            put(
                "shapes",
                count_in(
                    e,
                    content,
                    &[
                        "<draw:custom-shape",
                        "<draw:rect ",
                        "<draw:ellipse ",
                        "<draw:line ",
                        "<draw:polygon ",
                        "<draw:path ",
                    ],
                ),
            );
            put("text_boxes", count_in(e, content, &["<draw:text-box"]));
            if kind == PkgKind::Ods {
                put(
                    "pivot_tables",
                    count_in(e, content, &["<table:data-pilot-table "]),
                );
                put(
                    "database_ranges",
                    count_in(e, content, &["<table:database-range "]),
                );
                put(
                    "print_setup",
                    count_in(e, content, &["table:print-ranges="]),
                );
            }
            if kind == PkgKind::Odt {
                put("format_changes", count_in(e, content, &["<text:format-change", "<table:table-row-deletion", "<table:table-row-insertion"]));
                put("sections", count_in(e, content, &["<text:section "]));
                put(
                    "indexes",
                    count_in(
                        e,
                        content,
                        &[
                            "<text:alphabetical-index ",
                            "<text:bibliography ",
                            "<text:illustration-index ",
                            "<text:table-index ",
                            "<text:object-index ",
                            "<text:user-index ",
                        ],
                    ),
                );
                put(
                    "fields",
                    count_in(
                        e,
                        content,
                        &[
                            "<text:sequence ",
                            "<text:user-field-get ",
                            "<text:variable-get ",
                            "<text:bibliography-mark ",
                        ],
                    ),
                );
            }
        }
        PkgKind::Pptx => {}
    }
    f
}

/// The kinds of content that the original has more of than the saved package.
pub fn losses(kind: PkgKind, original: &Entries, saved: &Entries) -> Vec<Loss> {
    let after = features(kind, saved);
    features(kind, original)
        .into_iter()
        .filter_map(|(id, before)| {
            let after = after.get(id).copied().unwrap_or(0);
            (after < before).then_some(Loss { id, before, after })
        })
        .collect()
}

/// What a file loses when it becomes a file of another format (`from` and `to` are names or endings). Only content that a person put
/// into the file counts, not how one format stores what the other stores in its own way.
pub fn losses_in_format(from: &str, original: &[u8], to: &str, saved: &[u8]) -> Vec<Loss> {
    // The name of a kind in the one format, and in the other.
    const COUNTED: [(&str, &str); 15] = [
        ("change_history", "change_history"),
        ("macros", "macros"),
        ("embedded_objects", "embedded_objects"),
        ("smartart", "smartart"),
        ("form_controls", "forms"),
        ("forms", "form_controls"),
        ("digital_signatures", "digital_signatures"),
        ("pivot_tables", "pivot_tables"),
        ("excel_tables", "database_ranges"),
        ("threaded_comments", "threaded_comments"),
        ("external_links", "external_links"),
        ("slicers", "slicers"),
        ("data_connections", "data_connections"),
        ("glossary", "glossary"),
        ("content_controls", "content_controls"),
    ];
    let Some(kind) = PkgKind::from_name(from) else { return Vec::new() };
    let count = |kind: Option<PkgKind>, bytes: &[u8]| kind.and_then(|k| Some(features(k, &zip_read(bytes).ok()?))).unwrap_or_default();
    let (had, has) = (count(Some(kind), original), count(PkgKind::from_name(to), saved));
    COUNTED
        .iter()
        .filter_map(|(id, there)| {
            let (before, after) = (*had.get(id)?, has.get(there).or(has.get(id)).copied().unwrap_or(0));
            (after < before).then_some(Loss { id, before, after })
        })
        .collect()
}

// ---------------------------------------------------------------------------------------------------------- keep

pub(crate) fn get<'a>(e: &'a Entries, name: &str) -> Option<&'a Vec<u8>> {
    e.iter()
        .find(|(n, _)| n.eq_ignore_ascii_case(name))
        .map(|(_, b)| b)
}

pub(crate) fn has(e: &Entries, name: &str) -> bool {
    get(e, name).is_some()
}

pub(crate) fn set(e: &mut Entries, name: &str, bytes: Vec<u8>) {
    match e.iter_mut().find(|(n, _)| n.eq_ignore_ascii_case(name)) {
        Some(slot) => slot.1 = bytes,
        None => e.push((name.to_string(), bytes)),
    }
}

/// Inserts `add` before the closing tag `close` of a part (or at the end when there is none).
pub(crate) fn insert_before_close(part: &str, close: &str, add: &str) -> String {
    match part.rfind(close) {
        Some(i) => format!("{}{}{}", &part[..i], add, &part[i..]),
        None => format!("{part}{add}"),
    }
}

/// Adds a content-type override, unless the part already has one.
pub(crate) fn add_override(e: &mut Entries, part: &str, content_type: &str) {
    let Some(ct) = get(e, "[Content_Types].xml").map(|b| text(b).into_owned()) else {
        return;
    };
    if ct.contains(&format!("PartName=\"/{part}\"")) {
        return;
    }
    let add = format!("<Override PartName=\"/{part}\" ContentType=\"{content_type}\"/>");
    set(
        e,
        "[Content_Types].xml",
        insert_before_close(&ct, "</Types>", &add).into_bytes(),
    );
}

/// Adds a default content type for an extension, unless there is one.
fn add_default(e: &mut Entries, ext: &str, content_type: &str) {
    let Some(ct) = get(e, "[Content_Types].xml").map(|b| text(b).into_owned()) else {
        return;
    };
    if ct
        .to_ascii_lowercase()
        .contains(&format!("extension=\"{ext}\""))
    {
        return;
    }
    let add = format!("<Default Extension=\"{ext}\" ContentType=\"{content_type}\"/>");
    set(
        e,
        "[Content_Types].xml",
        insert_before_close(&ct, "</Types>", &add).into_bytes(),
    );
}

/// Adds a relationship to a .rels part (made when missing), with a fresh id. Gives back the id used.
pub(crate) fn add_rel(e: &mut Entries, rels: &str, rel_type: &str, target: &str) -> String {
    let cur = get(e, rels)
        .map(|b| text(b).into_owned())
        .unwrap_or_else(|| "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"></Relationships>".into());
    if let Some(id) = rel_entries(&cur.into_bytes())
        .iter()
        .find(|r| r.target == target && r.kind == rel_type)
        .map(|r| r.id.clone())
    {
        return id;
    }
    let cur = get(e, rels).map(|b| text(b).into_owned()).unwrap_or_else(|| "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"></Relationships>".into());
    let mut k = 1;
    while cur.contains(&format!("Id=\"rIdKeep{k}\"")) {
        k += 1;
    }
    let add = format!("<Relationship Id=\"rIdKeep{k}\" Type=\"{rel_type}\" Target=\"{target}\"/>");
    set(
        e,
        rels,
        insert_before_close(&cur, "</Relationships>", &add).into_bytes(),
    );
    format!("rIdKeep{k}")
}

/// One relationship of a .rels part.
pub(crate) struct Rel {
    pub id: String,
    pub kind: String,
    pub target: String,
}

pub(crate) fn rel_entries(b: &[u8]) -> Vec<Rel> {
    let Some(root) = xml::parse_lenient(b).ok() else {
        return Vec::new();
    };
    root.all_local("Relationship")
        .iter()
        .filter_map(|n| {
            Some(Rel {
                id: n.attr("Id")?.to_string(),
                kind: n.attr("Type").unwrap_or_default().to_string(),
                target: n.attr("Target")?.to_string(),
            })
        })
        .collect()
}

/// The .rels part of a part ("xl/tables/table1.xml" -> "xl/tables/_rels/table1.xml.rels").
pub(crate) fn rels_of(part: &str) -> String {
    match part.rsplit_once('/') {
        Some((dir, file)) => format!("{dir}/_rels/{file}.rels"),
        None => format!("_rels/{part}.rels"),
    }
}

/// A relationship target as a package path, resolved against the folder of the part that holds the relationship.
/// Nothing for a target outside the package (a file path, a URL).
pub(crate) fn resolve(dir: &str, target: &str) -> Option<String> {
    let t = target.replace('\\', "/");
    if t.contains("://") || t.starts_with("file:") {
        return None;
    }
    let mut out: Vec<&str> = if t.starts_with('/') {
        Vec::new()
    } else {
        dir.split('/').filter(|s| !s.is_empty()).collect()
    };
    for seg in t.trim_start_matches('/').split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                out.pop()?;
            }
            s => out.push(s),
        }
    }
    (!out.is_empty()).then(|| out.join("/"))
}

/// The content type the original package gives a part, from its [Content_Types].xml.
pub(crate) fn original_content_type(original: &Entries, part: &str) -> Option<String> {
    let root = xml::parse_lenient(get(original, "[Content_Types].xml")?).ok()?;
    let want = format!("/{part}");
    root.all_local("Override")
        .iter()
        .find(|n| {
            n.attr("PartName")
                .is_some_and(|p| p.eq_ignore_ascii_case(&want))
        })
        .and_then(|n| n.attr("ContentType"))
        .map(|c| c.to_string())
}

/// The content type that the package gives to every part with this file name ending.
fn default_content_type(e: &Entries, ext: &str) -> Option<String> {
    let root = xml::parse_lenient(get(e, "[Content_Types].xml")?).ok()?;
    let list = root.all_local("Default");
    list.iter().find(|n| n.attr("Extension").is_some_and(|x| x.eq_ignore_ascii_case(ext)))?.attr("ContentType").map(str::to_string)
}

/// Copies one part (and its own relationships) from the original into the saved package, when the saved package
/// does not have it. The content type comes from the original, or from `fallback` when the original has none.
pub(crate) fn copy_part(original: &Entries, saved: &mut Entries, part: &str, fallback: &str) -> bool {
    if has(saved, part) {
        return true;
    }
    let Some(bytes) = get(original, part) else {
        return false;
    };
    saved.push((part.to_string(), bytes.clone()));
    let ext = lower(part.rsplit('.').next().unwrap_or(""));
    match original_content_type(original, part) {
        Some(ct) => add_override(saved, part, &ct),
        // A picture has its type from its file name ending, for all pictures together.
        None if ext != "xml" => {
            if let Some(ct) = default_content_type(original, &ext) {
                add_default(saved, &ext, &ct);
            }
        }
        None if !fallback.is_empty() => add_override(saved, part, fallback),
        None => {}
    }
    let rels = rels_of(part);
    if let Some(b) = get(original, &rels) {
        if !has(saved, &rels) {
            saved.push((rels, b.clone()));
        }
    }
    true
}

/// The sheet names of a workbook, in sheet order.
fn sheet_names(e: &Entries) -> Vec<String> {
    get(e, "xl/workbook.xml")
        .and_then(|b| xml::parse_lenient(b).ok())
        .map(|wb| {
            wb.all_local("sheet")
                .iter()
                .filter_map(|s| s.attr("name").map(|n| n.to_string()))
                .collect()
        })
        .unwrap_or_default()
}

pub(crate) const REL_NS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

/// The main part of an OOXML package and its relationships part ("word/document.xml", "word/_rels/document.xml.rels").
pub(crate) fn main_part(kind: PkgKind) -> (&'static str, &'static str) {
    match kind {
        PkgKind::Xlsx => ("xl/workbook.xml", "xl/_rels/workbook.xml.rels"),
        PkgKind::Pptx => ("ppt/presentation.xml", "ppt/_rels/presentation.xml.rels"),
        _ => ("word/document.xml", "word/_rels/document.xml.rels"),
    }
}

/// Custom XML data parts (customXml/item*.xml with their properties and relationships) and custom document properties.
fn keep_ooxml_package_parts(
    kind: PkgKind,
    original: &Entries,
    saved: &mut Entries,
    kept: &mut Vec<&'static str>,
) {
    if !has(saved, "[Content_Types].xml") {
        return;
    }
    let (main, main_rels) = main_part(kind);
    if !has(saved, main) {
        return;
    }
    // Custom XML data: the items, their properties, and their own relationships (item -> itemProps).
    let custom: Vec<&(String, Vec<u8>)> = original
        .iter()
        .filter(|(n, _)| lower(n).starts_with("customxml/"))
        .collect();
    if !custom.is_empty()
        && !saved
            .iter()
            .any(|(n, _)| lower(n).starts_with("customxml/"))
    {
        for (n, b) in &custom {
            saved.push((n.clone(), b.clone()));
            let l = lower(n);
            if l.starts_with("customxml/itemprops") && l.ends_with(".xml") {
                add_override(
                    saved,
                    n,
                    "application/vnd.openxmlformats-officedocument.customXmlProperties+xml",
                );
            } else if l.starts_with("customxml/item")
                && l.ends_with(".xml")
                && !l.contains("/_rels/")
            {
                add_rel(
                    saved,
                    main_rels,
                    &format!("{REL_NS}/customXml"),
                    &format!("../{n}"),
                );
            }
        }
        add_default(saved, "xml", "application/xml");
        add_default(
            saved,
            "rels",
            "application/vnd.openxmlformats-package.relationships+xml",
        );
        kept.push("custom_xml");
    }
    // The theme: charts that go back as they were take their colours from it.
    let dir = main.split('/').next().unwrap_or("");
    let theme = get(original, main_rels)
        .and_then(|b| rel_entries(b).into_iter().find(|r| r.kind.ends_with("/theme")))
        .and_then(|r| resolve(dir, &r.target))
        .unwrap_or_else(|| format!("{dir}/theme/theme1.xml"));
    if kind == PkgKind::Xlsx && !saved.iter().any(|(n, _)| lower(n).contains("/theme/")) {
        if let Some(b) = get(original, &theme) {
            saved.push(("xl/theme/theme1.xml".into(), b.clone()));
            add_override(saved, "xl/theme/theme1.xml", "application/vnd.openxmlformats-officedocument.theme+xml");
            add_rel(saved, main_rels, &format!("{REL_NS}/theme"), "theme/theme1.xml");
            kept.push("theme");
        }
    }
    // Title, author, subject, keywords and the date of the first save. Only the date of the last change is new.
    let core = get(original, "_rels/.rels")
        .and_then(|b| rel_entries(b).into_iter().find(|r| r.kind.ends_with("/core-properties")))
        .and_then(|r| resolve("", &r.target))
        .unwrap_or_else(|| "docProps/core.xml".into());
    if let Some(b) = get(original, &core).filter(|_| !has(saved, "docProps/core.xml"))
    {
        let core = core_with_date(b, &crate::doc::docx::now_iso());
        saved.push(("docProps/core.xml".into(), core));
        add_override(
            saved,
            "docProps/core.xml",
            "application/vnd.openxmlformats-package.core-properties+xml",
        );
        add_rel(
            saved,
            "_rels/.rels",
            "http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties",
            "docProps/core.xml",
        );
        kept.push("core_properties");
    }
    // Custom document properties (docProps/custom.xml): names and values that other programs and document
    // management systems set.
    if let Some(b) = get(original, "docProps/custom.xml") {
        if !has(saved, "docProps/custom.xml") {
            saved.push(("docProps/custom.xml".into(), b.clone()));
            add_override(
                saved,
                "docProps/custom.xml",
                "application/vnd.openxmlformats-officedocument.custom-properties+xml",
            );
            add_rel(
                saved,
                "_rels/.rels",
                &format!("{REL_NS}/custom-properties"),
                "docProps/custom.xml",
            );
            kept.push("custom_properties");
        }
    }
}

/// `docProps/core.xml` with another date for the last change (`dcterms:modified`), when it has one.
fn core_with_date(core: &[u8], now: &str) -> Vec<u8> {
    let Ok(t) = std::str::from_utf8(core) else {
        return core.to_vec();
    };
    let place = t.find("<dcterms:modified").and_then(|a| {
        let from = a + t.get(a..)?.find('>')? + 1;
        let to = from + t.get(from..)?.find("</dcterms:modified>")?;
        Some((from, to))
    });
    match place {
        Some((a, b)) => format!("{}{now}{}", &t[..a], &t[b..]).into_bytes(),
        None => core.to_vec(),
    }
}

/// The worksheet parts of a workbook, in sheet order.
fn sheet_parts(e: &Entries) -> Vec<String> {
    let Some(wb) = get(e, "xl/workbook.xml").and_then(|b| xml::parse_lenient(b).ok()) else {
        return Vec::new();
    };
    let rels: BTreeMap<String, String> = get(e, "xl/_rels/workbook.xml.rels")
        .and_then(|b| xml::parse_lenient(b).ok())
        .map(|r| {
            r.all_local("Relationship")
                .iter()
                .filter_map(|n| Some((n.attr("Id")?.to_string(), n.attr("Target")?.to_string())))
                .collect()
        })
        .unwrap_or_default();
    wb.all_local("sheet")
        .iter()
        .filter_map(|s| {
            let id = s
                .attrs
                .iter()
                .find(|(k, _)| k == "r:id" || k.ends_with(":id"))?
                .1
                .clone();
            let t = rels.get(&id)?.replace('\\', "/");
            Some(if let Some(abs) = t.strip_prefix('/') {
                abs.to_string()
            } else {
                format!("xl/{t}")
            })
        })
        .collect()
}

/// The element without namespace prefixes (the saved sheets use the default namespace) and without the r:id of a
/// printer-settings part that is not kept.
pub(crate) fn plain(mut n: Node) -> Node {
    if let Some((_, local)) = n.name.split_once(':') {
        n.name = local.to_string();
    }
    n.attrs
        .retain(|(k, _)| !k.ends_with(":id") && !k.starts_with("xmlns"));
    n.children = n.children.into_iter().map(plain).collect();
    n
}

/// The elements of a sheet part for printing, in the order of the schema.
pub(crate) const ORDER: [&str; 6] = ["printOptions", "pageMargins", "pageSetup", "headerFooter", "rowBreaks", "colBreaks"];

/// Print setup of each sheet (print options, margins, page setup, header and footer, page breaks): the XLSX model
/// does not hold it, so it goes back into the saved sheet of the same name, at its place in the schema order.
fn keep_xlsx_print_setup(original: &Entries, saved: &mut Entries, kept: &mut Vec<&'static str>) {
    // Elements of the saved sheet that come after the print setup in the schema order.
    const AFTER: [&str; 9] = [
        "<customProperties",
        "<cellWatches",
        "<ignoredErrors",
        "<smartTags",
        "<drawing",
        "<legacyDrawing",
        "<picture",
        "<tableParts",
        "<extLst",
    ];
    let (from, to) = (sheet_parts(original), sheet_parts(saved));
    let (old, new) = (sheet_names(original), sheet_names(saved));
    let mut any = false;
    for (i, dst) in to.iter().enumerate() {
        // The sheet of the same name. A sheet with a new name is found by its place, when no sheet came or went.
        let same = new.get(i).and_then(|n| old.iter().position(|o| o == n));
        let Some(src) = same.or((old.len() == new.len() && new.get(i).is_some_and(|n| !old.contains(n))).then_some(i)).and_then(|k| from.get(k)) else { continue };
        let Some(src_node) = get(original, src).and_then(|b| xml::parse_lenient(b).ok()) else { continue };
        let Some(dst_text) = get(saved, dst).map(|b| text(b).into_owned()) else { continue };
        let mut add = String::new();
        for name in ORDER {
            if dst_text.contains(&format!("<{name}")) {
                continue;
            }
            let local = |n: &&Node| n.name == name || n.name.rsplit(':').next() == Some(name);
            if let Some(el) = src_node.children.iter().find(|c| local(c)) {
                plain(el.clone()).to_xml(&mut add);
            }
        }
        if add.is_empty() {
            continue;
        }
        let at = AFTER
            .iter()
            .filter_map(|t| dst_text.find(t))
            .min()
            .or_else(|| dst_text.rfind("</worksheet>"));
        let Some(at) = at else { continue };
        let out = format!("{}{}{}", &dst_text[..at], add, &dst_text[at..]);
        set(saved, dst, out.into_bytes());
        any = true;
    }
    if any {
        kept.push("print_setup");
    }
}

/// Inserts `add` into a part before the first of `marks` that it holds, else before `close`.
pub(crate) fn insert_in_part(e: &mut Entries, part: &str, marks: &[&str], close: &str, add: &str) -> bool {
    let Some(cur) = get(e, part).map(|b| text(b).into_owned()) else {
        return false;
    };
    let at = marks
        .iter()
        .filter_map(|m| cur.find(m))
        .min()
        .or_else(|| cur.rfind(close));
    let Some(at) = at else { return false };
    set(
        e,
        part,
        format!("{}{}{}", &cur[..at], add, &cur[at..]).into_bytes(),
    );
    true
}

/// The parts of a workbook that no sheet holds and that can go back unchanged: external links and data connections, with
/// the references of the workbook to them. Excel Tables, pivot tables and comment threads are in the model of their
/// sheet (see [`crate::sheet_parts`]). What cannot go back safely (slicers and timelines)
/// stays out and is reported as a loss.
fn keep_xlsx_parts(original: &Entries, saved: &mut Entries, kept: &mut Vec<&'static str>) {
    if !has(saved, "[Content_Types].xml") || !has(saved, "xl/workbook.xml") {
        return;
    }
    let wb_rels = "xl/_rels/workbook.xml.rels";
    let saved_has =
        |saved: &Entries, pred: &dyn Fn(&str) -> bool| saved.iter().any(|(n, _)| pred(&lower(n)));

    // Data connections (xl/connections.xml), referenced from the workbook.
    if !has(saved, "xl/connections.xml")
        && copy_part(
            original,
            saved,
            "xl/connections.xml",
            "application/vnd.openxmlformats-officedocument.spreadsheetml.connections+xml",
        )
    {
        add_rel(
            saved,
            wb_rels,
            &format!("{REL_NS}/connections"),
            "connections.xml",
        );
        kept.push("data_connections");
    }

    // External links: the parts, their external targets, and the workbook list of them.
    // Formulas name them by their place in that list ("[2]Sheet1!A1"), so the list keeps its order.
    let list = get(original, wb_rels).map(|b| rel_entries(b)).unwrap_or_default();
    let links: Vec<String> = get(original, "xl/workbook.xml")
        .and_then(|b| xml::parse_lenient(b).ok())
        .map(|wb| {
            wb.all_local("externalReference")
                .iter()
                .filter_map(|r| {
                    let id = &r.attrs.iter().find(|(k, _)| k.ends_with(":id"))?.1;
                    resolve("xl", &list.iter().find(|x| x.id == *id)?.target)
                })
                .collect()
        })
        .unwrap_or_default();
    if !links.is_empty()
        && !saved_has(saved, &|n| {
            is_xml_in(n, "xl/externallinks/", "externallink")
        })
    {
        let mut refs = String::new();
        for part in &links {
            if copy_part(
                original,
                saved,
                part,
                "application/vnd.openxmlformats-officedocument.spreadsheetml.externalLink+xml",
            ) {
                let target = part.strip_prefix("xl/").unwrap_or(part);
                let id = add_rel(saved, wb_rels, &format!("{REL_NS}/externalLink"), target);
                refs.push_str(&format!("<externalReference r:id=\"{id}\"/>"));
            }
        }
        if !refs.is_empty()
            && insert_in_part(
                saved,
                "xl/workbook.xml",
                &["<definedNames", "<calcPr", "<extLst"],
                "</workbook>",
                &format!("<externalReferences>{refs}</externalReferences>"),
            )
        {
            kept.push("external_links");
        }
    }
}

/// The data model of Power Pivot: its part, and the list of its tables in the workbook. The tables of the sheets, the
/// connections and the names that it uses are in the file without this.
fn keep_xlsx_model(original: &Entries, saved: &mut Entries) {
    const URI: &str = "{FCE2AD5D-F65C-4FA6-A056-5C36A1767C68}";
    let (wb, wb_rels) = ("xl/workbook.xml", "xl/_rels/workbook.xml.rels");
    let list = get(original, wb_rels).map(|b| rel_entries(b)).unwrap_or_default();
    let Some(r) = list.iter().find(|r| r.kind.ends_with("/powerPivotData")) else { return };
    let ext = get(original, wb).and_then(|b| xml::parse_lenient(b).ok()).and_then(|w| {
        let mut n = (*w.all_local("ext").iter().find(|e| e.attr("uri").is_some_and(|u| u.eq_ignore_ascii_case(URI)))?).clone();
        let model = n.children.iter().find(|c| c.name.ends_with(":dataModel"))?.name.clone();
        let prefix = model.split(':').next()?;
        n.set_attr(&format!("xmlns:{prefix}"), Some("http://schemas.microsoft.com/office/spreadsheetml/2010/11/main"));
        let mut t = String::new();
        n.to_xml(&mut t);
        Some(t)
    });
    let (Some(ext), Some(part)) = (ext, resolve("xl", &r.target)) else { return };
    if has(saved, &part) || !has(saved, "xl/connections.xml") {
        return;
    }
    // One list of extensions can be there already.
    let done = match get(saved, wb).map(|b| text(b).into_owned()) {
        Some(t) if t.contains("</extLst>") => {
            set(saved, wb, insert_before_close(&t, "</extLst>", &ext).into_bytes());
            true
        }
        Some(_) => insert_in_part(saved, wb, &[], "</workbook>", &format!("<extLst>{ext}</extLst>")),
        None => false,
    };
    if done && copy_part(original, saved, &part, "application/vnd.openxmlformats-officedocument.model+data") {
        add_rel(saved, wb_rels, &r.kind, part.strip_prefix("xl/").unwrap_or(&part));
    }
}

/// What the workbook says about its names besides their formulas: a hidden one, a comment, a name of a macro.
fn keep_name_marks(original: &Entries, saved: &mut Entries) {
    const MARKS: &[&str] = &["comment", "customMenu", "description", "help", "statusBar", "hidden", "function", "vbProcedure", "xlm", "functionGroupId", "shortcutKey", "publishToServer", "workbookParameter"];
    let Some(old) = get(original, "xl/workbook.xml").and_then(|b| xml::parse_lenient(b).ok()) else { return };
    let (was, now) = (sheet_names(original), sheet_names(saved));
    // A name belongs to the workbook or to a sheet, which can have another place now.
    let key = |sheets: &[String], n: &Node| -> Option<(String, Option<String>)> {
        let sheet = match n.attr_local("localSheetId") {
            Some(i) => Some(sheets.get(i.parse::<usize>().ok()?)?.to_lowercase()),
            None => None,
        };
        Some((n.attr("name")?.to_lowercase(), sheet))
    };
    let marks: BTreeMap<(String, Option<String>), String> = old
        .all_local("definedName")
        .into_iter()
        .filter_map(|n| {
            let m: String = MARKS.iter().filter_map(|k| Some((k, n.attr(k)?))).filter(|m| !matches!(m.1, "" | "0" | "false")).map(|(k, v)| format!(" {k}=\"{}\"", xml::esc(v))).collect();
            (!m.is_empty()).then_some((key(&was, n)?, m))
        })
        .collect();
    if marks.is_empty() {
        return;
    }
    let Some(t) = get(saved, "xl/workbook.xml").map(|b| text(b).into_owned()) else { return };
    let mut out = String::with_capacity(t.len());
    let mut rest = t.as_str();
    while let Some(i) = rest.find("<definedName ") {
        let Some(end) = rest[i..].find('>').map(|e| i + e) else { break };
        let mark = xml::parse(format!("{}/>", &rest[i..end]).as_bytes()).ok().filter(|n| MARKS.iter().all(|k| n.attr(k).is_none())).and_then(|n| marks.get(&key(&now, &n)?));
        out += &rest[..end];
        out += mark.map_or("", String::as_str);
        rest = &rest[end..];
    }
    out += rest;
    set(saved, "xl/workbook.xml", out.into_bytes());
}

/// The glossary (building blocks) of a document: word/glossary/* with the reference from the document part.
fn keep_docx_parts(original: &Entries, saved: &mut Entries, kept: &mut Vec<&'static str>) {
    if !has(saved, "[Content_Types].xml")
        || !has(saved, "word/document.xml")
        || has(saved, "word/glossary/document.xml")
    {
        return;
    }
    let parts: Vec<String> = original
        .iter()
        .map(|(n, _)| n.clone())
        .filter(|n| lower(n).starts_with("word/glossary/") && !lower(n).contains("/_rels/"))
        .collect();
    if parts.is_empty() {
        return;
    }
    let mut any = false;
    for part in &parts {
        any |= copy_part(
            original,
            saved,
            part,
            if lower(part) == "word/glossary/document.xml" { "application/vnd.openxmlformats-officedocument.wordprocessingml.document.glossary+xml" } else { "" },
        );
    }
    if any {
        add_rel(
            saved,
            "word/_rels/document.xml.rels",
            &format!("{REL_NS}/glossaryDocument"),
            "glossary/document.xml",
        );
        kept.push("glossary");
    }
}

/// The entry of a library of macros that has a password, as the manifest of the file has it: it says how the part is encrypted.
fn locked_entry(original: &Entries, name: &str) -> Option<String> {
    let m = text(get(original, "META-INF/manifest.xml")?).into_owned();
    let at = m.find(&format!("manifest:full-path=\"{}\"", xml::esc(name)))?;
    let from = m[..at].rfind("<manifest:file-entry")?;
    let part = &m[from..];
    let end = part.find("</manifest:file-entry>").map(|e| e + "</manifest:file-entry>".len())?;
    let e = &part[..end];
    (e.contains("<manifest:encryption-data") && e.matches("<manifest:file-entry").count() == 1).then(|| e.to_string())
}

/// Macros (Basic/, Scripts/, Dialogs/) and the document properties (meta.xml) of an OpenDocument package, with their
/// manifest entries.
fn keep_odf_parts(original: &Entries, saved: &mut Entries, kept: &mut Vec<&'static str>) {
    let Some(manifest) = get(saved, "META-INF/manifest.xml").map(|b| text(b).into_owned()) else {
        return;
    };
    let mut add = String::new();
    let have: HashSet<String> = saved.iter().map(|(n, _)| n.clone()).collect();
    let mut took_macros = false;
    let mut took_meta = false;
    let mut took_settings = false;
    for (n, b) in original {
        let l = lower(n);
        let is_macro =
            l.starts_with("basic/") || l.starts_with("scripts/") || l.starts_with("dialogs/");
        let is_meta = l == "meta.xml";
        // View and print settings of the document (settings.xml): the model does not hold them.
        let is_settings = l == "settings.xml";
        if !(is_macro || is_meta || is_settings) || have.contains(n) {
            continue;
        }
        saved.push((n.clone(), b.clone()));
        let mime = if l.ends_with(".xml") {
            "text/xml"
        } else {
            "application/binary"
        };
        if !manifest.contains(&format!("manifest:full-path=\"{}\"", xml::esc(n))) {
            if let Some(e) = locked_entry(original, n) {
                add.push_str(&e);
                took_macros |= is_macro;
                continue;
            }
            add.push_str(&format!(
                "<manifest:file-entry manifest:full-path=\"{}\" manifest:media-type=\"{mime}\"/>",
                xml::esc(n)
            ));
        }
        took_macros |= is_macro;
        took_meta |= is_meta;
        took_settings |= is_settings;
    }
    if !add.is_empty() {
        set(
            saved,
            "META-INF/manifest.xml",
            insert_before_close(&manifest, "</manifest:manifest>", &add).into_bytes(),
        );
    }
    if took_macros {
        kept.push("macros");
    }
    if took_meta {
        kept.push("document_properties");
    }
    if took_settings {
        kept.push("settings");
    }
}

/// Copies a part and every part that it needs (its relationships inside the package), each with a content type of its own.
pub(crate) fn copy_tree(original: &Entries, saved: &mut Entries, part: &str, fallback: &str) -> bool {
    let mut next = vec![part.to_string()];
    let mut any = false;
    while let Some(p) = next.pop() {
        if has(saved, &p) {
            continue;
        }
        let ext = lower(p.rsplit('.').next().unwrap_or(""));
        // A saved package can have another meaning for the same file name ending, so each part names its type.
        let kind = original_content_type(original, &p).or_else(|| default_content_type(original, &ext));
        if !copy_part(original, saved, &p, fallback) {
            continue;
        }
        any = true;
        if let Some(ct) = kind.as_deref().or(Some(fallback).filter(|f| !f.is_empty() && p == part)) {
            add_override(saved, &p, ct);
        }
        let dir = p.rsplit_once('/').map_or("", |(d, _)| d);
        if let Some(rels) = get(original, &rels_of(&p)) {
            next.extend(rel_entries(rels).iter().filter_map(|r| resolve(dir, &r.target)));
        }
    }
    any
}

/// Whether a file with this name can hold macros. The others (.docx, .xlsx ...) must not have them: Word and Excel refuse
/// such a file.
pub fn holds_macros(name: &str) -> bool {
    matches!(crate::office_logic::format_ext(name).as_str(), "docm" | "dotm" | "xlsm" | "xltm" | "pptm" | "potm" | "ppsm")
}

/// The parts of the original that belong to its macros: the VBA project with its signatures, the names that the macros
/// have for the workbook, the keys and toolbars of Word, and the buttons on the ribbon.
fn keep_macros(kind: PkgKind, original: &Entries, saved: &mut Entries, kept: &mut Vec<&'static str>) {
    let (main, main_rels) = main_part(kind);
    if !has(saved, "[Content_Types].xml") || !has(saved, main) {
        return;
    }
    let dir = main.split('/').next().unwrap_or("");
    let list = get(original, main_rels).map(|b| rel_entries(b)).unwrap_or_default();
    let mut took = false;
    for r in &list {
        let fallback = match r.kind.rsplit('/').next() {
            Some("vbaProject") => "application/vnd.ms-office.vbaProject",
            Some("keyMapCustomizations") => "application/vnd.ms-word.keyMapCustomizations+xml",
            Some("attachedToolbars") => "application/vnd.ms-word.attachedToolbars",
            _ => continue,
        };
        let Some(part) = resolve(dir, &r.target) else { continue };
        if copy_tree(original, saved, &part, fallback) {
            let target = part.strip_prefix(&format!("{dir}/")).map_or_else(|| format!("/{part}"), str::to_string);
            add_rel(saved, main_rels, &r.kind, &target);
            took |= r.kind.ends_with("/vbaProject");
        }
    }
    if !took {
        return;
    }
    kept.push("macros");
    if kind == PkgKind::Xlsx {
        let code = get(original, main).and_then(|b| xml::parse_lenient(b).ok()).and_then(|wb| Some(wb.all_local("workbookPr").first()?.attr("codeName")?.to_string()));
        let at = get(saved, main).map(|b| text(b).into_owned());
        if let (Some(code), Some(wb)) = (code, at) {
            if !wb.contains("<workbookPr") {
                let add = format!("<workbookPr codeName=\"{}\"/>", xml::esc(&code));
                insert_in_part(saved, main, &["<workbookProtection", "<bookViews", "<sheets"], "</workbook>", &add);
            }
        }
    }
}

/// The buttons that a file adds to the ribbon (customUI). They run macros, so they go only into a file with macros.
fn keep_ribbon(original: &Entries, saved: &mut Entries) {
    let list = get(original, "_rels/.rels").map(|b| rel_entries(b)).unwrap_or_default();
    for r in list.iter().filter(|r| r.kind.ends_with("/ui/extensibility")) {
        if let Some(part) = resolve("", &r.target) {
            if copy_tree(original, saved, &part, "application/xml") {
                add_rel(saved, "_rels/.rels", &r.kind, &part);
            }
        }
    }
}

/// Gives the package the content type that belongs to its file name ending. A file with macros and one without have
/// different types, and Word and Excel do not open a file whose type and name disagree. A name without macros also takes
/// the VBA project out of a presentation, because the slide editor changes the first package in place.
fn fit_name(kind: PkgKind, name: &str, e: &mut Entries) -> bool {
    let macros = holds_macros(name);
    let Some(ct) = get(e, "[Content_Types].xml").map(|b| text(b).into_owned()) else { return false };
    let new = match kind {
        PkgKind::Pptx => {
            use crate::slides::package as pkg;
            let Some(v) = pkg::Variant::from_ext(&crate::office_logic::format_ext(name)) else { return false };
            if v == pkg::variant_of(ct.as_bytes()) {
                return false;
            }
            if !macros {
                let drop: Vec<String> = pkg::macro_parts(&ct).iter().map(|p| lower(p.trim_start_matches('/'))).collect();
                e.retain(|(n, _)| !drop.iter().any(|d| lower(n) == *d || lower(n) == lower(&rels_of(d))));
                let rels = "ppt/_rels/presentation.xml.rels";
                if let Some(r) = get(e, rels).map(|b| text(b).into_owned()) {
                    set(e, rels, pkg::drop_vba_rel(&r).into_bytes());
                }
            }
            pkg::retarget_content_types(&ct, v)
        }
        PkgKind::Docx => {
            let (plain, with) = ("application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml", "application/vnd.ms-word.document.macroEnabled.main+xml");
            if macros { ct.replace(plain, with) } else { return false }
        }
        PkgKind::Xlsx => {
            let (plain, with) = ("application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml", "application/vnd.ms-excel.sheet.macroEnabled.main+xml");
            if macros { ct.replace(plain, with) } else { return false }
        }
        _ => return false,
    };
    set(e, "[Content_Types].xml", new.into_bytes());
    true
}

/// Puts back, into the saved package, the parts of the original that can go back unchanged. `name` is the name of the
/// saved file: macros go back only into a kind of file that can hold them.
pub fn keep(kind: PkgKind, name: &str, original: &Entries, saved: &mut Entries) -> Vec<&'static str> {
    let mut kept = Vec::new();
    match kind {
        PkgKind::Docx | PkgKind::Xlsx => {
            keep_ooxml_package_parts(kind, original, saved, &mut kept);
            if crate::save_parts::keep(kind, original, saved) {
                kept.push("parts");
            }
            if kind == PkgKind::Xlsx {
                keep_xlsx_print_setup(original, saved, &mut kept);
                keep_xlsx_parts(original, saved, &mut kept);
                keep_xlsx_model(original, saved);
                keep_name_marks(original, saved);
            } else {
                keep_docx_parts(original, saved, &mut kept);
            }
            if holds_macros(name) {
                keep_macros(kind, original, saved, &mut kept);
                keep_ribbon(original, saved);
            }
        }
        PkgKind::Odt | PkgKind::Ods => {
            keep_odf_parts(original, saved, &mut kept);
            if crate::save_parts::keep_odf(original, saved) {
                kept.push("parts");
            }
        }
        // The slide editors change the original package in place, so they keep everything already.
        PkgKind::Pptx | PkgKind::Odp => {}
    }
    kept
}

/// The bytes to write under `name`, and what they still drop of `original` (empty: there is no first file, or it had
/// another format). When a package cannot be read, the saved bytes are given back unchanged with no losses: this check
/// must never stop a save.
pub fn report(name: &str, original: &[u8], saved: Vec<u8>) -> SaveReport {
    let nothing = |bytes| SaveReport { bytes, losses: Vec::new(), kept: Vec::new() };
    let Some(kind) = PkgKind::from_name(name) else { return nothing(saved) };
    // Only a new file with macros in its name needs a change when there is no original.
    if original.is_empty() && !holds_macros(name) {
        return nothing(saved);
    }
    let Ok(mut out) = zip_read(&saved) else { return nothing(saved) };
    if out.is_empty() {
        return nothing(saved);
    }
    let orig = crate::save_parts::usual_names(kind, zip_read(original).unwrap_or_default());
    let kept = if orig.is_empty() { Vec::new() } else { keep(kind, name, &orig, &mut out) };
    let changed = fit_name(kind, name, &mut out);
    let mut bytes = if kept.is_empty() && !changed { saved } else { crate::doc::odt::write_package(&out) };
    // Each paragraph that nobody changed stays as the file had it.
    if let Some(b) = (kind == PkgKind::Docx && !orig.is_empty()).then(|| crate::doc::docx::splice::keep(original, &bytes, &orig, &out)).flatten() {
        out = zip_read(&b).unwrap_or(out);
        bytes = b;
    }
    let losses = if orig.is_empty() { Vec::new() } else { losses(kind, &orig, &out) };
    SaveReport { bytes, losses, kept }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn zip(parts: &[(&str, &str)]) -> Vec<u8> {
        crate::doc::odt::write_package(
            &parts
                .iter()
                .map(|(n, b)| (n.to_string(), b.as_bytes().to_vec()))
                .collect::<Vec<_>>(),
        )
    }

    fn fixture(path: &str) -> Vec<u8> {
        std::fs::read(format!(
            "{}/tests/fixtures/{path}",
            env!("CARGO_MANIFEST_DIR")
        ))
        .unwrap_or_default()
    }

    #[test]
    fn kind_from_the_name() {
        assert_eq!(PkgKind::from_name("Budget.XLSM"), Some(PkgKind::Xlsx));
        assert_eq!(PkgKind::from_name("ods"), Some(PkgKind::Ods));
        assert_eq!(PkgKind::from_name("notes.txt"), None);
    }

    #[test]
    fn xlsx_losses_name_each_kind() {
        let wb = "<workbook xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\"><sheets><sheet name=\"A\" sheetId=\"1\" r:id=\"rId1\"/></sheets></workbook>";
        let rels = "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"x/worksheet\" Target=\"worksheets/sheet1.xml\"/></Relationships>";
        let orig = zip(&[
            ("[Content_Types].xml", "<Types></Types>"),
            ("xl/workbook.xml", wb),
            ("xl/_rels/workbook.xml.rels", rels),
            (
                "xl/worksheets/sheet1.xml",
                "<worksheet><sheetData/></worksheet>",
            ),
            ("xl/pivotTables/pivotTable1.xml", "<pivotTableDefinition/>"),
            ("xl/pivotTables/pivotTable2.xml", "<pivotTableDefinition/>"),
            ("xl/tables/table1.xml", "<table/>"),
            ("xl/vbaProject.bin", "macro"),
        ]);
        let saved = zip(&[
            ("[Content_Types].xml", "<Types></Types>"),
            ("xl/workbook.xml", wb),
            ("xl/_rels/workbook.xml.rels", rels),
            (
                "xl/worksheets/sheet1.xml",
                "<worksheet><sheetData/></worksheet>",
            ),
        ]);
        let r = report("a.xlsx", &orig, saved);
        // These parts are not referenced by any sheet or workbook entry, so there is nothing safe to
        // reattach them to: they stay warned losses. Referenced parts go back (next test).
        let ids: Vec<(&str, u32)> = r.losses.iter().map(|l| (l.id, l.before)).collect();
        assert_eq!(
            ids,
            vec![("excel_tables", 1), ("macros", 1), ("pivot_tables", 2)]
        );
    }

    #[test]
    fn xlsx_unknown_parts_go_back_with_their_references() {
        let rel = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
        let wb = format!(
            "<workbook xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\" xmlns:r=\"{rel}\"><sheets><sheet name=\"Data\" sheetId=\"1\" r:id=\"rId1\"/></sheets><externalReferences><externalReference r:id=\"rIdE\"/></externalReferences><pivotCaches><pivotCache cacheId=\"7\" r:id=\"rId9\"/></pivotCaches><calcPr/></workbook>"
        );
        let wb_rels = format!(
            "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"{rel}/worksheet\" Target=\"worksheets/sheet1.xml\"/><Relationship Id=\"rIdE\" Type=\"{rel}/externalLink\" Target=\"externalLinks/externalLink1.xml\"/><Relationship Id=\"rId9\" Type=\"{rel}/pivotCacheDefinition\" Target=\"pivotCache/pivotCacheDefinition1.xml\"/></Relationships>"
        );
        let sheet_rels = format!(
            "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId2\" Type=\"{rel}/table\" Target=\"../tables/table1.xml\"/><Relationship Id=\"rId3\" Type=\"{rel}/pivotTable\" Target=\"../pivotTables/pivotTable1.xml\"/><Relationship Id=\"rId4\" Type=\"http://schemas.microsoft.com/office/2017/10/relationships/threadedComment\" Target=\"../threadedComments/threadedComment1.xml\"/></Relationships>"
        );
        let ct = "<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Override PartName=\"/xl/tables/table1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.table+xml\"/></Types>";
        let orig = zip(&[
            ("[Content_Types].xml", ct),
            ("xl/workbook.xml", &wb),
            ("xl/_rels/workbook.xml.rels", &wb_rels),
            ("xl/worksheets/sheet1.xml", "<worksheet><sheetData/></worksheet>"),
            ("xl/worksheets/_rels/sheet1.xml.rels", &sheet_rels),
            ("xl/tables/table1.xml", "<table name=\"Sales\" ref=\"A1:B3\"/>"),
            ("xl/pivotTables/pivotTable1.xml", "<pivotTableDefinition name=\"P\" cacheId=\"7\"/>"),
            ("xl/pivotCache/pivotCacheDefinition1.xml", "<pivotCacheDefinition cacheId=\"7\"/>"),
            ("xl/pivotCache/_rels/pivotCacheDefinition1.xml.rels", &format!("<Relationships><Relationship Id=\"rId1\" Type=\"{rel}/pivotCacheRecords\" Target=\"pivotCacheRecords1.xml\"/></Relationships>")),
            ("xl/pivotCache/pivotCacheRecords1.xml", "<pivotCacheRecords/>"),
            ("xl/externalLinks/externalLink1.xml", "<externalLink/>"),
            ("xl/externalLinks/_rels/externalLink1.xml.rels", "<Relationships><Relationship Id=\"rId1\" Type=\"x\" Target=\"file:///tmp/other.xlsx\" TargetMode=\"External\"/></Relationships>"),
            ("xl/connections.xml", "<connections/>"),
            ("xl/threadedComments/threadedComment1.xml", "<ThreadedComments><threadedComment ref=\"A1\"/></ThreadedComments>"),
            ("xl/persons/person.xml", "<personList/>"),
            ("xl/diagrams/data1.xml", "<dgm:relIds/>"),
        ]);
        let saved_wb = format!("<workbook xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\" xmlns:r=\"{rel}\"><sheets><sheet name=\"Data\" sheetId=\"1\" r:id=\"rId1\"/></sheets><calcPr fullCalcOnLoad=\"1\"/></workbook>");
        let saved = zip(&[
            ("[Content_Types].xml", "<Types></Types>"),
            ("xl/workbook.xml", &saved_wb),
            ("xl/_rels/workbook.xml.rels", &format!("<Relationships><Relationship Id=\"rId1\" Type=\"{rel}/worksheet\" Target=\"worksheets/sheet1.xml\"/></Relationships>")),
            ("xl/worksheets/sheet1.xml", "<worksheet xmlns:r=\"r\"><sheetData/></worksheet>"),
        ]);
        let r = report("a.xlsx", &orig, saved);
        for id in ["external_links", "data_connections"] {
            assert!(r.kept.contains(&id), "{id} not kept: {:?}", r.kept);
        }
        // The parts of sheets come from the writer, and here nothing wrote them.
        assert_eq!(
            r.losses.iter().map(|l| l.id).collect::<Vec<_>>(),
            vec!["excel_tables", "pivot_tables", "smartart", "threaded_comments"],
            "{:?}",
            r.losses
        );
        let out = zip_read(&r.bytes).unwrap_or_default();
        for part in [
            "xl/externalLinks/externalLink1.xml",
            "xl/connections.xml",
        ] {
            assert!(has(&out, part), "{part} missing");
        }
        let book = text(
            get(&out, "xl/workbook.xml")
                .map(|b| b.as_slice())
                .unwrap_or_default(),
        )
        .into_owned();
        assert!(
            book.contains("<externalReferences><externalReference r:id=\""),
            "{book}"
        );
        // The saved package still opens as a workbook.
        assert!(crate::xlsx::read(&r.bytes).is_ok());
    }

    #[test]
    fn the_data_model_and_the_marks_of_names_are_kept() {
        let rel = REL_NS;
        let book = |extra: &str, sheets: &str| format!("<workbook xmlns=\"m\" xmlns:r=\"{rel}\"><sheets>{sheets}</sheets>{extra}</workbook>");
        let types = "<Types><Default Extension=\"data\" ContentType=\"application/vnd.openxmlformats-officedocument.model+data\"/></Types>";
        let orig = zip(&[
            ("[Content_Types].xml", types),
            ("xl/workbook.xml", &book("<definedNames><definedName name=\"_xlcn.T\" hidden=\"1\">T[]</definedName><definedName name=\"Rate\" localSheetId=\"1\" comment=\"The tax &amp; more\">1</definedName></definedNames><extLst><ext uri=\"{0}\"/><ext uri=\"{FCE2AD5D-F65C-4FA6-A056-5C36A1767C68}\" xmlns:x15=\"http://schemas.microsoft.com/office/spreadsheetml/2010/11/main\"><x15:dataModel><x15:modelTables><x15:modelTable id=\"T\" name=\"T\" connection=\"C\"/></x15:modelTables></x15:dataModel></ext></extLst>", "<sheet name=\"A\"/><sheet name=\"B\"/>")),
            ("xl/_rels/workbook.xml.rels", &format!("<Relationships><Relationship Id=\"rId6\" Type=\"{rel}/powerPivotData\" Target=\"model/item.data\"/></Relationships>")),
            ("xl/model/item.data", "the model"),
            ("xl/connections.xml", "<connections/>"),
        ]);
        // The sheet B is the first one now.
        let saved = zip(&[
            ("[Content_Types].xml", "<Types></Types>"),
            ("xl/workbook.xml", &book("<definedNames><definedName name=\"_xlcn.T\">T[]</definedName><definedName name=\"Rate\" localSheetId=\"0\">1</definedName><definedName name=\"Rate\">2</definedName></definedNames>", "<sheet name=\"B\"/><sheet name=\"A\"/>")),
            ("xl/_rels/workbook.xml.rels", "<Relationships></Relationships>"),
        ]);
        let r = report("a.xlsx", &orig, saved);
        assert!(r.losses.is_empty(), "{:?}", r.losses);
        let out = zip_read(&r.bytes).unwrap_or_default();
        let part = |n: &str| text(get(&out, n).map(|b| b.as_slice()).unwrap_or_default()).into_owned();
        assert_eq!(part("xl/model/item.data"), "the model");
        assert!(part("[Content_Types].xml").contains("model+data") && part("xl/_rels/workbook.xml.rels").contains("model/item.data"));
        let wb = part("xl/workbook.xml");
        for t in ["<definedName name=\"_xlcn.T\" hidden=\"1\">", "localSheetId=\"0\" comment=\"The tax &amp; more\">1<", "<definedName name=\"Rate\">2<", "<x15:modelTable id=\"T\""] {
            assert!(wb.contains(t), "{t} in {wb}");
        }
        assert!(xml::parse(wb.as_bytes()).is_ok(), "{wb}");
    }

    #[test]
    fn docx_glossary_and_odf_settings_are_kept() {
        let orig = zip(&[
            ("[Content_Types].xml", "<Types></Types>"),
            ("word/document.xml", "<w:document/>"),
            (
                "word/glossary/document.xml",
                "<w:document><w:body/></w:document>",
            ),
        ]);
        let saved = zip(&[
            ("[Content_Types].xml", "<Types></Types>"),
            ("word/document.xml", "<w:document/>"),
        ]);
        let r = report("a.docx", &orig, saved);
        assert!(
            r.kept.contains(&"glossary") && r.losses.is_empty(),
            "{:?} {:?}",
            r.kept,
            r.losses
        );
        let out = zip_read(&r.bytes).unwrap_or_default();
        assert!(has(&out, "word/glossary/document.xml"));
        let rels = text(
            get(&out, "word/_rels/document.xml.rels")
                .map(|b| b.as_slice())
                .unwrap_or_default(),
        )
        .into_owned();
        assert!(rels.contains("glossaryDocument"), "{rels}");

        let man = "<manifest:manifest xmlns:manifest=\"urn:oasis:names:tc:opendocument:xmlns:manifest:1.0\"></manifest:manifest>";
        let orig = zip(&[
            ("mimetype", "application/vnd.oasis.opendocument.spreadsheet"),
            ("content.xml", "<office:document-content/>"),
            ("settings.xml", "<office:document-settings/>"),
            ("META-INF/manifest.xml", man),
        ]);
        let saved = zip(&[
            ("mimetype", "application/vnd.oasis.opendocument.spreadsheet"),
            ("content.xml", "<office:document-content/>"),
            ("META-INF/manifest.xml", man),
        ]);
        let r = report("a.ods", &orig, saved);
        assert!(r.kept.contains(&"settings"), "{:?}", r.kept);
        let out = zip_read(&r.bytes).unwrap_or_default();
        assert!(has(&out, "settings.xml"));
        let m = text(
            get(&out, "META-INF/manifest.xml")
                .map(|b| b.as_slice())
                .unwrap_or_default(),
        )
        .into_owned();
        assert!(m.contains("settings.xml"), "{m}");
    }

    #[test]
    fn xlsx_print_setup_goes_back_into_its_sheet() {
        let wb = "<workbook xmlns:r=\"r\"><sheets><sheet name=\"A\" sheetId=\"1\" r:id=\"rId1\"/></sheets></workbook>";
        let rels = "<Relationships><Relationship Id=\"rId1\" Type=\"x/worksheet\" Target=\"worksheets/sheet1.xml\"/></Relationships>";
        let orig = zip(&[
            ("[Content_Types].xml", "<Types></Types>"),
            ("xl/workbook.xml", wb),
            ("xl/_rels/workbook.xml.rels", rels),
            (
                "xl/worksheets/sheet1.xml",
                "<x:worksheet xmlns:x=\"m\" xmlns:r=\"r\"><x:sheetData/><x:pageMargins left=\"0.5\" right=\"0.5\" top=\"1\" bottom=\"1\" header=\"0.3\" footer=\"0.3\"/><x:pageSetup orientation=\"landscape\" r:id=\"rId9\"/><x:headerFooter><x:oddFooter>Page &amp;P</x:oddFooter></x:headerFooter></x:worksheet>",
            ),
        ]);
        let saved = zip(&[
            ("[Content_Types].xml", "<Types></Types>"),
            ("xl/workbook.xml", wb),
            ("xl/_rels/workbook.xml.rels", rels),
            (
                "xl/worksheets/sheet1.xml",
                "<worksheet xmlns=\"m\"><sheetData/><drawing r:id=\"rId1\"/></worksheet>",
            ),
        ]);
        let r = report("a.xlsx", &orig, saved);
        assert_eq!(r.kept, vec!["print_setup"]);
        assert!(r.losses.is_empty(), "{:?}", r.losses);
        let out = zip_read(&r.bytes).unwrap_or_default();
        let sheet = text(
            get(&out, "xl/worksheets/sheet1.xml")
                .map(|b| b.as_slice())
                .unwrap_or_default(),
        )
        .into_owned();
        assert!(sheet.contains("<pageMargins left=\"0.5\""), "{sheet}");
        assert!(
            sheet.contains("<pageSetup orientation=\"landscape\"/>"),
            "printer settings part id dropped: {sheet}"
        );
        assert!(
            sheet.contains("<oddFooter>Page &amp;P</oddFooter>"),
            "{sheet}"
        );
        assert!(
            sheet.find("<headerFooter").unwrap_or(usize::MAX) < sheet.find("<drawing").unwrap_or(0),
            "schema order: {sheet}"
        );
    }

    #[test]
    fn custom_xml_and_custom_properties_are_kept() {
        let orig = zip(&[
            ("[Content_Types].xml", "<Types></Types>"),
            ("_rels/.rels", "<Relationships></Relationships>"),
            ("word/document.xml", "<w:document/>"),
            ("customXml/item1.xml", "<b:Sources/>"),
            ("customXml/itemProps1.xml", "<ds:datastoreItem/>"),
            ("customXml/_rels/item1.xml.rels", "<Relationships/>"),
            ("docProps/custom.xml", "<Properties/>"),
            ("docProps/core.xml", "<cp:coreProperties><dc:title>T</dc:title><dcterms:modified xsi:type=\"x\">2001-01-01T00:00:00Z</dcterms:modified></cp:coreProperties>"),
        ]);
        let saved = zip(&[
            (
                "[Content_Types].xml",
                "<Types><Default Extension=\"xml\" ContentType=\"application/xml\"/></Types>",
            ),
            ("_rels/.rels", "<Relationships></Relationships>"),
            ("word/document.xml", "<w:document/>"),
            (
                "word/_rels/document.xml.rels",
                "<Relationships></Relationships>",
            ),
        ]);
        let r = report("a.docx", &orig, saved);
        assert_eq!(
            r.kept,
            vec!["custom_xml", "core_properties", "custom_properties"]
        );
        assert!(r.losses.is_empty(), "{:?}", r.losses);
        let out = zip_read(&r.bytes).unwrap_or_default();
        let core = text(
            get(&out, "docProps/core.xml")
                .map(|b| b.as_slice())
                .unwrap_or_default(),
        )
        .into_owned();
        assert!(
            core.contains("<dc:title>T</dc:title>")
                && !core.contains("2001-01-01")
                && core.contains("</dcterms:modified>"),
            "{core}"
        );
        let ct = text(
            get(&out, "[Content_Types].xml")
                .map(|b| b.as_slice())
                .unwrap_or_default(),
        )
        .into_owned();
        assert!(
            ct.contains("/customXml/itemProps1.xml") && ct.contains("/docProps/custom.xml"),
            "{ct}"
        );
        let rels = text(
            get(&out, "word/_rels/document.xml.rels")
                .map(|b| b.as_slice())
                .unwrap_or_default(),
        )
        .into_owned();
        assert!(rels.contains("Target=\"../customXml/item1.xml\""), "{rels}");
        let root = text(
            get(&out, "_rels/.rels")
                .map(|b| b.as_slice())
                .unwrap_or_default(),
        )
        .into_owned();
        assert!(root.contains("custom-properties"), "{root}");
    }

    #[test]
    fn odf_macros_and_metadata_are_kept() {
        let man = "<manifest:manifest xmlns:manifest=\"urn:oasis:names:tc:opendocument:xmlns:manifest:1.0\"><manifest:file-entry manifest:full-path=\"/\" manifest:media-type=\"application/vnd.oasis.opendocument.text\"/></manifest:manifest>";
        let orig = zip(&[
            ("mimetype", "application/vnd.oasis.opendocument.text"),
            ("content.xml", "<office:document-content/>"),
            ("meta.xml", "<office:document-meta/>"),
            ("Basic/script-lc.xml", "<library:libraries/>"),
            ("Basic/Standard/Module1.xml", "<script:module/>"),
            ("META-INF/manifest.xml", man),
        ]);
        let saved = zip(&[
            ("mimetype", "application/vnd.oasis.opendocument.text"),
            ("content.xml", "<office:document-content/>"),
            ("META-INF/manifest.xml", man),
        ]);
        let r = report("a.odt", &orig, saved);
        assert_eq!(r.kept, vec!["macros", "document_properties"]);
        assert!(r.losses.is_empty(), "{:?}", r.losses);
        let out = zip_read(&r.bytes).unwrap_or_default();
        assert_eq!(
            out.first().map(|(n, _)| n.as_str()),
            Some("mimetype"),
            "mimetype stays first"
        );
        let m = text(
            get(&out, "META-INF/manifest.xml")
                .map(|b| b.as_slice())
                .unwrap_or_default(),
        )
        .into_owned();
        assert!(
            m.contains("Basic/Standard/Module1.xml") && m.contains("meta.xml"),
            "{m}"
        );
    }

    #[test]
    fn a_library_of_macros_with_a_password_stays_encrypted() {
        let head = "<manifest:manifest xmlns:manifest=\"urn:oasis:names:tc:opendocument:xmlns:manifest:1.0\"><manifest:file-entry manifest:full-path=\"/\" manifest:media-type=\"application/vnd.oasis.opendocument.text\"/>";
        let entry = "<manifest:file-entry manifest:full-path=\"Basic/Mine/Module1.xml\" manifest:media-type=\"text/xml\" manifest:size=\"5\"><manifest:encryption-data manifest:checksum=\"abc\"><manifest:algorithm manifest:algorithm-name=\"http://www.w3.org/2001/04/xmlenc#aes256-cbc\"/></manifest:encryption-data></manifest:file-entry>";
        let man = format!("{head}{entry}</manifest:manifest>");
        let orig = zip(&[("mimetype", "application/vnd.oasis.opendocument.text"), ("content.xml", "<office:document-content/>"), ("Basic/Mine/Module1.xml", "\u{1}\u{2}"), ("META-INF/manifest.xml", &man)]);
        // The document itself opens without a password.
        assert!(!crate::odf_crypto::is_encrypted(&orig));
        let plain = format!("{head}</manifest:manifest>");
        let saved = zip(&[("mimetype", "application/vnd.oasis.opendocument.text"), ("content.xml", "<office:document-content/>"), ("META-INF/manifest.xml", &plain)]);
        let out = zip_read(&report("a.odt", &orig, saved).bytes).unwrap_or_default();
        assert!(text(get(&out, "META-INF/manifest.xml").map(|b| b.as_slice()).unwrap_or_default()).contains(entry));
        assert!(!crate::odf_crypto::is_encrypted(&zip(&[("mimetype", "x"), ("META-INF/manifest.xml", &man)])));
        let whole = man.replace("Basic/Mine/Module1.xml", "content.xml");
        assert!(crate::odf_crypto::is_encrypted(&zip(&[("mimetype", "x"), ("META-INF/manifest.xml", &whole)])));
    }

    #[test]
    fn a_save_with_nothing_unmodelled_reports_nothing() {
        for name in [
            "corpus/sales.xlsx",
            "corpus/lo-sales.xlsx",
            "corpus/report.docx",
            "corpus/lo-report.docx",
            "corpus/comments.docx",
            "corpus/hf-notes.docx",
            "corpus/sales.ods",
            "corpus/report.odt",
            "corpus/comments.odt",
            "corpus/hf-notes.odt",
        ] {
            let orig = fixture(name);
            if orig.is_empty() {
                continue;
            }
            let kind = PkgKind::from_name(name).unwrap_or(PkgKind::Xlsx);
            let saved = match kind {
                PkgKind::Xlsx => crate::xlsx::read(&orig)
                    .and_then(|w| crate::xlsx::write(&w))
                    .unwrap_or_default(),
                PkgKind::Ods => crate::ods::read(&orig)
                    .and_then(|w| crate::ods::write(&w))
                    .unwrap_or_default(),
                PkgKind::Odt => crate::doc::odt::read(&orig, false)
                    .map(|d| crate::doc::odt::write(&d))
                    .unwrap_or_default(),
                _ => crate::doc::docx::read(&orig, false, true)
                    .map(|d| crate::doc::docx::write(&d))
                    .unwrap_or_default(),
            };
            let r = report(name, &orig, saved);
            assert!(r.losses.is_empty(), "{name}: {:?}", r.losses);
        }
    }

    #[test]
    fn a_file_that_is_not_a_package_never_stops_the_save() {
        let r = report("a.docx", b"not a zip", vec![1, 2, 3]);
        assert_eq!(r.bytes, vec![1, 2, 3]);
        assert!(r.losses.is_empty() && r.kept.is_empty());
    }
}
