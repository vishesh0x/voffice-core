//! Reading a .docx package into the document model.
use super::*;
use crate::doc::geo::{self, Geo, HfBody, Inline, TableFloat, TablePlace};
use crate::doc::object::{self, Held, Object};
use crate::doc::notes_kept::NoteBody;
use crate::doc::{Code, CommentBody, More, SectionHeads};
use std::sync::Arc;

// ------------------------------------------------------------------ reading

/// The namespaces the reader knows, with the prefix it looks for (Transitional and Strict OOXML). A part that uses other
/// prefixes is renamed to these (xml::canon_prefixes).
pub(super) const DOCX_NS: &[(&str, &str)] = &[
    ("http://schemas.openxmlformats.org/wordprocessingml/2006/main", "w"),
    ("http://purl.oclc.org/ooxml/wordprocessingml/main", "w"),
    ("http://schemas.openxmlformats.org/officeDocument/2006/relationships", "r"),
    ("http://purl.oclc.org/ooxml/officeDocument/relationships", "r"),
    ("http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing", "wp"),
    ("http://purl.oclc.org/ooxml/drawingml/wordprocessingDrawing", "wp"),
    ("http://schemas.openxmlformats.org/drawingml/2006/main", "a"),
    ("http://purl.oclc.org/ooxml/drawingml/main", "a"),
    ("http://schemas.openxmlformats.org/drawingml/2006/picture", "pic"),
    ("http://purl.oclc.org/ooxml/drawingml/picture", "pic"),
    ("http://schemas.openxmlformats.org/officeDocument/2006/math", "m"),
    ("http://purl.oclc.org/ooxml/officeDocument/math", "m"),
    ("http://schemas.openxmlformats.org/markup-compatibility/2006", "mc"),
    ("http://schemas.microsoft.com/office/word/2010/wordprocessingShape", "wps"),
    ("http://schemas.microsoft.com/office/word/2010/wordml", "w14"),
    ("http://schemas.microsoft.com/office/word/2012/wordml", "w15"),
    ("http://schemas.microsoft.com/office/word/2010/wordprocessingGroup", "wpg"),
    ("http://schemas.microsoft.com/office/word/2010/wordprocessingCanvas", "wpc"),
    ("http://schemas.openxmlformats.org/drawingml/2006/lockedCanvas", "lc"),
    ("http://schemas.openxmlformats.org/drawingml/2006/chart", "c"),
    ("http://purl.oclc.org/ooxml/drawingml/chart", "c"),
    ("http://schemas.microsoft.com/office/drawing/2014/chartex", "cx"),
    ("http://schemas.openxmlformats.org/drawingml/2006/diagram", "dgm"),
    ("http://purl.oclc.org/ooxml/drawingml/diagram", "dgm"),
    ("urn:schemas-microsoft-com:vml", "v"),
    ("urn:schemas-microsoft-com:office:office", "o"),
    ("urn:schemas-microsoft-com:office:word", "w10"),
    // Word 2003 XML uses the same names for paragraphs, runs and tables.
    ("http://schemas.microsoft.com/office/word/2003/wordml", "w"),
    ("http://schemas.openxmlformats.org/package/2006/relationships", ""),
];

/// A part of the package as a tree, with the usual prefixes and one branch of each mc:AlternateContent.
pub(super) fn parse_part(b: &[u8]) -> Result<xml::Node, String> {
    let mut n = xml::parse(b)?;
    xml::canon_prefixes(&mut n, DOCX_NS);
    units::plain(&mut n);
    select_alternates(&mut n, 0);
    Ok(n)
}

/// The namespaces that Word understands in an mc:Choice's Requires (the newer drawing, shape and Word 2010 to 2019 parts).
pub(super) const KNOWN_REQUIRES: &[&str] = &[
    "wps", "wpg", "wpc", "wpi", "w14", "w15", "w16", "w16se", "w16cid", "w16cex", "w16sdtdh", "wp14", "a14", "a15", "a16", "m", "v", "cx", "cx1",
    "cx2", "cx3", "cx4", "cx5", "cx6", "cx7", "cx8", "aink", "am3d", "o", "w10",
];

/// The names that stand for the charts since Word 2016 in an mc:Choice.
const NEWER_CHARTS: &[(&str, &str)] = &[
    ("cx", "http://schemas.microsoft.com/office/drawing/2014/chartex"),
    ("cx1", "http://schemas.microsoft.com/office/drawing/2015/9/8/chartex"),
    ("cx2", "http://schemas.microsoft.com/office/drawing/2015/10/21/chartex"),
    ("cx3", "http://schemas.microsoft.com/office/drawing/2016/5/9/chartex"),
    ("cx4", "http://schemas.microsoft.com/office/drawing/2016/5/10/chartex"),
    ("cx5", "http://schemas.microsoft.com/office/drawing/2016/5/11/chartex"),
    ("cx6", "http://schemas.microsoft.com/office/drawing/2016/5/12/chartex"),
    ("cx7", "http://schemas.microsoft.com/office/drawing/2016/5/13/chartex"),
    ("cx8", "http://schemas.microsoft.com/office/drawing/2016/5/14/chartex"),
];

/// Both branches that [`select_alternates`] kept, under their own names again.
pub(super) fn both_branches(n: &Node) -> Option<Node> {
    let [picture, chart] = n.children.as_slice() else { return None };
    let uri = NEWER_CHARTS.iter().find(|p| Some(p.0) == chart.attr("Requires"))?;
    let mut chart = Node { name: "mc:Choice".into(), ..chart.clone() };
    chart.set_attr(&format!("xmlns:{}", uri.0), Some(uri.1));
    let mut out = Node::new("mc:AlternateContent", &[]);
    out.children = vec![chart, Node { name: "mc:Fallback".into(), ..picture.clone() }];
    Some(out)
}

/// Keeps one branch of each mc:AlternateContent, as Word does: the first mc:Choice whose Requires it understands, else the
/// mc:Fallback. The kept branch is named mc:Choice, which the readers walk into; the others are dropped. Before, the readers
/// always walked the Choice and never the Fallback, so text that a file kept only in the Fallback was lost.
pub(super) fn select_alternates(n: &mut xml::Node, depth: usize) {
    if depth > xml::MAX_DEPTH + 2 {
        return;
    }
    if n.name == "mc:AlternateContent" {
        let pick = n
            .children
            .iter()
            .position(|c| c.name == "mc:Choice" && c.attr("Requires").is_some_and(|r| r.split_whitespace().all(|p| KNOWN_REQUIRES.contains(&p))))
            .or_else(|| n.children.iter().position(|c| c.name == "mc:Fallback"))
            .or_else(|| n.children.iter().position(|c| c.name == "mc:Choice"));
        // Word stores the newer charts with a picture of them beside. The picture shows, and both stay for a save.
        let newer = |c: &xml::Node| c.name == "mc:Choice" && c.attr("Requires").is_some_and(|r| r.starts_with("cx") && NEWER_CHARTS.iter().any(|p| p.0 == r));
        if let (Some(a), Some(b)) = (pick.filter(|k| newer(&n.children[*k])), n.children.iter().position(|c| c.name == "mc:Fallback" && !c.children.is_empty())) {
            let picture = xml::Node { name: "mc:Choice".into(), ..std::mem::take(&mut n.children[b]) };
            let chart = xml::Node { name: "mc:Fallback".into(), ..std::mem::take(&mut n.children[a]) };
            n.retain_children(|_| false);
            n.children = vec![picture, chart];
        } else if let Some(k) = pick {
            let mut i = 0;
            n.retain_children(|_| {
                let keep = i == k;
                i += 1;
                keep
            });
            if let Some(c) = n.children.first_mut() {
                c.name = "mc:Choice".into();
            }
        }
    }
    for c in n.children.iter_mut() {
        select_alternates(c, depth + 1);
    }
}

/// The widest cell span kept. Word itself has at most 63 columns; a span of 2,000,000,000 asked for 48 GB and stopped the app.
pub(super) const MAX_SPAN: i32 = 64;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Mode {
    Accept,
    Reject,
    Keep,
}

/// Reads a .docx; tracked changes are accepted, or rejected with `reject` (the document as it was before
/// them), or kept marked in the runs with `keep`.
///
/// Pictures come as paragraphs of their own, and text boxes as their plain text; shapes and charts are left out. Programs
/// that can show drawings in their place use [`read_whole`].
pub fn read(data: &[u8], reject: bool, keep: bool) -> Result<Doc, DocError> {
    read_with(data, reject, keep, false, &mut Vec::new())
}

/// Reads a .docx with its pictures, shapes and charts where the file has them: in the line of text ([`Run::object`]) or on the
/// page ([`crate::doc::geo::Geo::floats`]). Only an inline picture that is alone in its paragraph is a picture paragraph.
pub fn read_whole(data: &[u8], reject: bool, keep: bool) -> Result<Doc, DocError> {
    read_with(data, reject, keep, true, &mut Vec::new())
}

/// Where a part of the body ends: how many paragraphs the document has after it, and whether something of it (a page break
/// at its end) goes into the next one.
#[derive(Clone, Copy, Debug)]
pub(super) struct Mark {
    pub(super) end: usize,
    pub(super) open: bool,
}

/// The automatic space of web pages is none over the first paragraph, under the last one of a cell, and between the items of a list.
fn settle_auto(ps: &mut [Para], looks: &Looks) {
    fn go(ps: &mut [Para], looks: &Looks, cell: bool) {
        let autos: Vec<[bool; 2]> = ps
            .iter()
            .map(|p| {
                let of = |g: &Option<Arc<Geo>>| g.as_ref().map_or([None; 2], |g| g.auto);
                let (own, style) = (of(&p.geo), of(&looks.of(p).geo));
                [0, 1].map(|k| own[k].or(style[k]) == Some(true))
            })
            .collect();
        let list = |p: &Para| lists::is_list(p).then(|| p.geo.as_ref().and_then(|g| g.list.as_ref()).map(Arc::as_ptr));
        let lists: Vec<_> = ps.iter().map(list).collect();
        let n = ps.len();
        for (i, p) in ps.iter_mut().enumerate() {
            let same = |k: usize| lists[i].is_some() && lists.get(k) == Some(&lists[i]);
            if autos[i][0] && (i == 0 || same(i - 1)) {
                p.before = Some(0.0);
            }
            if autos[i][1] && (cell && i + 1 == n || same(i + 1)) {
                p.after = Some(0.0);
            }
            if let Some(t) = &mut p.table {
                t.rich.iter_mut().for_each(|(_, ps)| go(ps, looks, true));
            }
        }
    }
    go(ps, looks, false);
}

fn rels_of(part: &str) -> String {
    part.rsplit_once('/').map_or_else(|| format!("_rels/{part}.rels"), |(d, n)| format!("{d}/_rels/{n}.rels"))
}

/// What a note holds for the next save, with the links that it uses. Empty: it uses other parts of the file, or names that the new
/// part does not know.
fn note_xml(n: &Node, links: &HashMap<String, String>) -> (String, Vec<(String, String)>) {
    fn fits(n: &Node, links: &HashMap<String, String>, used: &mut Vec<(String, String)>) -> bool {
        let known = |k: &str| matches!(k.split_once(':').map_or("", |k| k.0), "w" | "w14" | "xml");
        known(&n.name)
            && n.attrs.iter().all(|(k, v)| {
                known(k) || k == "r:id" && n.name == "w:hyperlink" && links.get(v).map(|to| if !used.iter().any(|u| u.0 == *v) { used.push((v.clone(), to.clone())) }).is_some()
            })
            && n.children.iter().all(|c| fits(c, links, used))
    }
    let (mut out, mut used) = (String::new(), Vec::new());
    for c in &n.children {
        if !fits(c, links, &mut used) {
            return Default::default();
        }
        c.to_xml(&mut out);
    }
    (out, used)
}

/// The paragraphs of a comment for the next save. Empty: they use other parts of the file, or names that the new part does not know.
fn body_xml(c: &Node) -> String {
    fn fits(n: &Node) -> bool {
        let known = |k: &str| matches!(k.split_once(':').map_or("", |k| k.0), "w" | "w14" | "xml");
        known(&n.name) && n.attrs.iter().all(|a| known(&a.0)) && n.children.iter().all(fits)
    }
    let mut out = String::new();
    for p in c.kids("w:p") {
        if !fits(p) {
            return String::new();
        }
        let mut p = p.clone();
        p.set_attr("w14:paraId", None);
        p.set_attr("w14:textId", None);
        p.to_xml(&mut out);
    }
    out
}

pub(super) fn read_with(data: &[u8], reject: bool, keep: bool, objects: bool, marks: &mut Vec<Mark>) -> Result<Doc, DocError> {
    // A .docx with a password is not a zip: Word keeps it encrypted inside an OLE file (EncryptedPackage).
    if data.starts_with(&[0xD0, 0xCF, 0x11, 0xE0]) {
        let cfb = crate::legacy::Cfb::new(data.to_vec()).ok();
        let locked = cfb.as_ref().is_some_and(|c| c.open("EncryptedPackage").is_some() || c.open("EncryptionInfo").is_some());
        // With its password, crate::office_crypto::decrypt gives the package back for this reader.
        return Err(DocError(if locked { crate::office_crypto::PASSWORD_NEEDED.into() } else { "This is an old Word (.doc) file, not a .docx file".into() }));
    }
    let (z, bad_parts) = match flat_word_parts(data) {
        Some(z) => (z, Vec::new()),
        None => read_zip_marked(data)?,
    };
    let z = normalize_package(z);
    let Some(document_xml) = z.get("word/document.xml") else {
        return Err(DocError(if data.starts_with(b"PK") { "This file is damaged: its main part is missing".into() } else { "Not a .docx file".into() }));
    };
    // The main part is read even when it is damaged: the text up to the fault is shown, and the document is marked damaged.
    let (document, bad_xml) = xml::parse_marked(document_xml).map(|(mut n, bad)| {
        xml::canon_prefixes(&mut n, DOCX_NS);
        units::plain(&mut n);
        select_alternates(&mut n, 0);
        (n, bad)
    }).map_err(|_| DocError("This file is damaged: its main part cannot be read".into()))?;
    let damaged = bad_xml || bad_parts.iter().any(|p| p.eq_ignore_ascii_case("word/document.xml") || p.ends_with("document.xml"));
    let mut document = document;
    let data_parts = controls::Data::of(&z);
    controls::settle(&mut document, &data_parts, 0);
    // A damaged file can have more bodies: the text of all of them shows.
    if document.kids("w:body").nth(1).is_some() {
        let mut more = Vec::new();
        for b in document.children.iter_mut().filter(|c| c.name == "w:body").skip(1) {
            more.append(&mut b.children);
        }
        if let Some(b) = document.children.iter_mut().find(|c| c.name == "w:body") {
            b.children.append(&mut more);
        }
    }
    let document = document;
    let Some(body) = document.child("w:body") else {
        let mut d = Doc::new(Vec::new(), Looks::default_looks());
        d.damaged = damaged;
        return Ok(d);
    };
    let rels: HashMap<String, String> = z
        .get("word/_rels/document.xml.rels")
        .and_then(|b| parse_part(b).ok())
        .map(|r| {
            r.all("Relationship")
                .iter()
                .filter_map(|n| Some((n.attr("Id")?.to_string(), n.attr("Target")?.to_string())))
                .collect()
        })
        .unwrap_or_default();
    let looks = DocxLooks::new(&z, &document);
    // Notes: footnotes and endnotes, each kind numbered in the order they are referenced.
    let note_texts = |part: &str, tag: &str| -> HashMap<String, NoteBody> {
        let links: HashMap<String, String> = z
            .get(&rels_of(part))
            .and_then(|b| parse_part(b).ok())
            .map(|r| r.kids("Relationship").filter(|n| n.attr("TargetMode") == Some("External")).filter_map(|n| Some((n.attr("Id")?.to_string(), n.attr("Target")?.to_string()))).collect())
            .unwrap_or_default();
        z.get(part)
            .and_then(|b| parse_part(b).ok())
            .map(|root| {
                root.all(tag)
                    .iter()
                    .filter(|n| n.attr("w:type").is_none())
                    .map(|n| {
                        let text = n
                            .all("w:p")
                            .iter()
                            .map(|p| p.all("w:t").iter().map(|t| t.text.as_str()).collect::<String>())
                            .collect::<Vec<_>>()
                            .join("\n");
                        let (xml, links) = note_xml(n, &links);
                        (n.attr("w:id").unwrap_or("").to_string(), NoteBody { end: tag == "w:endnote", text: trim(&text).to_string(), xml, links, ..Default::default() })
                    })
                    .collect()
            })
            .unwrap_or_default()
    };
    let foot_src = note_texts("word/footnotes.xml", "w:footnote");
    let end_src = note_texts("word/endnotes.xml", "w:endnote");
    // Comments: their text from comments.xml; the paragraph and the words they cover from the markers.
    struct Src {
        author: String,
        date: String,
        text: String,
        body: CommentBody,
        /// The w14:paraId of the comment's last paragraph, which commentsExtended.xml names it by.
        para_id: Option<String>,
    }
    let comment_src: Vec<(String, Src)> = z
        .get("word/comments.xml")
        .and_then(|b| parse_part(b).ok())
        .map(|root| {
            root.all("w:comment")
                .iter()
                .map(|c| {
                    let text = c
                        .all("w:p")
                        .iter()
                        .map(|p| p.all("w:t").iter().map(|t| t.text.as_str()).collect::<String>())
                        .collect::<Vec<_>>()
                        .join("\n");
                    (
                        c.attr("w:id").unwrap_or("").to_string(),
                        Src {
                            author: c.attr("w:author").unwrap_or("").to_string(),
                            date: c.attr("w:date").unwrap_or("").to_string(),
                            body: CommentBody { text: trim(&text).to_string(), initials: c.attr("w:initials").unwrap_or("").to_string(), xml: body_xml(c) },
                            text: trim(&text).to_string(),
                            para_id: c.all("w:p").last().and_then(|p| p.attr("w14:paraId")).map(|v| v.to_ascii_uppercase()),
                        },
                    )
                })
                .collect()
        })
        .unwrap_or_default();
    // Anchor (the w:p node, by address: the tree is not mutated while reading) and quoted words per comment.
    let mut anchor_of: HashMap<String, usize> = HashMap::new();
    let mut quote_of: HashMap<String, String> = HashMap::new();
    if !comment_src.is_empty() {
        fn scan(n: &Node, p: Option<usize>, open: &mut Vec<String>, anchor_of: &mut HashMap<String, usize>, quote_of: &mut HashMap<String, String>, depth: usize) {
            if depth > 500 {
                return;
            }
            for c in &n.children {
                match c.name.as_str() {
                    "w:commentRangeStart" => {
                        if let Some(id) = c.attr("w:id") {
                            if !open.iter().any(|o| o == id) {
                                open.push(id.to_string());
                            }
                            quote_of.entry(id.to_string()).or_default();
                            if let Some(p) = p {
                                anchor_of.entry(id.to_string()).or_insert(p);
                            }
                        }
                    }
                    "w:commentRangeEnd" => {
                        if let Some(id) = c.attr("w:id") {
                            open.retain(|o| o != id);
                        }
                    }
                    "w:commentReference" => {
                        if let (Some(id), Some(p)) = (c.attr("w:id"), p) {
                            anchor_of.entry(id.to_string()).or_insert(p);
                        }
                    }
                    "w:t" => {
                        for id in open.iter() {
                            if let Some(q) = quote_of.get_mut(id) {
                                q.push_str(&c.text);
                            }
                        }
                    }
                    "w:p" => scan(c, Some(c as *const Node as usize), open, anchor_of, quote_of, depth + 1),
                    _ => scan(c, p, open, anchor_of, quote_of, depth + 1),
                }
            }
        }
        scan(body, None, &mut Vec::new(), &mut anchor_of, &mut quote_of, 0);
    }
    let tracked = (body.all("w:ins").len() + body.all("w:del").len() + body.all("w:moveFrom").len() + body.all("w:moveTo").len()) as i32;
    let mode = if reject {
        Mode::Reject
    } else if keep {
        Mode::Keep
    } else {
        Mode::Accept
    };
    let author = if tracked > 0 && mode == Mode::Keep {
        body.all("w:ins")
            .into_iter()
            .next()
            .or_else(|| body.all("w:del").into_iter().next())
            .and_then(|n| n.attr("w:author"))
            .map(|s| s.to_string())
    } else {
        None
    };
    // Lists: numbering.xml says whether a list level is a bullet or a number; a paragraph is in a list
    // through its own w:numPr or through its style's.
    let numbering = z.get("word/numbering.xml").and_then(|b| parse_part(b).ok());
    let mut abstract_fmt: HashMap<String, HashMap<String, String>> = HashMap::new();
    let mut abstract_text: HashMap<String, HashMap<String, String>> = HashMap::new();
    let mut num_to_abstract: HashMap<String, String> = HashMap::new();
    // The numbers that one list (numId) begins with again, and the levels that do not start again after each level over them.
    let mut num_over: HashMap<(String, i32), i32> = HashMap::new();
    let mut num_restart: HashMap<(String, i32), i32> = HashMap::new();
    if let Some(num) = &numbering {
        for a in num.kids("w:abstractNum") {
            if let Some(id) = a.attr("w:abstractNumId") {
                abstract_text.insert(
                    id.to_string(),
                    a.kids("w:lvl")
                        .filter_map(|l| {
                            let t = l.child("w:lvlText").and_then(|n| n.attr("w:val"))?;
                            Some((l.attr("w:ilvl").unwrap_or("0").to_string(), t.to_string()))
                        })
                        .collect(),
                );
                abstract_fmt.insert(
                    id.to_string(),
                    a.kids("w:lvl")
                        .map(|l| {
                            (
                                l.attr("w:ilvl").unwrap_or("0").to_string(),
                                places::format_of(l).unwrap_or("bullet").to_string(),
                            )
                        })
                        .collect(),
                );
            }
        }
        for n in num.kids("w:num") {
            num_to_abstract.insert(
                n.attr("w:numId").unwrap_or("").to_string(),
                n.child("w:abstractNumId").and_then(|x| x.attr("w:val")).unwrap_or("").to_string(),
            );
        }
        for a in num.kids("w:abstractNum") {
            for l in a.kids("w:lvl") {
                if let (Some(id), Some(lv), Some(v)) = (a.attr("w:abstractNumId"), i32_of(l.attr("w:ilvl")), i32_of(l.child("w:lvlRestart").and_then(|x| x.attr("w:val")))) {
                    num_restart.insert((id.to_string(), lv), v);
                }
            }
        }
        for n in num.kids("w:num") {
            let id = n.attr("w:numId").unwrap_or("").to_string();
            for o in n.kids("w:lvlOverride") {
                if let (Some(lv), Some(st)) = (i32_of(o.attr("w:ilvl")), i32_of(o.child("w:startOverride").and_then(|x| x.attr("w:val")))) {
                    num_over.insert((id.clone(), lv), st);
                }
            }
        }
    }
    let source = Source::of(&z, "word/document.xml", &document);
    let mut reader = Reader {
        z: &z,
        source: &source,
        codes: Codes::of(body, false, if keep { &[] } else if reject { &["w:ins", "w:moveTo"] } else { &["w:del", "w:moveFrom"] }),
        rels: &rels,
        looks: &looks,
        foot_src: &foot_src,
        end_src: &end_src,
        abstract_fmt: &abstract_fmt,
        num_to_abstract: &num_to_abstract,
        mode,
        changes: Default::default(),
        notes: Vec::new(),
        note_bodies: Vec::new(),
        own_mark: false,
        out: Vec::new(),
        para_of: HashMap::new(),
        bookmark_src: Vec::new(),
        names: Vec::new(),
        section_src: Vec::new(),
        section_widths: body.all("w:sectPr").iter().map(|s| page_of_section(Some(s)).text_width() * EMU_PER_PT).collect(),
        break_next: false,
        drop_at: None,
        col_next: false,
        table_depth: 0,
        cell_fmt: None,
        weak: weak_defaults(&z, &looks),
        block: None,
        inline: Default::default(),
        bullet_uses: HashMap::new(),
        num_over: &num_over,
        num_restart: &num_restart,
        word_counts: Default::default(),
        endnotes: Vec::new(),
        in_header: false,
        objects,
        art_depth: 0,
        old_tables: old_tables(&z),
        split_break: split_break(&z),
    };
    for child in &body.children {
        reader.walk(child, 0);
        marks.push(Mark { end: reader.out.len(), open: reader.break_next || reader.letters_wait() });
    }
    // The bookmarks after the last paragraph.
    let places = reader.codes.take_places();
    if let Some(p) = reader.out.last_mut().filter(|p| p.table.is_none()) {
        p.objects.extend(places.into_iter().map(place));
    }
    let Reader { notes, mut out, para_of, bookmark_src, section_src, bullet_uses, endnotes, note_bodies, .. } = reader;
    // Each numbered item holds Word's number for now: keep it only where counting on would give another number.
    lists::drop_needless_starts(&mut out);
    controls::seal(&mut out);

    let mut doc = Doc::new(out, looks.looks());
    doc.looks.bullets = file_bullets(&bullet_uses, &abstract_fmt, &abstract_text);
    if let Some(s) = z.get("word/settings.xml").and_then(|b| parse_part(b).ok()) {
        doc.looks.skip_top = !old_tables(&z);
        doc.looks.grid_cells = on(s.child("w:compat").and_then(|c| c.child("w:adjustLineHeightInTable")));
        doc.looks.add_space = on(s.child("w:compat").and_then(|c| c.child("w:doNotUseHTMLParagraphAutoSpacing")));
        doc.looks.tab = s.child("w:defaultTabStop").and_then(|t| f32_of(t.attr("w:val"))).filter(|v| *v > 0.0).map_or(0.0, |v| (v / 20.0).clamp(1.0, 1000.0));
    }
    if !doc.looks.add_space {
        settle_auto(&mut doc.paras, &doc.looks);
    }
    doc.footnotes = notes;
    doc.endnotes = endnotes;
    doc.note_bodies = note_bodies;
    doc.tracked_changes = tracked;
    if let Some(a) = author {
        doc.rev_author = a;
    }
    if mode != Mode::Keep {
        doc.settle_changes(mode == Mode::Accept);
    }
    for (id, c) in &comment_src {
        let para = anchor_of.get(id).and_then(|p| para_of.get(p)).copied().or_else(|| doc.paras.len().checked_sub(1));
        doc.comments.push(Comment {
            author: c.author.clone(),
            date: c.date.clone(),
            text: c.text.clone(),
            para,
            quote: quote_of.get(id).map(|q| trim(q).to_string()).unwrap_or_default(),
            key: id.clone(),
            body: Some(std::sync::Arc::new(c.body.clone())),
            ..Default::default()
        });
    }
    // Threads (Word 2013 and later): commentsExtended.xml gives each comment, by the paraId of its last paragraph, the comment
    // it answers and whether it is resolved.
    if let Some(ext) = z.get("word/commentsExtended.xml").and_then(|b| parse_part(b).ok()) {
        let first = doc.comments.len() - comment_src.len();
        let index_of: HashMap<&str, usize> =
            comment_src.iter().enumerate().filter_map(|(k, (_, c))| Some((c.para_id.as_deref()?, first + k))).collect();
        for e in ext.all_local("commentEx") {
            let Some(&k) = e.attr_local("paraId").and_then(|p| index_of.get(p.to_ascii_uppercase().as_str())) else { continue };
            doc.comments[k].done = matches!(e.attr_local("done"), Some("1") | Some("true") | Some("on"));
            doc.comments[k].parent = e.attr_local("paraIdParent").and_then(|p| index_of.get(p.to_ascii_uppercase().as_str())).copied();
        }
        threads::fit(&mut doc.comments);
    }
    for (name, node) in &bookmark_src {
        if let Some(&para) = para_of.get(node) {
            doc.bookmarks.push(Bookmark { name: name.clone(), para: Some(para) });
        }
    }
    // Header and footer of the (last) section: the default ones, else the first given.
    let sect = body.all("w:sectPr").into_iter().last();
    let text_emu = doc.looks.page.text_width() * EMU_PER_PT;
    let part = |tag: &str| -> String {
        let Some(sect) = sect else { return String::new() };
        let refs: Vec<&Node> = sect.kids(tag).collect();
        let Some(r) = refs.iter().find(|r| r.attr("w:type") == Some("default")).or_else(|| refs.iter().find(|r| r.attr("w:type") != Some("first"))) else {
            return String::new();
        };
        hf_text(&z, &rels, r)
    };
    doc.header = part("w:headerReference");
    doc.footer = part("w:footerReference");
    // The logo and the line of the default header and footer.
    let art = |tag: &str, header: bool| -> HfArt {
        let Some(sect) = sect else { return HfArt::default() };
        let refs: Vec<&Node> = sect.kids(tag).collect();
        match refs.iter().find(|r| r.attr("w:type") == Some("default")).or_else(|| refs.iter().find(|r| r.attr("w:type") != Some("first"))) {
            Some(r) => hf_art(&z, &rels, r, header, text_emu),
            None => HfArt::default(),
        }
    };
    doc.header_art = art("w:headerReference", true);
    doc.footer_art = art("w:footerReference", false);
    // The complete headers and footers: their paragraphs, tables, pictures and tab stops.
    let sects: Vec<&Node> = section_src.iter().copied().chain(sect).collect();
    // Different odd and even pages: settings.xml turns it on.
    doc.even_odd = z
        .get("word/settings.xml")
        .and_then(|b| parse_part(b).ok())
        .and_then(|st| st.child("w:evenAndOddHeaders").map(|e| !matches!(e.attr("w:val"), Some("0") | Some("false") | Some("off"))))
        .unwrap_or(false);
    let titled = |s: &Node| s.child("w:titlePg").is_some_and(|t| matches!(t.attr("w:val"), None | Some("1") | Some("true") | Some("on")));
    // The part of each section, for header and footer and each kind. A section that names none goes on with that of the section
    // before it.
    let mut refs: Vec<[[Option<&Node>; 3]; 2]> = Vec::new();
    for s in &sects {
        let mut now = refs.last().copied().unwrap_or_default();
        for (f, tag) in ["w:headerReference", "w:footerReference"].into_iter().enumerate() {
            for (kind, ty) in ["default", "first", "even"].into_iter().enumerate() {
                now[f][kind] = s.kids(tag).find(|r| r.attr("w:type").unwrap_or("default") == ty).or(now[f][kind]);
            }
        }
        refs.push(now);
    }
    let shows_kind = |k: usize, kind: usize, even: bool| kind == 0 || kind == 1 && sects.get(k).is_some_and(|s| titled(s)) || kind == 2 && even;
    let text_at = |k: usize, f: usize, kind: usize| refs.get(k).and_then(|r| r[f][kind]).map_or(String::new(), |r| hf_text(&z, &rels, r));
    for (k, s) in sects.iter().enumerate() {
        let width = page_of_section(Some(s)).text_width() * EMU_PER_PT;
        for f in 0..2 {
            for kind in 0..3 {
                let Some(r) = refs[k][f][kind].filter(|_| shows_kind(k, kind, doc.even_odd)) else { continue };
                let text = hf_text(&z, &rels, r);
                let Some(paras) = hf_paras(&z, &rels, &looks, r, width) else { continue };
                // The same header in many sections is held once. One without text is found only by its section.
                if trim(&text).is_empty() || !doc.hf_bodies.iter().any(|b| b.footer == (f == 1) && b.kind == kind as u8 && b.text == text && b.paras == paras) {
                    let mut boxes = false;
                    each_para(&paras, &mut |p| boxes |= p.objects.iter().any(|h| h.object.xml.contains("<w:txbxContent")));
                    doc.hf_bodies.push(HfBody { footer: f == 1, kind: kind as u8, section: k, text, paras });
                }
            }
        }
    }
    // The header and footer of the model are those of section 0 when there are section breaks, and sections[i] has those of
    // section i+1.
    if !section_src.is_empty() {
        (doc.header, doc.footer) = (text_at(0, 0, 0), text_at(0, 1, 0));
        for k in 1..sects.len() {
            let heads = SectionHeads { first_page: titled(sects[k]), first: [text_at(k, 0, 1), text_at(k, 1, 1)], even: [text_at(k, 0, 2), text_at(k, 1, 2)] };
            doc.sections.push(SectionProps { header: text_at(k, 0, 0), footer: text_at(k, 1, 0), heads: Some(Arc::new(heads)) });
        }
    }
    doc.first_page = sects.first().is_some_and(|s| titled(s));
    if doc.first_page {
        (doc.first_header, doc.first_footer) = (text_at(0, 0, 1), text_at(0, 1, 1));
    }
    if doc.even_odd {
        (doc.even_header, doc.even_footer) = (text_at(0, 0, 2), text_at(0, 1, 2));
    }
    doc.looks.page.color = page_color(&z, &document);
    doc.theme = source.theme();
    // A watermark is a WordArt shape in a header: its text is the textpath's string.
    doc.watermark = sect
        .map(|s| s.kids("w:headerReference").collect::<Vec<_>>())
        .unwrap_or_default()
        .iter()
        .find_map(|r| {
            let target = rels.get(r.attr("r:id")?)?;
            let bytes = part_bytes(&z, target)?;
            let root = parse_part(bytes).ok()?;
            root.all("v:textpath")
                .iter()
                .find_map(|t| t.attr("string").filter(|s| !trim(s).is_empty()).map(|s| s.to_string()))
        })
        .unwrap_or_default();
    doc.fonts = read_fonts(&z);
    doc.damaged = damaged;
    Ok(doc)
}

/// The parts of a Word document written as one XML file, or None for any other file. Word 2007 flat XML (pkg:package) holds
/// each part in a pkg:part, as XML (pkg:xmlData) or base64 (pkg:binaryData). Word 2003 XML (w:wordDocument) is one part with
/// the same paragraphs, runs and tables, so it is read as the main part (its own styles and pictures are not read).
pub(super) fn flat_word_parts(data: &[u8]) -> Option<HashMap<String, Vec<u8>>> {
    crate::office_logic::flat_word_kind(data)?;
    let root = xml::parse_marked(data).ok()?.0;
    let mut out: HashMap<String, Vec<u8>> = HashMap::new();
    if root.name.ends_with("package") {
        for part in root.all_local("part") {
            let Some(name) = part.attr_local("name") else { continue };
            let name = name.trim_start_matches('/').to_string();
            if let Some(x) = part.children.iter().find(|c| c.name.ends_with("xmlData")).and_then(|x| x.children.first()) {
                let mut s = String::new();
                x.to_mixed_xml(&mut s);
                out.insert(name, s.into_bytes());
            } else if let Some(b) = part.children.iter().find(|c| c.name.ends_with("binaryData")) {
                if let Some(bytes) = crate::docs::html::base64_decode(&b.text.split_whitespace().collect::<String>()) {
                    out.insert(name, bytes);
                }
            }
        }
    } else {
        out.insert("word/document.xml".into(), data.to_vec());
    }
    Some(out)
}

/// The package with its parts where the reader looks for them. Some programs write the main part somewhere else
/// ("word/document2.xml", "document.xml" at the top, "Word/Document.xml"), or zip names with back slashes. The package's own
/// list (_rels/.rels) says where the main part is; it and the parts beside it are moved under word/, and the usual part names
/// get their usual letter case.
pub(super) fn normalize_package(z: HashMap<String, Vec<u8>>) -> HashMap<String, Vec<u8>> {
    let mut z: HashMap<String, Vec<u8>> =
        z.into_iter().map(|(k, v)| (k.replace('\\', "/").trim_start_matches('/').to_string(), v)).collect();
    if z.contains_key("word/document.xml") {
        return z;
    }
    let find = |z: &HashMap<String, Vec<u8>>, name: &str| z.keys().find(|k| k.eq_ignore_ascii_case(name)).cloned();
    // The main part named by the package's relationships, else the usual name in any letter case.
    let target = find(&z, "_rels/.rels")
        .and_then(|k| parse_part(&z[&k]).ok())
        .and_then(|r| {
            r.all("Relationship")
                .iter()
                .find(|n| n.attr("Type").is_some_and(|t| t.ends_with("/officeDocument")))
                .and_then(|n| n.attr("Target"))
                .map(|t| t.trim_start_matches('/').replace('\\', "/"))
        })
        .and_then(|t| find(&z, &t))
        .or_else(|| find(&z, "word/document.xml"));
    let Some(main) = target else { return z };
    let (dir, file) = match main.rsplit_once('/') {
        Some((d, f)) => (d.to_string(), f.to_string()),
        None => (String::new(), main.clone()),
    };
    let mut out: HashMap<String, Vec<u8>> = HashMap::new();
    for (k, v) in z.drain() {
        let rest = if dir.is_empty() {
            if k.eq_ignore_ascii_case("[Content_Types].xml") || k.eq_ignore_ascii_case("_rels/.rels") || k.starts_with("docProps/") {
                out.insert(k, v);
                continue;
            }
            Some(k.clone())
        } else if k.len() > dir.len() && k[..dir.len()].eq_ignore_ascii_case(&dir) && k.as_bytes()[dir.len()] == b'/' {
            Some(k[dir.len() + 1..].to_string())
        } else {
            None
        };
        let Some(rest) = rest else {
            out.insert(k, v);
            continue;
        };
        let rest = if rest.eq_ignore_ascii_case(&file) {
            "document.xml".to_string()
        } else if rest.eq_ignore_ascii_case(&format!("_rels/{file}.rels")) {
            "_rels/document.xml.rels".to_string()
        } else {
            const KNOWN: [&str; 10] = ["styles.xml", "numbering.xml", "footnotes.xml", "endnotes.xml", "comments.xml", "fontTable.xml", "settings.xml", "theme/theme1.xml", "_rels/fontTable.xml.rels", "commentsExtended.xml"];
            KNOWN.iter().find(|n| n.eq_ignore_ascii_case(&rest)).map(|n| n.to_string()).unwrap_or(rest)
        };
        out.insert(format!("word/{rest}"), v);
    }
    out
}

/// A package part by relationship target ("media/image1.png" is under word/, "/word/..." is absolute). Targets with
/// "./" and "../", back slashes or %-escapes ("b%20c.png" for "b c.png") are found too.
pub(super) fn part_bytes<'a>(z: &'a HashMap<String, Vec<u8>>, target: &str) -> Option<&'a [u8]> {
    let path = |t: &str| -> String {
        let t = t.replace('\\', "/");
        let full = match t.strip_prefix('/') {
            Some(abs) => abs.to_string(),
            None => format!("word/{t}"),
        };
        let mut parts: Vec<&str> = Vec::new();
        for seg in full.split('/') {
            match seg {
                "" | "." => {}
                ".." => {
                    parts.pop();
                }
                s => parts.push(s),
            }
        }
        parts.join("/")
    };
    let p = path(target);
    if let Some(v) = z.get(&p) {
        return Some(v.as_slice());
    }
    let decoded = percent_decode(target);
    if decoded != target {
        if let Some(v) = z.get(&path(&decoded)) {
            return Some(v.as_slice());
        }
    }
    z.iter().find(|(k, _)| k.eq_ignore_ascii_case(&p)).map(|(_, v)| v.as_slice())
}

/// "%20" and the like as the bytes they stand for (a relationship target is a URI).
pub(super) fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() && b[i + 1].is_ascii_hexdigit() && b[i + 2].is_ascii_hexdigit() {
            let hex = |c: u8| (c as char).to_digit(16).unwrap_or(0) as u8;
            out.push(hex(b[i + 1]) * 16 + hex(b[i + 2]));
            i += 3;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The text of a header/footer part referenced by `r`, with PAGE/NUMPAGES fields as {PAGE}/{PAGES}.
pub(super) fn hf_text(z: &HashMap<String, Vec<u8>>, rels: &HashMap<String, String>, r: &Node) -> String {
    let Some(target) = r.attr("r:id").and_then(|id| rels.get(id)) else {
        return String::new();
    };
    let Some(bytes) = part_bytes(z, target) else {
        return String::new();
    };
    let Ok(mut root) = parse_part(bytes) else {
        return String::new();
    };
    controls::settle(&mut root, &controls::Data::of(z), 0);
    let text = root.all("w:p").iter().map(|p| field_text(p)).collect::<Vec<_>>().join("\n");
    // Tabs stay: they put the text at the left, centre or right (a logo before a tab is not kept).
    let text = text.trim_matches(|c: char| c != '\t' && c.is_whitespace());
    if text.chars().all(|c| c.is_whitespace()) { String::new() } else { text.to_string() }
}

/// The paragraphs of a header or footer as they are drawn: with page fields as {PAGE} and {PAGES}, pictures in their line and
/// tables. None when there is nothing to show, or when it holds what only the plain header shows (a text box).
#[inline(never)]
pub(super) fn hf_paras(z: &HashMap<String, Vec<u8>>, rels: &HashMap<String, String>, looks: &DocxLooks, r: &Node, text_emu: f32) -> Option<Vec<Para>> {
    let target = rels.get(r.attr("r:id")?)?;
    let mut root = parse_part(part_bytes(z, target)?).ok()?;
    controls::settle(&mut root, &controls::Data::of(z), 0);
    let root = with_page_tokens(&root);
    let path = target.trim_start_matches('/');
    let rels_path = match path.rsplit_once('/') {
        Some((d, n)) if target.starts_with('/') => format!("{d}/_rels/{n}.rels"),
        Some((d, n)) => format!("word/{d}/_rels/{n}.rels"),
        None => format!("word/_rels/{path}.rels"),
    };
    let own: HashMap<String, String> = z
        .get(&rels_path)
        .and_then(|b| parse_part(b).ok())
        .map(|r| r.all("Relationship").iter().filter_map(|n| Some((n.attr("Id")?.to_string(), n.attr("Target")?.to_string()))).collect())
        .unwrap_or_default();
    let (texts, fmt, abs, starts) = (HashMap::new(), HashMap::new(), HashMap::new(), HashMap::new());
    let source = Source::of(z, &path_from("word", target), &root);
    let mut reader = Reader {
        z,
        source: &source,
        codes: Codes::of(&root, true, &["w:del", "w:moveFrom"]),
        rels: &own,
        looks,
        foot_src: &texts,
        end_src: &texts,
        abstract_fmt: &fmt,
        num_to_abstract: &abs,
        mode: Mode::Accept,
        changes: Default::default(),
        notes: Vec::new(),
        note_bodies: Vec::new(),
        own_mark: false,
        out: Vec::new(),
        para_of: HashMap::new(),
        bookmark_src: Vec::new(),
        names: Vec::new(),
        section_src: Vec::new(),
        section_widths: vec![text_emu],
        break_next: false,
        drop_at: None,
        col_next: false,
        table_depth: 0,
        cell_fmt: None,
        weak: Default::default(),
        block: None,
        inline: Default::default(),
        bullet_uses: HashMap::new(),
        num_over: &starts,
        num_restart: &starts,
        word_counts: Default::default(),
        endnotes: Vec::new(),
        in_header: true,
        objects: true,
        art_depth: 0,
        old_tables: old_tables(z),
        split_break: split_break(z),
    };
    for c in &root.children {
        reader.walk(c, 0);
    }
    let shows = |p: &Para| p.is_block() || !p.objects.is_empty() || !trim(&p.text()).is_empty() || p.geo.as_ref().is_some_and(|g| !g.floats.is_empty() || g.rules.iter().flatten().any(|r| r.width > 0.0));
    reader.out.iter().any(shows).then_some(reader.out)
}

/// The picture and the line of a header or footer part: the first picture with its tab place, and the line under the
/// header's last paragraph (or over the footer's first paragraph).
pub(super) fn hf_art(z: &HashMap<String, Vec<u8>>, rels: &HashMap<String, String>, r: &Node, header: bool, text_emu: f32) -> HfArt {
    let mut art = HfArt::default();
    let Some(target) = r.attr("r:id").and_then(|id| rels.get(id)) else { return art };
    let Some(root) = part_bytes(z, target).and_then(|b| parse_part(b).ok()) else { return art };
    let paras = root.all("w:p");
    // The line: a paragraph border under the header or over the footer.
    let edge = if header { paras.last().and_then(|p| p.child("w:pPr")?.child("w:pBdr")?.child("w:bottom")) } else { paras.first().and_then(|p| p.child("w:pPr")?.child("w:pBdr")?.child("w:top")) };
    if let Some(e) = edge {
        if !matches!(e.attr("w:val"), None | Some("none") | Some("nil")) {
            let c = e.attr("w:color").unwrap_or("auto");
            art.rule = if c.len() == 6 && c.chars().all(|ch| ch.is_ascii_hexdigit()) { c.to_uppercase() } else { "000000".to_string() };
        }
    }
    // The part's own relationships ("header1.xml" has "_rels/header1.xml.rels" beside it).
    let (dir, name) = match target.trim_start_matches('/').rsplit_once('/') { Some((d, n)) => (format!("{d}/"), n.to_string()), None => (String::new(), target.to_string()) };
    let rels_path = if target.starts_with('/') { format!("{}_rels/{name}.rels", dir) } else { format!("word/{dir}_rels/{name}.rels") };
    let part_rels: HashMap<String, String> = z
        .get(&rels_path)
        .and_then(|b| parse_part(b).ok())
        .map(|r| r.all("Relationship").iter().filter_map(|n| Some((n.attr("Id")?.to_string(), n.attr("Target")?.to_string()))).collect())
        .unwrap_or_default();
    // The look of the text: the first run that has text gives it.
    if let Some(rpr) = paras.iter().flat_map(|p| p.all("w:r")).find(|r| r.all("w:t").iter().any(|t| !trim(&t.text).is_empty())).and_then(|r| r.child("w:rPr")) {
        if let Some(f) = rpr.child("w:rFonts").and_then(|f| f.attr("w:ascii").or(f.attr("w:hAnsi"))) {
            art.font = f.to_string();
        }
        if let Some(c) = rpr.child("w:color").and_then(|c| c.attr("w:val")).filter(|c| c.len() == 6 && c.chars().all(|ch| ch.is_ascii_hexdigit())) {
            art.color = c.to_uppercase();
        }
        if let Some(sz) = rpr.child("w:sz").and_then(|s| s.attr("w:val")).and_then(|v| v.parse::<f32>().ok()).filter(|v| *v > 0.0 && *v < 400.0) {
            art.size = sz / 2.0;
        }
    }
    for p in &paras {
        // Tabs before the picture and in the whole paragraph give its tab place.
        fn walk<'a>(n: &'a Node, tabs: &mut usize, found: &mut Option<(&'a Node, &'a Node, usize)>, container: Option<&'a Node>, depth: usize) {
            if depth > 200 { return; }
            for c in &n.children {
                match c.name.as_str() {
                    "w:pPr" | "w:rPr" | "mc:Fallback" => {}
                    "w:tab" | "w:ptab" => *tabs += 1,
                    // A tab can also be a tab character in the text.
                    "w:t" => *tabs += c.text.matches('\t').count(),
                    "wp:inline" | "wp:anchor" => walk(c, tabs, found, Some(c), depth + 1),
                    "a:blip" => {
                        if found.is_none() {
                            if let Some(cn) = container { *found = Some((c, cn, *tabs)); }
                        }
                    }
                    _ => walk(c, tabs, found, container, depth + 1),
                }
            }
        }
        let mut tabs = 0;
        let mut found = None;
        walk(p, &mut tabs, &mut found, None, 0);
        let Some((blip, container, before)) = found else { continue };
        let Some(bytes) = blip.attr("r:embed").and_then(|id| part_rels.get(id)).and_then(|t| {
            if let Some(abs) = t.strip_prefix('/') { z.get(abs) } else { z.get(&format!("word/{dir}{t}")) }
        }) else { continue };
        let cx = container.child("wp:extent").and_then(|e| e.attr("cx")).and_then(|v| v.parse::<f32>().ok());
        let frac = cx.map(|cx| (cx / text_emu).clamp(0.01, 1.0)).unwrap_or(0.2);
        let Some(im) = Image::from_raw(bytes.clone(), frac) else { continue };
        art.pic = Some(im);
        art.slot = match tabs {
            0 => 1,
            1 => if before == 0 { 0 } else { 2 },
            _ => before.min(2) as i32,
        };
        break;
    }
    art
}

/// A header / footer paragraph as text, with PAGE / NUMPAGES fields (simple or complex) as {PAGE} / {PAGES}.
pub(super) fn field_text(p: &Node) -> String {
    fn token(instr: &str) -> Option<&'static str> {
        match trim(instr).split(' ').next().unwrap_or("").to_uppercase().as_str() {
            "PAGE" => Some(notes::PAGE),
            "NUMPAGES" | "SECTIONPAGES" => Some(notes::PAGES),
            _ => None,
        }
    }
    /// `fields`: the open fields, each with its instruction and whether its result shows now.
    fn walk(n: &Node, sb: &mut String, fields: &mut Vec<(String, bool)>, depth: usize) {
        if depth > 500 {
            return;
        }
        for c in &n.children {
            match c.name.as_str() {
                // Tab stops in the paragraph's properties are not tabs in the text.
                "w:pPr" | "w:rPr" | "w:rt" => {}
                "w:fldSimple" => match token(c.attr("w:instr").unwrap_or("")) {
                    Some(t) => sb.push_str(t),
                    None => walk(c, sb, fields, depth + 1),
                },
                "w:fldChar" => {
                    let kind = c.attr("w:fldCharType");
                    if kind == Some("begin") {
                        fields.push((String::new(), false));
                        continue;
                    }
                    let Some(k) = fields.len().checked_sub(1) else { continue };
                    let outside = fields[..k].iter().all(|f| f.1);
                    let page = token(&fields[k].0);
                    if let Some(t) = page.filter(|_| outside && !fields[k].1) {
                        sb.push_str(t);
                        // The number that was there when the file was saved does not show.
                        fields[k].0.clear();
                    } else if kind == Some("separate") {
                        fields[k].1 = true;
                    }
                    if kind == Some("end") {
                        fields.pop();
                    }
                }
                "w:instrText" => {
                    if let Some(f) = fields.last_mut() {
                        f.0.push_str(&c.text);
                    }
                }
                "w:t" if fields.iter().all(|f| f.1) => sb.push_str(&c.text),
                "w:tab" | "w:ptab" if fields.iter().all(|f| f.1) => sb.push('\t'),
                "w:t" | "w:tab" | "w:ptab" => {}
                _ => walk(c, sb, fields, depth + 1),
            }
        }
    }
    let mut sb = String::new();
    walk(p, &mut sb, &mut Vec::new(), 0);
    sb
}

/// Every file of a zip package, with the Kotlin `readZip` limits (a zip bomb fails instead of exhausting memory).
/// The reader uses [read_zip_marked]; the tests use this one to look inside a saved package.
#[cfg(test)]
pub(super) fn read_zip(data: &[u8]) -> Result<HashMap<String, Vec<u8>>, DocError> {
    read_zip_marked(data).map(|(z, _)| z)
}

/// Every file of a zip package (with the same limits), and the names of the parts whose bytes were damaged (a bad checksum or bad compressed data). Such a part keeps
/// the bytes that could be read: one damaged picture no longer refuses the whole document.
pub(super) fn read_zip_marked(data: &[u8]) -> Result<(HashMap<String, Vec<u8>>, Vec<String>), DocError> {
    // The list at the end of the package (the central directory) names every file. When that list is damaged, as in a cut
    // or corrupted download, the files are read one after another from their own headers instead, as the old Kotlin reader did.
    let mut files = ZipFiles::default();
    let listed = (|| -> Result<Result<(), DocError>, zip::result::ZipError> {
        let mut zip = zip::ZipArchive::new(Cursor::new(data))?;
        for i in 0..zip.len() {
            let mut entry = zip.by_index(i)?;
            if entry.is_dir() {
                continue;
            }
            let name = entry.name().map(|n| n.into_owned()).unwrap_or_default();
            if let Err(e) = files.add(name, &mut entry) {
                return Ok(Err(e));
            }
        }
        Ok(Ok(()))
    })();
    match listed {
        Ok(Ok(())) => return Ok((files.out, files.damaged)),
        Ok(Err(e)) => return Err(e),
        Err(_) => {}
    }
    let mut files = ZipFiles::default();
    for (name, bytes) in crate::zip_salvage::salvage(data) {
        files.add(name, &mut bytes.as_slice())?;
    }
    if files.out.is_empty() {
        return Err(DocError(if data.starts_with(b"PK") { DAMAGED.into() } else { "Not a .docx file".into() }));
    }
    Ok((files.out, files.damaged))
}

/// The message for a package that is too damaged to show anything.
pub(super) const DAMAGED: &str = "This file is damaged and has no part that can be read";

/// The files read from a package so far, and the limits that stop a zip bomb.
#[derive(Default)]
pub(super) struct ZipFiles {
    pub(super) out: HashMap<String, Vec<u8>>,
    pub(super) total: u64,
    pub(super) damaged: Vec<String>,
}

impl ZipFiles {
    pub(super) const MAX_ENTRY: u64 = 64_000_000;
    pub(super) const MAX_TOTAL: u64 = 256_000_000;
    pub(super) const MAX_ENTRIES: usize = 20_000;

    pub(super) fn add(&mut self, name: String, entry: &mut dyn Read) -> Result<(), DocError> {
        if self.out.len() >= Self::MAX_ENTRIES && !self.out.contains_key(&name) {
            return Err(DocError("Too many files inside the package".into()));
        }
        // Some programs write the paths with back slashes.
        let name = if name.contains('\\') { name.replace('\\', "/") } else { name };
        let mut bytes = Vec::new();
        // On a bad checksum or bad compressed data the bytes read up to the fault are kept (read_to_end keeps them).
        if entry.take(Self::MAX_ENTRY + 1).read_to_end(&mut bytes).is_err() {
            self.damaged.push(name.clone());
        }
        if bytes.len() as u64 > Self::MAX_ENTRY {
            return Err(DocError(format!("“{name}” inside the package is too large to open")));
        }
        self.total += bytes.len() as u64;
        if self.total > Self::MAX_TOTAL {
            return Err(DocError("The package is too large to open".into()));
        }
        self.out.insert(name, bytes);
        Ok(())
    }
}

pub(super) struct Reader<'a> {
    pub(super) z: &'a HashMap<String, Vec<u8>>,
    /// The package, for the objects that go back into a saved file.
    pub(super) source: &'a Source<'a>,
    pub(super) codes: Codes,
    pub(super) rels: &'a HashMap<String, String>,
    pub(super) looks: &'a DocxLooks,
    pub(super) foot_src: &'a HashMap<String, NoteBody>,
    pub(super) end_src: &'a HashMap<String, NoteBody>,
    pub(super) abstract_fmt: &'a HashMap<String, HashMap<String, String>>,
    pub(super) num_to_abstract: &'a HashMap<String, String>,
    pub(super) mode: Mode,
    /// The authors and dates of the tracked changes, see [`Reader::change`].
    pub(super) changes: std::cell::RefCell<Vec<std::sync::Arc<RevBy>>>,
    pub(super) notes: Vec<String>,
    /// What the file says of the notes besides their text, in the order of the text.
    pub(super) note_bodies: Vec<Arc<NoteBody>>,
    /// The mark of the last note comes next, as text.
    pub(super) own_mark: bool,
    pub(super) out: Vec<Para>,
    pub(super) para_of: HashMap<usize, usize>,
    pub(super) bookmark_src: Vec<(String, usize)>,
    /// The bookmarks that begin before the next paragraph.
    pub(super) names: Vec<String>,
    pub(super) section_src: Vec<&'a Node>,
    /// The width of the text in each section, in EMU: pictures are a share of it.
    pub(super) section_widths: Vec<f32>,
    pub(super) break_next: bool,
    /// The paragraph that has only the large first letters of the next one.
    pub(super) drop_at: Option<usize>,
    /// The break of `break_next` is one to the next column.
    col_next: bool,
    pub(super) table_depth: usize,
    /// What the table style says of the text in the cell that is read now.
    pub(super) cell_fmt: Option<Arc<CellStyle<'a>>>,
    /// The size and the alignment that the standard style sets, but that are weaker than a table style (see [`weak_defaults`]).
    pub(super) weak: (bool, bool),
    /// The content control around the paragraphs that are read now, and the one around the runs.
    pub(super) block: Option<Arc<Control>>,
    pub(super) inline: std::cell::RefCell<Option<Arc<Control>>>,
    /// How many bullet paragraphs use each abstract list, to find the file's main bullet marks.
    pub(super) bullet_uses: HashMap<String, usize>,
    /// The numbers that a list (numId) gives a level by itself (w:startOverride), and the w:lvlRestart of each definition.
    pub(super) num_over: &'a HashMap<(String, i32), i32>,
    pub(super) num_restart: &'a HashMap<(String, i32), i32>,
    pub(super) word_counts: WordCounts,
    /// Endnote texts in the order they are referenced.
    pub(super) endnotes: Vec<String>,
    pub(super) in_header: bool,
    /// Drawings stay in their line of text or at their place on the page.
    pub(super) objects: bool,
    /// How many shapes the text that is read now stands in.
    pub(super) art_depth: usize,
    /// Word counts older documents' tables from the text in the first cell, and newer ones' from the edge of the table.
    pub(super) old_tables: bool,
    /// The end of a paragraph that is a page break starts a line on the next page (an option of older documents).
    pub(super) split_break: bool,
}

/// A piece of the text of a run.
struct Piece {
    text: String,
    art: Option<Arc<Inline>>,
    object: Option<Arc<Object>>,
    field: Option<Arc<Equation>>,
    /// The field that is open here, and where it goes.
    code: Option<Arc<Code>>,
    link: Option<String>,
}

/// A bookmark without text, as a thing that goes with its paragraph.
fn place(name: String) -> Held {
    Held { object: Arc::new(Object { kind: object::ObjectKind::Place, floating: true, pieces: 1, name, ..Default::default() }), shown: object::Shown::Not }
}

/// One piece of a paragraph's inline content, with the hyperlink it sits in and its tracked-change mark.
pub(super) enum Item<'a> {
    Run(&'a Node, Option<String>, i32, Option<Arc<Control>>),
    /// An equation: its plain text and its element.
    Math(String, &'a Node, Option<String>, i32, Option<Arc<Control>>),
    Text(String, Option<String>, i32, Option<Arc<Control>>),
    /// The start or the end of a bookmark, the start and the end of a simple field.
    Mark(&'a Node),
    /// Text with small letters over it (`w:ruby`) comes next; its end.
    Ruby(&'a Node, String),
    RubyEnd,
    Field(&'a Node),
    FieldEnd,
}

impl<'a> Reader<'a> {
    pub(super) fn eff_mode(&self) -> Mode {
        self.mode
    }

    /// The mark that the runs inside a change carry through the reader: 1 inserted or 2 deleted in the two lowest bits, and
    /// above them the number of its author and date in `changes`.
    fn change(&self, n: &Node, kind: i32) -> i32 {
        let by = RevBy { author: n.attr("w:author").unwrap_or("").to_string(), date: n.attr("w:date").unwrap_or("").to_string() };
        let mut l = self.changes.borrow_mut();
        let k = l.iter().rposition(|b| **b == by).unwrap_or_else(|| {
            l.push(std::sync::Arc::new(by));
            l.len() - 1
        });
        kind | i32::try_from(k + 1).map_or(0, |k| k.saturating_mul(4) & !3)
    }

    pub(super) fn rev_by(&self, rev: i32) -> Option<std::sync::Arc<RevBy>> {
        let k = usize::try_from(rev >> 2).ok()?.checked_sub(1)?;
        self.changes.borrow().get(k).filter(|_| self.eff_mode() == Mode::Keep).cloned()
    }

    fn text_emu(&self) -> f32 {
        let w = &self.section_widths;
        w.get(self.section_src.len()).or(w.last()).copied().unwrap_or(TEXT_WIDTH_EMU)
    }

    pub(super) fn rev_visible(&self, rev: i32) -> bool {
        match self.eff_mode() {
            Mode::Accept => rev & 3 != 2,
            Mode::Reject => rev & 3 != 1,
            Mode::Keep => true,
        }
    }

    pub(super) fn rev_out(&self, rev: i32) -> i32 {
        if self.eff_mode() == Mode::Keep {
            rev & 3
        } else {
            0
        }
    }

    /// Word's number for an item. All lists (numId) of one definition count together; one that says a number of its own starts
    /// with it, and then the others go on from there.
    fn word_number(&mut self, id: &str, level: i32) -> i32 {
        let abs = self.num_to_abstract.get(id).cloned().unwrap_or_else(|| format!("={id}"));
        let shape = self.looks.lists.shapes.get(id);
        let start = |k: i32| self.num_over.get(&(id.to_string(), k)).copied().or_else(|| Some(shape?.levels.get(k as usize)?.start)).unwrap_or(1).max(0);
        let first = self.word_counts.used.insert((id.to_string(), level));
        let c = self.word_counts.lists.entry(abs.clone()).or_insert([None; lists::MAX as usize + 1]);
        // A level that no item has shown yet counts as begun once a deeper one has an item.
        for k in 0..level {
            c[k as usize].get_or_insert(start(k));
            self.word_counts.used.insert((id.to_string(), k));
        }
        let n = match self.num_over.get(&(id.to_string(), level)).filter(|_| first) {
            Some(v) => (*v).max(0),
            None => c[level as usize].map_or(start(level), |n| n.saturating_add(1)),
        };
        c[level as usize] = Some(n);
        for k in level + 1..=lists::MAX {
            // w:lvlRestart: 0 is never, and n is only after level n or one over it.
            if self.num_restart.get(&(abs.clone(), k)).is_none_or(|r| level < *r) {
                c[k as usize] = None;
            }
        }
        n
    }

    pub(super) fn list_kind(&mut self, num_id: Option<&str>, ilvl: Option<&str>) -> Option<PStyle> {
        let num_id = num_id?;
        if num_id == "0" {
            return None;
        }
        let level = i32_of(ilvl).unwrap_or(0).clamp(0, lists::MAX).to_string();
        let level = level.as_str();
        let abs = self.num_to_abstract.get(num_id);
        let fmt = abs.and_then(|a| self.abstract_fmt.get(a)).and_then(|m| m.get(level)).map(|s| s.as_str());
        let shape = self.looks.lists.shapes.get(num_id).and_then(|s| s.levels.get(level.trim().parse::<usize>().ok()?));
        // A level without a number and without a mark only gives the place of the text.
        if shape.is_some_and(|l| matches!(l.format.as_str(), "none" | "bullet") && l.text.is_empty()) {
            return None;
        }
        // A list can have levels of its own in place of those of its definition.
        let bullet = shape.map(|l| l.format.as_str()).filter(|f| !f.is_empty()).or(fmt).unwrap_or("bullet") == "bullet";
        if bullet {
            if let Some(a) = abs {
                *self.bullet_uses.entry(a.clone()).or_insert(0) += 1;
            }
        }
        Some(if bullet { PStyle::Bullet } else { PStyle::Number })
    }

    /// The settings of text that the app does not show.
    fn more(&self, style: Option<&str>, rpr: Option<&Node>) -> Option<Arc<More>> {
        const KNOWN: [&str; 26] = [
            "rStyle", "rFonts", "b", "i", "caps", "smallCaps", "strike", "dstrike", "vanish", "specVanish", "color", "spacing", "sz", "szCs", "u", "highlight", "shd", "vertAlign", "rPrChange", "ins", "del", "moveFrom",
            "moveTo", "noProof", "bCs", "iCs",
        ];
        let style = self.looks.kept_style(style);
        let mut xml = String::new();
        for c in rpr.map(|r| &r.children[..]).unwrap_or_default() {
            if c.name.strip_prefix("w:").is_some_and(|n| !KNOWN.contains(&n)) {
                let mut c = Node { children: Vec::new(), ..c.clone() };
                c.attrs.retain(|(k, _)| k.starts_with("w:"));
                c.to_xml(&mut xml);
            }
        }
        (style.is_some() || !xml.is_empty()).then(|| Arc::new(More { style, xml }))
    }

    /// Text up to here, in the field that is open now.
    fn piece(&self, sb: &mut String) -> Piece {
        Piece { text: std::mem::take(sb), art: None, object: None, field: None, code: self.codes.code(), link: self.codes.link() }
    }

    /// The mark that a person gave the last note. Its text in the note itself starts with it too.
    fn mark_note(&mut self, mark: &str) {
        let Some(b) = self.note_bodies.last_mut().map(Arc::make_mut) else { return };
        b.mark = mark.to_string();
        if let Some(t) = b.text.strip_prefix(mark.trim()).filter(|_| !mark.trim().is_empty()) {
            b.text = t.trim_start().to_string();
            if let Some(n) = if b.end { self.endnotes.last_mut() } else { self.notes.last_mut() } {
                n.clone_from(&b.text);
            }
        }
    }

    /// The start or the end of a bookmark between paragraphs.
    fn mark(&mut self, n: &Node) {
        if n.name == "w:bookmarkStart" {
            self.names.extend(n.attr("w:name").filter(|n| !n.starts_with('_')).map(str::to_string));
        }
        self.codes.mark(n);
    }

    pub(super) fn walk(&mut self, n: &'a Node, depth: usize) {
        if depth > 500 {
            return;
        }
        match n.name.as_str() {
            "w:p" | "w:tbl" | "w:altChunk" => {
                let from = self.out.len();
                match n.name.as_str() {
                    "w:p" => self.para(n),
                    "w:tbl" => self.table(n),
                    _ => self.alt_chunk(n),
                }
                if self.block.is_some() {
                    self.out.iter_mut().skip(from).for_each(|p| p.control = self.block.clone());
                }
            }
            "w:sdt" => {
                let outer = self.block.clone();
                self.block = controls::control_of(n, outer.clone());
                for c in &n.children {
                    self.walk(c, depth + 1);
                }
                self.block = outer;
            }
            "w:sectPr" | "w:pPr" | "w:tblPr" | "w:sdtPr" | "mc:Fallback" => {}
            "w:bookmarkStart" | "w:bookmarkEnd" | "w:commentRangeStart" | "w:commentRangeEnd" => self.mark(n),
            _ => {
                for c in &n.children {
                    self.walk(c, depth + 1);
                }
            }
        }
    }

    /// An imported part (w:altChunk): some programs and mail merges put a piece of HTML or RTF into the document this way,
    /// and Word shows it in place. Its paragraphs are read with the HTML or RTF reader; it showed nothing before.
    #[inline(never)]
    pub(super) fn alt_chunk(&mut self, n: &'a Node) {
        let Some(target) = n.attr("r:id").and_then(|id| self.rels.get(id)) else { return };
        let Some(bytes) = part_bytes(self.z, target) else { return };
        let lower = target.to_ascii_lowercase();
        let doc = if lower.ends_with(".rtf") || bytes.starts_with(b"{\\rtf") {
            crate::doc::rtf::read(bytes).ok()
        } else if lower.ends_with(".htm") || lower.ends_with(".html") || lower.ends_with(".xhtml") || bytes.trim_ascii_start().starts_with(b"<") {
            let html = String::from_utf8_lossy(bytes);
            Some(crate::docs::bridge::to_doc(&crate::docs::html::from_html(&html), None))
        } else {
            None
        };
        if let Some(d) = doc {
            self.out.extend(d.paras.into_iter().filter(|p| !(p.text().trim().is_empty() && !p.is_block())));
        }
    }

    /// The runs of a paragraph in order, each with its hyperlink and tracked-change mark. Content controls,
    /// smart tags and simple fields are transparent; equations and checkbox controls become text.
    pub(super) fn linked(&self, n: &'a Node, link: &Option<String>, rev: i32, out: &mut Vec<Item<'a>>, depth: usize) {
        if depth > 500 {
            return;
        }
        for c in &n.children {
            match c.name.as_str() {
                "w:r" => match over_text(c) {
                    Some((base, text)) => {
                        out.push(Item::Ruby(c, text));
                        self.linked(base, link, rev, out, depth + 1);
                        out.push(Item::RubyEnd);
                    }
                    None => out.push(Item::Run(c, link.clone(), rev, self.inline.borrow().clone())),
                },
                "w:hyperlink" => {
                    let l = c
                        .attr("r:id")
                        .and_then(|id| self.rels.get(id).cloned())
                        .map(|to| match c.attr("w:anchor").filter(|a| !a.is_empty() && !to.contains('#')) { Some(a) => format!("{to}#{a}"), None => to })
                        .or_else(|| c.attr("w:anchor").map(|a| format!("#{a}")))
                        .or_else(|| link.clone());
                    self.linked(c, &l, rev, out, depth + 1);
                }
                "w:ins" | "w:moveTo" => self.linked(c, link, self.change(c, 1), out, depth + 1),
                "w:del" | "w:moveFrom" => self.linked(c, link, self.change(c, 2), out, depth + 1),
                "w:pPr" | "w:rPr" | "w:sdtPr" => {}
                "w:bookmarkStart" | "w:bookmarkEnd" | "w:commentRangeStart" | "w:commentRangeEnd" => out.push(Item::Mark(c)),
                "w:fldSimple" => {
                    out.push(Item::Field(c));
                    self.linked(c, link, rev, out, depth + 1);
                    out.push(Item::FieldEnd);
                }
                "m:oMath" | "m:oMathPara" => {
                    let t = omml_text(c);
                    if !t.is_empty() {
                        out.push(Item::Math(t, c, link.clone(), rev, self.inline.borrow().clone()));
                    }
                }
                "w:sdt" => {
                    let outer = self.inline.borrow().clone();
                    *self.inline.borrow_mut() = controls::control_of(c, outer.clone());
                    if let Some(glyph) = checkbox_glyph(c) {
                        // Word writes the glyph as the control's content too; keep one canonical glyph.
                        let content = c.child("w:sdtContent");
                        let text: String = content.map(|x| x.all("w:t").iter().map(|t| t.text.as_str()).collect()).unwrap_or_default();
                        if text.chars().all(|ch| "☐☑☒□■✓✔✗ ".contains(ch)) {
                            out.push(Item::Text(glyph.to_string(), link.clone(), rev, self.inline.borrow().clone()));
                        } else {
                            // A sign of the file's own gets a box before it, unless a save here has put one there.
                            if !text.starts_with(['☐', '☑']) {
                                out.push(Item::Text(glyph.to_string(), link.clone(), rev, self.inline.borrow().clone()));
                            }
                            if let Some(content) = content {
                                self.linked(content, link, rev, out, depth + 1);
                            }
                        }
                    } else {
                        self.linked(c, link, rev, out, depth + 1);
                    }
                    *self.inline.borrow_mut() = outer;
                }
                _ => self.linked(c, link, rev, out, depth + 1),
            }
        }
    }

    pub(super) fn para(&mut self, p: &'a Node) {
        let ppr = p.child("w:pPr");
        let style_raw = ppr.and_then(|x| x.child("w:pStyle")).and_then(|x| x.attr("w:val"));
        let sty = style_raw.unwrap_or("").to_lowercase();
        // A paragraph that only ends a section has no number and does not count.
        let numbers = ppr.and_then(|x| x.child("w:sectPr")).is_none() || !p.all("w:r").is_empty();
        let num_pr = ppr.and_then(|x| x.child("w:numPr")).filter(|_| numbers);
        let styled = style_raw.or(self.looks.default_id.as_deref()).filter(|_| numbers).and_then(|s| self.looks.style_number(s));
        let list = if let Some(np) = num_pr.filter(|np| np.child("w:numId").is_some()) {
            self.list_kind(np.child("w:numId").and_then(|n| n.attr("w:val")), np.child("w:ilvl").and_then(|n| n.attr("w:val")))
        } else if let Some((id, lvl)) = &styled {
            let lvl = num_pr.and_then(|np| np.child("w:ilvl")).and_then(|n| n.attr("w:val")).map_or(lvl.to_string(), str::to_string);
            self.list_kind(Some(id), Some(&lvl))
        } else if sty.contains("listbullet") || sty.contains("list bullet") {
            Some(PStyle::Bullet)
        } else if sty.contains("listnumber") || sty.contains("list number") {
            Some(PStyle::Number)
        } else {
            None
        };
        let style = if let Some(s) = style_raw.and_then(|s| self.looks.kind(s)) {
            s
        } else if sty.starts_with("listparagraph_") && list.is_none() {
            PStyle::Body
        } else if let Some(l) = list {
            l
        } else {
            PStyle::Body
        };

        let mut items = Vec::new();
        self.linked(p, &None, 0, &mut items, 0);
        let mut floats = Vec::new();
        let mut objects: Vec<Held> = Vec::new();
        let mut run_list: Vec<Run> = Vec::new();
        let mut break_after = false;
        // A page break inside the paragraph makes two of it. In headers, cells and shapes there is no next page.
        let parts_here = self.table_depth == 0 && self.art_depth == 0 && !self.in_header;
        let came = self.break_next;
        let mut float_cuts: Vec<usize> = Vec::new();
        // An object on the page stands before the next break of the paragraph.
        let mut drawn = false;
        let (all_fmt, style_fmt) = self.looks.para_fmt(style_raw);
        let style_look = self.looks.look(style_raw);
        let mut style_fmt = style_fmt;
        let cell_fmt = self.cell_fmt.clone();
        let cell_fmt = cell_fmt.as_ref().map(|c| &c.run);
        if self.weak.0 && cell_fmt.is_some_and(|c| c.size.is_some()) && style_raw.is_none_or(|s| Some(s) == self.looks.default_id.as_deref()) {
            style_fmt.size = None;
        }
        let all_fmt = cell_fmt.map_or_else(|| all_fmt.clone(), |c| c.over(&all_fmt));
        let style_hidden = style_fmt.hidden.or(all_fmt.hidden).unwrap_or(false);
        // Text with small letters over it that is a part of a field without a text.
        let mut unseen = false;
        for item in items {
            if unseen {
                unseen = !matches!(item, Item::RubyEnd);
                continue;
            }
            let (node, link, rev, control) = match item {
                Item::Ruby(n, text) => {
                    unseen = !self.codes.ruby(n, &text);
                    if unseen {
                        n.children.iter().filter(|c| c.name != "w:rPr").for_each(|c| self.codes.hidden_child(n.child("w:rPr"), c));
                    }
                    continue;
                }
                Item::RubyEnd => {
                    self.codes.simple_end();
                    continue;
                }
                Item::Math(t, n, link, rev, control) => {
                    if self.rev_visible(rev) && self.codes.shows() {
                        let math = equation_xml(n).map(|xml| std::sync::Arc::new(Equation { text: t.clone(), xml }));
                        run_list.push(Run { text: t, link, rev: self.rev_out(rev), by: self.rev_by(rev), math, control, code: self.codes.code(), marks: self.codes.marks(), ..Run::default() });
                    }
                    continue;
                }
                Item::Text(t, link, rev, control) => {
                    if self.rev_visible(rev) && !t.is_empty() && self.codes.shows() {
                        run_list.push(Run { text: t, link, rev: self.rev_out(rev), by: self.rev_by(rev), control, code: self.codes.code(), marks: self.codes.marks(), ..Run::default() });
                    }
                    continue;
                }
                Item::Run(n, link, rev, control) => (n, link, rev, control),
                Item::Mark(n) => {
                    self.codes.mark(n);
                    continue;
                }
                Item::Field(n) => {
                    self.codes.simple(n);
                    continue;
                }
                Item::FieldEnd => {
                    self.codes.simple_end();
                    continue;
                }
            };
            if !self.rev_visible(rev) {
                continue;
            }
            let rpr = node.child("w:rPr");
            let char_id = rpr.and_then(|r| r.child("w:rStyle")).and_then(|n| n.attr("w:val"));
            let look = self.looks.char_look(char_id, rpr);
            let fmt = Run { more: self.more(char_id, rpr), ..look.run(&all_fmt, &style_fmt, &style_look, cell_fmt) };
            let mut sb = String::new();
            // The text of the run in pieces: an object in the line of text and a reading over text are runs of their own.
            let mut pieces: Vec<Piece> = Vec::new();
            for c in run_children(node) {
                match c.name.as_str() {
                    "w:fldChar" => {
                        // The text up to here belongs to the field that was open.
                        if !sb.is_empty() {
                            pieces.push(self.piece(&mut sb));
                        }
                        match self.codes.step(rpr, c) {
                            Step::Next => {}
                            Step::Text(mut t, code) => {
                                let p = self.piece(&mut t);
                                pieces.push(Piece { code: code.or_else(|| p.code.clone()), ..p });
                            }
                            Step::Hidden(xml) => objects.push(Held { object: Arc::new(Object { kind: object::ObjectKind::Field, floating: true, pieces: 1, xml, ..Default::default() }), shown: object::Shown::Not }),
                        }
                    }
                    "w:instrText" => self.codes.instruction(rpr, c),
                    "w:rPr" => {}
                    _ if !self.codes.shows() => self.codes.hidden_child(rpr, c),
                    "w:t" | "w:delText" if std::mem::take(&mut self.own_mark) => self.mark_note(&c.text),
                    "w:t" | "w:delText" => sb.push_str(&c.text),
                    "w:tab" => sb.push('\t'),
                    "w:br" => {
                        if c.attr("w:type") == Some("page") {
                            if !drawn && sb.is_empty() && run_list.is_empty() && pieces.is_empty() {
                                (self.break_next, self.col_next) = (true, false);
                            } else if parts_here && self.codes.code().is_none() {
                                sb.push(PAGE_END);
                                float_cuts.push(floats.len());
                            } else {
                                break_after = true;
                            }
                        } else if c.attr("w:type") == Some("column") && parts_here && self.codes.code().is_none() {
                            sb.push(COLUMN_END);
                            float_cuts.push(floats.len());
                        } else {
                            sb.push('\n');
                        }
                    }
                    "w:cr" => sb.push('\n'),
                    "w:footnoteReference" => {
                        let body = c.attr("w:id").and_then(|id| self.foot_src.get(id)).cloned().unwrap_or_default();
                        self.notes.push(body.text.clone());
                        self.note_bodies.push(Arc::new(body));
                        self.own_mark = c.attr("w:customMarkFollows").is_some_and(|v| !matches!(v, "0" | "false" | "off"));
                        let before = sb.chars().last().or_else(|| pieces.last().map_or_else(|| run_list.last()?.text.chars().last(), |p| p.text.chars().last()));
                        sb.push_str(&notes::beside(before, notes::sup(self.notes.len())));
                    }
                    "w:endnoteReference" => {
                        let body = c.attr("w:id").and_then(|id| self.end_src.get(id)).cloned().unwrap_or(NoteBody { end: true, ..Default::default() });
                        self.endnotes.push(body.text.clone());
                        self.note_bodies.push(Arc::new(body));
                        self.own_mark = c.attr("w:customMarkFollows").is_some_and(|v| !matches!(v, "0" | "false" | "off"));
                        let before = sb.chars().last().or_else(|| pieces.last().map_or_else(|| run_list.last()?.text.chars().last(), |p| p.text.chars().last()));
                        sb.push_str(&notes::beside(before, endnotes::sup(self.endnotes.len())));
                    }
                    // A hyphen that keeps its words together is a character of its own; a soft hyphen shows only at a line end.
                    "w:noBreakHyphen" => sb.push('\u{2011}'),
                    "w:softHyphen" => sb.push('\u{AD}'),
                    "w:drawing" | "w:pict" | "w:object" | "mc:AlternateContent" => {
                        // The charts since Word 2016 come with a picture beside them, which shows.
                        let both = both_branches(c);
                        let c = if both.is_some() { c.children[0].children.first().unwrap_or(c) } else { c };
                        let art = Art::of(c, rev).with(both);
                        drawn |= !art.in_text() && !is_watermark(c);
                        if self.objects {
                            let shown = self.shown(c);
                            // What stands in the text of a shape goes back with the shape.
                            let keep = |own: bool| (self.art_depth == 0).then(|| self.source.object(&art, &self.looks.lists, own, 1)).flatten();
                            let own = |a: &crate::doc::geo::Art| a.picture().is_some() && art.pictures().len() == 1;
                            match shown {
                                Some(Shown::Line(l)) => {
                                    let object = keep(own(&l.art));
                                    pieces.push(self.piece(&mut sb));
                                    pieces.push(Piece { object, art: Some(Arc::new(l)), ..self.piece(&mut object::MARK.to_string()) });
                                }
                                Some(Shown::Page(f)) => floats.push(crate::doc::geo::Float { kept: keep(own(&f.art)), ..f }),
                                None if is_watermark(c) => {}
                                // Something in the line that this program cannot draw keeps its place there.
                                None if art.in_text() && art.size.is_some_and(|s| s.0 > 0.0 && s.1 > 0.0) => {
                                    if let Some(o) = keep(false) {
                                        pieces.push(self.piece(&mut sb));
                                        pieces.push(Piece { object: Some(o), ..self.piece(&mut object::MARK.to_string()) });
                                    }
                                }
                                None => objects.extend(held(keep(false), object::Shown::Not)),
                            }
                        } else if art.in_text() {
                            if let Some(o) = self.source.object(&art, &self.looks.lists, false, 1) {
                                let o = self.with_sight(o, c);
                                pieces.push(self.piece(&mut sb));
                                pieces.push(Piece { object: Some(o), ..self.piece(&mut object::MARK.to_string()) });
                            }
                        }
                    }
                    "w:sym" => {
                        if let Some(g) = sym_glyph(c) {
                            sb.push(g);
                        }
                    }
                    "w:ruby" => {
                        if let Some(b) = ruby(c) {
                            pieces.push(self.piece(&mut sb));
                            pieces.push(Piece { field: Some(Arc::new(b.clone())), ..self.piece(&mut b.text.clone()) });
                        }
                    }
                    _ => {}
                }
            }
            pieces.push(self.piece(&mut sb));
            for Piece { text, art, object, field, code, link: goes } in pieces.into_iter().filter(|p| !p.text.is_empty()) {
                // Letters of complex scripts have a look of their own.
                let parts = match look.is_complex {
                    _ if art.is_some() || object.is_some() || field.is_some() => vec![(0..text.len(), false)],
                    Some(true) => vec![(0..text.len(), true)],
                    _ => crate::doc::geo::scripts(&text),
                };
                // And so have Chinese, Japanese and Korean letters, but only a font.
                let asian = (crate::doc::geo::has_asian(&text) && art.is_none() && object.is_none() && field.is_none())
                    .then(|| look.asian.as_ref().or(style_fmt.asian.as_ref()).or(all_fmt.asian.as_ref()).filter(|f| !f.is_empty() && *f != fmt.font.as_ref().unwrap_or(&style_look.font)).cloned())
                    .flatten();
                if parts.iter().any(|p| p.1) || asian.is_some() {
                    let asian = asian.map(|f| Run { font: Some(f), ..fmt.clone() });
                    let complex = Run { more: fmt.more.clone(), ..look.for_complex().run(&all_fmt.for_complex(), &style_fmt.for_complex(), &style_look.complex(), cell_fmt.map(RunFmt::for_complex).as_ref()) };
                    let parts = parts.into_iter().flat_map(|(at, c)| if c || asian.is_none() { vec![(at, c, false)] } else { crate::doc::geo::asian_parts(&text, at).into_iter().map(|(at, a)| (at, false, a)).collect() });
                    for (at, c, a) in parts {
                        let own = if c { &complex } else { asian.as_ref().filter(|_| a).unwrap_or(&fmt) };
                        run_list.push(Run { text: text[at].to_string(), code: code.clone(), marks: self.codes.marks(), link: link.clone().or(goes.clone()), rev: self.rev_out(rev), by: self.rev_by(rev), control: control.clone(), ..own.clone() });
                    }
                    continue;
                }
                run_list.push(Run {
                    text,
                    art,
                    object,
                    code,
                    marks: self.codes.marks(),
                    link: link.clone().or(goes),
                    rev: self.rev_out(rev),
                    by: self.rev_by(rev),
                    field,
                    control: control.clone(),
                    ..fmt.clone()
                });
            }
        }

        let mut parts = at_page_ends(run_list);
        let own_break = on(ppr.and_then(|x| x.child("w:pageBreakBefore")));
        // A column break at the start is where the paragraph itself starts. After a page break it leaves an empty line there.
        let starts_column = !own_break && !self.break_next && parts.get(1).is_some_and(|p| p.1) && parts.first().is_some_and(|p| p.0.is_empty()) && float_cuts.first() == Some(&0);
        if starts_column {
            parts.remove(0);
            float_cuts.remove(0);
        }
        let mut column_after = false;
        // With nothing after the last break the next paragraph starts the page. Word keeps a picture on the page that stands alone
        // there on the page before the break, but not a shape.
        let pictures = |l: &[crate::doc::geo::Float]| l.iter().all(|f| f.art.picture().is_some());
        if parts.len() > 1 && parts.last().is_some_and(|p| p.0.is_empty() && !p.1) && pictures(&floats[float_cuts.last().map_or(0, |c| *c).min(floats.len())..]) {
            parts.pop();
            float_cuts.pop();
            break_after = true;
        }
        let mut next_parts = parts.split_off(1);
        let mut run_list = parts.pop().unwrap_or_default().0;
        let numbered = num_pr.and_then(|n| n.child("w:numId")).is_some_and(|n| n.attr("w:val") != Some("0")) || styled.is_some() || matches!(style, PStyle::Bullet | PStyle::Number);
        if !next_parts.is_empty() && numbered {
            // The second part of a list item would get a number of its own.
            column_after = next_parts.iter().all(|p| p.1);
            run_list.extend(next_parts.drain(..).flat_map(|p| p.0));
            float_cuts.clear();
            break_after = true;
        }
        // A picture that is alone in its line is a paragraph of its own, which the editor can change.
        let alone = self.objects && !self.in_header && self.table_depth == 0 && self.art_depth == 0 && floats.is_empty() && next_parts.is_empty() && {
            let mut arts = run_list.iter().filter(|r| r.is_object());
            // A picture paragraph has the shape of its picture and is no wider than the text.
            let fits = |i: &Inline| i.art.picture().is_some_and(|p| (image_aspect(p) * i.h / i.w - 1.0).abs() < 0.03) && i.w * EMU_PER_PT <= self.text_emu() * 1.01;
            matches!((arts.next().map(|r| r.art.as_ref().is_some_and(|a| fits(a))), arts.next()), (Some(true), None)) && run_list.iter().all(|r| r.is_object() || trim(&r.text).is_empty())
        };
        let (mut images, mut boxes) = (Vec::new(), Vec::new());
        if !self.objects {
            self.drawings(p, &mut images, &mut boxes, &mut objects);
        } else if alone {
            self.drawings(p, &mut images, &mut Vec::new(), &mut Vec::new());
            if images.len() == 1 { run_list.clear() } else { images.clear() }
        }
        let has_text_box = !boxes.is_empty();
        let sect_pr = ppr.and_then(|x| x.child("w:sectPr"));
        if self.table_depth == 0 {
            if let Some(s) = sect_pr {
                self.section_src.push(s);
            }
        }
        self.names.extend(p.all("w:bookmarkStart").iter().filter_map(|b| b.attr("w:name")).filter(|n| !n.starts_with('_')).map(str::to_string));
        // A paragraph that is only a page break: the break carries to the next paragraph.
        if run_list.is_empty()
            && images.is_empty()
            && boxes.is_empty()
            && objects.is_empty()
            && floats.is_empty()
            && self.break_next
            && p.all("w:br").iter().any(|b| b.attr("w:type") == Some("page"))
        {
            return;
        }
        // The same for a paragraph that starts with the break.
        let stays = self.break_next && !came && !self.split_break && parts_here && run_list.is_empty() && boxes.is_empty() && {
            let on_page = |i: &(Image, Option<Held>)| i.1.as_ref().is_some_and(|h| h.object.floating);
            pictures(&floats) && images.iter().all(on_page) && !(floats.is_empty() && images.is_empty())
        };
        let col_break = starts_column || !own_break && !stays && self.break_next && self.col_next;
        let page_break = self.break_next && !stays || own_break || starts_column;
        let mut first_index: Option<usize> = None;
        let mut letters_here = false;
        let mut last_index: Option<usize> = None;
        let text_emitted = !run_list.is_empty() || (images.is_empty() && boxes.is_empty());
        if text_emitted {
            let mut para = Para::new(style, runs::norm(run_list));
            if style == PStyle::Bullet || style == PStyle::Number {
                // No ilvl anywhere (python-docx's List Bullet 2/3 styles carry only a numId): the level
                // is the style name's digit.
                let suffix = ["listbullet", "listnumber", "list"].iter().find_map(|pre| {
                    sty.strip_prefix(pre)
                        .and_then(|rest| rest.strip_suffix(|c: char| ('2'..='9').contains(&c)).map(|_| rest))
                        .and_then(|rest| rest.chars().last())
                        .and_then(|c| c.to_digit(10))
                        .map(|d| d as i32 - 1)
                        .filter(|_| sty.len() == pre.len() + 1)
                });
                para.level = num_pr
                    .and_then(|np| np.child("w:ilvl"))
                    .and_then(|n| i32_of(n.attr("w:val")))
                    .or_else(|| styled.as_ref().map(|s| s.1).filter(|l| *l > 0 || suffix.is_none()))
                    .or(suffix)
                    .unwrap_or(0)
                    .clamp(0, lists::MAX);
                // Word's number for the item: each list (numId) counts on through the whole document, from its start.
                let num_id = num_pr
                    .and_then(|np| np.child("w:numId"))
                    .and_then(|n| n.attr("w:val"))
                    .map(str::to_string)
                    .or_else(|| styled.as_ref().map(|s| s.0.clone()));
                if let Some(id) = num_id.filter(|id| id != "0") {
                    let n = self.word_number(&id, para.level);
                    if style == PStyle::Number {
                        para.start = lists::stated(n);
                        if let Some(s) = self.looks.lists.shapes.get(&id) {
                            self.word_counts.seen.state(s, para.level as usize, n);
                        }
                    }
                }
            }
            para.style_id = style_raw.map(|s| self.looks.remap_id(s)).or_else(|| self.looks.default_id.as_deref().map(|s| self.looks.remap_id(s)));
            let look = self.looks.look(style_raw.or(self.looks.default_id.as_deref()));
            para.align = ppr
                .and_then(|x| x.child("w:jc"))
                .and_then(|n| n.attr("w:val"))
                .map(jc)
                .or_else(|| self.style_align(style_raw, &look))
                .unwrap_or(0);
            let full = ppr.map(|p| measured(p, look.size_pt));
            let ppr = full.as_deref();
            if let Some(sp) = ppr.and_then(|x| x.child("w:spacing")) {
                if let Some(v) = f32_of(sp.attr("w:before")) {
                    para.before = Some(v / 20.0);
                }
                if let Some(v) = f32_of(sp.attr("w:after")) {
                    para.after = Some(v / 20.0);
                }
                if matches!(sp.attr("w:lineRule"), None | Some("auto")) {
                    if let Some(v) = f32_of(sp.attr("w:line")) {
                        para.line = Some((v / 240.0).clamp(0.8, 3.0));
                    }
                }
            }
            if let Some(ind) = ppr.and_then(|x| x.child("w:ind")) {
                if let Some(v) = f32_of(ind.attr("w:left").or_else(|| ind.attr("w:start"))) {
                    para.indent = v / 20.0;
                }
                if let Some(v) = f32_of(ind.attr("w:firstLine")) {
                    para.first_line = v / 20.0;
                }
                if let Some(v) = f32_of(ind.attr("w:hanging")) {
                    para.first_line = -v / 20.0;
                }
            }
            let mut geo = Geo::default();
            if let Some(ppr) = ppr {
                // A frame says only where it is not as that of the style.
                if ppr.child("w:framePr").is_some() {
                    geo.frame = self.looks.look(style_raw).geo.and_then(|g| g.frame);
                }
                add_geo(&mut geo, ppr);
                let of_style = look.geo.as_ref().map_or([None; 2], |g| g.auto);
                for (k, v) in [&mut para.before, &mut para.after].into_iter().enumerate() {
                    if geo.auto[k].or(of_style[k]) == Some(true) && (geo.auto[k].is_some() || v.is_some()) {
                        *v = Some(self.looks.auto_space);
                    } else if geo.auto[k] == Some(false) && of_style[k] == Some(true) && v.is_none() {
                        *v = look.geo.as_ref().map(|g| g.plain[k]);
                    }
                }
                if para.runs.is_empty() {
                    // Only the end mark gives the height of a line without text.
                    geo.end_size = ppr.child("w:rPr").and_then(|r| r.child("w:sz")).and_then(|n| f32_of(n.attr("w:val"))).map_or(0.0, |v| (v / 2.0).clamp(0.5, 400.0));
                }
            }
            if let Some(v) = cell_fmt.and_then(|c| c.size).filter(|_| para.runs.is_empty() && geo.end_size == 0.0 && style_fmt.size.is_none()) {
                geo.end_size = v.clamp(0.5, 400.0);
            }
            // The definition of the list, also for a heading that has a number and is no list item here.
            let direct = num_pr.and_then(|np| np.child("w:numId")).and_then(|n| n.attr("w:val")).map(str::to_string);
            if let Some(shape) = direct.clone().or_else(|| styled.as_ref().map(|s| s.0.clone())).and_then(|id| self.looks.lists.shapes.get(&id)) {
                geo.list = Some(shape.clone());
                if !matches!(style, PStyle::Bullet | PStyle::Number) {
                    let l = num_pr.and_then(|np| np.child("w:ilvl")).and_then(|n| i32_of(n.attr("w:val"))).or(styled.as_ref().map(|s| s.1)).unwrap_or(0);
                    let l = l.clamp(0, lists::MAX);
                    geo.numbered = l as u8 + 1;
                    let (id, shape) = (direct.or_else(|| styled.as_ref().map(|s| s.0.clone())).unwrap_or_default(), shape.clone());
                    if shape.levels[l as usize].format != "bullet" {
                        let n = self.word_number(&id, l);
                        para.start = self.word_counts.seen.state(&shape, l as usize, n);
                    }
                }
            }
            let mut next_floats: Vec<Vec<crate::doc::geo::Float>> = Vec::new();
            for cut in float_cuts.iter().rev() {
                next_floats.push(floats.split_off((*cut).min(floats.len())));
            }
            geo.floats = std::mem::take(&mut floats);
            para.geo = geo.packed();
            if page_break {
                (para.page_break, para.col_break) = (true, col_break);
                self.break_next = stays;
            }
            if let Some(f) = ppr.and_then(|x| x.child("w:framePr")).filter(|f| f.attr("w:dropCap").is_some_and(|v| v != "none")) {
                let n = para.text().chars().count();
                para.set_drop(crate::doc::geo::DropCap {
                    lines: i32_of(f.attr("w:lines")).unwrap_or(1).clamp(1, 10) as u8,
                    letters: n.clamp(1, 255) as u8,
                    gap: f32_of(f.attr("w:hSpace")).map_or(0.0, |v| (v / 20.0).clamp(0.0, 400.0)),
                    margin: f.attr("w:dropCap") == Some("margin"),
                    size: para.runs.iter().map(|r| r.size).fold(0.0, f32::max),
                });
                letters_here = (1..=40).contains(&n) && para.end_rev == 0;
            }
            para.keep_next = on_opt(ppr.and_then(|x| x.child("w:keepNext")));
            para.keep_lines = on_opt(ppr.and_then(|x| x.child("w:keepLines")));
            para.widow = on_opt(ppr.and_then(|x| x.child("w:widowControl")));
            para.hidden = on_opt(ppr.and_then(|x| x.child("w:rPr")).and_then(|r| r.child("w:vanish"))).unwrap_or(style_hidden);
            // The end of the paragraph itself can be a change.
            for (tag, kind) in [("w:ins", 1), ("w:moveTo", 1), ("w:del", 2), ("w:moveFrom", 2)] {
                if let Some(n) = ppr.and_then(|x| x.child("w:rPr")).and_then(|r| r.child(tag)) {
                    let rev = self.change(n, kind);
                    (para.end_rev, para.end_by) = (kind, self.rev_by(rev));
                }
            }
            const KNOWN: [&str; 18] = [
                "bidi", "pStyle", "keepNext", "keepLines", "pageBreakBefore", "widowControl", "numPr", "suppressLineNumbers", "pBdr", "shd", "tabs", "spacing", "ind", "jc", "cnfStyle", "rPr", "sectPr", "pPrChange",
            ];
            para.more = if para.drop_cap { rest(ppr, &[&KNOWN[..], &["framePr"]].concat()) } else { rest(ppr, &KNOWN) };
            para.no_line_numbers = on(ppr.and_then(|x| x.child("w:suppressLineNumbers")));
            first_index = Some(self.out.len());
            self.out.push(para);
            for (runs, column) in next_parts {
                let Some(before) = self.out.last_mut() else { break };
                let mut next = Para { runs: runs::norm(runs), page_break: true, col_break: column, joined: true, before: Some(0.0), first_line: 0.0, drop_cap: false, objects: Vec::new(), ..before.clone() };
                // The end of the paragraph is that of its last part.
                (before.end_rev, before.end_by) = (0, None);
                next.set_floats(next_floats.pop().unwrap_or_default());
                if next.geo.as_ref().is_some_and(|g| g.first.is_some()) || look.geo.as_ref().is_some_and(|g| g.first.is_some()) {
                    let g = next.geo.as_deref().cloned().unwrap_or_default();
                    next.geo = Geo { first: Some(0.0), ..g }.packed();
                }
                self.out.push(next);
            }
            last_index = self.out.len().checked_sub(1);
        }
        for (tb, object) in boxes {
            let mut para = Para { text_box: Some(tb), objects: object.into_iter().collect(), of_last: first_index.is_some(), ..Default::default() };
            if first_index.is_none() && page_break {
                (para.page_break, para.col_break) = (true, col_break);
                self.break_next = false;
            }
            if first_index.is_none() {
                first_index = Some(self.out.len());
            }
            last_index = Some(self.out.len());
            self.out.push(para);
        }
        // A small inline picture before the text (a coloured square before "PROPOSAL") stays on the text's line as the
        // paragraph's mark, as Word shows it, and is not split off into a picture block.
        if images.len() == 1 && text_emitted && !has_text_box && picture_first(p) {
            if let Some(t) = first_index {
                let im = &images[0].0;
                let cx = im.frac * self.text_emu();
                let cy = cx / image_aspect(im).max(0.05);
                if im.wrap == 0 && im.ready() && cx <= MARK_MAX_EMU && cy <= MARK_MAX_EMU && self.out[t].image.is_none() {
                    self.out[t].mark = images.pop().map(|i| i.0);
                }
            }
        }
        if !text_emitted && matches!(style, PStyle::Bullet | PStyle::Number) {
            // An item that is only a picture shows no number here, but the next one goes on after it.
            let (id, l) = (num_pr.and_then(|np| np.child("w:numId")), num_pr.and_then(|np| np.child("w:ilvl")));
            let id = id.and_then(|n| n.attr("w:val")).map(str::to_string).or_else(|| styled.as_ref().map(|s| s.0.clone()));
            let l = l.and_then(|n| i32_of(n.attr("w:val"))).or(styled.as_ref().map(|s| s.1)).unwrap_or(0);
            if let Some(id) = id.filter(|id| id != "0") {
                self.word_number(&id, l.clamp(0, lists::MAX));
            }
        }
        if !images.is_empty() {
            // A picture-only paragraph that may lose its pictures on the platform gets a stand-in empty
            // paragraph (kept only when none of the pictures is shown); with text, the text paragraph
            // is what remains, as in Kotlin.
            if !text_emitted && images.iter().any(|im| !im.0.ready()) {
                let mut stand = Para::new(style, Vec::new());
                stand.stand_in = true;
                stand.style_id = style_raw.map(|s| self.looks.remap_id(s));
                (stand.page_break, stand.col_break) = (page_break, col_break);
                self.out.push(stand);
            }
            // A picture before the text of its paragraph (a mark before a label) comes first, and every picture takes the
            // paragraph's alignment, as Word lays it out.
            let look = self.looks.look(style_raw);
            let align = ppr.and_then(|x| x.child("w:jc")).and_then(|n| n.attr("w:val")).map(jc).or_else(|| self.style_align(style_raw, &look)).unwrap_or(0);
            let space = |a: &str| f32_of(ppr.and_then(|x| x.child("w:spacing")).and_then(|s| s.attr(a))).map(|v| v / 20.0);
            let count = images.len();
            for (k, (im, object)) in images.into_iter().enumerate() {
                let mut para = Para { objects: object.into_iter().collect(), of_last: first_index.is_some(), ..Default::default() };
                // The space of the paragraph goes over its first and under its last part.
                para.before = Some(if k == 0 && !text_emitted { space("w:before").unwrap_or(look.before) } else { 0.0 });
                para.after = Some(if k + 1 == count && !text_emitted { space("w:after").unwrap_or(look.after) } else { 0.0 });
                para.image = Some(im);
                para.align = align;
                if k == 0 && first_index.is_none() && page_break {
                    (para.page_break, para.col_break) = (true, col_break);
                    self.break_next = false;
                }
                if first_index.is_none() {
                    first_index = Some(self.out.len());
                }
                last_index = Some(self.out.len());
                self.out.push(para);
            }
        }
        // The shapes that do not show go with the first paragraph that there is, and so do bookmarks without text.
        if first_index.is_some() {
            objects.extend(self.codes.take_places().into_iter().map(place));
        }
        if let Some(i) = first_index.filter(|_| !objects.is_empty()) {
            self.out[i].objects.append(&mut objects);
        }
        if let (Some(t), true) = (first_index.filter(|_| text_emitted && !has_text_box), picture_first(p)) {
            let n = self.out.len() - t - 1;
            if n > 0 && self.out.len() > t + 1 && self.out[t + 1..].iter().all(|q| q.image.is_some()) {
                let starts = (std::mem::take(&mut self.out[t].page_break), std::mem::take(&mut self.out[t].col_break));
                self.out[t..].rotate_right(n);
                self.out[t].of_last = false;
                (self.out[t].page_break, self.out[t].col_break) = starts;
            }
        }
        if sect_pr.is_some() && self.table_depth == 0 {
            if let Some(i) = last_index.or_else(|| self.out.len().checked_sub(1)) {
                self.out[i].section_break = true;
                self.out[i].section_page = sect_pr.map(|s| std::sync::Arc::new(page_of_section(Some(s))));
            }
        }
        if let Some(mut i) = first_index {
            if self.drop_at.take().is_some_and(|k| k + 1 == i && self.join_letters(k)) {
                i -= 1;
            }
            self.drop_at = letters_here.then_some(i);
            self.para_of.insert(p as *const Node as usize, i);
        }
        for name in std::mem::take(&mut self.names) {
            self.bookmark_src.push((name, p as *const Node as usize));
        }
        if break_after {
            (self.break_next, self.col_next) = (true, column_after);
        }
    }

    /// The large first letters of a paragraph are read, and the paragraph is not.
    fn letters_wait(&self) -> bool {
        self.drop_at.is_some_and(|k| k + 1 == self.out.len())
    }

    /// Puts the large first letters, which paragraph `k` has alone, into the paragraph after it.
    fn join_letters(&mut self, k: usize) -> bool {
        let [a, b] = match self.out.get(k..k + 2) {
            Some([a, b]) => [a, b],
            _ => return false,
        };
        if !a.drop_cap || b.drop_cap || b.is_block() || b.text().trim().is_empty() {
            return false;
        }
        let like = b.runs.iter().find(|r| !r.is_object()).cloned().unwrap_or_default();
        let a = self.out.remove(k);
        let b = &mut self.out[k];
        let mut letters: Vec<Run> = a.runs.iter().map(|r| if r.is_object() { r.clone() } else { Run { size: like.size, more: like.more.clone(), ..r.clone() } }).collect();
        letters.append(&mut b.runs);
        b.runs = runs::norm(letters);
        if let Some(d) = a.drop() {
            b.set_drop(d);
        }
        if a.page_break {
            (b.page_break, b.col_break, b.joined) = (true, a.col_break, a.joined);
        }
        b.objects.extend(a.objects);
        let mut floats = a.geo.as_ref().map(|g| g.floats.clone()).unwrap_or_default();
        floats.extend(b.floats().iter().cloned());
        b.set_floats(floats);
        true
    }

    /// The pictures and the text boxes of a paragraph, and the shapes that the app does not show, each with what the file has of
    /// it. Objects in the line of text are runs.
    fn drawings(&mut self, p: &'a Node, images: &mut Vec<(Image, Option<Held>)>, boxes: &mut Vec<(TextBox, Option<Held>)>, objects: &mut Vec<Held>) {
        for art in arts(p) {
            if !self.rev_visible(art.rev) || art.in_text() {
                continue;
            }
            if drawing::is_hidden(art.node) {
                let o = (self.art_depth == 0).then(|| self.source.object(&art, &self.looks.lists, false, 1)).flatten();
                objects.extend(held(o, object::Shown::Not));
                continue;
            }
            let text = art.text();
            let pics: Vec<Image> = art.pictures().iter().filter_map(|id| self.picture(&art, id)).collect();
            let pieces = pics.len() + usize::from(!text.is_empty());
            let own = art.kind == object::ObjectKind::Picture && pieces == 1 && text.is_empty();
            let o = (self.art_depth == 0).then(|| self.source.object(&art, &self.looks.lists, own, pieces.max(1))).flatten();
            if pieces == 0 {
                let o = o.map(|o| self.with_sight(o, art.node));
                objects.extend(held(o, object::Shown::Not));
                continue;
            }
            // A picture in the text that stands alone is one of the app's own.
            let o = if art.floating || !own { o.map(|o| self.with_sight(o, art.node)) } else { o };
            if !text.is_empty() {
                let (shape, fill) = art.look();
                let tb = TextBox { text, shape, fill };
                let h = held(o.clone(), object::Shown::Text(tb.clone()));
                boxes.push((tb, h));
            }
            for im in pics {
                let h = held(o.clone(), object::Shown::picture(&im));
                images.push((im, h));
            }
        }
    }

    /// The object with the look that the app draws, for an app that has no objects in its text.
    fn with_sight(&mut self, o: Arc<Object>, n: &'a Node) -> Arc<Object> {
        if self.objects || is_watermark(n) {
            return o;
        }
        let sight = match self.shown(n) {
            Some(Shown::Line(i)) => crate::doc::show::Sight::Line(i),
            Some(Shown::Page(f)) => crate::doc::show::Sight::Page(f),
            None => return o,
        };
        Arc::new(Object { sight: Some(Arc::new(sight)), ..(*o).clone() })
    }

    /// One picture of a drawing, with crop, rotation and wrap.
    fn picture(&self, art: &Art, id: &str) -> Option<Image> {
        let bytes = part_bytes(self.z, self.rels.get(id)?)?;
        // A small mark or icon keeps its own size: only a picture wider than the text is made smaller.
        let frac = art.size.map_or(0.6, |(w, _)| (w * EMU_PER_PT / self.text_emu()).clamp(0.01, 1.0));
        let mut im = Image::from_raw(bytes.to_vec(), frac).unwrap_or_else(|| Image {
            bytes: bytes.to_vec(),
            ext: String::new(),
            w: 0,
            h: 0,
            frac,
            crop_l: 0.0,
            crop_t: 0.0,
            crop_r: 0.0,
            crop_b: 0.0,
            rotation: 0,
            wrap: 0,
        });
        if let Some(sr) = art.node.all("a:srcRect").into_iter().next() {
            let f = |a: &str| (f32_of(sr.attr(a)).unwrap_or(0.0) / 100_000.0).clamp(0.0, 0.9);
            (im.crop_l, im.crop_t, im.crop_r, im.crop_b) = (f("l"), f("t"), f("r"), f("b"));
        }
        if let Some(rot) = art.node.all("a:xfrm").into_iter().next().and_then(|x| x.attr("rot")).and_then(|v| v.parse::<i64>().ok()) {
            im.rotation = (((rot / 60_000) % 360 + 360) % 360) as i32;
        }
        if art.floating {
            im.wrap = art.wrap();
        }
        Some(im)
    }

    /// The alignment that the styles of the paragraph and of the table give.
    fn style_align(&self, style: Option<&str>, look: &Look) -> Option<i32> {
        let own = Some(look.align).filter(|a| *a >= 0 && *a != self.looks.base.align);
        let weak = self.weak.1 && style.is_none_or(|s| Some(s) == self.looks.default_id.as_deref());
        let table = || self.cell_fmt.as_ref().and_then(|c| c.align);
        own.filter(|_| !weak).or_else(table).or((look.align >= 0).then_some(look.align))
    }

    /// The paragraph settings of a table style hold where the style of the paragraph leaves Word's own defaults.
    fn style_paras(&self, set: &[&Node], ps: &mut [Para]) {
        if set.is_empty() {
            return;
        }
        let base = &self.looks.base;
        let o = set.iter().fold(base.clone(), |l, p| self.looks.apply_para(l, Some(p)));
        for p in ps {
            let look = self.looks.look(p.style_id.as_deref());
            if p.before.is_none() && look.before == base.before && o.before != base.before {
                p.before = Some(o.before);
            }
            if p.after.is_none() && look.after == base.after && o.after != base.after {
                p.after = Some(o.after);
            }
            if p.line.is_none() && look.line == base.line && o.line != base.line && p.geo.as_ref().is_none_or(|g| g.line.is_none()) {
                p.line = Some(o.line);
            }
        }
    }

    pub(super) fn table(&mut self, t: &'a Node) {
        let start = self.out.len();
        // A page break before the table is that of the table, and not of the first paragraph in it.
        let page_break = std::mem::take(&mut self.break_next);
        let col_break = page_break && self.col_next;
        self.drop_at = None;
        self.table_depth += 1;
        let trs = rows_of(t);
        let tbl_pr = t.child("w:tblPr");
        let mut style = TableStyle::of(self.looks, tbl_pr, &trs);
        let mut rows: Vec<Vec<String>> = Vec::new();
        let mut rich: Vec<((u32, u32), Vec<Para>)> = Vec::new();
        let mut grid_ends: Vec<usize> = Vec::new();
        for (r, tr) in trs.iter().enumerate() {
            let mut row: Vec<String> = Vec::new();
            let mut c = gap(tr, "w:gridBefore");
            for (tc, gs) in spans_of(tr) {
                let n0 = self.out.len();
                let outer = self.block.take();
                let look = style.cell(self.looks, r, c, gs);
                let outer_fmt = self.cell_fmt.replace(look.clone());
                self.in_cell(tc, 0);
                self.block = outer;
                self.cell_fmt = outer_fmt;
                let mut ps: Vec<Para> = self.out.drain(n0..).collect();
                self.style_paras(&look.paras, &mut ps);
                // Only a cell with one plain empty paragraph needs no paragraphs of its own.
                let normal = self.looks.default_id.as_deref().map(|s| self.looks.remap_id(s));
                let special = |p: &Para| *p != Para { style_id: normal.clone(), ..Para::default() };
                if ps.len() > 1 || ps.iter().any(special) || !look.paras.is_empty() {
                    rich.push(((r as u32, c as u32), ps.clone()));
                }
                while row.len() <= c {
                    row.push(String::new());
                }
                row[c] = rich_text(&ps);
                c += gs;
            }
            grid_ends.push(c);
            rows.push(row);
        }
        self.table_depth -= 1;
        self.break_next = false;
        // The columns that all rows have, or those of a gap at the end of a row.
        let cols = grid_ends.iter().zip(&trs).map(|(c, tr)| c + gap(tr, "w:gridAfter")).max().unwrap_or(0);
        if rows.is_empty() || cols == 0 {
            self.break_next = page_break;
            return;
        }
        for row in &mut rows {
            row.resize(cols, String::new());
        }
        // Lines: the table's own borders (or a "Grid" table style that the file does not define), unless every cell turns all four
        // of its sides off.
        fn visible(side: Option<&Node>) -> bool {
            side.is_some_and(|s| !matches!(s.attr("w:val"), Some("nil") | Some("none")) && s.attr("w:sz") != Some("0"))
        }
        let borders = tbl_pr.and_then(|x| x.child("w:tblBorders")).or_else(|| style.table_prop("w:tblBorders"));
        let table_lines = match borders {
            Some(b) => b.children.iter().any(|s| visible(Some(s))),
            None => tbl_pr
                .and_then(|x| x.child("w:tblStyle"))
                .and_then(|n| n.attr("w:val"))
                .is_some_and(|v| v.to_lowercase().contains("grid") && self.looks.table_style(v).is_none()),
        };
        let tcs: Vec<&Node> = trs.iter().flat_map(|tr| cells_of(tr)).collect();
        let cells_off = !tcs.is_empty()
            && tcs.iter().all(|tc| {
                tc.child("w:tcPr").and_then(|x| x.child("w:tcBorders")).is_some_and(|b| {
                    ["w:top", "w:left", "w:bottom", "w:right"].iter().all(|side| b.child(side).is_some_and(|s| !visible(Some(s))))
                })
            });
        let widths: Option<Vec<f32>> = t
            .child("w:tblGrid")
            .map(|g| g.kids("w:gridCol").filter_map(|c| f32_of(c.attr("w:w"))).collect());
        // Some programs write no grid, or one without widths: a row with a width for every column gives them.
        let widths = widths.filter(|w: &Vec<f32>| w.len() == cols && w.iter().all(|v| *v > 0.0)).or_else(|| {
            trs.iter().find_map(|tr| {
                let w: Vec<f32> = cells_of(tr)
                    .filter_map(|tc| tc.child("w:tcPr")?.child("w:tcW").filter(|w| matches!(w.attr("w:type"), None | Some("dxa"))).and_then(|w| f32_of(w.attr("w:w"))).filter(|v| *v > 0.0))
                    .collect();
                (w.len() == cols).then_some(w)
            })
        });
        // Merges and cell properties: gridSpan / vMerge, shading, padding, border style, header row,
        // text direction.
        let mut spans: HashMap<(u32, u32), (u32, u32)> = HashMap::new();
        let mut shading: Vec<((u32, u32), i32)> = Vec::new();
        let mut text_dir: Vec<((u32, u32), i32)> = Vec::new();
        let mut v_align: Vec<((u32, u32), i32)> = Vec::new();
        let mut repeat_header = false;
        let mut cell_pad: Option<f32> = None;
        // The row of the merge or span that starts at each column, while it can still grow down.
        let mut merge_top: HashMap<usize, usize> = HashMap::new();
        let n_rows = trs.len();
        let default_pads = margins(tbl_pr.and_then(|x| x.child("w:tblCellMar")), margins(style.table_prop("w:tblCellMar"), [0.0, 5.4, 0.0, 5.4]));
        let mut place = TablePlace { pads: default_pads, ..Default::default() };
        for (r, tr) in trs.iter().enumerate() {
            if on(tr.child("w:trPr").and_then(|x| x.child("w:cantSplit"))) {
                place.whole.push(r as u32);
            }
            if let Some(h) = tr.child("w:trPr").and_then(|x| x.child("w:trHeight")) {
                if let Some(v) = f32_of(h.attr("w:val")).filter(|v| *v > 0.0) {
                    place.heights.push((r as u32, (v / 20.0).min(1500.0), h.attr("w:hRule") == Some("exact")));
                }
            }
            if on(tr.child("w:trPr").and_then(|x| x.child("w:tblHeader"))) {
                repeat_header = true;
            }
            let tr_pr = tr.child("w:trPr");
            // Only the first row can be a header row in the app. The other rows keep the mark for the save.
            let known = ["cantSplit", "trHeight", "gridBefore", "gridAfter", "cnfStyle", "ins", "del", "trPrChange", "tblHeader"];
            if let Some(x) = rest(tr_pr, &known[..known.len() - usize::from(r > 0)]) {
                place.row_more.push((r as u32, x.to_string()));
            }
            let mut c = gap(tr, "w:gridBefore");
            let first = c;
            for (tc, gs) in spans_of(tr) {
                let tc_pr = tc.child("w:tcPr");
                let vm = tc_pr.and_then(|x| x.child("w:vMerge"));
                if vm.is_some_and(|v| v.attr("w:val") != Some("restart")) {
                    // Covered by the merge above: grow its row span. The merge that is open in this column is kept by
                    // column, so a long merge is not looked for again row by row (20,000 rows took 6 s).
                    if let Some(&sr) = merge_top.get(&c) {
                        if let Some(s) = spans.get_mut(&(sr as u32, c as u32)) {
                            s.0 = (r - sr + 1) as u32;
                        }
                    }
                } else {
                    merge_top.remove(&c);
                    if gs > 1 || vm.is_some() {
                        spans.insert((r as u32, c as u32), (1, gs as u32));
                        merge_top.insert(c, r);
                    }
                }
                let key = (r as u32, c as u32);
                let known = ["cnfStyle", "tcW", "gridSpan", "hMerge", "vMerge", "tcBorders", "shd", "tcMar", "vAlign", "cellIns", "cellDel", "cellMerge", "tcPrChange", "textDirection"];
                let turned = matches!(tc_pr.and_then(|x| x.child("w:textDirection")).and_then(|n| n.attr("w:val")), None | Some("btLr" | "tbRl" | "lrTb"));
                if let Some(x) = rest(tc_pr, &known[..known.len() - usize::from(!turned)]) {
                    place.cell_more.push((key, x.to_string()));
                }
                let from_style = style.cell(self.looks, r, c, gs);
                let color = shade_of(tc_pr.and_then(|x| x.child("w:shd"))).or(from_style.shade).unwrap_or(0);
                if color != 0 {
                    shading.push((key, color));
                }
                let own = tc_pr.and_then(|x| x.child("w:tcBorders"));
                let mut edges = from_style.edges;
                if let Some(b) = own {
                    for (k, names) in [["w:top", "w:top"], ["w:left", "w:start"], ["w:bottom", "w:bottom"], ["w:right", "w:end"]].iter().enumerate() {
                        if let Some(e) = edge_of(b.child(names[0]).or_else(|| b.child(names[1]))) {
                            edges[k] = Some(e);
                        }
                    }
                }
                if edges.iter().any(Option::is_some) {
                    place.edges.push((key, edges));
                }
                let own = from_style.pads.iter().copied().chain(tc_pr.and_then(|x| x.child("w:tcMar"))).fold(default_pads, |pads, m| margins(Some(m), pads));
                if own != default_pads {
                    place.cell_pads.push((key, own));
                }
                if let Some(d) = tc_pr.and_then(|x| x.child("w:textDirection")).and_then(|n| n.attr("w:val")) {
                    let dir = match d {
                        "btLr" => 1,
                        "tbRl" => 2,
                        _ => 0,
                    };
                    if dir != 0 {
                        text_dir.push(((r as u32, c as u32), dir));
                    }
                }
                let va = v_align_of(tc_pr).unwrap_or(from_style.v_align);
                if va != 0 {
                    v_align.push(((r as u32, c as u32), va));
                }
                if let Some(w) = tc_pr
                    .and_then(|x| x.child("w:tcMar"))
                    .and_then(|x| x.child("w:left"))
                    .and_then(|n| f32_of(n.attr("w:w")))
                {
                    cell_pad = Some(w / 20.0);
                }
                c += gs;
            }
            if first > 0 || c < cols {
                place.gaps.push((r as u32, first as u32, c as u32));
            }
        }
        // The gaps of the rows: one empty cell without lines. Its neighbours keep their lines.
        let gaps = place.gaps.clone();
        for &(r, first, end) in &gaps {
            let line = |k: usize| borders.map(|b| edge_of(["w:left", "w:right"].get(k).and_then(|n| b.child(n))).unwrap_or_default());
            for (from, to) in [(0, first), (end, cols as u32)] {
                if from >= to {
                    continue;
                }
                if to - from > 1 {
                    spans.insert((r, from), (1, to - from));
                }
                let open = |other: Option<u32>| other.is_some_and(|o| !gaps.iter().any(|g| g.0 == o && (from >= g.2 || to <= g.1)));
                let none = Some(Edge::default());
                let edges = [
                    if open(r.checked_sub(1)) { None } else { none },
                    if from == 0 { none } else { None },
                    if open(Some(r + 1).filter(|r| (*r as usize) < n_rows)) { None } else { none },
                    if from == 0 { None } else { none },
                ];
                place.edges.push(((r, from), edges));
                // The cell next to the gap is at the outer side of the table.
                let (at, side) = if from == 0 { (first, 1) } else { (spans.iter().find(|(k, s)| k.0 == r && k.1 + s.1 == end && k.1 >= first).map_or(end.saturating_sub(1), |(k, _)| k.1), 3) };
                if let Some(e) = line(usize::from(side == 3)).filter(|_| at < end) {
                    match place.edges.iter_mut().find(|x| x.0 == (r, at)) {
                        Some((_, l)) => l[side] = l[side].or(Some(e)),
                        None => {
                            let mut l = [None; 4];
                            l[side] = Some(e);
                            place.edges.push(((r, at), l));
                        }
                    }
                }
            }
        }
        place.edges.sort_by_key(|e| e.0);
        if let Some(w) = tbl_pr
            .and_then(|x| x.child("w:tblCellMar"))
            .and_then(|x| x.child("w:left"))
            .and_then(|n| f32_of(n.attr("w:w")))
        {
            cell_pad = Some(w / 20.0);
        }
        let border_val = borders.and_then(|b| b.child("w:top")).and_then(|n| n.attr("w:val"));
        // Each line as the file draws it (the Virek kit: a dark top rule, light lines inside, no outer sides).
        let lines: Vec<Edge> = match borders {
            Some(b) if !cells_off => [("w:top", "w:top"), ("w:left", "w:start"), ("w:bottom", "w:bottom"), ("w:right", "w:end"), ("w:insideH", "w:insideH"), ("w:insideV", "w:insideV")]
                .iter()
                .map(|(a, alt)| {
                    let side = b.child(a).or_else(|| b.child(alt));
                    let Some(side) = side.filter(|_| visible(side)) else {
                        return Edge::default();
                    };
                    let eighths = f32_of(side.attr("w:sz")).unwrap_or(4.0);
                    Edge { width: (eighths / 8.0).clamp(0.25, 6.0), color: side.attr("w:color").map(hex_color).unwrap_or(0) }
                })
                .collect(),
            _ => Vec::new(),
        };
        let mut table = Table::new(rows, table_lines && !cells_off, widths);
        table.lines = lines;
        table.rich = rich;
        table.spans = spans.into_iter().filter(|(_, s)| s.0 > 1 || s.1 > 1).collect();
        table.spans.sort();
        table.fit_spans();
        table.shading = shading;
        table.text_dir = text_dir;
        table.v_align = v_align;
        table.repeat_header = repeat_header;
        if let Some(pad) = cell_pad {
            table.cell_pad = pad;
        }
        table.border_style = match border_val {
            Some("double") => 1,
            Some("dashed") | Some("dashSmallGap") => 2,
            Some("dotted") => 3,
            Some("single") => {
                let sz = borders
                    .and_then(|b| b.child("w:top"))
                    .and_then(|n| i32_of(n.attr("w:sz")))
                    .unwrap_or(4);
                if sz >= 12 {
                    4
                } else {
                    0
                }
            }
            _ => 0,
        };
        // The place of the table and its width.
        // In a cell the width of the grid is the only one that is known.
        let grid: f32 = table.widths.iter().sum::<f32>() / 20.0;
        let text_w = if self.table_depth > 0 && grid > 0.0 { grid } else { self.text_emu() / EMU_PER_PT };
        let prop = |tag: &str| tbl_pr.and_then(|x| x.child(tag)).or_else(|| style.table_prop(tag));
        place.width = match prop("w:tblW").map(|w| (w.attr("w:type").unwrap_or("dxa"), w.attr("w:w").unwrap_or("0"))) {
            Some((_, v)) if v.ends_with('%') => v.trim_end_matches('%').parse::<f32>().unwrap_or(0.0) / 100.0 * text_w,
            Some(("pct", v)) => v.parse::<f32>().unwrap_or(0.0) / 5000.0 * text_w,
            Some(("dxa", v)) => v.parse::<f32>().ok().filter(|v| *v > 0.0).map_or(grid, |v| v / 20.0),
            _ => grid,
        }
        .clamp(0.0, 4000.0);
        place.rtl = on(prop("w:bidiVisual"));
        place.align = prop("w:jc").and_then(|n| n.attr("w:val")).map(jc).filter(|a| *a < 3).unwrap_or(0);
        place.x = prop("w:tblInd").filter(|n| matches!(n.attr("w:type"), None | Some("dxa"))).and_then(|n| f32_of(n.attr("w:w"))).unwrap_or(0.0) / 20.0;
        if self.old_tables && place.align == 0 {
            place.x -= default_pads[1];
        }
        let known = ["tblStyle", "tblStyleRowBandSize", "tblStyleColBandSize", "tblW", "jc", "tblInd", "tblBorders", "tblLayout", "tblCellMar", "tblLook", "tblPrChange"];
        // Until Word 2010 the text of the first cell of a floating table stood at its place, and not its edge. A saved file has the rules
        // of Word 2013.
        let mut moved = tbl_pr.cloned();
        if let Some(p) = moved.as_mut().and_then(|x| x.children.iter_mut().find(|c| c.name == "w:tblpPr")).filter(|p| self.old_tables && p.attr("w:tblpXSpec").is_none()) {
            let x = f32_of(p.attr("w:tblpX")).unwrap_or(0.0) - default_pads[1] * 20.0;
            p.set_attr("w:tblpX", Some(&format!("{}", x.round())));
        }
        let tbl_pr = moved.as_ref();
        place.more = rest(tbl_pr, &known).map_or(String::new(), |x| x.to_string());
        if let Some(p) = tbl_pr.and_then(|x| x.child("w:tblpPr")).filter(|_| self.table_depth == 0 && !self.in_header) {
            let tw = |a: &str| f32_of(p.attr(a)).unwrap_or(0.0).clamp(-40_000.0, 40_000.0) / 20.0;
            place.float = Some(TableFloat {
                x: spot_of(p, ["w:horzAnchor", "w:tblpX", "w:tblpXSpec"], 2),
                y: spot_of(p, ["w:vertAnchor", "w:tblpY", "w:tblpYSpec"], 0),
                room: [tw("w:leftFromText"), tw("w:topFromText"), tw("w:rightFromText"), tw("w:bottomFromText")],
            });
        }
        table.place = Some(Arc::new(place));
        let mut para = Para::default();
        (para.page_break, para.col_break) = (page_break, col_break);
        para.table = Some(table);
        let table_index = self.out.len();
        self.out.push(para);
        // Comments and bookmarks anchored inside the table belong to the table block.
        for idx in self.para_of.values_mut() {
            if *idx >= start && *idx != table_index {
                *idx = table_index;
            }
        }
    }

    /// Paragraphs anywhere in a cell: directly, in content controls (w:sdt) or in a nested table.
    pub(super) fn in_cell(&mut self, n: &'a Node, depth: usize) {
        if depth > 500 {
            return;
        }
        for k in &n.children {
            match k.name.as_str() {
 "w:p" => {
                    let from = self.out.len();
                    self.para(k);
                    if self.block.is_some() {
                        self.out.iter_mut().skip(from).for_each(|p| p.control = self.block.clone());
                    }
                }
                // A table in a cell stays a table. One in a header, or very deep, gives its paragraphs.
                "w:tbl" if !self.in_header && self.table_depth < 20 => self.table(k),
                "w:sdt" => {
                    let outer = self.block.clone();
                    self.block = controls::control_of(k, outer.clone());
                    self.in_cell(k, depth + 1);
                    self.block = outer;
                }
                "w:tbl" if self.objects && self.table_depth < 6 => self.table(k),
                "w:tcPr" | "w:tblPr" | "w:trPr" | "w:sdtPr" | "mc:Fallback" => {}
                "w:bookmarkStart" | "w:bookmarkEnd" => self.mark(k),
                _ => self.in_cell(k, depth + 1),
            }
        }
    }
}


/// Word's numbers so far: of each definition of a list by level, the lists that have had an item at a level, and what the model
/// counts by itself.
#[derive(Default)]
pub(super) struct WordCounts {
    lists: HashMap<String, [Option<i32>; lists::MAX as usize + 1]>,
    used: std::collections::HashSet<(String, i32)>,
    seen: geo::States,
}

/// The children of a run, with those of the branch of an mc:AlternateContent that the reader keeps.
fn run_children(r: &Node) -> Vec<&Node> {
    fn go<'a>(n: &'a Node, out: &mut Vec<&'a Node>, depth: usize) {
        for c in &n.children {
            if matches!(c.name.as_str(), "mc:AlternateContent" | "mc:Choice") && depth < 20 && both_branches(c).is_none() { go(c, out, depth + 1) } else { out.push(c) }
        }
    }
    let mut out = Vec::new();
    go(r, &mut out, 0);
    out
}

/// The rows of a table and the cells of a row, also those in content controls and tracked rows.
pub(super) fn rows_of(t: &Node) -> Vec<&Node> {
    let mut out = Vec::new();
    inside(t, "w:tr", &mut out, 0);
    out
}

/// The columns that a row leaves out at one of its ends.
pub(super) fn gap(tr: &Node, tag: &str) -> usize {
    tr.child("w:trPr").and_then(|p| p.child(tag)).and_then(|n| i32_of(n.attr("w:val"))).unwrap_or(0).clamp(0, 200) as usize
}

/// The cells of a row, each with its number of columns. A cell of the older form of a merge (w:hMerge) belongs to the one
/// before it.
pub(super) fn spans_of(tr: &Node) -> Vec<(&Node, usize)> {
    let mut out: Vec<(&Node, usize)> = Vec::new();
    for tc in cells_of(tr) {
        let pr = tc.child("w:tcPr");
        let n = pr.and_then(|x| x.child("w:gridSpan")).and_then(|n| i32_of(n.attr("w:val"))).unwrap_or(1).clamp(1, MAX_SPAN) as usize;
        match (pr.and_then(|x| x.child("w:hMerge")), out.last_mut()) {
            (Some(m), Some(last)) if m.attr("w:val") != Some("restart") => last.1 = (last.1 + n).min(MAX_SPAN as usize),
            _ => out.push((tc, n)),
        }
    }
    out
}

pub(super) fn cells_of(tr: &Node) -> impl Iterator<Item = &Node> {
    let mut out = Vec::new();
    inside(tr, "w:tc", &mut out, 0);
    out.into_iter()
}

fn inside<'a>(n: &'a Node, name: &str, out: &mut Vec<&'a Node>, depth: usize) {
    for c in &n.children {
        if c.name == name {
            out.push(c);
        } else if depth < 50 && matches!(c.name.as_str(), "w:sdt" | "w:sdtContent" | "w:customXml" | "w:smartTag" | "w:ins" | "w:moveTo") {
            inside(c, name, out, depth + 1);
        }
    }
}

/// Whether the size and the alignment that the standard style sets are weaker than those of a table style. Word has this rule for
/// 11 and 12 points and for text at the left, unless the file switches it off.
fn weak_defaults(z: &HashMap<String, Vec<u8>>, looks: &DocxLooks) -> (bool, bool) {
    let off = z.get("word/settings.xml").and_then(|b| parse_part(b).ok()).is_some_and(|s| {
        s.child("w:compat").is_some_and(|c| c.kids("w:compatSetting").any(|c| c.attr("w:name") == Some("overrideTableStyleFontSizeAndJustification") && matches!(c.attr("w:val"), Some("1" | "true" | "on"))))
    });
    let look = looks.look(None);
    (!off && (look.size_pt == 11.0 || look.size_pt == 12.0), !off && look.align <= 0)
}

/// Stands in the text of a run for a page break while a paragraph is read. No XML file can hold this character.
const PAGE_END: char = '\u{C}';
/// The same for a column break.
const COLUMN_END: char = '\u{B}';

/// The runs of a paragraph, apart at its page and column breaks. With each part, whether it starts a column.
fn at_page_ends(runs: Vec<Run>) -> Vec<(Vec<Run>, bool)> {
    let mut out = vec![(Vec::new(), false)];
    for r in runs {
        if !r.text.contains([PAGE_END, COLUMN_END]) {
            out.last_mut().into_iter().for_each(|l| l.0.push(r.clone()));
            continue;
        }
        for text in r.text.split_inclusive([PAGE_END, COLUMN_END]) {
            let end = text.chars().next_back().filter(|c| matches!(*c, PAGE_END | COLUMN_END));
            let text = text.trim_end_matches([PAGE_END, COLUMN_END]);
            if !text.is_empty() {
                out.last_mut().into_iter().for_each(|l| l.0.push(Run { text: text.to_string(), ..r.clone() }));
            }
            if let Some(end) = end {
                out.push((Vec::new(), end == COLUMN_END));
            }
        }
    }
    out
}

/// Whether a page break at the end of a paragraph leaves an empty line on the next page.
fn split_break(z: &HashMap<String, Vec<u8>>) -> bool {
    z.get("word/settings.xml").and_then(|b| parse_part(b).ok()).is_some_and(|s| s.child("w:compat").is_some_and(|c| on(c.child("w:splitPgBreakAndParaMark"))))
}

/// Whether the document is laid out by the rules of Word 2010 and older (its compatibility mode is under 15).
pub(super) fn old_tables(z: &HashMap<String, Vec<u8>>) -> bool {
    let mode = z.get("word/settings.xml").and_then(|b| parse_part(b).ok()).and_then(|s| {
        s.child("w:compat")?.kids("w:compatSetting").find(|c| c.attr("w:name") == Some("compatibilityMode"))?.attr("w:val")?.parse::<i32>().ok()
    });
    mode.unwrap_or(12) < 15
}


/// Word's named highlight colours, and a cell-style shading behind the text.
pub(super) fn highlight_of(rpr: Option<&Node>) -> i32 {
    const HIGHLIGHTS: &[(&str, u32)] = &[
        ("yellow", 0xFFFFFF00),
        ("green", 0xFF00FF00),
        ("cyan", 0xFF00FFFF),
        ("magenta", 0xFFFF00FF),
        ("blue", 0xFF0000FF),
        ("red", 0xFFFF0000),
        ("darkBlue", 0xFF000080),
        ("darkCyan", 0xFF008080),
        ("darkGreen", 0xFF008000),
        ("darkMagenta", 0xFF800080),
        ("darkRed", 0xFF800000),
        ("darkYellow", 0xFF808000),
        ("darkGray", 0xFF808080),
        ("lightGray", 0xFFC0C0C0),
        ("black", 0xFF000000),
        ("white", 0xFFFFFFFF),
    ];
    if let Some(v) = rpr.and_then(|r| r.child("w:highlight")).and_then(|n| n.attr("w:val")) {
        if let Some((_, c)) = HIGHLIGHTS.iter().find(|(name, _)| *name == v) {
            return *c as i32;
        }
    }
    rpr.and_then(|r| r.child("w:shd")).and_then(|n| n.attr("w:fill")).map(hex_color).unwrap_or(0)
}

/// The glyph of a checkbox content control (w14:checkbox in w:sdtPr), if this control is one.
pub(super) fn checkbox_glyph(sdt: &Node) -> Option<char> {
    let pr = sdt.child("w:sdtPr")?;
    let cb = pr.children.iter().find(|c| c.name == "w14:checkbox" || c.name == "w:checkbox")?;
    let checked = cb
        .children
        .iter()
        .find(|c| c.name == "w14:checked" || c.name == "w:checked")
        .and_then(|c| c.attr("w14:val").or_else(|| c.attr("w:val")))
        .is_some_and(|v| v == "1" || v == "true" || v == "on");
    Some(if checked { '☑' } else { '☐' })
}

/// A symbol-font character (w:sym) as the glyph it shows, for the common checkbox/bullet codes.
pub(super) fn sym_glyph(n: &Node) -> Option<char> {
    let code = n.attr("w:char")?;
    let v = u32::from_str_radix(code, 16).ok()?;
    match v {
        0xF0FE | 0xFE => Some('☑'),
        0xF0A8 | 0xA8 => Some('☐'),
        0xF0FC | 0xFC => Some('✓'),
        0xF0FB | 0xFB => Some('✗'),
        0xF0A7 | 0xA7 => Some('▪'),
        0xF0B7 | 0xB7 => Some('•'),
        _ => char::from_u32(v & 0xFF).filter(|c| !c.is_control()),
    }
}

/// A run that is only text with small letters over it: that text, and the letters. The settings of both can stand in another file.
fn over_text(r: &Node) -> Option<(&Node, String)> {
    let n = r.child("w:ruby")?;
    let text = |tag: &str| n.child(tag).map(|c| c.all("w:t").iter().map(|t| t.text.as_str()).collect::<String>()).unwrap_or_default();
    let (base, over) = (text("w:rubyBase"), text("w:rt"));
    let plain = r.children.iter().all(|c| matches!(c.name.as_str(), "w:rPr" | "w:ruby"));
    (plain && !base.trim().is_empty() && !over.trim().is_empty() && equation_xml(r).is_some()).then_some((n.child("w:rubyBase")?, over))
}

/// Text with its reading over it (furigana): the text, then the reading in brackets, and the whole as XML for a save.
fn ruby(n: &Node) -> Option<Equation> {
    let text = |tag: &str| n.child(tag).map(|c| c.all("w:t").iter().map(|t| t.text.as_str()).collect::<String>()).unwrap_or_default();
    let (base, over) = (text("w:rubyBase"), text("w:rt"));
    let shown = if over.trim().is_empty() || base.is_empty() { format!("{base}{over}") } else { format!("{base}({over})") };
    (!shown.is_empty()).then(|| Equation { text: shown, xml: equation_xml(n).map_or(String::new(), |x| format!("<w:r>{x}</w:r>")) })
}

/// The equation as XML that can stand in another document, or None when it uses a namespace that the writer does not declare.
fn equation_xml(n: &Node) -> Option<String> {
    fn known(n: &Node) -> bool {
        let ok = |k: &str| k.split_once(':').is_none_or(|(p, _)| matches!(p, "m" | "w" | "xml" | "xmlns"));
        ok(&n.name) && n.attrs.iter().all(|(k, _)| ok(k) && !k.starts_with("r:")) && n.children.iter().all(known)
    }
    if !known(n) {
        return None;
    }
    let mut n = n.clone();
    n.set_attr("xmlns:m", Some("http://schemas.openxmlformats.org/officeDocument/2006/math"));
    let mut out = String::new();
    n.to_mixed_xml(&mut out);
    Some(out)
}

/// Office Math as plain text: runs in order, fractions as a/b, scripts with ^ and _, roots with √,
/// delimiters kept, matrix rows separated by "; ". Property elements (m:*Pr) contribute nothing.
pub(in crate::doc) fn omml_text(n: &Node) -> String {
    fn kids(n: &Node, depth: usize) -> String {
        n.children.iter().map(|c| node(c, depth + 1)).collect()
    }
    fn child(n: &Node, name: &str, depth: usize) -> String {
        n.child(name).map(|c| kids(c, depth)).unwrap_or_default()
    }
    fn node(n: &Node, depth: usize) -> String {
        if depth > 200 {
            return String::new();
        }
        let local = n.name.rsplit(':').next().unwrap_or("");
        if local.ends_with("Pr") {
            return String::new();
        }
        match n.name.as_str() {
            "m:t" | "w:t" => n.text.clone(),
            "m:f" => {
                let num = child(n, "m:num", depth);
                let den = child(n, "m:den", depth);
                let wrap = |s: &str| {
                    if s.chars().count() > 1 && !s.starts_with('(') {
                        format!("({s})")
                    } else {
                        s.to_string()
                    }
                };
                format!("{}/{}", wrap(&num), wrap(&den))
            }
            "m:sSup" => format!("{}^{}", child(n, "m:e", depth), child(n, "m:sup", depth)),
            "m:sSub" => format!("{}_{}", child(n, "m:e", depth), child(n, "m:sub", depth)),
            "m:sSubSup" => format!("{}_{}^{}", child(n, "m:e", depth), child(n, "m:sub", depth), child(n, "m:sup", depth)),
            "m:sPre" => format!("{}_{}^{}", child(n, "m:e", depth), child(n, "m:sub", depth), child(n, "m:sup", depth)),
            "m:rad" => {
                let deg = child(n, "m:deg", depth);
                if deg.is_empty() {
                    format!("√({})", child(n, "m:e", depth))
                } else {
                    format!("√[{deg}]({})", child(n, "m:e", depth))
                }
            }
            "m:d" => {
                let pr = n.child("m:dPr");
                let beg = pr.and_then(|p| p.child("m:begChr")).and_then(|c| c.attr("m:val")).unwrap_or("(");
                let end = pr.and_then(|p| p.child("m:endChr")).and_then(|c| c.attr("m:val")).unwrap_or(")");
                let sep = pr.and_then(|p| p.child("m:sepChr")).and_then(|c| c.attr("m:val")).unwrap_or("|");
                let parts: Vec<String> = n.kids("m:e").map(|e| kids(e, depth)).collect();
                format!("{beg}{}{end}", parts.join(sep))
            }
            "m:nary" => {
                let chr = n
                    .child("m:naryPr")
                    .and_then(|p| p.child("m:chr"))
                    .and_then(|c| c.attr("m:val"))
                    .unwrap_or("∫");
                let sub = child(n, "m:sub", depth);
                let sup = child(n, "m:sup", depth);
                let mut s = chr.to_string();
                if !sub.is_empty() {
                    s.push_str(&format!("_{sub}"));
                }
                if !sup.is_empty() {
                    s.push_str(&format!("^{sup}"));
                }
                s.push_str(&child(n, "m:e", depth));
                s
            }
            "m:m" => n
                .kids("m:mr")
                .map(|row| row.kids("m:e").map(|e| kids(e, depth)).collect::<Vec<_>>().join(" "))
                .collect::<Vec<_>>()
                .join("; "),
            "m:eqArr" => n.kids("m:e").map(|e| kids(e, depth)).collect::<Vec<_>>().join("; "),
            "m:limLow" => format!("{}_{}", child(n, "m:e", depth), child(n, "m:lim", depth)),
            "m:limUpp" => format!("{}^{}", child(n, "m:e", depth), child(n, "m:lim", depth)),
            "m:func" => format!("{}{}", child(n, "m:fName", depth), child(n, "m:e", depth)),
            "m:acc" => {
                let chr = n
                    .child("m:accPr")
                    .and_then(|p| p.child("m:chr"))
                    .and_then(|c| c.attr("m:val"))
                    .unwrap_or("");
                format!("{}{}", child(n, "m:e", depth), chr)
            }
            "m:bar" => child(n, "m:e", depth),
            "m:groupChr" => child(n, "m:e", depth),
            "m:borderBox" | "m:box" | "m:phant" => child(n, "m:e", depth),
            _ => kids(n, depth),
        }
    }
    kids(n, 0)
}

/// The page colour (`w:background`), ARGB, or 0. Word shows it only when the settings say to show background shapes, and
/// so does LibreOffice; a file without settings shows it.
pub(super) fn page_color(z: &HashMap<String, Vec<u8>>, document: &Node) -> i32 {
    let Some(c) = document.child("w:background").and_then(|b| b.attr("w:color")).filter(|c| c.len() == 6 && c.chars().all(|x| x.is_ascii_hexdigit())) else {
        return 0;
    };
    let shown = match z.get("word/settings.xml").and_then(|b| parse_part(b).ok()) {
        Some(st) => on(st.child("w:displayBackgroundShape")),
        None => true,
    };
    if shown { hex_color(c) } else { 0 }
}
