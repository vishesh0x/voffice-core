//! Comments on slides.
//!
//! A .pptx file has one of two forms: the old one (`ppt/comments/comment1.xml` and `ppt/commentAuthors.xml`), which all versions of
//! PowerPoint read, and the one of Microsoft 365 (`modernComment_...xml` and `ppt/authors.xml`), which has states. A new comment takes
//! the form that the file has; a file without comments gets the old one. In an .odp file a comment is an element of its page.

/// A comment on a slide, or an answer to one.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct SlideComment {
    /// Empty: a new one.
    pub id: String,
    /// The comment that this one answers. Empty: none.
    pub parent: String,
    pub author: String,
    pub initials: String,
    /// "2027-01-02T08:00:00": the time of the clock on the wall where it was written. With "Z" or "+05:30" at its end the zone is known.
    pub date: String,
    pub text: String,
    /// The place of its mark, as parts of the slide.
    pub x: Option<f32>,
    pub y: Option<f32>,
    pub done: bool,
}

impl SlideComment {
    /// The initials that it has, or those of the name.
    pub fn short(&self) -> String {
        if self.initials.is_empty() {
            self.author.split_whitespace().filter_map(|w| w.chars().next()).take(3).flat_map(char::to_uppercase).collect()
        } else {
            self.initials.clone()
        }
    }
}

/// `all` with each answer under its comment. One whose comment is not there is a comment itself.
pub(crate) fn in_order(all: Vec<SlideComment>) -> Vec<SlideComment> {
    use std::collections::HashMap;
    // An answer to an answer belongs to the first comment.
    let up: HashMap<String, String> = all.iter().filter(|c| !c.parent.is_empty() && c.parent != c.id).map(|c| (c.id.clone(), c.parent.clone())).collect();
    let known: std::collections::HashSet<String> = all.iter().map(|c| c.id.clone()).collect();
    let root = |id: &str| {
        let mut at = id.to_string();
        for _ in 0..100 {
            match up.get(&at).filter(|p| known.contains(*p)) {
                Some(p) => at = p.clone(),
                None => return at,
            }
        }
        id.to_string()
    };
    let (mut first, mut answers): (Vec<SlideComment>, HashMap<String, Vec<SlideComment>>) = (Vec::new(), HashMap::new());
    for mut c in all {
        let r = root(&c.id);
        if r == c.id {
            c.parent = String::new();
            first.push(c);
        } else {
            c.parent = r.clone();
            answers.entry(r).or_default().push(c);
        }
    }
    first
        .into_iter()
        .flat_map(|c| {
            let of = answers.remove(&c.id).unwrap_or_default();
            std::iter::once(c).chain(of)
        })
        .collect()
}

/// Puts the comments of `from` into `package`, the same deck in the other format.
pub fn carry(from: &dyn super::model::DeckEditor, package: Vec<u8>, odp: bool) -> Vec<u8> {
    let slides = (0..).map(|i| from.comments(i)).take(from.slide_count()).collect::<Vec<_>>();
    if slides.iter().all(Vec::is_empty) {
        return package;
    }
    let Ok(entries) = super::model::read_entries(&package) else { return package };
    let mut to: Box<dyn super::model::DeckEditor> = if odp { Box::new(super::odp::OdpDoc::new(entries)) } else { Box::new(super::pptx::PptxDoc::new(entries)) };
    for (i, all) in slides.into_iter().enumerate() {
        let mut ids = std::collections::HashMap::new();
        for c in all {
            let old = c.id.clone();
            let parent = ids.get(&c.parent).cloned().unwrap_or_default();
            if let Some(id) = to.put_comment(i as i32, &SlideComment { id: String::new(), parent, ..c }) {
                ids.insert(old, id);
            }
        }
    }
    to.write()
}

/// A date and its zone in minutes from UTC.
fn zone(date: &str) -> (&str, Option<i64>) {
    if let Some(d) = date.strip_suffix('Z') {
        return (d, Some(0));
    }
    let at = date.len().wrapping_sub(6);
    match (date.get(..at), date.get(at..)) {
        (Some(d), Some(z)) if d.contains('T') && z.as_bytes()[3] == b':' && matches!(z.as_bytes()[0], b'+' | b'-') => {
            let n = |s: &str| s.parse::<i64>().ok();
            match (n(&z[1..3]), n(&z[4..6])) {
                (Some(h), Some(m)) => (d, Some((h * 60 + m) * if z.starts_with('-') { -1 } else { 1 })),
                _ => (date, None),
            }
        }
        _ => (date, None),
    }
}

/// The time of the clock on the wall, without its zone.
pub(crate) fn wall(date: &str) -> String {
    zone(date).0.to_string()
}

/// The time in UTC with parts of a second, without its zone.
pub(crate) fn utc(date: &str) -> String {
    let (d, z) = zone(date);
    let num = |r: std::ops::Range<usize>| d.get(r).and_then(|s| s.parse::<i64>().ok());
    let (Some(y), Some(mo), Some(day), Some(h), Some(mi), Some(s)) = (num(0..4), num(5..7), num(8..10), num(11..13), num(14..16), num(17..19)) else { return d.to_string() };
    let all = crate::numfmt::days_from_civil(y, mo, day) * 1440 + h * 60 + mi - z.unwrap_or(0);
    let (y, mo, day) = crate::numfmt::civil(all.div_euclid(1440));
    let (t, part) = (all.rem_euclid(1440), d.get(19..).filter(|p| p.starts_with('.')).unwrap_or(".000"));
    format!("{y:04}-{mo:02}-{day:02}T{:02}:{:02}:{s:02}{part}", t / 60, t % 60)
}
