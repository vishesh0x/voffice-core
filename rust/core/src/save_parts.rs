//! Parts of a Word or Excel file that a save puts back: the settings, the font table, properties of the company, people, pictures
//! in cells and the programs of the side panel. Without them another program opens the file with other rules.

use crate::save_loss::{add_override, add_rel, copy_tree, get, has, lower, main_part, rel_entries, resolve, set, text, Entries, PkgKind, REL_NS};
use crate::xml::{esc, parse_lenient, Node};

const REL: &str = "application/vnd.openxmlformats-officedocument.";

/// The parts by their usual names: some programs write back slashes, other letter cases or another name for the main part.
pub(crate) fn usual_names(kind: PkgKind, mut e: Entries) -> Entries {
    for (n, _) in &mut e {
        if n.contains('\\') || n.starts_with("./") || n.starts_with('/') {
            *n = n.replace('\\', "/").trim_start_matches("./").trim_start_matches('/').to_string();
        }
    }
    if kind.ooxml() {
        let (main, main_rels) = main_part(kind);
        let own = get(&e, "_rels/.rels").and_then(|b| rel_entries(b).into_iter().find(|r| r.kind.ends_with("/officeDocument"))).and_then(|r| resolve("", &r.target));
        if let Some(own) = own.filter(|o| *o != main && !has(&e, main) && o.rsplit_once('/').map(|p| p.0) == main.rsplit_once('/').map(|p| p.0)) {
            let rels = crate::save_loss::rels_of(&own);
            for (n, _) in &mut e {
                if n.eq_ignore_ascii_case(&own) {
                    *n = main.into();
                } else if n.eq_ignore_ascii_case(&rels) {
                    *n = main_rels.into();
                }
            }
        }
    }
    e
}

/// Puts the parts back, and says whether there were some.
pub(crate) fn keep(kind: PkgKind, original: &Entries, saved: &mut Entries) -> bool {
    let before = (saved.len(), get(saved, "word/settings.xml").cloned());
    put_back(kind, original, saved);
    before.0 != saved.len() || before.1.as_ref() != get(saved, "word/settings.xml")
}

fn put_back(kind: PkgKind, original: &Entries, saved: &mut Entries) {
    let (main, main_rels) = main_part(kind);
    if !has(saved, "[Content_Types].xml") || !has(saved, main) {
        return;
    }
    properties(original, saved);
    panels(original, saved);
    let dir = main.split('/').next().unwrap_or("");
    let links = get(original, main_rels).map(|b| rel_entries(b)).unwrap_or_default();
    for r in &links {
        let kept = match r.kind.rsplit('/').next() {
            Some("fontTable") => "wordprocessingml.fontTable+xml",
            Some("webSettings") => "wordprocessingml.webSettings+xml",
            Some("people") => "wordprocessingml.people+xml",
            Some("xmlMaps") => "",
            _ => continue,
        };
        let Some(part) = resolve(dir, &r.target).filter(|p| !has(saved, p)) else { continue };
        if copy_tree(original, saved, &part, &if kept.is_empty() { "application/xml".to_string() } else { format!("{REL}{kept}") }) {
            add_rel(saved, main_rels, &r.kind, &from(dir, &part));
        }
    }
    match kind {
        PkgKind::Docx => settings(original, saved),
        PkgKind::Xlsx => values(original, saved, &links),
        _ => {}
    }
}

/// A part as the parts of a folder name it.
fn from(dir: &str, part: &str) -> String {
    part.strip_prefix(&format!("{dir}/")).map_or_else(|| format!("/{part}"), str::to_string)
}

/// docProps/app.xml: the company, the manager and the template. The numbers of pages and words there are of the file before.
fn properties(original: &Entries, saved: &mut Entries) {
    const PART: &str = "docProps/app.xml";
    let Some(root) = get(original, PART).filter(|_| !has(saved, PART)).and_then(|b| parse_lenient(b).ok()) else { return };
    let mut x = String::new();
    for k in ["Template", "Manager", "Company", "HyperlinkBase"] {
        if let Some(n) = root.all_local(k).first().filter(|n| !n.text.trim().is_empty()) {
            x += &format!("<{k}>{}</{k}>", esc(&n.text));
        }
    }
    if x.is_empty() {
        return;
    }
    let part = format!("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Properties xmlns=\"http://schemas.openxmlformats.org/officeDocument/2006/extended-properties\">{x}</Properties>");
    saved.push((PART.into(), part.into_bytes()));
    add_override(saved, PART, &format!("{REL}extended-properties+xml"));
    add_rel(saved, "_rels/.rels", &format!("{REL_NS}/extended-properties"), PART);
}

/// The add-ins that show beside the document. The package itself names them.
fn panels(original: &Entries, saved: &mut Entries) {
    for r in get(original, "_rels/.rels").map(|b| rel_entries(b)).unwrap_or_default() {
        if !r.kind.ends_with("/webextensiontaskpanes") {
            continue;
        }
        let Some(part) = resolve("", &r.target).filter(|p| !has(saved, p)) else { continue };
        if copy_tree(original, saved, &part, "application/vnd.ms-office.webextensiontaskpanes+xml") {
            add_rel(saved, "_rels/.rels", &r.kind, &part);
        }
    }
}

/// The settings of a Word document as the file has them, with those that the app itself has. The protection of the document, the
/// mail merge, the hyphens and the rules of the Word version are there.
fn settings(original: &Entries, saved: &mut Entries) {
    const PART: &str = "word/settings.xml";
    // The first elements of the settings, in the order of the format, up to the last one that the app writes.
    const ORDER: [&str; 48] = [
        "writeProtection", "view", "zoom", "removePersonalInformation", "removeDateAndTime", "doNotDisplayPageBoundaries", "displayBackgroundShape", "printPostScriptOverText",
        "printFractionalCharacterWidth", "printFormsData", "embedTrueTypeFonts", "embedSystemFonts", "saveSubsetFonts", "saveFormsData", "mirrorMargins", "alignBordersAndEdges",
        "bordersDoNotSurroundHeader", "bordersDoNotSurroundFooter", "gutterAtTop", "hideSpellingErrors", "hideGrammaticalErrors", "activeWritingStyle", "proofState", "formsDesign",
        "attachedTemplate", "linkStyles", "stylePaneFormatFilter", "stylePaneSortMethod", "documentType", "mailMerge", "revisionView", "trackRevisions", "doNotTrackMoves",
        "doNotTrackFormatting", "documentProtection", "autoFormatOverride", "styleLockTheme", "styleLockQFSet", "defaultTabStop", "autoHyphenation", "consecutiveHyphenLimit",
        "hyphenationZone", "doNotHyphenateCaps", "showEnvelope", "summaryLength", "clickAndTypeStyle", "defaultTableStyle", "evenAndOddHeaders",
    ];
    const OURS: [&str; 4] = ["displayBackgroundShape", "embedTrueTypeFonts", "defaultTabStop", "evenAndOddHeaders"];
    let part = get(original, "word/_rels/document.xml.rels")
        .and_then(|b| rel_entries(b).into_iter().find(|r| r.kind.ends_with("/settings")))
        .and_then(|r| resolve("word", &r.target))
        .unwrap_or_else(|| PART.into());
    let (Some(mut root), Some(new)) = (get(original, &part).and_then(|b| parse_lenient(b).ok()), get(saved, PART).and_then(|b| parse_lenient(b).ok())) else { return };
    if root.name != "w:settings" || !root.children.iter().all(|c| c.name.contains(':')) {
        return;
    }
    let at = |n: &Node| ORDER.iter().position(|o| n.name.strip_prefix("w:") == Some(o));
    root.retain_children(|c| !OURS.iter().any(|o| c.name.strip_prefix("w:") == Some(o)));
    for n in new.children.iter().filter(|c| OURS.iter().any(|o| c.name.strip_prefix("w:") == Some(o))) {
        let k = root.children.iter().position(|c| at(c).is_none_or(|p| Some(p) > at(n))).unwrap_or(root.children.len());
        root.insert(k, n.clone());
    }
    // The lines above notes have the numbers of the new parts.
    for (list, notes) in [("w:footnotePr", "footnote"), ("w:endnotePr", "endnote")] {
        let there = has(saved, &format!("word/{notes}s.xml"));
        if let Some(n) = root.child_mut(list) {
            n.retain_children(|c| c.name != format!("w:{notes}"));
            if there {
                for id in ["-1", "0"] {
                    n.add(Node::new(&format!("w:{notes}"), &[("w:id", id)]));
                }
            }
        }
    }
    // The files that settings name: the template and the list of a mail merge.
    let name = part.rsplit('/').next().unwrap_or("settings.xml");
    let links = get(original, &format!("word/_rels/{name}.rels")).map(|b| rel_entries(b)).unwrap_or_default();
    fn known(n: &mut Node, ids: &[&str]) {
        n.retain_children(|c| c.attrs.iter().all(|(k, v)| k != "r:id" || ids.contains(&v.as_str())));
        n.children.iter_mut().for_each(|c| known(c, ids));
    }
    known(&mut root, &links.iter().map(|l| l.id.as_str()).collect::<Vec<_>>());
    if let Some(b) = get(original, &format!("word/_rels/{name}.rels")).cloned().filter(|_| !links.is_empty()) {
        for l in &links {
            if let Some(p) = resolve("word", &l.target).filter(|p| get(original, p).is_some()) {
                copy_tree(original, saved, &p, "");
            }
        }
        set(saved, "word/_rels/settings.xml.rels", b);
    }
    let mut x = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n");
    root.to_mixed_xml(&mut x);
    set(saved, PART, x.into_bytes());
}

/// The lists behind the marks of cells: pictures in cells and other richer values.
fn values(original: &Entries, saved: &mut Entries, links: &[crate::save_loss::Rel]) {
    const LISTS: &str = "xl/metadata.xml";
    let sheet = |n: &str| lower(n).starts_with("xl/worksheets/sheet") && n.ends_with(".xml");
    let marked: Vec<usize> = saved.iter().enumerate().filter(|(_, (n, b))| sheet(n) && b.windows(5).any(|w| w == b" vm=\"")).map(|(i, _)| i).collect();
    if marked.is_empty() {
        return;
    }
    let root = links
        .iter()
        .find(|r| r.kind.ends_with("/sheetMetadata"))
        .and_then(|r| resolve("xl", &r.target))
        .and_then(|p| parse_lenient(get(original, &p)?).ok())
        .filter(|m| m.children.iter().any(|c| c.name == "valueMetadata"));
    let Some(mut root) = root else {
        for i in marked {
            let t = text(&saved[i].1).into_owned();
            let mut out = String::with_capacity(t.len());
            let mut parts = t.split(" vm=\"");
            out += parts.next().unwrap_or("");
            parts.for_each(|p| out += p.split_once('"').map_or("", |p| p.1));
            saved[i].1 = out.into_bytes();
        }
        return;
    };
    // The new file can have formulas that spill: they need their own mark in the same lists.
    if let Some(own) = get(saved, LISTS).and_then(|b| parse_lenient(b).ok()) {
        let at = spill(&mut root, &own);
        if at != 1 {
            for (n, b) in saved.iter_mut().filter(|(n, _)| sheet(n)) {
                let _ = n;
                *b = text(b).replace(" cm=\"1\"", &format!(" cm=\"{at}\"")).into_bytes();
            }
        }
    }
    let mut x = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n");
    root.to_mixed_xml(&mut x);
    set(saved, LISTS, x.into_bytes());
    add_override(saved, LISTS, &format!("{REL}spreadsheetml.sheetMetadata+xml"));
    add_rel(saved, "xl/_rels/workbook.xml.rels", &format!("{REL_NS}/sheetMetadata"), "metadata.xml");
    for r in links {
        let Some(part) = resolve("xl", &r.target).filter(|p| lower(p).starts_with("xl/richdata/") && !has(saved, p)) else { continue };
        if copy_tree(original, saved, &part, "") {
            add_rel(saved, "xl/_rels/workbook.xml.rels", &r.kind, &from("xl", &part));
        }
    }
}

/// The number of the mark of formulas that spill, which is made when the lists do not have it.
fn spill(lists: &mut Node, own: &Node) -> usize {
    let types = |l: &Node| l.child("metadataTypes").map(|t| t.children.iter().filter_map(|c| c.attr("name").map(str::to_string)).collect::<Vec<_>>()).unwrap_or_default();
    let names = types(lists);
    let kind = names.iter().position(|n| n == "XLDAPR").map_or(names.len() + 1, |i| i + 1);
    let number = kind.to_string();
    if kind <= names.len() {
        let found = lists.child("cellMetadata").and_then(|m| m.children.iter().position(|b| b.children.iter().any(|r| r.attr("t") == Some(&number) && r.attr("v") == Some("0"))));
        if let Some(i) = found {
            return i + 1;
        }
    }
    let count = |n: &mut Node| {
        let k = n.children.len().to_string();
        n.set_attr("count", Some(&k));
    };
    if kind > names.len() {
        if let Some(t) = own.child("metadataTypes").and_then(|t| t.children.first()) {
            let list = lists.child_or_insert(0, "metadataTypes");
            list.add(t.clone());
            count(list);
        }
        if let Some(f) = own.child("futureMetadata") {
            lists.attrs.extend(own.attrs.iter().filter(|a| a.0.starts_with("xmlns:")).filter(|a| lists.attrs.iter().all(|b| b.0 != a.0)).cloned().collect::<Vec<_>>());
            lists.insert(1, f.clone());
        }
    }
    let at = lists.children.iter().position(|c| matches!(c.name.as_str(), "cellMetadata" | "valueMetadata" | "extLst")).unwrap_or(lists.children.len());
    let cells = lists.child_or_insert(at, "cellMetadata");
    let mut block = Node::new("bk", &[]);
    block.add(Node::new("rc", &[("t", &number), ("v", "0")]));
    cells.add(block);
    count(cells);
    cells.children.len()
}

/// The names that a program gives to parts of an OpenDocument file (.rdf files) and what they point to.
pub(crate) fn keep_odf(original: &Entries, saved: &mut Entries) -> bool {
    let Some(list) = get(saved, "META-INF/manifest.xml").map(|b| text(b).into_owned()) else { return false };
    // manifest.rdf says only which parts there are; without another file of the kind it has nothing to say.
    if !original.iter().any(|(n, _)| lower(n).ends_with(".rdf") && lower(n) != "manifest.rdf") {
        return false;
    }
    let mut add = String::new();
    for (n, b) in original.iter().filter(|(n, _)| lower(n).ends_with(".rdf")) {
        if !has(saved, n) {
            saved.push((n.clone(), b.clone()));
            add += &format!("<manifest:file-entry manifest:full-path=\"{}\" manifest:media-type=\"application/rdf+xml\"/>", esc(n));
        }
    }
    set(saved, "META-INF/manifest.xml", crate::save_loss::insert_before_close(&list, "</manifest:manifest>", &add).into_bytes());
    !add.is_empty()
}
