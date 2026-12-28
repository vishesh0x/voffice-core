//! Redaction: pages become pictures, and of what they had only the text that no black box covers stays in the file.

pub use crate::pdf_kept_text::Gray;
use crate::pdf_kept_text::Layers;
use crate::pdf_text::Rect;
use crate::pdf::{deref, f2, flat_page, jpeg_info, load, named_destination, page_rect, rotation_of, save};
use lopdf::{dictionary, Dictionary, Document, Object, ObjectId, Stream};
use std::collections::{BTreeMap, BTreeSet};

/// A page to redact.
#[derive(Debug, Clone, Default)]
pub struct RedactedPage {
    /// Zero-based.
    pub index: usize,
    /// The page as displayed, with the black boxes in the picture.
    pub jpeg: Vec<u8>,
    /// The black boxes, 0..1 of the page as displayed.
    pub boxes: Vec<Rect>,
    /// The same picture in grey ([`Gray::of_rgba`], about 600 points wide). Empty: the page keeps no text.
    pub picture: Gray,
}

/// [`redact_pages`] with no text left on the pages.
pub fn replace_pages_with_jpegs(bytes: &[u8], pages: &[(usize, Vec<u8>)]) -> Result<Vec<u8>, String> {
    redact_pages(bytes, &pages.iter().map(|(index, jpeg)| RedactedPage { index: *index, jpeg: jpeg.clone(), ..Default::default() }).collect::<Vec<_>>())
}

/// Replaces whole pages by pictures of them (a redaction burns the black boxes into the raster, so nothing underneath survives). The
/// words that no box touches lie over the picture without being drawn, so they can still be selected, searched and read aloud
/// (see `pdf_kept_text`). The page keeps its object number, so a link to it still works.
///
/// Gone from the file: the old content, notes, links and form fields of these pages, and everything that only they used. Gone from the
/// whole document, because the words of a page can be there too: bookmarks, attached files, scripts, the document's title, author and
/// other information, page labels, layer names, article threads and the text for screen readers. The form fields of the other
/// pages become fixed text, and links between pages stay.
pub fn redact_pages(bytes: &[u8], pages: &[RedactedPage]) -> Result<Vec<u8>, String> {
    let mut doc = load(bytes)?;
    let ids: Vec<ObjectId> = doc.get_pages().values().copied().collect();
    if pages.is_empty() {
        return save(doc);
    }
    // What each new page needs, before its old objects go.
    let mut new = Vec::new();
    let mut layers = Layers::default();
    for RedactedPage { index, jpeg, boxes, picture } in pages {
        let id = *ids.get(*index).ok_or_else(|| format!("page {} does not exist", index + 1))?;
        let (w, h, comps) = jpeg_info(jpeg)?;
        let cs = match comps {
            1 => "DeviceGray",
            3 => "DeviceRGB",
            _ => return Err("only gray and RGB JPEGs are supported".into()),
        };
        let old = flat_page(&doc, id)?;
        let (_, _, bw, bh) = page_rect(&doc, &old);
        let turned = rotation_of(&doc, &old).rem_euclid(180) != 0;
        let parent = doc.get_dictionary(id).ok().and_then(|d| d.get(b"Parent").ok()).and_then(|o| o.as_reference().ok());
        let (pw, ph) = if turned { (bh, bw) } else { (bw, bh) };
        let text = if picture.px.is_empty() { String::new() } else { layers.text(&doc, id, boxes, picture, pw, ph) };
        new.push((id, jpeg, w, h, cs, (pw, ph), parent, text));
    }
    let gone: BTreeSet<ObjectId> = new.iter().map(|n| n.0).collect();
    let kept: Vec<ObjectId> = ids.iter().copied().filter(|id| !gone.contains(id)).collect();

    links_by_place(&mut doc, &ids);
    crate::pdf_forms::burn_in(&mut doc)?;
    scrub_hidden_text(&mut doc);
    let stop: BTreeSet<ObjectId> = ids.iter().copied().collect();
    let gone: Vec<ObjectId> = gone.into_iter().collect();
    let theirs = reach(&doc, &gone, &stop);
    trim_resources(&mut doc, &kept, &gone, &theirs);
    let still = reach(&doc, &kept, &stop);
    for id in theirs.difference(&still) {
        // The list of layers names these; their names are gone already.
        if !doc.get_dictionary(*id).is_ok_and(|d| d.get(b"Type").ok().and_then(|t| t.as_name().ok()) == Some(b"OCG")) {
            doc.objects.remove(id);
        }
    }

    for (id, jpeg, w, h, cs, (pw, ph), parent, text) in new {
        let mut image = Stream::new(
            dictionary! { "Type" => "XObject", "Subtype" => "Image", "Width" => w as i64, "Height" => h as i64, "ColorSpace" => cs, "BitsPerComponent" => 8, "Filter" => "DCTDecode" },
            jpeg.clone(),
        );
        image.allows_compression = false;
        let image_id = doc.add_object(image);
        let mut contents = Stream::new(Dictionary::new(), format!("q {} 0 0 {} 0 0 cm /Im0 Do Q\n{text}", f2(pw), f2(ph)).into_bytes());
        let mut resources = dictionary! { "XObject" => dictionary! { "Im0" => image_id } };
        if !text.is_empty() {
            let _ = contents.compress();
            resources.set("Font", dictionary! { "F0" => layers.font(&mut doc) });
        }
        let contents = doc.add_object(contents);
        let mut page = dictionary! {
            "Type" => "Page",
            "MediaBox" => vec![0.into(), 0.into(), Object::from(pw), Object::from(ph)],
            "Resources" => resources,
            "Contents" => contents,
        };
        if let Some(p) = parent {
            page.set("Parent", Object::Reference(p));
        }
        doc.objects.insert(id, Object::Dictionary(page));
    }
    layers.finish(&mut doc);
    save(doc)
}

/// The values of a dictionary, without the ways from a note to its page, its form and the note that it answers.
fn parts(d: &Dictionary) -> impl Iterator<Item = &Object> {
    let note = d.has(b"Rect");
    d.iter().filter(move |(k, _)| !(note && matches!(k.as_slice(), b"Parent" | b"P" | b"IRT"))).map(|(_, v)| v)
}

/// Every object that these pages use. Another page (`stop`) is not a part of a page.
fn reach(doc: &Document, pages: &[ObjectId], stop: &BTreeSet<ObjectId>) -> BTreeSet<ObjectId> {
    let pages: Vec<Dictionary> = pages.iter().filter_map(|id| flat_page(doc, *id).ok()).collect();
    let mut seen = BTreeSet::new();
    let mut todo: Vec<&Object> = pages.iter().flat_map(parts).collect();
    while let Some(o) = todo.pop() {
        match o {
            Object::Reference(id) if !stop.contains(id) && seen.insert(*id) => todo.extend(doc.objects.get(id)),
            Object::Array(a) => todo.extend(a),
            Object::Dictionary(d) => todo.extend(parts(d)),
            Object::Stream(s) => todo.extend(parts(&s.dict)),
            _ => {}
        }
    }
    seen
}

/// A dictionary inside an object: the object and the keys to it.
type Spot = (ObjectId, Vec<Vec<u8>>);

fn spot_of(d: &Dictionary, at: &Spot, key: &[u8]) -> Option<Spot> {
    Some(match d.get(key).ok()? {
        Object::Reference(id) => (*id, Vec::new()),
        _ => (at.0, at.1.iter().cloned().chain([key.to_vec()]).collect()),
    })
}

fn dict_at<'a>(doc: &'a Document, at: &Spot) -> Option<&'a Dictionary> {
    let mut d = doc.get_dictionary(at.0).ok()?;
    for k in &at.1 {
        d = d.get(k).ok()?.as_dict().ok()?;
    }
    Some(d)
}

fn dict_at_mut<'a>(doc: &'a mut Document, at: &Spot) -> Option<&'a mut Dictionary> {
    let mut d = doc.objects.get_mut(&at.0)?.as_dict_mut().ok()?;
    for k in &at.1 {
        d = d.get_mut(k).ok()?.as_dict_mut().ok()?;
    }
    Some(d)
}

/// The page or the part of the page tree that has the resources of a page.
fn resources_of(doc: &Document, page: ObjectId) -> Option<Spot> {
    let mut id = page;
    for _ in 0..32 {
        let d = doc.get_dictionary(id).ok()?;
        if let Some(s) = spot_of(d, &(id, Vec::new()), b"Resources") {
            return Some(s);
        }
        id = d.get(b"Parent").ok()?.as_reference().ok()?;
    }
    None
}

/// The names in the content of a page: `/Im0`, with `#20` read as a space. A picture inside the content can give a few names too many.
fn names_in(data: &[u8], out: &mut BTreeSet<Vec<u8>>) {
    let hex = |b: Option<&u8>| b.and_then(|b| (*b as char).to_digit(16)).map(|v| v as u8);
    let mut i = 0;
    while i < data.len() {
        i += 1;
        if data[i - 1] != b'/' {
            continue;
        }
        let mut name = Vec::new();
        while let Some(&b) = data.get(i).filter(|b| !b" \t\r\n\x0c\0/[]<>(){}%".contains(b)) {
            match (b, hex(data.get(i + 1)), hex(data.get(i + 2))) {
                (b'#', Some(a), Some(c)) => {
                    name.push(a * 16 + c);
                    i += 3;
                }
                _ => {
                    name.push(b);
                    i += 1;
                }
            }
        }
        out.insert(name);
    }
}

/// The names that the content of a page uses. None: a part of it cannot be read.
fn names_used(doc: &Document, page: ObjectId) -> Option<BTreeSet<Vec<u8>>> {
    let mut out = BTreeSet::new();
    let read = |o: &Object, out: &mut BTreeSet<Vec<u8>>| match deref(doc, o) {
        Object::Stream(s) if s.dict.has(b"Filter") => s.decompressed_content_with_limit(crate::pdf_text::MAX_CONTENT).map(|c| names_in(&c, out)).ok(),
        Object::Stream(s) => Some(names_in(&s.content, out)),
        _ => Some(()),
    };
    let d = flat_page(doc, page).ok()?;
    match d.get(b"Contents").map(|o| deref(doc, o)) {
        Ok(Object::Array(a)) => a.iter().try_for_each(|o| read(o, &mut out))?,
        Ok(o) => read(o, &mut out)?,
        Err(_) => {}
    }
    // A form, a pattern or a letter without resources of its own takes those of the page.
    let res = d.get(b"Resources").ok().map(|o| deref(doc, o)).and_then(|o| o.as_dict().ok());
    for key in [&b"XObject"[..], b"Pattern", b"Font"] {
        let Some(Object::Dictionary(list)) = res.and_then(|r| r.get(key).ok()).map(|o| deref(doc, o)) else { continue };
        for (_, o) in list {
            match deref(doc, o) {
                Object::Stream(s) if !s.dict.has(b"Resources") && s.dict.get(b"Subtype").ok().and_then(|t| t.as_name().ok()) != Some(b"Image") => read(o, &mut out)?,
                Object::Dictionary(f) if !f.has(b"Resources") => {
                    if let Ok(Object::Dictionary(letters)) = f.get(b"CharProcs").map(|o| deref(doc, o)) {
                        letters.iter().try_for_each(|(_, o)| read(o, &mut out))?;
                    }
                }
                _ => {}
            }
        }
    }
    Some(out)
}

/// Programs often give one list of pictures, forms and marked words to all pages. What only the replaced pages use goes out of the
/// lists of the other pages.
fn trim_resources(doc: &mut Document, kept: &[ObjectId], gone: &[ObjectId], theirs: &BTreeSet<ObjectId>) {
    const LISTS: [&[u8]; 7] = [b"XObject", b"Pattern", b"Properties", b"ExtGState", b"Font", b"Shading", b"ColorSpace"];
    let mut used: BTreeMap<Spot, Option<BTreeSet<Vec<u8>>>> = BTreeMap::new();
    let mut owners = BTreeSet::new();
    for page in kept {
        let Some(at) = resources_of(doc, *page) else { continue };
        let names = names_used(doc, *page);
        for list in LISTS {
            let Some(spot) = dict_at(doc, &at).and_then(|d| spot_of(d, &at, list)) else { continue };
            match (used.entry(spot).or_insert_with(|| Some(BTreeSet::new())), &names) {
                (Some(all), Some(names)) => all.extend(names.iter().cloned()),
                (all, _) => *all = None,
            }
        }
        owners.insert(at.0);
    }
    for (spot, names) in used {
        let (Some(names), Some(d)) = (names, dict_at_mut(doc, &spot)) else { continue };
        let drop: Vec<Vec<u8>> = d.iter().filter(|(k, v)| !names.contains(*k) && v.as_reference().map_or(true, |id| theirs.contains(&id))).map(|(k, _)| k.clone()).collect();
        for k in drop {
            d.remove(&k);
        }
    }
    // A list in the page tree that no other page takes.
    for page in gone {
        let mut id = *page;
        for _ in 0..32 {
            let Ok(d) = doc.get_dictionary(id) else { break };
            let up = d.get(b"Parent").ok().and_then(|o| o.as_reference().ok());
            if !owners.contains(&id) && !kept.iter().any(|k| resources_of(doc, *k).is_some_and(|s| Some(s) == spot_of(d, &(id, Vec::new()), b"Resources"))) {
                if let Some(Object::Dictionary(d)) = doc.objects.get_mut(&id) {
                    d.remove(b"Resources");
                }
            }
            let Some(up) = up else { break };
            id = up;
        }
    }
}

/// Links that name a place go to the page itself, because the list of names goes away. A link that leads to no page loses its target.
fn links_by_place(doc: &mut Document, pages: &[ObjectId]) {
    fn walk(o: &mut Object, f: &mut dyn FnMut(&mut Dictionary), depth: usize) {
        let d = match o {
            Object::Array(a) if depth < 64 => return a.iter_mut().for_each(|o| walk(o, f, depth + 1)),
            Object::Dictionary(d) => d,
            Object::Stream(s) => &mut s.dict,
            _ => return,
        };
        f(d);
        if depth < 64 {
            d.iter_mut().for_each(|(_, o)| walk(o, f, depth + 1));
        }
    }
    fn key_of(d: &Dictionary) -> Option<&'static [u8]> {
        let is = |k: &[u8], v: &[u8]| d.get(k).ok().and_then(|o| o.as_name().ok()) == Some(v);
        if is(b"S", b"GoTo") { Some(b"D") } else { (is(b"Subtype", b"Link") && d.has(b"Dest")).then_some(b"Dest") }
    }
    let catalog = doc.trailer.get(b"Root").and_then(|r| r.as_reference()).ok().and_then(|id| doc.get_dictionary(id).ok()).cloned().unwrap_or_default();
    let mut objects = std::mem::take(&mut doc.objects);
    let mut wanted = Vec::new();
    for o in objects.values_mut() {
        walk(o, &mut |d| wanted.extend(key_of(d).and_then(|k| d.get(k).ok()).cloned()), 0);
    }
    doc.objects = objects;
    let place = |target: &Object| -> Option<Object> {
        let mut o = deref(doc, target).clone();
        for _ in 0..4 {
            o = match &o {
                Object::String(s, _) | Object::Name(s) => named_destination(doc, &catalog, s)?,
                Object::Dictionary(d) => deref(doc, d.get(b"D").ok()?).clone(),
                _ => break,
            };
        }
        let first = o.as_array().ok()?.first()?.as_reference().ok()?;
        pages.contains(&first).then_some(o)
    };
    let found: Vec<(Object, Option<Object>)> = wanted.iter().map(|w| (w.clone(), place(w))).collect();
    let mut next = found.into_iter();
    // The same walk again meets the same links in the same order.
    for o in doc.objects.values_mut() {
        walk(
            o,
            &mut |d| {
                let Some(k) = key_of(d) else { return };
                d.remove(b"SD");
                if !d.has(k) {
                    return;
                }
                match next.next() {
                    Some((_, Some(p))) => d.set(k, p),
                    _ => {
                        d.remove(k);
                    }
                }
            },
            0,
        );
    }
}

/// Removes the places outside the page content where a redacted word can stay: the document information (title,
/// author, subject, keywords ...), XMP metadata of the document and of every object, private application data
/// (PieceInfo), and the structure tree, whose alternate and actual texts repeat the words of the old pages. Also
/// removed: bookmark titles (Outlines), embedded files and name trees (Names, Dests, EF), document and page actions
/// (OpenAction, AA) and scripts, which can name the old text, article threads, page labels, the names of layers, and the
/// trailer file identifier, which can link the redacted file back to the original.
fn scrub_hidden_text(doc: &mut Document) {
    doc.trailer.remove(b"Info");
    doc.trailer.remove(b"ID");
    if let Ok(root) = doc.trailer.get(b"Root").and_then(|r| r.as_reference()) {
        if let Ok(Object::Dictionary(cat)) = doc.get_object_mut(root) {
            for key in [
                &b"AcroForm"[..],
                b"NeedsRendering",
                b"StructTreeRoot",
                b"MarkInfo",
                b"Metadata",
                b"PieceInfo",
                b"Outlines",
                b"Names",
                b"Dests",
                b"Threads",
                b"PageLabels",
                b"SpiderInfo",
                b"DPartRoot",
                b"OpenAction",
                b"AA",
                b"Perms",
                b"Legal",
                b"Requirements",
                b"Collection",
            ] {
                cat.remove(key);
            }
        }
        layers_without_names(doc, root);
    }
    let mut layer = 0;
    for obj in doc.objects.values_mut() {
        let dict = match obj {
            Object::Dictionary(d) => d,
            Object::Stream(s) => &mut s.dict,
            _ => continue,
        };
        for key in [
            &b"Metadata"[..],
            b"PieceInfo",
            // Embedded-file streams and file-specification dictionaries, wherever they are referenced from.
            b"EF",
            b"AF",
            // Additional actions can hold JavaScript that names the redacted text.
            b"AA",
            // A page's place in the removed structure tree.
            b"StructParents",
            b"StructParent",
        ] {
            dict.remove(key);
        }
        let is = |k: &[u8], v: &[u8]| dict.get(k).ok().and_then(|o| o.as_name().ok()) == Some(v);
        if is(b"Type", b"Page") {
            // The places of an article on the page lead to the article's title.
            dict.remove(b"B");
            dict.remove(b"DPart");
        } else if is(b"Type", b"OCG") {
            layer += 1;
            dict.set("Name", Object::string_literal(format!("Layer {layer}")));
            dict.remove(b"Usage");
        } else if is(b"S", b"JavaScript") {
            dict.set("JS", Object::string_literal(""));
        } else if is(b"Subtype", b"Widget") {
            // A field that its form does not list: only its look stays.
            for k in [&b"Parent"[..], b"V", b"DV", b"T", b"TU", b"TM", b"Opt", b"A"] {
                dict.remove(k);
            }
        }
    }
}

/// Which layers show stays as it is. The words in the lists of layers go.
fn layers_without_names(doc: &mut Document, root: ObjectId) {
    let at = (root, Vec::new());
    let Some(top) = dict_at(doc, &at).and_then(|d| spot_of(d, &at, b"OCProperties")) else { return };
    let mut lists: Vec<Spot> = dict_at(doc, &top).and_then(|d| spot_of(d, &top, b"D")).into_iter().collect();
    if let Some(d) = dict_at_mut(doc, &top) {
        d.remove(b"Configs");
    }
    while let Some(spot) = lists.pop() {
        if let Some(d) = dict_at_mut(doc, &spot) {
            for k in [&b"Name"[..], b"Creator", b"Order", b"AS"] {
                d.remove(k);
            }
        }
    }
}
