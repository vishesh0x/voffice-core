//! A save over a Word file keeps each paragraph and table that nobody changed exactly as the file had it.
//!
//! The writer makes the whole document new from the model, and the model does not know all that Word can say. So both files
//! are read here: the one that was opened, and the one that the writer made. Where the same paragraphs come out of both, the
//! XML of the first file takes the place of the new one; only its numbers (of lists, notes, comments, bookmarks and linked
//! parts) become those of the new file.
//!
//! A paragraph is the same when the writer makes the same of it as of the paragraph of the file. The result is read and
//! written once more, too: what does not give the document of the writer again stays as the writer made it.

use super::read::{self, Mark};
use super::{Doc, Looks, PageSetup, Para};
use crate::save_loss::{copy_part, get, set, text, Entries};
use crate::platform_logic::zip_read;
use std::collections::{HashMap, HashSet};
use std::ops::Range;

const MAIN: &str = "word/document.xml";
const RELS: &str = "word/_rels/document.xml.rels";
/// Larger packages go without this: they would be read three times.
const MAX: usize = 64 * 1024 * 1024;
/// The same for the XML of the text alone.
const MAX_TEXT: usize = 24 * 1024 * 1024;

/// One tag: its name, and its attributes with the places of their values.
struct Tag<'a> {
    name: &'a str,
    at: usize,
    attrs: Vec<(&'a str, Range<usize>)>,
    end: usize,
    closes: bool,
    empty: bool,
}

/// The tags of a piece of XML.
struct Tags<'a> {
    x: &'a str,
    at: usize,
}

impl<'a> Iterator for Tags<'a> {
    type Item = Tag<'a>;

    fn next(&mut self) -> Option<Tag<'a>> {
        loop {
            let at = self.at + self.x[self.at..].find('<')?;
            let rest = &self.x[at..];
            let skip = |end: &str| rest.find(end).map(|p| at + p + end.len());
            if rest.starts_with("<!--") {
                self.at = skip("-->")?;
                continue;
            }
            if rest.starts_with("<![CDATA[") {
                self.at = skip("]]>")?;
                continue;
            }
            if rest.starts_with("<?") || rest.starts_with("<!") {
                self.at = skip(">")?;
                continue;
            }
            let b = self.x.as_bytes();
            let closes = b.get(at + 1) == Some(&b'/');
            let from = at + 1 + usize::from(closes);
            let mut p = from;
            while p < b.len() && !matches!(b[p], b' ' | b'\t' | b'\r' | b'\n' | b'/' | b'>') {
                p += 1;
            }
            let name = &self.x[from..p];
            let mut attrs = Vec::new();
            let mut empty = false;
            loop {
                while p < b.len() && matches!(b[p], b' ' | b'\t' | b'\r' | b'\n') {
                    p += 1;
                }
                match b.get(p)? {
                    b'>' => break,
                    b'/' => {
                        empty = true;
                        p += 1;
                    }
                    _ => {
                        let eq = p + self.x[p..].find('=')?;
                        let key = self.x[p..eq].trim();
                        let mut q = eq + 1;
                        while matches!(b.get(q)?, b' ' | b'\t' | b'\r' | b'\n') {
                            q += 1;
                        }
                        let quote = *b.get(q)?;
                        if !matches!(quote, b'"' | b'\'') {
                            return None;
                        }
                        let end = q + 1 + self.x[q + 1..].find(quote as char)?;
                        attrs.push((key, q + 1..end));
                        p = end + 1;
                    }
                }
            }
            self.at = p + 1;
            return Some(Tag { name, at, attrs, end: p + 1, closes, empty });
        }
    }
}

fn tags(x: &str) -> Tags<'_> {
    Tags { x, at: 0 }
}

/// The first tag of a document and the parts of its body.
struct Body<'a> {
    x: &'a str,
    /// The attributes of the first tag.
    root: Vec<(&'a str, &'a str)>,
    /// Where the first tag ends (its `>`).
    root_end: usize,
    parts: Vec<Range<usize>>,
}

impl<'a> Body<'a> {
    fn of(x: &'a str) -> Option<Body<'a>> {
        let mut depth = 0usize;
        let mut out = Body { x, root: Vec::new(), root_end: 0, parts: Vec::new() };
        let mut inside = false;
        let mut from = 0;
        for t in tags(x) {
            if t.closes {
                depth = depth.checked_sub(1)?;
                match depth {
                    0 => return Some(out),
                    1 => inside = false,
                    2 if inside => out.parts.push(from..t.end),
                    _ => {}
                }
                continue;
            }
            match depth {
                0 => {
                    if t.name != "w:document" {
                        return None;
                    }
                    out.root = t.attrs.iter().map(|(k, v)| (*k, &x[v.clone()])).collect();
                    out.root_end = t.end - 1;
                }
                1 => {
                    // A damaged file can have more than one body.
                    if t.name == "w:body" {
                        if !out.parts.is_empty() || t.empty {
                            return None;
                        }
                        inside = true;
                    }
                }
                2 if inside => {
                    from = t.at;
                    if t.empty {
                        out.parts.push(from..t.end);
                    }
                }
                _ => {}
            }
            depth += usize::from(!t.empty);
        }
        None
    }

    fn space(&self, prefix: &str) -> Option<&'a str> {
        self.root.iter().find(|(k, _)| k.strip_prefix("xmlns:") == Some(prefix)).map(|(_, v)| *v)
    }

    fn ignorable(&self) -> Vec<&'a str> {
        self.root.iter().find(|(k, _)| *k == "mc:Ignorable").map(|(_, v)| v.split_whitespace().collect()).unwrap_or_default()
    }
}

/// A file as it is needed here.
struct Side<'a> {
    body: Body<'a>,
    doc: Doc,
    marks: Vec<Mark>,
}

impl<'a> Side<'a> {
    fn of(package: &[u8], main: &'a str) -> Option<Side<'a>> {
        let body = Body::of(main)?;
        let mut marks = Vec::new();
        let doc = read::read_with(package, false, true, true, &mut marks).ok()?;
        (marks.len() == body.parts.len() && !doc.damaged).then_some(Side { body, doc, marks })
    }

    /// For each number of paragraphs, the part of the body that ends there, when nothing of it goes into the next one.
    fn closed(&self) -> HashMap<usize, usize> {
        let mut out = HashMap::from([(0, 0)]);
        for (i, m) in self.marks.iter().enumerate().filter(|(_, m)| !m.open) {
            out.entry(m.end).or_insert(i + 1);
        }
        // An empty paragraph with a page break is no paragraph here, and the break goes into the next one.
        // (The large first letters of a paragraph are a part before it with the same end, and that end is closed.)
        self.marks.iter().enumerate().filter(|(i, m)| m.open && self.marks.get(i + 1).is_none_or(|n| n.open || n.end != m.end)).for_each(|(_, m)| {
            out.remove(&m.end);
        });
        out
    }

    /// The parts of the body that hold the paragraphs of a range with closed ends.
    fn parts(&self, closed: &HashMap<usize, usize>, r: &Range<usize>) -> Option<Range<usize>> {
        let end = *closed.get(&r.end)?;
        let from = self.marks[..end].iter().rposition(|m| m.end <= r.start).map_or(0, |i| i + 1);
        (from < end).then_some(from..end)
    }

    fn xml(&self, parts: &Range<usize>) -> &'a str {
        &self.body.x[self.body.parts[parts.start].start..self.body.parts[parts.end - 1].end]
    }

    fn range(&self, parts: &Range<usize>) -> Range<usize> {
        self.body.parts[parts.start].start..self.body.parts[parts.end - 1].end
    }
}

/// For each paragraph of `new`, the paragraph of `old` that it is, in order.
fn pairs(old: &[Para], new: &[Para]) -> Vec<Option<usize>> {
    let mut out = vec![None; new.len()];
    let mut p = 0;
    while p < old.len().min(new.len()) && old[p] == new[p] {
        out[p] = Some(p);
        p += 1;
    }
    let mut s = 0;
    while s < old.len().min(new.len()) - p && old[old.len() - 1 - s] == new[new.len() - 1 - s] {
        out[new.len() - 1 - s] = Some(old.len() - 1 - s);
        s += 1;
    }
    // Between them: the next paragraph with the same text that is the same in all.
    let end = old.len() - s;
    let mut by_text: HashMap<String, Vec<usize>> = HashMap::new();
    for (i, o) in old[..end].iter().enumerate().skip(p).rev() {
        by_text.entry(o.text()).or_default().push(i);
    }
    let mut from = p;
    for (k, n) in new.iter().enumerate().take(new.len() - s).skip(p) {
        let Some(l) = by_text.get_mut(&n.text()) else { continue };
        while l.last().is_some_and(|i| *i < from) {
            l.pop();
        }
        if let Some(i) = l.iter().rev().take(20).copied().find(|i| old[*i] == *n) {
            // Far away it is another one: the paragraphs between would have no partner.
            if i - from <= 200 || new.len() - k < 50 {
                out[k] = Some(i);
                from = i + 1;
            }
        }
    }
    out
}

/// What a value in the XML refers to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Kind {
    List,
    Comment,
    Footnote,
    Endnote,
    Bookmark,
    Other,
}

/// The values of a piece of XML that are only right in their own file.
#[derive(Default)]
struct Refs<'a> {
    numbers: Vec<(Kind, &'a str, Range<usize>, Option<&'a str>)>,
    rels: Vec<(&'a str, Range<usize>)>,
    styles: Vec<&'a str>,
    prefixes: HashSet<&'a str>,
}

impl<'a> Refs<'a> {
    fn of(x: &'a str) -> Refs<'a> {
        Refs::without(x, &(0..0))
    }

    /// The same without what is in a part of it.
    fn without(x: &'a str, part: &Range<usize>) -> Refs<'a> {
        let mut out = Refs::default();
        let mut own: HashSet<&str> = HashSet::new();
        for t in tags(x).filter(|t| !part.contains(&t.at)) {
            out.prefixes.extend(t.name.split_once(':').map(|p| p.0));
            if t.closes {
                continue;
            }
            let kind = match t.name {
                "w:numId" => Some((Kind::List, "w:val")),
                "w:commentRangeStart" | "w:commentRangeEnd" | "w:commentReference" => Some((Kind::Comment, "w:id")),
                "w:footnoteReference" => Some((Kind::Footnote, "w:id")),
                "w:endnoteReference" => Some((Kind::Endnote, "w:id")),
                "w:bookmarkStart" | "w:bookmarkEnd" => Some((Kind::Bookmark, "w:id")),
                n if n.starts_with("w:perm") || n.ends_with("RangeStart") || n.ends_with("RangeEnd") => Some((Kind::Other, "w:id")),
                _ => None,
            };
            let mut name = None;
            for (k, v) in &t.attrs {
                if let Some(p) = k.strip_prefix("xmlns:") {
                    own.insert(p);
                    continue;
                }
                if let Some((p, _)) = k.split_once(':') {
                    out.prefixes.insert(p);
                    if p == "r" || *k == "o:relid" {
                        out.rels.push((&x[v.clone()], v.clone()));
                    }
                }
                if *k == "w:val" && matches!(t.name, "w:pStyle" | "w:rStyle" | "w:tblStyle") {
                    out.styles.push(&x[v.clone()]);
                }
                if *k == "w:name" {
                    name = Some(&x[v.clone()]);
                }
            }
            if let Some((kind, key)) = kind {
                if let Some((_, v)) = t.attrs.iter().find(|a| a.0 == key) {
                    out.numbers.push((kind, t.name, v.clone(), name));
                }
            }
        }
        for p in own.into_iter().chain(["xml"]) {
            out.prefixes.remove(p);
        }
        out
    }
}

/// A relationship: its type, its target, and whether that is outside the file.
type Rel = (String, String, bool);

fn rels_of(e: &Entries) -> HashMap<String, Rel> {
    let Some(b) = get(e, RELS) else { return HashMap::new() };
    let Ok(n) = crate::xml::parse_lenient(b) else { return HashMap::new() };
    n.all_local("Relationship")
        .iter()
        .filter_map(|r| Some((r.attr("Id")?.to_string(), (r.attr("Type")?.to_string(), r.attr("Target")?.to_string(), r.attr("TargetMode") == Some("External")))))
        .collect()
}

/// The two packages with their links.
struct Links<'a> {
    old_file: &'a Entries,
    old: HashMap<String, Rel>,
    new: HashMap<String, Rel>,
    /// What was found or added for the links of the old file.
    known: HashMap<String, Option<String>>,
    added: usize,
}

impl Links<'_> {
    /// The link in the new file for a link of the old one.
    fn of(&mut self, id: &str, file: &mut Entries) -> Option<String> {
        if let Some(k) = self.known.get(id) {
            return k.clone();
        }
        let found = self.find(id, file);
        self.known.insert(id.to_string(), found.clone());
        found
    }

    fn find(&mut self, id: &str, file: &mut Entries) -> Option<String> {
        let (kind, target, outside) = self.old.get(id)?.clone();
        let last = |t: &str| t.rsplit('/').next().unwrap_or("").to_string();
        let part = |t: &str| crate::xlsx::resolve_path("word", t);
        let same = |r: &Rel| {
            last(&r.0) == last(&kind) && r.2 == outside && if outside { r.1 == target } else { get(self.old_file, &part(&target)).is_some_and(|a| get(file, &part(&r.1)).is_some_and(|b| a == b)) }
        };
        if let Some(own) = self.new.get(id).filter(|r| same(r)) {
            let _ = own;
            return Some(id.to_string());
        }
        let mut ids: Vec<&String> = self.new.iter().filter(|(_, r)| same(r)).map(|(k, _)| k).collect();
        ids.sort();
        if let Some(k) = ids.first() {
            return Some(k.to_string());
        }
        if !outside {
            // A part that the writer left out comes with it, but never over another one.
            if get(file, &part(&target)).is_some() || !copy_part(self.old_file, file, &part(&target), "") {
                return None;
            }
        }
        self.added += 1;
        let id = format!("rIdOwn{}", self.added);
        let list = text(get(file, RELS)?).into_owned();
        let at = list.rfind("</Relationships>")?;
        let mode = if outside { " TargetMode=\"External\"" } else { "" };
        let one = format!("<Relationship Id=\"{id}\" Type=\"{}\" Target=\"{}\"{mode}/>", crate::xml::esc(&kind), crate::xml::esc(&target));
        set(file, RELS, format!("{}{one}{}", &list[..at], &list[at..]).into_bytes());
        self.new.insert(id.clone(), (kind, target, outside));
        Some(id)
    }
}

/// The ids of the styles of a file, and that of its usual paragraph.
fn styles_of(e: &Entries) -> (HashSet<String>, Option<String>) {
    let Some(b) = get(e, "word/styles.xml") else { return Default::default() };
    let x = text(b);
    let (mut all, mut usual) = (HashSet::new(), None);
    for t in tags(&x).filter(|t| t.name == "w:style" && !t.closes) {
        let of = |k: &str| t.attrs.iter().find(|a| a.0 == k).map(|a| &x[a.1.clone()]);
        let Some(id) = of("w:styleId") else { continue };
        all.insert(id.to_string());
        if of("w:type") == Some("paragraph") && matches!(of("w:default"), Some("1" | "true" | "on")) {
            usual = Some(id.to_string());
        }
    }
    (all, usual)
}

/// The elements in the first element of a part: the name of each, and its place.
fn elements(x: &str) -> Vec<(&str, Range<usize>)> {
    let (mut out, mut depth, mut from) = (Vec::new(), 0usize, 0);
    for t in tags(x) {
        if t.closes {
            depth = depth.saturating_sub(1);
            if depth == 1 {
                out.push((t.name, from..t.end));
            }
            continue;
        }
        if depth == 1 {
            from = t.at;
            if t.empty {
                out.push((t.name, from..t.end));
            }
        }
        depth += usize::from(!t.empty);
    }
    out
}

/// The value of an attribute of the first tag.
fn attr<'a>(x: &'a str, key: &str) -> Option<&'a str> {
    tags(x).next()?.attrs.iter().find(|a| a.0 == key).map(|a| &x[a.1.clone()])
}

/// How the styles of the old file go into the new one.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Styles {
    /// All as they were: nobody changed one.
    Whole,
    /// Those that the new file does not have.
    Missing,
}

const STYLES: &str = "word/styles.xml";
const NUMBERS: &str = "word/numbering.xml";

/// Puts the styles of the old file into the new one. The writer makes only the styles that the model knows; table styles,
/// styles of single letters, and settings of styles that the model does not know come from here.
fn put_styles(old: &Entries, file: &mut Entries, how: Styles) -> Option<()> {
    let (a, b) = (text(get(old, STYLES)?).into_owned(), text(get(file, STYLES)?).into_owned());
    let (ea, eb) = (elements(&a), elements(&b));
    let ids = |x: &str, l: &[(&str, Range<usize>)]| -> HashSet<String> { l.iter().filter(|e| e.0 == "w:style").filter_map(|e| attr(&x[e.1.clone()], "w:styleId").map(String::from)).collect() };
    let (ia, ib) = (ids(&a, &ea), ids(&b, &eb));
    if ia.is_empty() || !a.contains("<w:styles") || !b.contains("<w:styles") {
        return None;
    }
    let one = |x: &str, r: &Range<usize>| (attr(&x[r.clone()], "w:styleId").unwrap_or("").to_string(), x[r.clone()].to_string());
    let mut add: Vec<String> = Vec::new();
    let mut out = match how {
        Styles::Whole => {
            // The styles that the writer added stay when something in the file names them.
            let all: Vec<String> = file.iter().filter(|e| e.0.starts_with("word/") && e.0.ends_with(".xml") && e.0 != STYLES).map(|e| text(&e.1).into_owned()).collect();
            let mut need: Vec<(String, String)> = eb.iter().filter(|e| e.0 == "w:style").map(|e| one(&b, &e.1)).filter(|s| !ia.contains(&s.0)).collect();
            let named = |x: &str, id: &str| x.contains(&format!("w:val=\"{id}\""));
            let mut found = true;
            while found {
                found = false;
                need.retain(|(id, x)| {
                    let hit = all.iter().any(|p| named(p, id)) || add.iter().any(|p| named(p, id));
                    if hit {
                        // One usual style is enough.
                        add.push(x.replacen(" w:default=\"1\"", "", 1));
                        found = true;
                    }
                    !hit
                });
            }
            with_lists(&a, old, file)?
        }
        Styles::Missing => {
            let l: String = ea.iter().filter(|e| e.0 == "w:style").map(|e| one(&a, &e.1)).filter(|s| !ib.contains(&s.0)).map(|s| s.1.replacen(" w:default=\"1\"", "", 1)).collect();
            if l.is_empty() {
                return None;
            }
            add.push(with_lists(&l, old, file)?);
            b.clone()
        }
    };
    let at = out.rfind("</w:styles>")?;
    out.insert_str(at, &add.concat());
    // The prefixes that the added styles need.
    let (from, root) = if how == Styles::Whole { (&b, &a) } else { (&a, &b) };
    let head = tags(root).next()?;
    let first = tags(from).next()?;
    let mut more = String::new();
    for p in Refs::of(&add.concat()).prefixes {
        let key = format!("xmlns:{p}");
        let of = |t: &Tag, x: &str| t.attrs.iter().find(|a| a.0 == key).map(|a| x[a.1.clone()].to_string());
        match (of(&first, from), of(&head, root)) {
            (Some(x), Some(y)) if x != y => return None,
            (Some(x), None) => more += &format!(" {key}=\"{x}\""),
            _ => {}
        }
    }
    let at = tags(&out).next()?.end - 1;
    out.insert_str(at, &more);
    set(file, STYLES, out.into_bytes());
    Some(())
}

/// XML without the attributes whose prefix is not known (marks of Word for itself); None when an element has such a prefix.
fn with_prefixes(x: &str, known: &HashSet<&str>) -> Option<String> {
    let (mut out, mut at) = (String::with_capacity(x.len()), 0);
    for t in tags(x) {
        if t.name.split_once(':').is_some_and(|p| !known.contains(p.0)) {
            return None;
        }
        for (k, v) in t.attrs.iter().filter(|a| a.0.split_once(':').is_some_and(|p| !known.contains(p.0) && p.0 != "xml")) {
            let from = x[..v.start].rfind(k)?;
            out += &x[at..from];
            at = v.end + 1;
        }
    }
    out += &x[at..];
    Some(out)
}

/// Styles with the numbers of their lists in the new file: each list comes with them.
fn with_lists(styles: &str, old: &Entries, file: &mut Entries) -> Option<String> {
    let at: Vec<Range<usize>> = tags(styles).filter(|t| t.name == "w:numId").filter_map(|t| t.attrs.iter().find(|a| a.0 == "w:val").map(|a| a.1.clone())).filter(|r| &styles[r.clone()] != "0").collect();
    if at.is_empty() {
        return Some(styles.to_string());
    }
    if get(file, NUMBERS).is_none() {
        // No list is in the new file: the lists of the old one go in as they are.
        copy_part(old, file, NUMBERS, "").then_some(())?;
        crate::save_loss::add_rel(file, RELS, &format!("{}/numbering", crate::save_loss::REL_NS), "numbering.xml");
        return Some(styles.to_string());
    }
    let (a, b) = (text(get(old, NUMBERS)?).into_owned(), text(get(file, NUMBERS)?).into_owned());
    let (ea, eb) = (elements(&a), elements(&b));
    let top = |key: &str, name: &str| eb.iter().filter(|e| e.0 == name).filter_map(|e| attr(&b[e.1.clone()], key)?.parse::<u32>().ok()).max().unwrap_or(0);
    let (mut next_abstract, mut next_num) = (top("w:abstractNumId", "w:abstractNum") + 1, top("w:numId", "w:num") + 1);
    let of = |name: &str, key: &str, id: &str| ea.iter().find(|e| e.0 == name && attr(&a[e.1.clone()], key) == Some(id)).map(|e| &a[e.1.clone()]);
    let mut lists: HashMap<&str, u32> = HashMap::new();
    let mut nums: HashMap<&str, u32> = HashMap::new();
    let (mut new_abstract, mut new_nums) = (String::new(), String::new());
    for r in &at {
        let id = &styles[r.clone()];
        if nums.contains_key(id) {
            continue;
        }
        let num = of("w:num", "w:numId", id)?;
        let link = tags(num).find(|t| t.name == "w:abstractNumId").and_then(|t| t.attrs.iter().find(|a| a.0 == "w:val").map(|a| a.1.clone()))?;
        let list = &num[link.clone()];
        let own = match lists.get(list) {
            Some(n) => *n,
            None => {
                let x = of("w:abstractNum", "w:abstractNumId", list)?;
                // A picture as the bullet has a number of its own.
                if x.contains("w:lvlPicBulletId") {
                    return None;
                }
                let v = tags(x).next()?.attrs.iter().find(|a| a.0 == "w:abstractNumId").map(|a| a.1.clone())?;
                let n = next_abstract;
                next_abstract += 1;
                new_abstract += &format!("{}{n}{}", &x[..v.start], &x[v.end..]);
                lists.insert(list, n);
                n
            }
        };
        let v = tags(num).next()?.attrs.iter().find(|a| a.0 == "w:numId").map(|a| a.1.clone())?;
        new_nums += &format!("{}{next_num}{}{own}{}", &num[..v.start], &num[v.end..link.start], &num[link.end..]);
        nums.insert(id, next_num);
        next_num += 1;
    }
    let known: HashSet<&str> = tags(&b).next()?.attrs.iter().filter_map(|a| a.0.strip_prefix("xmlns:")).collect();
    let (new_abstract, new_nums) = (with_prefixes(&new_abstract, &known)?, with_prefixes(&new_nums, &known)?);
    let first = eb.iter().find(|e| e.0 == "w:num").map(|e| e.1.start);
    let last = eb.iter().rfind(|e| e.0 == "w:num").map(|e| e.1.end);
    let end = b.rfind("</w:numbering>")?;
    let (first, last) = (first.unwrap_or(end), last.unwrap_or(end));
    set(file, NUMBERS, format!("{}{new_abstract}{}{new_nums}{}", &b[..first], &b[first..last], &b[last..]).into_bytes());
    let mut out = String::with_capacity(styles.len());
    let mut from = 0;
    for r in at {
        out += &styles[from..r.start];
        out += &nums[&styles[r.clone()]].to_string();
        from = r.end;
    }
    out += &styles[from..];
    Some(out)
}

/// The XML with the name of the usual style in each paragraph that says none.
fn with_style<'a>(x: &'a str, style: &str) -> std::borrow::Cow<'a, str> {
    let mut out = String::new();
    let mut at = 0;
    let mut l = tags(x).peekable();
    while let Some(t) = l.next() {
        if t.closes || t.name != "w:p" {
            continue;
        }
        let own = format!("<w:pStyle w:val=\"{style}\"/>");
        if t.empty {
            out += &x[at..t.end - 2];
            out += &format!("><w:pPr>{own}</w:pPr></w:p>");
            at = t.end;
            continue;
        }
        match l.next_if(|n| n.name == "w:pPr" && !n.closes) {
            Some(p) if p.empty => {
                out += &x[at..p.at];
                out += &format!("<w:pPr>{own}</w:pPr>");
                at = p.end;
            }
            Some(p) => {
                if l.peek().is_none_or(|n| n.name != "w:pStyle") {
                    out += &x[at..p.end];
                    out += &own;
                    at = p.end;
                }
            }
            None => {
                out += &x[at..t.end];
                out += &format!("<w:pPr>{own}</w:pPr>");
                at = t.end;
            }
        }
    }
    if at == 0 {
        return x.into();
    }
    out += &x[at..];
    out.into()
}

/// The styles of the two files.
struct Styled {
    old: HashSet<String>,
    new: HashSet<String>,
}

/// Where the settings of a section are in the XML of a paragraph.
fn section(x: &str) -> Option<Range<usize>> {
    let mut from = None;
    let mut inside = 0;
    for t in tags(x).filter(|t| t.name == "w:sectPr") {
        if t.empty && inside == 0 {
            return Some(t.at..t.end);
        }
        if t.closes {
            inside -= 1;
            if inside == 0 {
                return Some(from?..t.end);
            }
        } else if !t.empty {
            if inside == 0 {
                from = Some(t.at);
            }
            inside += 1;
        }
    }
    None
}

/// The XML of the old file with the numbers of the new one; None when it does not fit in there.
fn moved(old: &str, new: &str, styles: &Styled, links: &mut Links, file: &mut Entries, marks: &mut usize) -> Option<(String, HashSet<String>)> {
    // The page of a section at the end of a paragraph is always that of the writer.
    let (cut_a, cut_b) = (section(old), section(new));
    if cut_a.is_some() != cut_b.is_some() {
        return None;
    }
    let (cut_a, cut_b) = (cut_a.unwrap_or_default(), cut_b.unwrap_or_default());
    let (mut a, b) = (Refs::without(old, &cut_a), Refs::without(new, &cut_b));
    if !a.styles.iter().all(|s| styles.new.contains(*s) || !styles.old.contains(*s)) {
        return None;
    }
    let mut edits: Vec<(Range<usize>, String)> = Vec::new();
    if !cut_a.is_empty() {
        edits.push((cut_a, new[cut_b].to_string()));
        a.prefixes.extend(["r", "w"]);
    }
    let mut drop: Vec<Range<usize>> = Vec::new();
    // Bookmarks that the new file does not have: Word's own (the last place of the cursor), and those of programs.
    let named: HashSet<&str> = b.numbers.iter().filter(|n| n.0 == Kind::Bookmark).filter_map(|n| n.3).collect();
    let mut lost: HashMap<&str, Option<usize>> = HashMap::new();
    for n in a.numbers.iter().filter(|n| n.0 == Kind::Bookmark && n.1 == "w:bookmarkStart") {
        if !n.3.is_some_and(|k| named.contains(k)) {
            let id = &old[n.2.clone()];
            let ends = a.numbers.iter().any(|e| e.1 == "w:bookmarkEnd" && &old[e.2.clone()] == id);
            lost.insert(id, ends.then(|| {
                *marks += 1;
                *marks
            }));
        }
    }
    let known: Vec<&str> = a.numbers.iter().filter(|n| n.1 == "w:bookmarkStart").map(|n| &old[n.2.clone()]).collect();
    let ends_here = b.numbers.iter().filter(|n| n.1 == "w:bookmarkEnd").count();
    let mut mine: Vec<&(Kind, &str, Range<usize>, Option<&str>)> = Vec::new();
    for n in &a.numbers {
        let id = &old[n.2.clone()];
        match lost.get(id).filter(|_| n.0 == Kind::Bookmark) {
            Some(Some(k)) => edits.push((n.2.clone(), k.to_string())),
            // Its end is in another paragraph, which can be a new one.
            Some(None) => drop.push(n.2.clone()),
            None if n.1 == "w:bookmarkEnd" && !known.contains(&id) && ends_here == 0 => drop.push(n.2.clone()),
            None => mine.push(n),
        }
    }
    for kind in [Kind::List, Kind::Comment, Kind::Footnote, Kind::Endnote, Kind::Bookmark, Kind::Other] {
        let of = |l: &mut dyn Iterator<Item = &(Kind, &'_ str, Range<usize>, Option<&'_ str>)>| -> Vec<(String, Range<usize>, Option<String>)> {
            l.filter(|n| n.0 == kind).map(|n| (n.1.to_string(), n.2.clone(), n.3.map(String::from))).collect()
        };
        let (x, y) = (of(&mut mine.iter().copied()), of(&mut b.numbers.iter()));
        if x.len() != y.len() || x.iter().zip(&y).any(|(x, y)| x.0 != y.0 || kind == Kind::Bookmark && x.2 != y.2) {
            return None;
        }
        edits.extend(x.into_iter().zip(y).map(|(x, y)| (x.1, new[y.1].to_string())));
    }
    for (id, at) in &a.rels {
        if !id.is_empty() {
            edits.push((at.clone(), links.of(id, file)?));
        }
    }
    // The marks that go away, as whole tags.
    for t in tags(old) {
        if t.attrs.iter().any(|(_, v)| drop.iter().any(|d| d == v)) {
            if !t.empty {
                return None;
            }
            edits.push((t.at..t.end, String::new()));
        }
    }
    edits.sort_by_key(|e| e.0.start);
    let mut out = String::with_capacity(old.len() + 64);
    let mut at = 0;
    for (r, t) in edits {
        if r.start < at {
            return None;
        }
        out += &old[at..r.start];
        out += &t;
        at = r.end;
    }
    out += &old[at..];
    Some((out, a.prefixes.into_iter().map(String::from).collect()))
}

/// The places of the cells of a table, row by row; not those of tables in its cells.
fn cells(x: &str) -> Vec<Vec<Range<usize>>> {
    let mut out: Vec<Vec<Range<usize>>> = Vec::new();
    let (mut depth, mut from) = (0, 0);
    for t in tags(x).filter(|t| !t.empty) {
        match (t.name, t.closes) {
            ("w:tbl", false) => depth += 1,
            ("w:tbl", true) => depth -= 1,
            ("w:tr", false) if depth == 1 => out.push(Vec::new()),
            ("w:tc", false) if depth == 1 => from = t.at,
            ("w:tc", true) if depth == 1 => out.last_mut().into_iter().for_each(|r| r.push(from..t.end)),
            _ => {}
        }
    }
    out
}

/// The words in a piece of XML.
fn words(x: &str) -> String {
    let (mut out, mut at) = (String::new(), 0);
    for t in tags(x) {
        out += &x[at..t.at];
        // A break or a picture between two words counts.
        if !t.closes && matches!(t.name, "w:p" | "w:br" | "w:cr" | "w:sym" | "w:drawing" | "w:pict" | "w:object") {
            out.push('\u{1}');
        }
        at = t.end;
    }
    out
}

/// The table of the old file with those cells of the new one that say another thing.
fn table(old: &str, new: &str, move_in: &mut dyn FnMut(&str, &str) -> Option<(String, HashSet<String>)>) -> Option<(String, HashSet<String>)> {
    let (a, b) = (cells(old), cells(new));
    if a.is_empty() || a.len() != b.len() || a.iter().zip(&b).any(|(x, y)| x.len() != y.len()) {
        return None;
    }
    let (mut out, mut used) = (String::with_capacity(old.len()), HashSet::new());
    let (mut i, mut k) = (0, 0);
    let mut add = |x: &str, y: &str, out: &mut String| {
        let (t, p) = move_in(x, y)?;
        *out += &t;
        used.extend(p);
        Some(())
    };
    for (x, y) in a.iter().flatten().zip(b.iter().flatten()) {
        add(&old[i..x.start], &new[k..y.start], &mut out)?;
        let (p, q) = (&old[x.clone()], &new[y.clone()]);
        if words(p) != words(q) || add(p, q, &mut out).is_none() {
            out += q;
        }
        (i, k) = (x.end, y.end);
    }
    add(&old[i..], &new[k..], &mut out)?;
    Some((out, used))
}

/// The document of the writer with the first tag that all its parts need.
fn root(old: &Body, new: &Body, used: &HashSet<String>) -> Option<String> {
    let mut add = String::new();
    let mut more: Vec<&str> = new.ignorable();
    let skip = old.ignorable();
    let mut used: Vec<&str> = used.iter().map(String::as_str).collect();
    used.sort_unstable();
    for p in used {
        let Some(o) = old.space(p) else { continue };
        match new.space(p) {
            Some(n) if n == o => {}
            Some(_) => return None,
            None => add += &format!(" xmlns:{p}=\"{o}\""),
        }
        if skip.contains(&p) && !more.contains(&p) {
            more.push(p);
        }
    }
    let head = &new.x[..new.root_end];
    let mut out = format!("{head}{add}");
    if more.len() > new.ignorable().len() {
        if new.space("mc").is_none() && !add.contains(" xmlns:mc=") {
            out += " xmlns:mc=\"http://schemas.openxmlformats.org/markup-compatibility/2006\"";
        }
        let list = format!("mc:Ignorable=\"{}\"", more.join(" "));
        match new.root.iter().find(|(k, _)| *k == "mc:Ignorable") {
            Some((_, v)) => {
                let was = [format!("mc:Ignorable=\"{v}\""), format!("mc:Ignorable='{v}'")];
                let w = was.iter().find(|w| out.contains(w.as_str()))?;
                out = out.replacen(w.as_str(), &list, 1);
            }
            None => out += &format!(" {list}"),
        }
    }
    Some(out)
}

/// XML of the first file that takes the place of a part of the new one.
struct Edit {
    at: Range<usize>,
    xml: String,
    used: HashSet<String>,
    /// Its paragraphs in the new document.
    paras: Range<usize>,
}

/// `original` and `saved` are the files, `old` and `new` their parts. Gives the better package, or None when nothing is
/// better or the result is not sure.
pub(crate) fn keep(original: &[u8], saved: &[u8], old: &Entries, new: &Entries) -> Option<Vec<u8>> {
    if original.len() > MAX || saved.len() > MAX || old.iter().chain(new).map(|e| e.1.len()).sum::<usize>() > 4 * MAX {
        return None;
    }
    let (was, now) = (std::str::from_utf8(get(old, MAIN)?).ok()?, std::str::from_utf8(get(new, MAIN)?).ok()?);
    if was.len().max(now.len()) > MAX_TEXT {
        return None;
    }
    let (a, b) = (Side::of(original, was)?, Side::of(saved, now)?);
    // What the writer makes of the file when nobody changes it.
    let still = again(&a.doc, old).filter(|d| d.paras.len() == a.doc.paras.len());
    let partner = pairs(still.as_ref().map_or(&a.doc.paras, |d| &d.paras), &b.doc.paras);
    let whole = still.as_ref().is_some_and(|d| d.looks == b.doc.looks);
    let heads = still.as_ref().is_some_and(|d| heads_same(d, &b.doc));
    let pages = still.is_some_and(|d| d.looks.page == b.doc.looks.page && section_pages(&d) == section_pages(&b.doc));
    let best = [whole.then_some(Styles::Whole), Some(Styles::Missing), None].into_iter().enumerate().filter(|(i, s)| *i > 0 || s.is_some()).find_map(|(_, how)| {
        let mut file = new.clone();
        if let Some(h) = how {
            put_styles(old, &mut file, h)?;
        }
        put(&a, &b, &partner, old, file, how)
    });
    let from = best.as_deref().unwrap_or(saved);
    let with_heads = heads.then(|| pages.then(|| put_heads(from, &a.doc, old, true)).flatten().or_else(|| put_heads(from, &a.doc, old, false))).flatten();
    with_heads.or(best)
}

/// One try to make the better package. `file`: the new parts, with its styles.
fn put(a: &Side, b: &Side, partner: &[Option<usize>], old: &Entries, mut file: Entries, how: Option<Styles>) -> Option<Vec<u8>> {
    let now = b.body.x;
    let (ends_a, ends_b) = (a.closed(), b.closed());
    let mut links = Links { old_file: old, old: rels_of(old), new: rels_of(&file), known: HashMap::new(), added: 0 };
    let (styles, usual) = styles_of(&file);
    // A paragraph without a style has the usual one, which can have another name in the new file.
    let (old_styles, old_usual) = styles_of(old);
    let was_usual = old_usual.filter(|s| usual.as_ref() != Some(s));
    let styles = Styled { old: old_styles, new: styles };
    // Numbers for bookmarks that no other one has.
    let mut marks = 1_000_000;
    let mut edits: Vec<Edit> = Vec::new();
    let mut fit = |x: &str, y: &str, file: &mut Entries| {
        let x = was_usual.as_ref().map_or(x.into(), |s| with_style(x, s));
        moved(&x, y, &styles, &mut links, file, &mut marks)
    };
    // The next paragraph of the old file that has no partner yet.
    let mut next = 0;
    let mut k = 0;
    while k < partner.len() {
        // A table with other words in some cells keeps the rest.
        if let (None, Some(_)) = (partner[k], &b.doc.paras[k].table) {
            let free = (next..partner[k..].iter().flatten().next().copied().unwrap_or(a.doc.paras.len())).find(|i| a.doc.paras[*i].table.is_some());
            if let Some(i) = free {
                next = i + 1;
                if let (Some(pa), Some(pb)) = (a.parts(&ends_a, &(i..i + 1)), b.parts(&ends_b, &(k..k + 1))) {
                    if let Some((xml, used)) = table(a.xml(&pa), b.xml(&pb), &mut |x, y| fit(x, y, &mut file)) {
                        edits.push(Edit { at: b.range(&pb), xml, used, paras: k..k + 1 });
                    }
                }
            }
        }
        next = partner[k].map_or(next, |i| i + 1);
        let Some(i) = partner[k].filter(|i| ends_a.contains_key(i) && ends_b.contains_key(&k)) else {
            k += 1;
            continue;
        };
        // The shortest run of paragraphs that is whole in both files.
        let run = (1..partner.len() - k + 1)
            .take_while(|n| partner[k + n - 1] == Some(i + n - 1))
            .find(|n| ends_a.contains_key(&(i + n)) && ends_b.contains_key(&(k + n)));
        let Some(n) = run else {
            k += 1;
            continue;
        };
        if let (Some(pa), Some(pb)) = (a.parts(&ends_a, &(i..i + n)), b.parts(&ends_b, &(k..k + n))) {
            let (x, y) = (a.xml(&pa), b.xml(&pb));
            if x != y {
                if let Some((xml, used)) = fit(x, y, &mut file) {
                    edits.push(Edit { at: b.range(&pb), xml, used, paras: k..k + n });
                }
            }
        }
        k += n;
    }
    // A paragraph can say another thing between other paragraphs or with other styles. Those that do stay as the writer made them.
    for _ in 0..4 {
        if edits.is_empty() && how.is_none() {
            return None;
        }
        let used: HashSet<String> = edits.iter().flat_map(|e| e.used.iter().cloned()).collect();
        let mut out = root(&a.body, &b.body, &used)?;
        let mut at = b.body.root_end;
        for e in &edits {
            out += &now[at..e.at.start];
            out += &e.xml;
            at = e.at.end;
        }
        out += &now[at..];
        set(&mut file, MAIN, out.into_bytes());
        let bytes = crate::doc::odt::write_package(&file);
        let c = read_whole(&bytes)?;
        let twice = again(&c, old)?;
        if c.damaged || c.paras.len() != b.doc.paras.len() || ![&c, &twice].iter().any(|d| same(&b.doc, d) && looks(d, &b.doc, (how == Some(Styles::Whole)).then_some(&a.doc))) {
            return None;
        }
        // Each paragraph is that of the writer, at once or after one more save.
        let whole = twice.paras.len() == c.paras.len();
        let other: Vec<usize> = (0..c.paras.len()).filter(|i| c.paras[*i] != b.doc.paras[*i] && !(whole && twice.paras[*i] == b.doc.paras[*i])).collect();
        if other.is_empty() {
            return Some(bytes);
        }
        // Those that say another thing go, or, when they are not from the first file, the one before them.
        let before = edits.len();
        edits.retain(|e| !other.iter().any(|i| e.paras.contains(i)));
        if edits.len() == before {
            edits.retain(|e| !other.contains(&e.paras.end));
        }
        if edits.len() == before {
            return None;
        }
    }
    None
}

fn read_whole(package: &[u8]) -> Option<Doc> {
    read::read_with(package, false, true, true, &mut Vec::new()).ok()
}

/// The place of a header or footer in a file: the number of its section, its tag and its type.
type Place<'a> = (usize, &'a str, &'a str);

/// The headers and footers that the sections of a document name, each with the place of its link, and the settings of each
/// section: the end of the first tag (0: it is the only one), and the whole.
fn heads_of(x: &str) -> (Vec<(Place<'_>, Range<usize>)>, Vec<(usize, Range<usize>)>) {
    let (mut out, mut starts): (Vec<(Place, Range<usize>)>, Vec<(usize, Range<usize>)>) = (Vec::new(), Vec::new());
    let mut old = 0;
    for t in tags(x) {
        match t.name {
            // The settings of the section before a recorded change.
            "w:sectPrChange" if !t.empty => old = if t.closes { 0 } else { 1 },
            "w:sectPr" if old == 0 && t.closes => starts.last_mut().into_iter().for_each(|s| s.1.end = t.end),
            "w:sectPr" if old == 0 => starts.push((if t.empty { 0 } else { t.end }, t.at..t.end)),
            "w:headerReference" | "w:footerReference" if old == 0 && !t.closes => {
                let of = |k: &str| t.attrs.iter().find(|a| a.0 == k).map(|a| a.1.clone());
                if let (Some(id), Some(n)) = (of("r:id"), starts.len().checked_sub(1)) {
                    out.push(((n, t.name, of("w:type").map_or("default", |v| &x[v])), id));
                }
            }
            _ => {}
        }
    }
    (out, starts)
}

fn section_pages(d: &Doc) -> Vec<Option<std::sync::Arc<PageSetup>>> {
    d.paras.iter().filter(|p| p.section_break).map(|p| p.section_page.clone()).collect()
}

fn heads_same(a: &Doc, b: &Doc) -> bool {
    a.header == b.header
        && a.footer == b.footer
        && a.first_page == b.first_page
        && a.first_header == b.first_header
        && a.first_footer == b.first_footer
        && a.even_odd == b.even_odd
        && a.even_header == b.even_header
        && a.even_footer == b.even_footer
        && a.watermark == b.watermark
        && a.header_art == b.header_art
        && a.footer_art == b.footer_art
        && a.sections == b.sections
        && a.hf_bodies == b.hf_bodies
}

/// The package with the headers and footers of the first file, when nobody changed one. `pages`: nobody changed the page of a
/// section, so the settings of the sections come from the first file too.
fn put_heads(package: &[u8], first: &Doc, old: &Entries, pages: bool) -> Option<Vec<u8>> {
    let mut file = zip_read(package).ok()?;
    let (styles, before) = (styles_of(&file).0, styles_of(old).0);
    let (was, now) = (text(get(old, MAIN)?).into_owned(), text(get(&file, MAIN)?).into_owned());
    let ((a, starts_a), (b, starts_b)) = (heads_of(&was), heads_of(&now));
    // A file without page settings gets none.
    let none = pages && starts_a.len() + 1 == starts_b.len() && !b.iter().any(|h| h.0 .0 == starts_a.len());
    if !none && starts_a.len() != starts_b.len() || !pages && (a.is_empty() || starts_b.iter().any(|s| s.0 == 0)) || !now.contains(&format!("xmlns:r=\"{}\"", crate::save_loss::REL_NS)) {
        return None;
    }
    let (rels_a, mut rels_b) = (rels_of(old), rels_of(&file));
    let mut add: Vec<(usize, String)> = Vec::new();
    // The part of the new file that each part of the old one became.
    let mut made: HashMap<String, String> = HashMap::new();
    let mut n = 0;
    let mut links: Vec<(Range<usize>, String)> = Vec::new();
    for (place, at) in &a {
        let id = &was[at.clone()];
        let (kind, target, false) = rels_a.get(id)? else { return None };
        let part = crate::xlsx::resolve_path("word", target);
        let link = match b.iter().find(|h| h.0 == *place) {
            Some(h) => now[h.1.clone()].to_string(),
            None => match made.get(&part) {
                Some(l) => l.clone(),
                None => {
                    n += 1;
                    let own = format!("own{n}{}", part.rsplit('/').next()?);
                    let l = crate::save_loss::add_rel(&mut file, RELS, kind, &own);
                    rels_b.insert(l.clone(), (kind.clone(), own.clone(), false));
                    set(&mut file, &format!("word/{own}"), Vec::new());
                    let type_of = if place.1 == "w:headerReference" { "header" } else { "footer" };
                    crate::save_loss::add_override(&mut file, &format!("word/{own}"), &format!("application/vnd.openxmlformats-officedocument.wordprocessingml.{type_of}+xml"));
                    l
                }
            },
        };
        links.push((at.clone(), link.clone()));
        if !pages && !b.iter().any(|h| h.0 == *place) {
            add.push((starts_b[place.0].0, format!("<{} w:type=\"{}\" r:id=\"{link}\"/>", place.1, place.2)));
        }
        let to = crate::xlsx::resolve_path("word", &rels_b.get(&link)?.1);
        if made.insert(part.clone(), link).is_some() {
            continue;
        }
        let x = text(get(old, &part)?).into_owned();
        let refs = Refs::of(&x);
        // Lists have other numbers in the new file.
        if refs.numbers.iter().any(|r| !matches!(r.0, Kind::Bookmark) && &x[r.2.clone()] != "0") || !refs.styles.iter().all(|s| styles.contains(*s) || !before.contains(*s)) {
            return None;
        }
        // What the part links to comes with it, under a name that the new file does not have.
        let side = |p: &str| p.rsplit_once('/').map_or(format!("_rels/{p}.rels"), |(d, f)| format!("{d}/_rels/{f}.rels"));
        file.retain(|e| !e.0.eq_ignore_ascii_case(&side(&to)));
        if let Some(l) = get(old, &side(&part)).map(|b| text(b).into_owned()) {
            let mut out = String::new();
            let mut at = 0;
            for t in tags(&l).filter(|t| t.name == "Relationship") {
                let of = |k: &str| t.attrs.iter().find(|a| a.0 == k).map(|a| a.1.clone());
                if of("TargetMode").is_some_and(|m| &l[m] == "External") {
                    continue;
                }
                let v = of("Target")?;
                let dir = part.rsplit_once('/').map_or("", |p| p.0);
                let from = crate::xlsx::resolve_path(dir, &l[v.clone()]);
                let bytes = get(old, &from)?;
                let name = match get(&file, &from) {
                    Some(b) if b == bytes => from.clone(),
                    Some(_) => {
                        let (d, f) = from.rsplit_once('/')?;
                        let own = format!("{d}/own{n}{}{f}", part.rsplit('/').next()?.trim_end_matches(".xml"));
                        // A part with links of its own keeps its name.
                        if get(old, &side(&from)).is_some() || get(&file, &own).is_some_and(|b| b != bytes) {
                            return None;
                        }
                        set(&mut file, &own, bytes.clone());
                        own
                    }
                    None => copy_part(old, &mut file, &from, "").then(|| from.clone())?,
                };
                out += &l[at..v.start];
                out += &format!("/{name}");
                at = v.end;
            }
            out += &l[at..];
            set(&mut file, &side(&to), out.into_bytes());
        }
        set(&mut file, &to, x.into_bytes());
    }
    add.sort_by_key(|a| a.0);
    let (mut out, mut at) = (String::with_capacity(now.len()), 0);
    for (p, t) in add {
        out += &now[at..p];
        out += &t;
        at = p;
    }
    if pages {
        let known: HashSet<&str> = tags(&now).find(|t| t.name == "w:document")?.attrs.iter().filter_map(|a| a.0.strip_prefix("xmlns:")).collect();
        for (i, (_, to)) in starts_b.iter().enumerate() {
            out += &now[at..to.start];
            at = to.end;
            let Some((_, from)) = starts_a.get(i) else { continue };
            let (mut x, mut p) = (String::new(), from.start);
            for (r, l) in links.iter().filter(|l| from.contains(&l.0.start)) {
                x += &was[p..r.start];
                x += l;
                p = r.end;
            }
            x += &was[p..from.end];
            out += &with_prefixes(&x, &known)?;
        }
    }
    out += &now[at..];
    set(&mut file, MAIN, out.into_bytes());
    let bytes = crate::doc::odt::write_package(&file);
    let (was, now) = (read_whole(package)?, read_whole(&bytes)?);
    let text = |d: &Doc| -> Vec<String> { d.paras.iter().map(|p| p.text()).collect() };
    let paras = now.paras == was.paras || pages && now.paras.len() == was.paras.len() && now.paras.iter().zip(&was.paras).all(|(x, y)| x == y || x.section_break && y.section_break) && text(&now) == text(&was);
    let page = now.looks == was.looks || pages && now.looks.page == first.looks.page && section_pages(&now) == section_pages(first) && Looks { page: was.looks.page.clone(), ..now.looks.clone() } == was.looks;
    (!now.damaged && paras && page && same(&now, &was) && heads_same(&now, first)).then_some(bytes)
}

/// A document after a save over the file `old`.
fn again(d: &Doc, old: &Entries) -> Option<Doc> {
    let mut parts = zip_read(&super::write(d)).ok()?;
    crate::save_loss::keep(crate::save_loss::PkgKind::Docx, "a.docx", old, &mut parts);
    read_whole(&crate::doc::odt::write_package(&parts))
}

/// Whether `d` looks as the document of the writer `b`, where its styles can also be those of the first file.
fn looks(d: &Doc, b: &Doc, first: Option<&Doc>) -> bool {
    let rest = |l: &Looks| Looks { by_style: Vec::new(), by_id: Vec::new(), ..l.clone() };
    let used: Vec<_> = b.paras.iter().map(|p| p.style).collect();
    // There can be more styles than before. Those that a file does not have look as in a new document.
    let covers = |b: &Looks| {
        b.by_id.iter().all(|(k, l)| d.looks.id(k) == Some(l)) && b.by_style.iter().filter(|(k, _)| used.contains(k)).all(|(k, l)| d.looks.style(*k) == Some(l))
    };
    rest(&d.looks) == rest(&b.looks) && (covers(&b.looks) || first.is_some_and(|a| covers(&a.looks)))
}

/// Whether two documents are the same beside their paragraphs.
fn same(a: &Doc, b: &Doc) -> bool {
    a.comments == b.comments && a.footnotes == b.footnotes && a.endnotes == b.endnotes
}
