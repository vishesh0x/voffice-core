//! Fields and bookmarks of a .docx file: which text is the result of which field, and which bookmarks it stands in; and back.
use crate::doc::comments::{is_mark, mark_of};
use super::*;
use crate::doc::Code;
use std::sync::Arc;

/// The parts of an instruction: words, and text in quotes.
pub(crate) fn words(t: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut c = t.chars().peekable();
    while let Some(ch) = c.next() {
        match ch {
            '"' | '\u{201C}' => {
                let mut w = String::new();
                while let Some(ch) = c.next() {
                    match ch {
                        '"' | '\u{201D}' => break,
                        // "C:\\a.docx": a backslash before a backslash or a quote is only a mark.
                        '\\' if matches!(c.peek(), Some('\\' | '"')) => w.extend(c.next()),
                        ch => w.push(ch),
                    }
                }
                out.push(w);
            }
            ch if ch.is_whitespace() => {}
            ch => {
                let mut w = ch.to_string();
                while let Some(ch) = c.next_if(|c| !c.is_whitespace() && *c != '"') {
                    w.push(ch);
                }
                out.push(w);
            }
        }
    }
    out
}

/// Where a HYPERLINK field goes: an address, "#name" for a bookmark, or both.
fn link_of(instr: &str) -> Option<String> {
    let w = words(instr);
    let (mut to, mut name) = (None, None);
    let mut i = 1;
    while i < w.len() {
        match w[i].as_str() {
            "\\l" => {
                name = w.get(i + 1);
                i += 1;
            }
            "\\o" | "\\t" => i += 1,
            s if s.starts_with('\\') && s.len() < 3 => {}
            _ if to.is_none() => to = Some(&w[i]),
            _ => {}
        }
        i += 1;
    }
    match (to.filter(|t| !t.is_empty()), name.filter(|t| !t.is_empty())) {
        (Some(t), Some(n)) => Some(format!("{t}#{n}")),
        (Some(t), None) => Some(t.clone()),
        (None, Some(n)) => Some(format!("#{n}")),
        (None, None) => None,
    }
}

/// The text that a field without a result shows.
fn made(instr: &str, begin: &Node) -> String {
    let w = words(instr);
    let name = w.first().map(|n| n.to_uppercase()).unwrap_or_default();
    let data = begin.child("w:ffData");
    match name.as_str() {
        "MACROBUTTON" => {
            // MACROBUTTON name text: the text goes on to the end.
            let rest = instr.trim_start().get(name.len()..).unwrap_or("").trim_start();
            rest.split_once(char::is_whitespace).map_or(String::new(), |r| r.1.trim().to_string())
        }
        "SYMBOL" => {
            let n = w.get(1).and_then(|v| v.strip_prefix("0x").or_else(|| v.strip_prefix("0X")).map_or_else(|| v.parse::<u32>().ok(), |h| u32::from_str_radix(h, 16).ok()));
            let font = w.iter().position(|x| x == "\\f").and_then(|i| w.get(i + 1)).map(|f| f.to_lowercase()).unwrap_or_default();
            let symbols = font.contains("symbol") || font.contains("dings");
            match n {
                Some(n) if symbols && !w.iter().any(|x| x == "\\u") => sym_glyph(&Node { name: "w:sym".into(), attrs: vec![("w:char".into(), format!("{:X}", 0xF000 | n & 0xFF))], ..Default::default() }).map(String::from),
                Some(n) => char::from_u32(n).filter(|c| !c.is_control()).map(String::from),
                None => None,
            }
            .unwrap_or_default()
        }
        "EQ" => crate::doc::rtf::eq_text(instr.trim_start().get(2..).unwrap_or("")),
        "FORMCHECKBOX" => {
            let b = data.and_then(|d| d.child("w:checkBox"));
            let v = b.and_then(|b| b.child("w:checked").or_else(|| b.child("w:default")));
            if on(v) { "☒" } else { "☐" }.into()
        }
        "FORMDROPDOWN" => {
            let l = data.and_then(|d| d.child("w:ddList"));
            let at = l.and_then(|l| l.child("w:result").or_else(|| l.child("w:default"))).and_then(|r| i32_of(r.attr("w:val"))).unwrap_or(0).max(0) as usize;
            l.and_then(|l| l.kids("w:listEntry").nth(at)).and_then(|e| e.attr("w:val")).unwrap_or("").to_string()
        }
        "FORMTEXT" => data.and_then(|d| d.child("w:textInput")).and_then(|t| t.child("w:default")).and_then(|d| d.attr("w:val")).unwrap_or("").to_string(),
        _ => String::new(),
    }
}

/// A run with one child, with only what a field needs of it.
fn run_with(rpr: Option<&Node>, c: &Node) -> String {
    fn clean(n: &Node, depth: usize) -> Option<Node> {
        if depth > 40 || !n.name.starts_with("w:") || matches!(n.name.as_str(), "w:drawing" | "w:pict" | "w:object" | "w:footnoteReference" | "w:endnoteReference" | "w:commentReference") {
            return None;
        }
        let mut m = Node { name: n.name.clone(), text: n.text.clone(), ..Default::default() };
        m.attrs.extend(n.attrs.iter().filter(|(k, _)| k.starts_with("w:") || k == "xml:space").cloned());
        m.children.extend(n.children.iter().filter_map(|c| clean(c, depth + 1)));
        Some(m)
    }
    let Some(mut c) = clean(c, 0) else { return String::new() };
    if matches!(c.name.as_str(), "w:instrText" | "w:t") {
        c.attrs.retain(|a| a.0 != "xml:space");
        c.attrs.push(("xml:space".into(), "preserve".into()));
    }
    let mut out = String::from("<w:r>");
    if let Some(p) = rpr.and_then(|p| clean(p, 0)) {
        p.to_xml(&mut out);
    }
    c.to_xml(&mut out);
    out.push_str("</w:r>");
    out
}

struct Field {
    /// The element that begins it.
    begin: Node,
    xml: String,
    instr: String,
    /// Its result has begun.
    result: bool,
    /// In a header: page numbers are a mark of the model, and the number in the file does not show.
    number: bool,
    code: Option<Arc<Code>>,
    link: Option<String>,
}

/// The fields and bookmarks that are open at a place of a story.
#[derive(Default)]
pub(super) struct Codes {
    /// The w:fldChar elements that belong to complete fields, and the numbers of bookmarks that end.
    good: HashSet<usize>,
    ends: HashSet<String>,
    header: bool,
    fields: Vec<Field>,
    marks: Vec<(String, String)>,
    /// The bookmarks that have text in them, and those with none that wait for their paragraph.
    used: HashSet<String>,
    places: Vec<String>,
    now: Option<Arc<Vec<String>>>,
}

/// What a piece of a field means for the text.
pub(super) enum Step {
    /// Nothing, or the text before it ends here.
    Next,
    /// Text that the file does not have: the page number of a header, or a result that this app made.
    Text(String, Option<Arc<Code>>),
    /// A field that shows nothing.
    Hidden(String),
}

impl Codes {
    pub(super) fn of(root: &Node, header: bool, skip: &[&str]) -> Codes {
        fn go(n: &Node, skip: &[&str], open: &mut Vec<Vec<usize>>, out: &mut Codes, depth: usize) {
            for c in &n.children {
                match c.name.as_str() {
                    "w:fldChar" => match c.attr("w:fldCharType") {
                        Some("begin") => open.push(vec![address(c)]),
                        Some("separate") => {
                            if let Some(f) = open.last_mut() {
                                f.push(address(c));
                            }
                        }
                        Some("end") => {
                            if let Some(f) = open.pop() {
                                out.good.extend(f);
                                out.good.insert(address(c));
                            }
                        }
                        _ => {}
                    },
                    "w:bookmarkEnd" => out.ends.extend(c.attr("w:id").map(str::to_string)),
                    "w:commentRangeEnd" => out.ends.extend(c.attr("w:id").map(mark_of)),
                    // The text of a box is a story of its own.
                    "w:txbxContent" | "mc:Fallback" => {}
                    name if skip.contains(&name) => {}
                    _ if depth < 500 => go(c, skip, open, out, depth + 1),
                    _ => {}
                }
            }
        }
        let mut out = Codes { header, ..Default::default() };
        go(root, skip, &mut Vec::new(), &mut out, 0);
        out
    }

    /// The field that hides the text now, because its instruction still goes on.
    fn cover(&self) -> Option<usize> {
        self.fields.iter().position(|f| !f.result)
    }

    /// Whether text at this place shows.
    pub(super) fn shows(&self) -> bool {
        self.fields.iter().all(|f| f.result && !f.number)
    }

    pub(super) fn code(&self) -> Option<Arc<Code>> {
        self.fields.iter().rev().find_map(|f| f.code.clone())
    }

    pub(super) fn link(&self) -> Option<String> {
        self.fields.iter().rev().find_map(|f| f.link.clone())
    }

    pub(super) fn marks(&mut self) -> Option<Arc<Vec<String>>> {
        if self.used.len() < self.marks.len() || self.marks.iter().any(|m| !self.used.contains(&m.1)) {
            self.used.extend(self.marks.iter().map(|m| m.1.clone()));
        }
        self.now.clone()
    }

    pub(super) fn mark(&mut self, n: &Node) {
        let Some(id) = n.attr("w:id") else { return };
        if matches!(n.name.as_str(), "w:commentRangeStart" | "w:commentRangeEnd") {
            let mark = mark_of(id);
            self.marks.retain(|m| m.0 != mark);
            if n.name == "w:commentRangeStart" && self.ends.contains(&mark) {
                self.used.insert(mark.clone());
                self.marks.push((mark.clone(), mark));
            }
        } else if n.name == "w:bookmarkStart" {
            // Word's place of the last edit is no bookmark of a person or a field.
            let Some(name) = n.attr("w:name").filter(|name| *name != "_GoBack" && self.ends.contains(id)) else { return };
            self.marks.push((id.to_string(), name.to_string()));
        } else {
            let (used, places) = (&self.used, &mut self.places);
            self.marks.retain(|m| {
                if m.0 == id && !used.contains(&m.1) {
                    places.push(m.1.clone());
                }
                m.0 != id
            });
        }
        self.now = (!self.marks.is_empty()).then(|| Arc::new(self.marks.iter().map(|m| m.1.clone()).collect()));
    }

    /// The bookmarks without text up to here. The document itself has those that a person made, so only a header gives them.
    pub(super) fn take_places(&mut self) -> Vec<String> {
        let header = self.header;
        std::mem::take(&mut self.places).into_iter().filter(|n| header || n.starts_with('_')).collect()
    }

    /// Text in the instruction of a field: a part of it, and no text of the page.
    pub(super) fn hidden_child(&mut self, rpr: Option<&Node>, c: &Node) {
        let Some(k) = self.cover() else { return };
        let inner = self.fields.len() - 1 > k && self.fields[self.fields.len() - 1].result;
        let f = &mut self.fields[k];
        f.xml.push_str(&run_with(rpr, c));
        if inner && c.name == "w:t" {
            f.instr.push_str(&c.text);
        }
    }

    pub(super) fn instruction(&mut self, rpr: Option<&Node>, c: &Node) {
        let Some(k) = self.cover() else { return };
        let top = self.fields.len() - 1;
        let f = &mut self.fields[k];
        f.xml.push_str(&run_with(rpr, c));
        if k == top {
            f.instr.push_str(&c.text);
        }
    }

    /// A w:fldSimple, whose content is its result.
    pub(super) fn simple(&mut self, n: &Node) {
        let instr = n.attr("w:instr").unwrap_or("").to_string();
        let begin = Node { name: "w:fldChar".into(), attrs: vec![("w:fldCharType".into(), "begin".into())], ..Default::default() };
        let mut code = Node { name: "w:instrText".into(), ..Default::default() };
        code.text = instr.clone();
        let xml = format!("{}{}", run_with(None, &begin), run_with(None, &code));
        self.fields.push(Field { begin, xml, instr, result: false, number: false, code: None, link: None });
        if self.cover() == Some(self.fields.len() - 1) {
            self.start_result();
        }
    }

    pub(super) fn simple_end(&mut self) {
        self.fields.pop();
    }

    /// Small letters over the text that comes next (`w:ruby`), up to `simple_end`. False: the text is part of a field that does
    /// not show it.
    pub(super) fn ruby(&mut self, run: &Node, text: &str) -> bool {
        let Some(n) = run.child("w:ruby") else { return false };
        if !self.shows() {
            return false;
        }
        let mut xml = String::from("<w:r>");
        run.child("w:rPr").into_iter().for_each(|p| p.to_mixed_xml(&mut xml));
        xml.push_str("<w:ruby>");
        n.child("w:rubyPr").into_iter().chain(n.child("w:rt")).for_each(|p| p.to_mixed_xml(&mut xml));
        xml.push_str("<w:rubyBase>");
        let align = n.child("w:rubyPr").and_then(|p| p.child("w:rubyAlign")).and_then(|a| a.attr("w:val")).unwrap_or("distributeSpace");
        let code = Code { xml, align: crate::doc::asian::align_of(align), parent: self.code(), ..Code::ruby(text) };
        self.fields.push(Field { begin: Node::default(), xml: String::new(), instr: String::new(), result: true, number: false, code: Some(Arc::new(code)), link: None });
        true
    }

    fn start_result(&mut self) {
        let parent = self.fields[..self.fields.len() - 1].iter().rev().find_map(|f| f.code.clone());
        let Some(f) = self.fields.last_mut() else { return };
        f.result = true;
        let name = f.instr.split_whitespace().next().unwrap_or("").to_uppercase();
        if name == "HYPERLINK" {
            f.link = link_of(&f.instr);
            if f.link.is_some() {
                return;
            }
        }
        f.code = Some(Arc::new(Code { instr: f.instr.trim().to_string(), xml: f.xml.clone(), parent, ..Default::default() }));
    }

    pub(super) fn step(&mut self, rpr: Option<&Node>, c: &Node) -> Step {
        if !self.good.contains(&address(c)) {
            return Step::Next;
        }
        let page = |f: &Field| match f.instr.split_whitespace().next().unwrap_or("").to_uppercase().as_str() {
            "PAGE" => Some(notes::PAGE),
            "NUMPAGES" | "SECTIONPAGES" => Some(notes::PAGES),
            _ => None,
        };
        match c.attr("w:fldCharType") {
            Some("begin") => {
                if let Some(k) = self.cover() {
                    self.fields[k].xml.push_str(&run_with(rpr, c));
                }
                let xml = run_with(rpr, c);
                self.fields.push(Field { begin: c.clone(), xml, instr: String::new(), result: false, number: false, code: None, link: None });
                Step::Next
            }
            Some("separate") => {
                let top = self.fields.len().saturating_sub(1);
                match self.cover() {
                    Some(k) if k == top => {
                        if let Some(t) = page(&self.fields[k]).filter(|_| self.header) {
                            (self.fields[k].result, self.fields[k].number) = (true, true);
                            return Step::Text(t.to_string(), None);
                        }
                        self.start_result();
                    }
                    Some(k) => {
                        self.fields[k].xml.push_str(&run_with(rpr, c));
                        self.fields[top].result = true;
                    }
                    None => {}
                }
                Step::Next
            }
            Some("end") => {
                let top = self.fields.len().saturating_sub(1);
                let cover = self.cover();
                let Some(f) = self.fields.pop() else { return Step::Next };
                match cover {
                    Some(k) if k == top => {
                        if let Some(t) = page(&f).filter(|_| self.header) {
                            return Step::Text(t.to_string(), None);
                        }
                        let text = made(&f.instr, &f.begin);
                        if text.is_empty() {
                            return Step::Hidden(format!("{}{END}", f.xml));
                        }
                        let code = Code { instr: f.instr.trim().to_string(), xml: f.xml, made: Some(text.clone()), parent: self.code(), ..Default::default() };
                        Step::Text(text, Some(Arc::new(code)))
                    }
                    Some(k) => {
                        self.fields[k].xml.push_str(&run_with(rpr, c));
                        Step::Next
                    }
                    None => {
                        // Nothing holds the field: its result is empty. A form field shows its state then, any other shows nothing.
                        let Some(code) = f.code.filter(|c| Arc::strong_count(c) == 1) else { return Step::Next };
                        let name = code.name();
                        let text = if matches!(name.as_str(), "FORMCHECKBOX" | "FORMDROPDOWN") { made(&f.instr, &f.begin) } else { String::new() };
                        if text.is_empty() {
                            return Step::Hidden(format!("{}{SEPARATE}{END}", f.xml));
                        }
                        Step::Text(text.clone(), Some(Arc::new(Code { made: Some(text), ..(*code).clone() })))
                    }
                }
            }
            _ => Step::Next,
        }
    }
}

fn address<T>(n: &T) -> usize {
    std::ptr::from_ref(n) as usize
}

const SEPARATE: &str = "<w:r><w:fldChar w:fldCharType=\"separate\"/></w:r>";
const RUBY_END: &str = "</w:rubyBase></w:ruby></w:r>";
const END: &str = "<w:r><w:fldChar w:fldCharType=\"end\"/></w:r>";

/// What stands before and after a run in the new file, and what takes its place.
#[derive(Default)]
pub(super) struct Around {
    pub(super) before: String,
    pub(super) after: String,
    pub(super) instead: Option<String>,
}

/// The fields and bookmarks of a story, by the address of the runs. `bookmarks`: those that the document has, with their
/// paragraph (none in a header, where only the hidden ones stay). `comments`: the key and the number of each.
pub(super) fn around(ps: &[Para], bookmarks: &[Bookmark], comments: &[(&str, u32)]) -> (HashMap<usize, Around>, HashSet<String>) {
    let mut out = HashMap::new();
    let mut done = HashSet::new();
    let mut texts = HashMap::new();
    // A field that has pieces in more than one story is none.
    fn stories<'a>(ps: &'a [Para], top: Option<usize>, out: &mut Vec<Vec<(usize, &'a Run)>>) {
        let k = out.len();
        out.push(Vec::new());
        for (i, p) in ps.iter().enumerate() {
            let at = top.unwrap_or(i);
            out[k].extend(p.runs.iter().filter(|r| !r.text.is_empty()).map(|r| (at, r)));
            p.table.iter().flat_map(|t| &t.rich).for_each(|(_, ps)| stories(ps, Some(at), out));
        }
    }
    let mut all = Vec::new();
    stories(ps, None, &mut all);
    let mut number = 700 + bookmarks.len();
    /// The stretches of runs next to each other that have a thing.
    fn stretches<K: std::hash::Hash + Eq + Clone>(runs: &[(usize, &Run)], of: &dyn Fn(&Run) -> Vec<K>) -> Vec<(K, usize, usize)> {
        let mut out: Vec<(K, usize, usize)> = Vec::new();
        let mut last: HashMap<K, usize> = HashMap::new();
        for (i, (_, r)) in runs.iter().enumerate() {
            for k in of(r) {
                match last.get(&k).copied() {
                    Some(at) if out[at].2 + 1 == i => out[at].2 = i,
                    _ => {
                        last.insert(k.clone(), out.len());
                        out.push((k, i, i));
                    }
                }
            }
        }
        out
    }
    let chain = |r: &Run| -> Vec<Arc<Code>> {
        let mut l: Vec<Arc<Code>> = std::iter::successors(r.code.clone(), |c| c.parent.clone()).collect();
        l.reverse();
        l
    };
    // The same text in each stretch: the field was copied. Another text: a part was copied or cut off, and only the longest
    // stretch is the field.
    let mut codes = Vec::new();
    for (s, runs) in all.iter().enumerate() {
        for (k, a, b) in stretches(runs, &|r| chain(r).iter().map(|c| Arc::as_ptr(c) as usize).collect()) {
            let text: String = runs[a..=b].iter().map(|r| r.1.text.as_str()).collect();
            texts.entry(k).or_insert_with(Vec::new).push(text);
            codes.push((s, k, a, b));
        }
    }
    let by_ptr: HashMap<usize, Arc<Code>> = all.iter().flatten().flat_map(|(_, r)| chain(r)).map(|c| (Arc::as_ptr(&c) as usize, c)).collect();
    for (s, k, a, b) in codes {
        let runs = &all[s];
        let Some(code) = by_ptr.get(&k) else { continue };
        if let Some(t) = &code.made {
            for (_, r) in &runs[a..=b] {
                if r.text == *t {
                    out.entry(address(*r)).or_insert_with(Around::default).instead = Some(format!("{}{END}", code.xml));
                } else if let (Some(new), Some(_)) = (tick(&r.text), tick(t)) {
                    out.entry(address(*r)).or_insert_with(Around::default).instead = Some(format!("{}{END}", ticked(&code.xml, new)));
                }
            }
            continue;
        }
        let text: String = runs[a..=b].iter().map(|r| r.1.text.as_str()).collect();
        if texts.get(&k).is_some_and(|l| l.iter().any(|t| t.len() > text.len())) {
            continue;
        }
        let (before, after) = match code.ruby_text() {
            Some(t) => (
                crate::doc::asian::ruby_xml(code, t, runs[a].1.size),
                RUBY_END,
            ),
            None => (format!("{}{SEPARATE}", code.xml), END),
        };
        out.entry(address(runs[a].1)).or_insert_with(Around::default).before.push_str(&before);
        out.entry(address(runs[b].1)).or_insert_with(Around::default).after.insert_str(0, after);
    }
    for runs in &all {
        for (name, a, b) in stretches(runs, &|r| r.marks.iter().flat_map(|m| m.iter().cloned()).collect()) {
            if is_mark(&name) {
                if let Some((_, id)) = comments.iter().find(|c| mark_of(c.0) == name).filter(|_| done.insert(name.clone())) {
                    out.entry(address(runs[a].1)).or_insert_with(Around::default).before.push_str(&format!("<w:commentRangeStart w:id=\"{id}\"/>"));
                    out.entry(address(runs[b].1)).or_insert_with(Around::default).after.push_str(&format!("<w:commentRangeEnd w:id=\"{id}\"/><w:r><w:commentReference w:id=\"{id}\"/></w:r>"));
                }
                continue;
            }
            let there = name.starts_with('_') || bookmarks.iter().any(|m| m.name == name && m.para == Some(runs[a].0));
            if !there || !done.insert(name.clone()) {
                continue;
            }
            number += 1;
            out.entry(address(runs[a].1)).or_insert_with(Around::default).before.insert_str(0, &format!("<w:bookmarkStart w:id=\"{number}\" w:name=\"{}\"/>", esc(&name)));
            out.entry(address(runs[b].1)).or_insert_with(Around::default).after.push_str(&format!("<w:bookmarkEnd w:id=\"{number}\"/>"));
        }
    }
    (out, done)
}

/// Whether a box is ticked, for the one character of a check box.
fn tick(t: &str) -> Option<bool> {
    match t { "☐" => Some(false), "☒" | "☑" => Some(true), _ => None }
}

fn ticked(xml: &str, on: bool) -> String {
    let new = format!("<w:checked w:val=\"{}\"/>", i32::from(on));
    let old = xml.find("<w:checked").and_then(|a| Some((a, a + xml[a..].find('>')? + 1)));
    match (old, xml.find("</w:checkBox>")) {
        (Some((a, b)), _) => format!("{}{new}{}", &xml[..a], &xml[b..]),
        (None, Some(at)) => format!("{}{new}{}", &xml[..at], &xml[at..]),
        _ => xml.to_string(),
    }
}
