//! What a save keeps and what it drops.
//!
//! The DOCX, XLSX, ODT and ODS writers make a new package from the model, so content that the model does not hold
//! (pivot tables, macros, threaded comments, Excel Tables, print setup, SmartArt ...) is not in the saved file. This
//! module does two things after the writer:
//!
//! 1. [`keep`] copies the parts that can go back unchanged from the original package into the saved one: custom XML
//!    data and custom document properties (OOXML), print setup of each sheet, external links, data connections,
//!    pivot caches and tables, Excel Tables, threaded comments and query tables (XLSX), the glossary (DOCX),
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

    fn ooxml(self) -> bool {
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

type Entries = Vec<(String, Vec<u8>)>;

fn text(b: &[u8]) -> std::borrow::Cow<'_, str> {
    String::from_utf8_lossy(b)
}

fn lower(name: &str) -> String {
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

/// The amount of each kind of content that some writers drop.
pub fn features(kind: PkgKind, e: &Entries) -> BTreeMap<&'static str, u32> {
    let mut f: BTreeMap<&'static str, u32> = BTreeMap::new();
    let mut put = |id: &'static str, n: u32| {
        if n > 0 {
            *f.entry(id).or_insert(0) += n;
        }
    };
    if kind.ooxml() {
        put("macros", count_parts(e, |n| n.ends_with("vbaproject.bin")));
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
            put(
                "headers_footers",
                count_parts(e, |n| {
                    is_xml_in(n, "word/", "header") || is_xml_in(n, "word/", "footer")
                }),
            );
        }
        PkgKind::Odt | PkgKind::Ods | PkgKind::Odp => {
            let content = |n: &str| n == "content.xml";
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

// ---------------------------------------------------------------------------------------------------------- keep

fn get<'a>(e: &'a Entries, name: &str) -> Option<&'a Vec<u8>> {
    e.iter()
        .find(|(n, _)| n.eq_ignore_ascii_case(name))
        .map(|(_, b)| b)
}

fn has(e: &Entries, name: &str) -> bool {
    get(e, name).is_some()
}

fn set(e: &mut Entries, name: &str, bytes: Vec<u8>) {
    match e.iter_mut().find(|(n, _)| n.eq_ignore_ascii_case(name)) {
        Some(slot) => slot.1 = bytes,
        None => e.push((name.to_string(), bytes)),
    }
}

/// Inserts `add` before the closing tag `close` of a part (or at the end when there is none).
fn insert_before_close(part: &str, close: &str, add: &str) -> String {
    match part.rfind(close) {
        Some(i) => format!("{}{}{}", &part[..i], add, &part[i..]),
        None => format!("{part}{add}"),
    }
}

/// Adds a content-type override, unless the part already has one.
fn add_override(e: &mut Entries, part: &str, content_type: &str) {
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
fn add_rel(e: &mut Entries, rels: &str, rel_type: &str, target: &str) -> String {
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
struct Rel {
    id: String,
    kind: String,
    target: String,
    external: bool,
}

fn rel_entries(b: &[u8]) -> Vec<Rel> {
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
                external: n
                    .attr("TargetMode")
                    .is_some_and(|m| m.eq_ignore_ascii_case("External")),
            })
        })
        .collect()
}

/// The .rels part of a part ("xl/tables/table1.xml" -> "xl/tables/_rels/table1.xml.rels").
fn rels_of(part: &str) -> String {
    match part.rsplit_once('/') {
        Some((dir, file)) => format!("{dir}/_rels/{file}.rels"),
        None => format!("_rels/{part}.rels"),
    }
}

/// A relationship target as a package path, resolved against the folder of the part that holds the relationship.
/// Nothing for a target outside the package (a file path, a URL).
fn resolve(dir: &str, target: &str) -> Option<String> {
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

fn dir_of(part: &str) -> &str {
    part.rsplit_once('/').map(|(d, _)| d).unwrap_or("")
}

/// The content type the original package gives a part, from its [Content_Types].xml.
fn original_content_type(original: &Entries, part: &str) -> Option<String> {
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

/// Copies one part (and its own relationships) from the original into the saved package, when the saved package
/// does not have it. The content type comes from the original, or from `fallback` when the original has none.
fn copy_part(original: &Entries, saved: &mut Entries, part: &str, fallback: &str) -> bool {
    if has(saved, part) {
        return true;
    }
    let Some(bytes) = get(original, part) else {
        return false;
    };
    saved.push((part.to_string(), bytes.clone()));
    let ct = original_content_type(original, part).unwrap_or_else(|| fallback.to_string());
    if !ct.is_empty() {
        add_override(saved, part, &ct);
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

const REL_NS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

/// The main part of an OOXML package and its relationships part ("word/document.xml", "word/_rels/document.xml.rels").
fn main_part(kind: PkgKind) -> (&'static str, &'static str) {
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
    let theme = format!("{dir}/theme/theme1.xml");
    if kind == PkgKind::Xlsx && !saved.iter().any(|(n, _)| lower(n).contains("/theme/")) {
        if let Some(b) = get(original, &theme) {
            saved.push((theme.clone(), b.clone()));
            add_override(saved, &theme, "application/vnd.openxmlformats-officedocument.theme+xml");
            add_rel(saved, main_rels, &format!("{REL_NS}/theme"), "theme/theme1.xml");
            kept.push("theme");
        }
    }
    // Title, author, subject, keywords and the date of the first save. Only the date of the last change is new.
    if let Some(b) = get(original, "docProps/core.xml").filter(|_| !has(saved, "docProps/core.xml"))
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
fn insert_in_part(e: &mut Entries, part: &str, marks: &[&str], close: &str, add: &str) -> bool {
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

/// The parts of a workbook that the sheet model does not hold but that can go back unchanged, with the workbook
/// and sheet references that make them reachable: external links, data connections, pivot caches and pivot
/// tables, Excel Tables, threaded comments and persons, query tables. A part is only put back when the saved
/// package has none of its kind, and a sheet part only into the sheet of the same name, so an edited structure
/// is never given a reference to a part that belongs to another sheet. Pivot caches are marked refreshOnLoad,
/// because the cells under them may have changed. What cannot go back safely (SmartArt, slicers, charts,
/// embedded objects, the data model) stays out and is reported as a loss.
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
    let links: Vec<String> = original
        .iter()
        .map(|(n, _)| n.clone())
        .filter(|n| is_xml_in(&lower(n), "xl/externallinks/", "externallink"))
        .collect();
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

    // Pivot caches: definition and records, listed in the workbook with their cache ids.
    let orig_wb = get(original, "xl/workbook.xml").and_then(|b| xml::parse_lenient(b).ok());
    let orig_wb_rels = get(original, wb_rels)
        .map(|b| rel_entries(b))
        .unwrap_or_default();
    let caches: Vec<(String, String)> = orig_wb
        .as_ref()
        .map(|wb| {
            wb.all_local("pivotCache")
                .iter()
                .filter_map(|c| {
                    let cache_id = c.attr("cacheId")?.to_string();
                    let rid = c.attrs.iter().find(|(k, _)| k.ends_with(":id"))?.1.clone();
                    let rel = orig_wb_rels.iter().find(|r| r.id == rid)?;
                    Some((cache_id, resolve("xl", &rel.target)?))
                })
                .collect()
        })
        .unwrap_or_default();
    let saved_wb_text = get(saved, "xl/workbook.xml")
        .map(|b| text(b).into_owned())
        .unwrap_or_default();
    if !caches.is_empty() && !saved_wb_text.contains("<pivotCaches") {
        let mut refs = String::new();
        for (cache_id, part) in &caches {
            if !copy_part(original, saved, part, "application/vnd.openxmlformats-officedocument.spreadsheetml.pivotCacheDefinition+xml") {
                continue;
            }
            // The cells may have changed: ask the next program to refresh the cache from its source.
            if let Some(b) = get(saved, part).map(|b| text(b).into_owned()) {
                if let Some(at) = b.find("<pivotCacheDefinition") {
                    if let Some(end) = b[at..].find('>') {
                        let tag = &b[at..at + end];
                        if !tag.contains("refreshOnLoad") {
                            let out =
                                format!("{} refreshOnLoad=\"1\"{}", &b[..at + end], &b[at + end..]);
                            set(saved, part, out.into_bytes());
                        }
                    }
                }
            }
            // The records part that the definition points to.
            for rel in get(original, &rels_of(part))
                .map(|b| rel_entries(b))
                .unwrap_or_default()
            {
                if let Some(records) = resolve(dir_of(part), &rel.target) {
                    copy_part(original, saved, &records, "application/vnd.openxmlformats-officedocument.spreadsheetml.pivotCacheRecords+xml");
                }
            }
            let target = part.strip_prefix("xl/").unwrap_or(part);
            let id = add_rel(
                saved,
                wb_rels,
                &format!("{REL_NS}/pivotCacheDefinition"),
                target,
            );
            refs.push_str(&format!(
                "<pivotCache cacheId=\"{}\" r:id=\"{id}\"/>",
                xml::esc(cache_id)
            ));
        }
        if !refs.is_empty() {
            insert_in_part(
                saved,
                "xl/workbook.xml",
                &["<smartTagPr", "<functionGroups", "<extLst"],
                "</workbook>",
                &format!("<pivotCaches>{refs}</pivotCaches>"),
            );
        }
    }

    // Persons, for threaded comments.
    if !has(saved, "xl/persons/person.xml")
        && copy_part(
            original,
            saved,
            "xl/persons/person.xml",
            "application/vnd.openxmlformats-officedocument.spreadsheetml.person+xml",
        )
    {
        add_rel(
            saved,
            wb_rels,
            "http://schemas.microsoft.com/office/2017/10/relationships/person",
            "persons/person.xml",
        );
    }

    // Sheet parts, into the sheet of the same name only.
    let (from, to) = (sheet_parts(original), sheet_parts(saved));
    let (from_names, to_names) = (sheet_names(original), sheet_names(saved));
    let mut kept_tables = false;
    let mut kept_pivots = false;
    let mut kept_threaded = false;
    let mut kept_query = false;
    for (i, (src, dst)) in from.iter().zip(to.iter()).enumerate() {
        if from_names.get(i) != to_names.get(i) || from_names.get(i).is_none() {
            continue;
        }
        let dst_rels = rels_of(dst);
        let dst_text = get(saved, dst)
            .map(|b| text(b).into_owned())
            .unwrap_or_default();
        let mut table_refs = String::new();
        for rel in get(original, &rels_of(src))
            .map(|b| rel_entries(b))
            .unwrap_or_default()
        {
            if rel.external {
                continue;
            }
            let Some(part) = resolve(dir_of(src), &rel.target) else {
                continue;
            };
            let target = format!("../{}", part.strip_prefix("xl/").unwrap_or(&part));
            if rel.kind.ends_with("/table") && !dst_text.contains("<tableParts") {
                if copy_part(
                    original,
                    saved,
                    &part,
                    "application/vnd.openxmlformats-officedocument.spreadsheetml.table+xml",
                ) {
                    let id = add_rel(saved, &dst_rels, &rel.kind, &target);
                    table_refs.push_str(&format!("<tablePart r:id=\"{id}\"/>"));
                    kept_tables = true;
                }
            } else if rel.kind.ends_with("/pivotTable") {
                if copy_part(
                    original,
                    saved,
                    &part,
                    "application/vnd.openxmlformats-officedocument.spreadsheetml.pivotTable+xml",
                ) {
                    add_rel(saved, &dst_rels, &rel.kind, &target);
                    kept_pivots = true;
                }
            } else if rel.kind.ends_with("/threadedComment")
                || lower(&part).starts_with("xl/threadedcomments/")
            {
                if copy_part(
                    original,
                    saved,
                    &part,
                    "application/vnd.ms-excel.threadedcomments+xml",
                ) {
                    add_rel(saved, &dst_rels, &rel.kind, &target);
                    kept_threaded = true;
                }
            } else if rel.kind.ends_with("/queryTable") {
                if copy_part(
                    original,
                    saved,
                    &part,
                    "application/vnd.openxmlformats-officedocument.spreadsheetml.queryTable+xml",
                ) {
                    add_rel(saved, &dst_rels, &rel.kind, &target);
                    kept_query = true;
                }
            }
        }
        if !table_refs.is_empty() {
            let count = table_refs.matches("<tablePart ").count();
            insert_in_part(
                saved,
                dst,
                &["<extLst"],
                "</worksheet>",
                &format!("<tableParts count=\"{count}\">{table_refs}</tableParts>"),
            );
        }
    }
    if kept_tables {
        kept.push("excel_tables");
    }
    if kept_pivots {
        kept.push("pivot_tables");
    }
    if kept_threaded {
        kept.push("threaded_comments");
    }
    if kept_query && !kept.contains(&"data_connections") {
        kept.push("data_connections");
    }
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
            "application/vnd.openxmlformats-officedocument.wordprocessingml.document.glossary+xml",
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

/// Puts back, into the saved package, the parts of the original that can go back unchanged.
pub fn keep(kind: PkgKind, original: &Entries, saved: &mut Entries) -> Vec<&'static str> {
    let mut kept = Vec::new();
    match kind {
        PkgKind::Docx | PkgKind::Xlsx => {
            keep_ooxml_package_parts(kind, original, saved, &mut kept);
            if kind == PkgKind::Xlsx {
                keep_xlsx_print_setup(original, saved, &mut kept);
                keep_xlsx_parts(original, saved, &mut kept);
            } else {
                keep_docx_parts(original, saved, &mut kept);
            }
        }
        PkgKind::Odt | PkgKind::Ods => keep_odf_parts(original, saved, &mut kept),
        // The slide editors change the original package in place, so they keep everything already.
        PkgKind::Pptx | PkgKind::Odp => {}
    }
    kept
}

/// The bytes to write after a save over `original`, and what they still drop. When either package cannot be read,
/// the saved bytes are given back unchanged with no losses: this check must never stop a save.
pub fn report(kind: PkgKind, original: &[u8], saved: Vec<u8>) -> SaveReport {
    let (Ok(orig), Ok(mut out)) = (zip_read(original), zip_read(&saved)) else {
        return SaveReport {
            bytes: saved,
            losses: Vec::new(),
            kept: Vec::new(),
        };
    };
    if orig.is_empty() || out.is_empty() {
        return SaveReport {
            bytes: saved,
            losses: Vec::new(),
            kept: Vec::new(),
        };
    }
    let kept = keep(kind, &orig, &mut out);
    let losses = losses(kind, &orig, &out);
    let bytes = if kept.is_empty() {
        saved
    } else {
        crate::doc::odt::write_package(&out)
    };
    SaveReport {
        bytes,
        losses,
        kept,
    }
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
        let r = report(PkgKind::Xlsx, &orig, saved);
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
            "<workbook xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\" xmlns:r=\"{rel}\"><sheets><sheet name=\"Data\" sheetId=\"1\" r:id=\"rId1\"/></sheets><pivotCaches><pivotCache cacheId=\"7\" r:id=\"rId9\"/></pivotCaches><calcPr/></workbook>"
        );
        let wb_rels = format!(
            "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"{rel}/worksheet\" Target=\"worksheets/sheet1.xml\"/><Relationship Id=\"rId9\" Type=\"{rel}/pivotCacheDefinition\" Target=\"pivotCache/pivotCacheDefinition1.xml\"/></Relationships>"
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
        let r = report(PkgKind::Xlsx, &orig, saved);
        for id in [
            "excel_tables",
            "pivot_tables",
            "external_links",
            "data_connections",
            "threaded_comments",
        ] {
            assert!(r.kept.contains(&id), "{id} not kept: {:?}", r.kept);
        }
        // SmartArt cannot go back safely (its drawing reference is gone) and stays a warned loss.
        assert_eq!(
            r.losses.iter().map(|l| l.id).collect::<Vec<_>>(),
            vec!["smartart"],
            "{:?}",
            r.losses
        );
        let out = zip_read(&r.bytes).unwrap_or_default();
        for part in [
            "xl/tables/table1.xml",
            "xl/pivotTables/pivotTable1.xml",
            "xl/pivotCache/pivotCacheDefinition1.xml",
            "xl/pivotCache/pivotCacheRecords1.xml",
            "xl/externalLinks/externalLink1.xml",
            "xl/connections.xml",
            "xl/threadedComments/threadedComment1.xml",
            "xl/persons/person.xml",
        ] {
            assert!(has(&out, part), "{part} missing");
        }
        let sheet = text(
            get(&out, "xl/worksheets/sheet1.xml")
                .map(|b| b.as_slice())
                .unwrap_or_default(),
        )
        .into_owned();
        assert!(
            sheet.contains("<tableParts count=\"1\"><tablePart r:id=\""),
            "{sheet}"
        );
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
        assert!(
            book.contains("<pivotCaches><pivotCache cacheId=\"7\" r:id=\""),
            "{book}"
        );
        let def = text(
            get(&out, "xl/pivotCache/pivotCacheDefinition1.xml")
                .map(|b| b.as_slice())
                .unwrap_or_default(),
        )
        .into_owned();
        assert!(def.contains("refreshOnLoad=\"1\""), "{def}");
        let types = text(
            get(&out, "[Content_Types].xml")
                .map(|b| b.as_slice())
                .unwrap_or_default(),
        )
        .into_owned();
        assert!(
            types.contains("/xl/tables/table1.xml") && types.contains("spreadsheetml.table+xml"),
            "{types}"
        );
        // The saved package still opens as a workbook.
        assert!(crate::xlsx::read(&r.bytes).is_ok());
    }

    #[test]
    fn a_renamed_sheet_gets_no_parts_from_the_old_one() {
        let rel = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
        let wb = |name: &str| {
            format!("<workbook xmlns:r=\"{rel}\"><sheets><sheet name=\"{name}\" sheetId=\"1\" r:id=\"rId1\"/></sheets></workbook>")
        };
        let rels = format!("<Relationships><Relationship Id=\"rId1\" Type=\"{rel}/worksheet\" Target=\"worksheets/sheet1.xml\"/></Relationships>");
        let sheet_rels = format!("<Relationships><Relationship Id=\"rId2\" Type=\"{rel}/table\" Target=\"../tables/table1.xml\"/></Relationships>");
        let orig = zip(&[
            ("[Content_Types].xml", "<Types></Types>"),
            ("xl/workbook.xml", &wb("Data")),
            ("xl/_rels/workbook.xml.rels", &rels),
            (
                "xl/worksheets/sheet1.xml",
                "<worksheet><sheetData/></worksheet>",
            ),
            ("xl/worksheets/_rels/sheet1.xml.rels", &sheet_rels),
            (
                "xl/tables/table1.xml",
                "<table name=\"Sales\" ref=\"A1:B3\"/>",
            ),
        ]);
        let saved = zip(&[
            ("[Content_Types].xml", "<Types></Types>"),
            ("xl/workbook.xml", &wb("Other")),
            ("xl/_rels/workbook.xml.rels", &rels),
            (
                "xl/worksheets/sheet1.xml",
                "<worksheet><sheetData/></worksheet>",
            ),
        ]);
        let r = report(PkgKind::Xlsx, &orig, saved);
        assert!(!r.kept.contains(&"excel_tables"), "{:?}", r.kept);
        assert_eq!(
            r.losses.iter().map(|l| l.id).collect::<Vec<_>>(),
            vec!["excel_tables"]
        );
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
        let r = report(PkgKind::Docx, &orig, saved);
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
        let r = report(PkgKind::Ods, &orig, saved);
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
        let r = report(PkgKind::Xlsx, &orig, saved);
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
        let r = report(PkgKind::Docx, &orig, saved);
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
        let r = report(PkgKind::Odt, &orig, saved);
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
            let r = report(kind, &orig, saved);
            assert!(r.losses.is_empty(), "{name}: {:?}", r.losses);
        }
    }

    #[test]
    fn a_file_that_is_not_a_package_never_stops_the_save() {
        let r = report(PkgKind::Docx, b"not a zip", vec![1, 2, 3]);
        assert_eq!(r.bytes, vec![1, 2, 3]);
        assert!(r.losses.is_empty() && r.kept.is_empty());
    }
}
