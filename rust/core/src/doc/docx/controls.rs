//! Content controls (`w:sdt`): text that a form, a date picker, a list or a document property fills.
//!
//! [`settle`] runs on the main part and on headers before the reader. It puts each cell that stands in a control back into its
//! row (with the control around the text of the cell), and shows the value of the property or of the custom XML data that
//! a control is bound to, as Word does at open: the text that the file holds for it can be old.
//!
//! The reader keeps each control as a [`Control`] on its runs or paragraphs, and [`Open`] writes them back. A control
//! whose text was changed loses the link to its data, because Word would put the old value over the new text.

use super::{Control, Doc, Para};
use crate::xml::{self, Node};
use std::collections::HashMap;
use crate::doc::Run;
use std::sync::Arc;

type Parts = HashMap<String, Vec<u8>>;

/// The data that controls are bound to: (store id, root element).
pub(super) struct Data(Vec<(String, Node)>);

const CORE: &str = "{6C3C8BC8-F283-45AE-878A-BAB7291924A1}";
const APP: &str = "{6668398D-A668-4E3E-A5EB-62B293D839F1}";

impl Data {
    /// Nothing when no control of the document is bound (most files).
    pub(super) fn of(z: &Parts) -> Data {
        let bound = |n: &str, b: &[u8]| n.starts_with("word/") && n.ends_with(".xml") && b.windows(12).any(|w| w == b":dataBinding");
        if !z.iter().any(|(n, b)| bound(n, b)) {
            return Data(Vec::new());
        }
        let read = |n: &str| xml::parse(z.get(n)?).ok();
        let mut out = Vec::new();
        for (id, part) in [(CORE, "docProps/core.xml"), (APP, "docProps/app.xml")] {
            out.extend(read(part).map(|n| (id.to_string(), n)));
        }
        let mut items: Vec<&String> = z.keys().filter(|n| n.starts_with("customXml/item") && !n.starts_with("customXml/itemProps") && n.ends_with(".xml")).collect();
        items.sort();
        for item in items {
            let Some(root) = read(item) else { continue };
            let file = item.trim_start_matches("customXml/");
            // The properties of the item give its id: by the relationship, else by the number in the name.
            let props = read(&format!("customXml/_rels/{file}.rels"))
                .and_then(|r| r.all_local("Relationship").iter().find_map(|x| x.attr("Target").map(|t| format!("customXml/{}", t.rsplit('/').next().unwrap_or(t)))))
                .unwrap_or_else(|| format!("customXml/{}", file.replace("item", "itemProps")));
            let id = read(&props).and_then(|p| p.attr_local("itemID").map(str::to_uppercase)).unwrap_or_default();
            out.push((id, root));
        }
        Data(out)
    }

    /// The value at a path such as `/ns0:coreProperties[1]/ns1:title[1]` or `/a/b/@c`.
    fn value(&self, store: Option<&str>, path: &str) -> Option<String> {
        let store = store.map(str::to_uppercase).filter(|s| !s.is_empty());
        let known = store.as_ref().is_some_and(|s| self.0.iter().any(|d| d.0 == *s));
        self.0.iter().filter(|d| !known || Some(&d.0) == store.as_ref()).find_map(|d| at_path(&d.1, path))
    }
}

fn local(n: &str) -> &str {
    n.rsplit(':').next().unwrap_or(n)
}

fn at_path(root: &Node, path: &str) -> Option<String> {
    let mut at: Option<&Node> = None;
    for step in path.trim().split('/').filter(|s| !s.is_empty()) {
        if let Some(a) = step.strip_prefix('@') {
            return at?.attr_local(local(a)).map(str::to_string);
        }
        if step == "text()" {
            break;
        }
        let (name, rest) = step.split_once('[').unwrap_or((step, "1]"));
        let k = rest.trim_end_matches(']').trim().parse::<usize>().ok()?;
        let name = local(name);
        let fits = |n: &&Node| name == "*" || local(&n.name) == name;
        at = Some(match at {
            None => Some(root).filter(fits)?,
            Some(n) => n.children.iter().filter(fits).nth(k.checked_sub(1)?)?,
        });
    }
    fn text(n: &Node, out: &mut String, depth: usize) {
        for i in &n.order {
            match i {
                xml::Item::Text(t) => out.push_str(t),
                xml::Item::Child(c) if depth < 100 => text(&n.children[*c], out, depth + 1),
                _ => {}
            }
        }
    }
    let mut s = String::new();
    text(at?, &mut s, 0);
    Some(s)
}

/// Cells and rows out of their controls, and the values of bound controls.
pub(super) fn settle(n: &mut Node, data: &Data, depth: usize) {
    if depth > xml::MAX_DEPTH + 2 {
        return;
    }
    for c in &mut n.children {
        settle(c, data, depth + 1);
    }
    match n.name.as_str() {
        "w:tbl" | "w:tr" if n.children.iter().any(|c| matches!(c.name.as_str(), "w:sdt" | "w:customXml")) => {
            let mut flat = Vec::new();
            for c in std::mem::take(&mut n.children) {
                unwrap(c, &mut flat, 0);
            }
            n.order.clear();
            flat.into_iter().for_each(|c| n.add(c));
        }
        "w:sdt" if !data.0.is_empty() => fill(n, data),
        _ => {}
    }
}

/// What a control or a custom XML element in a table holds. A control around one cell goes around the text of the cell.
fn unwrap(mut n: Node, out: &mut Vec<Node>, depth: usize) {
    let inside: Vec<Node> = match n.name.as_str() {
        "w:sdt" => n.children.iter_mut().filter(|c| c.name == "w:sdtContent").flat_map(|c| std::mem::take(&mut c.children)).collect(),
        "w:customXml" => std::mem::take(&mut n.children).into_iter().filter(|c| c.name != "w:customXmlPr").collect(),
        _ => return out.push(n),
    };
    let from = out.len();
    for c in inside {
        if depth < 50 {
            unwrap(c, out, depth + 1);
        }
    }
    if n.name != "w:sdt" || out.len() != from + 1 || out[from].name != "w:tc" {
        return;
    }
    let cell = &mut out[from];
    let mut content = Node::new("w:sdtContent", &[]);
    let mut kept = Vec::new();
    for c in std::mem::take(&mut cell.children) {
        if c.name == "w:tcPr" { kept.push(c) } else { content.add(c) }
    }
    cell.order.clear();
    kept.into_iter().for_each(|c| cell.add(c));
    n.retain_children(|c| c.name != "w:sdtContent");
    n.add(content);
    cell.add(n);
}

/// Shows the value that the control is bound to.
fn fill(sdt: &mut Node, data: &Data) {
    let Some(pr) = sdt.child("w:sdtPr") else { return };
    let Some(b) = pr.child("w:dataBinding").or_else(|| pr.child("w15:dataBinding")) else { return };
    let get = |k: &str| b.attr_local(k);
    let Some(value) = get("xpath").and_then(|x| data.value(get("storeItemID"), x)).filter(|v| !v.trim().is_empty()) else { return };
    let value = if let Some(d) = pr.child("w:date") {
        let val = |k: &str| d.child(k).and_then(|n| n.attr("w:val"));
        date(&value, val("w:dateFormat").unwrap_or("yyyy-MM-dd"), val("w:lid").unwrap_or("en-US")).unwrap_or(value)
    } else if let Some(list) = pr.child("w:dropDownList").or_else(|| pr.child("w:comboBox")) {
        let item = list.kids("w:listItem").find(|i| i.attr("w:value") == Some(value.as_str()));
        item.and_then(|i| i.attr("w:displayText")).map(str::to_string).unwrap_or(value)
    } else if pr.child("w:text").is_some() {
        value
    } else {
        // Pictures, check boxes, and controls with formatted text: the file has what they show.
        return;
    };
    let shown: String = sdt.children.iter().filter(|c| c.name == "w:sdtContent").flat_map(|c| c.all("w:t")).map(|t| t.text.as_str()).collect();
    if shown == value {
        return;
    }
    let look = pr.child("w:rPr").cloned();
    let was_hint = pr.child("w:showingPlcHdr").is_some();
    if let Some(pr) = sdt.child_mut("w:sdtPr") {
        pr.retain_children(|c| c.name != "w:showingPlcHdr");
    }
    let Some(content) = sdt.child_mut("w:sdtContent") else { return };
    let mut left = Some(value);
    put(content, &mut left, was_hint, 0);
    let Some(value) = left else { return };
    // No text in the control yet.
    let mut t = Node::new("w:t", &[("xml:space", "preserve")]);
    t.order.push(xml::Item::Text(value.clone()));
    t.text = value;
    let mut r = Node::new("w:r", &[]);
    look.into_iter().for_each(|l| r.add(l));
    r.add(t);
    match content.child_mut("w:p") {
        Some(p) => p.add(r),
        None => content.add(r),
    }
}

/// The value goes into the first text; the others become empty. The grey look of a hint goes with the hint.
fn put(n: &mut Node, value: &mut Option<String>, was_hint: bool, depth: usize) {
    if n.name == "w:t" {
        let t = value.take().unwrap_or_default();
        n.order = vec![xml::Item::Text(t.clone())];
        n.text = t;
        return;
    }
    if was_hint && n.name == "w:rPr" {
        n.retain_children(|c| c.name != "w:rStyle");
    }
    if depth < 200 {
        n.children.iter_mut().for_each(|c| put(c, value, was_hint, depth + 1));
    }
}

/// A date of the data ("2024-03-15" or with a time) in the format of a Word date picker ("dddd, d MMMM yyyy").
fn date(value: &str, format: &str, lang: &str) -> Option<String> {
    let v = value.trim();
    let num = |a: usize, b: usize| v.get(a..b)?.parse::<u32>().ok();
    let (y, m, d) = (num(0, 4)?, num(5, 7)?, num(8, 10)?);
    if v.as_bytes().get(4) != Some(&b'-') || !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    let (h, min, s) = (num(11, 13).unwrap_or(0), num(14, 16).unwrap_or(0), num(17, 19).unwrap_or(0));
    let (l, c) = lang.split_once('-').unwrap_or((lang, ""));
    let names = crate::locale_names::names(crate::locale_names::lcid(l, c));
    // Zeller's rule, from Sunday.
    let (zy, zm) = if m < 3 { (y - 1, m + 12) } else { (y, m) };
    let day = ((d + 13 * (zm + 1) / 5 + zy + zy / 4 - zy / 100 + zy / 400 + 6) % 7) as usize;
    let mut out = String::new();
    let cs: Vec<char> = format.chars().collect();
    // "d" or "dd" is the day of the month; longer runs are names of the day.
    let with_day = cs.chunk_by(|a, b| a == b).any(|r| r[0] == 'd' && r.len() < 3);
    let mut i = 0;
    while i < cs.len() {
        let c = cs[i];
        if c == '\'' {
            i += 1;
            while i < cs.len() && cs[i] != '\'' {
                out.push(cs[i]);
                i += 1;
            }
            i += 1;
            continue;
        }
        let n = cs[i..].iter().take_while(|x| **x == c).count();
        let mut two = |v: u32| if n > 1 { out.push_str(&format!("{v:02}")) } else { out.push_str(&v.to_string()) };
        match c {
            'd' if n > 3 => out.push_str(names.days[day]),
            'd' if n == 3 => out.push_str(names.days_short[day]),
            'd' => two(d),
            'M' if n > 3 => out.push_str(names.month(m as usize - 1, with_day)),
            'M' if n == 3 => out.push_str(names.months_short[m as usize - 1]),
            'M' => two(m),
            'y' if n > 2 => out.push_str(&y.to_string()),
            'y' => two(y % 100),
            'H' => two(h),
            'h' => two((h + 11) % 12 + 1),
            'm' => two(min),
            's' => two(s),
            'a' | 'A' if cs[i..].iter().take(5).collect::<String>().eq_ignore_ascii_case("am/pm") => {
                out.push_str(if h < 12 { "AM" } else { "PM" });
                i += 5;
                continue;
            }
            _ => out.extend(std::iter::repeat_n(c, n)),
        }
        i += n;
    }
    Some(out)
}

// ----------------------------------------------------------------------------------------------------- the model

/// The control of a `w:sdt` element, inside `parent`.
pub(super) fn control_of(sdt: &Node, parent: Option<Arc<Control>>) -> Option<Arc<Control>> {
    const KNOWN: [&str; 3] = ["w", "w14", "w15"];
    fn clean(n: &mut Node, depth: usize) {
        let ok = |k: &str| k.split_once(':').is_none_or(|(p, _)| KNOWN.contains(&p));
        n.attrs.retain(|(k, _)| ok(k));
        n.retain_children(|c| ok(&c.name));
        if depth < 50 {
            n.children.iter_mut().for_each(|c| clean(c, depth + 1));
        }
    }
    let mut xml = String::new();
    for name in ["w:sdtPr", "w:sdtEndPr"] {
        if let Some(mut n) = sdt.child(name).cloned() {
            clean(&mut n, 0);
            n.to_xml(&mut xml);
        }
    }
    Some(Arc::new(Control { xml, text: String::new(), parent }))
}

type Key = *const Control;

/// The text inside each control of the document as it is now.
fn texts(paras: &[Para], outer: &[Key], out: &mut HashMap<Key, String>) {
    let chain = |c: &Option<Arc<Control>>| -> Vec<Key> { std::iter::successors(c.as_ref(), |c| c.parent.as_ref()).map(Arc::as_ptr).collect() };
    for p in paras {
        let mut block = chain(&p.control);
        block.extend(outer);
        for r in &p.runs {
            for k in chain(&r.control).iter().chain(&block) {
                out.entry(*k).or_default().push_str(&r.text);
            }
        }
        for k in &block {
            let t = out.entry(*k).or_default();
            if let Some(b) = &p.text_box {
                t.push_str(&b.text);
            }
            if let Some(b) = &p.table {
                b.rows.iter().flatten().for_each(|c| t.push_str(c));
            }
            t.push('\n');
        }
        if let Some(t) = &p.table {
            for ((r, c), ps) in &t.rich {
                if t.rich_at(*r as usize, *c as usize).is_some() {
                    texts(ps, &[], out);
                }
            }
        }
    }
}

fn any(paras: &[Para]) -> bool {
    paras.iter().any(|p| p.control.is_some() || p.runs.iter().any(|r| r.control.is_some()) || p.table.as_ref().is_some_and(|t| t.rich.iter().any(|(_, ps)| any(ps))))
}

/// Notes in each control the text that the file has in it, to see at a save whether it changed.
pub(super) fn seal(paras: &mut [Para]) {
    if !any(paras) {
        return;
    }
    let mut now = HashMap::new();
    texts(paras, &[], &mut now);
    type Done = HashMap<Key, Arc<Control>>;
    fn made(c: &Arc<Control>, now: &HashMap<Key, String>, done: &mut Done) -> Arc<Control> {
        let k = Arc::as_ptr(c);
        if let Some(d) = done.get(&k) {
            return d.clone();
        }
        let parent = c.parent.as_ref().map(|p| made(p, now, done));
        let new = Arc::new(Control { xml: c.xml.clone(), text: now.get(&k).cloned().unwrap_or_default(), parent });
        done.insert(k, new.clone());
        new
    }
    fn all(paras: &mut [Para], now: &HashMap<Key, String>, done: &mut Done) {
        for p in paras {
            for c in std::iter::once(&mut p.control).chain(p.runs.iter_mut().map(|r| &mut r.control)).flatten() {
                *c = made(c, now, done);
            }
            if let Some(t) = &mut p.table {
                t.rich.iter_mut().for_each(|(_, ps)| all(ps, now, done));
            }
        }
    }
    // The old controls stay alive until the end, so that no new one gets the address of an old one.
    let old: Vec<Para> = paras.to_vec();
    all(paras, &now, &mut HashMap::new());
    drop(old);
}

/// The controls that the writer is in, for one level (the body, a cell, or the runs of a paragraph).
#[derive(Default)]
pub(super) struct Open {
    stack: Vec<Arc<Control>>,
}

/// What a save needs all over the document: the text in each control now, and the date and the count of recorded changes.
#[derive(Default)]
pub(super) struct Now {
    texts: HashMap<Key, String>,
    pub(super) date: String,
    pub(super) changes: std::cell::Cell<usize>,
    /// The outside links: each gets a relationship (rIdLink1...). "#name" links point at a bookmark.
    pub(super) links: Vec<String>,
    /// The objects of the file that go back into it.
    pub(super) keeper: super::objects::Keeper,
    /// The fields and bookmarks at the runs, by their address, and the names of these bookmarks.
    pub(super) around: (HashMap<usize, super::codes::Around>, std::collections::HashSet<String>),
    /// What the file says of each footnote and of each endnote.
    pub(super) notes: (Notes, Notes),
}

type Notes = Vec<Option<Arc<crate::doc::notes_kept::NoteBody>>>;

impl Now {
    /// For a header or footer, which has no controls and links of its own.
    pub(super) fn with(keeper: super::objects::Keeper, paras: &[Para]) -> Now {
        Now { keeper, around: super::codes::around(paras, &[], &[]), ..Default::default() }
    }

    pub(super) fn of(doc: &Doc) -> Now {
        let mut now = HashMap::new();
        if any(&doc.paras) {
            texts(&doc.paras, &[], &mut now);
        }
        fn links(paras: &[Para], out: &mut Vec<String>) {
            for p in paras {
                for l in p.runs.iter().filter_map(|r| r.link.as_ref()).filter(|l| !l.starts_with('#')) {
                    if !out.contains(l) {
                        out.push(l.clone());
                    }
                }
                p.table.iter().flat_map(|t| &t.rich).for_each(|(_, ps)| links(ps, out));
            }
        }
        let mut l = Vec::new();
        links(&doc.paras, &mut l);
        let ids: Vec<(&str, u32)> = crate::doc::comments::numbers(doc).into_iter().map(|(i, n)| (doc.comments[i].key.as_str(), n)).filter(|c| !c.0.is_empty()).collect();
        Now { texts: now, date: super::now_iso(), changes: Default::default(), links: l, keeper: Default::default(), around: super::codes::around(&doc.paras, &doc.bookmarks, &ids), notes: crate::doc::notes_kept::of(doc) }
    }

    /// Whether the controls use names of Word 2010 and later, which the main part must declare then.
    pub(super) fn newer(&self, doc: &Doc) -> bool {
        fn go(paras: &[Para]) -> bool {
            let has = |c: &Option<Arc<Control>>| std::iter::successors(c.as_ref(), |c| c.parent.as_ref()).any(|c| c.xml.contains("w14:") || c.xml.contains("w15:"));
            paras.iter().any(|p| has(&p.control) || p.runs.iter().any(|r| has(&r.control)) || p.table.as_ref().is_some_and(|t| t.rich.iter().any(|(_, ps)| go(ps))))
        }
        !self.texts.is_empty() && go(&doc.paras)
    }

    /// The fields and bookmarks that begin and end at a run.
    pub(super) fn at(&self, r: &Run) -> Option<&super::codes::Around> {
        self.around.0.get(&(std::ptr::from_ref(r) as usize))
    }

    /// The properties of a control for the save.
    fn xml(&self, c: &Arc<Control>) -> String {
        let text = self.texts.get(&Arc::as_ptr(c)).map_or("", String::as_str);
        if text == c.text {
            return c.xml.clone();
        }
        // Changed here: the text is no hint any more, and the old value of the data must not come back over it.
        let wrapped = format!("<x xmlns:w=\"w\" xmlns:w14=\"w14\" xmlns:w15=\"w15\">{}</x>", c.xml);
        let Ok(mut n) = xml::parse(wrapped.as_bytes()) else { return c.xml.clone() };
        let mut out = String::new();
        for part in &mut n.children {
            part.retain_children(|k| !matches!(k.name.as_str(), "w:showingPlcHdr" | "w:dataBinding" | "w15:dataBinding"));
            if let Some(on) = part.child_mut("w14:checkbox").and_then(|b| b.child_mut("w14:checked")) {
                on.set_attr("w14:val", Some(if text.contains('☑') { "1" } else { "0" }));
            }
            // The day of a date picker belongs to the old text.
            if let Some(d) = part.child_mut("w:date") {
                d.set_attr("w:fullDate", None);
            }
            part.to_xml(&mut out);
        }
        out
    }
}

impl Open {
    /// Whether `next` needs other controls than the open ones.
    pub(super) fn changes(&self, next: &Option<Arc<Control>>) -> bool {
        match (self.stack.last(), next) {
            (None, None) => false,
            (Some(a), Some(b)) => !Arc::ptr_eq(a, b),
            _ => true,
        }
    }

    /// Closes and opens controls so that the next content is in `next`.
    pub(super) fn go(&mut self, next: &Option<Arc<Control>>, now: &Now, sb: &mut String) {
        if !self.changes(next) {
            return;
        }
        let mut want: Vec<Arc<Control>> = std::iter::successors(next.clone(), |c| c.parent.clone()).collect();
        want.reverse();
        let same = self.stack.iter().zip(&want).take_while(|(a, b)| Arc::ptr_eq(a, b)).count();
        for _ in same..self.stack.len() {
            sb.push_str("</w:sdtContent></w:sdt>");
        }
        self.stack.truncate(same);
        for c in want.into_iter().skip(same) {
            sb.push_str(&format!("<w:sdt>{}<w:sdtContent>", now.xml(&c)));
            self.stack.push(c);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_in_the_format_of_the_picker() {
        let d = |f: &str, l: &str| date("2024-03-15T14:05:09", f, l).unwrap_or_default();
        assert_eq!(d("dddd, MMMM d, yyyy", "en-US"), "Friday, March 15, 2024");
        assert_eq!(d("M/d/yy", "en-US"), "3/15/24");
        assert_eq!(d("dd.MM.yyyy HH:mm", "de-DE"), "15.03.2024 14:05");
        assert_eq!(d("d MMMM yyyy", "ru-RU"), "15 марта 2024");
        assert_eq!(d("h:mm:ss am/pm 'on' d MMM", "en-US"), "2:05:09 PM on 15 Mar");
        assert_eq!(date("tomorrow", "d", "en-US"), None);
    }

    #[test]
    fn paths_find_elements_and_attributes() {
        let n = xml::parse(b"<a><b>1</b><p:b xmlns:p='x'>2<c>3</c></p:b><d e='4'/></a>").unwrap_or_default();
        assert_eq!(at_path(&n, "/ns0:a[1]/ns0:b[2]").as_deref(), Some("23"));
        assert_eq!(at_path(&n, "/a/d/@e").as_deref(), Some("4"));
        assert_eq!(at_path(&n, "/a/z"), None);
        assert_eq!(at_path(&n, "/other"), None);
    }
}
