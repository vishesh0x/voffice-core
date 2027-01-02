//! "Update fields" for an app that has the document as its own data (`documents_core::doc::fields`).

use crate::doc::{doc_out_kept, doc_whole, DocData, DocKept};
use documents_core::doc::{fields, Para};
use documents_core::edit::word::WordEdit;

/// What only the app knows, for the fields of a document.
#[derive(uniffi::Record, Debug, Clone, PartialEq, Default)]
pub struct DocFieldFacts {
    /// The time on the clock of the user as seconds since 1970 (the time there, not in UTC).
    pub now: i64,
    /// The name of the file, without its folder.
    pub file: String,
    /// The page of each paragraph, and how many pages there are. Empty and 0: not known.
    pub pages: Vec<u32>,
    pub count: u32,
    /// The date and the time as the user writes them.
    pub short_date: String,
    pub short_time: String,
    /// The names of the months, and of the days from Monday, in the language of the app, and their short forms.
    pub months: Vec<String>,
    pub days: Vec<String>,
    pub short_months: Vec<String>,
    pub short_days: Vec<String>,
}

#[derive(uniffi::Record)]
pub struct DocFieldsEnd {
    /// The document has fields that can be new.
    pub found: bool,
    pub changed: u32,
    /// The document with the new fields. None: nothing changed.
    pub doc: Option<DocData>,
}

/// The pages for all paragraphs: the document has those with pictures that the app could not read again.
fn pages_of_all(pages: Vec<u32>, sent: &[(String, bool)], all: &[Para]) -> Vec<u32> {
    if pages.is_empty() || pages.len() == all.len() {
        return pages;
    }
    let (mut k, mut more) = (0, all.len().saturating_sub(sent.len()));
    let page = |k: usize| pages.get(k).or(pages.last()).copied().unwrap_or(1);
    all.iter()
        .map(|p| {
            let same = sent.get(k).is_some_and(|s| s.0 == p.text() && (s.1 || p.image.is_none()));
            if more > 0 && !same {
                more -= 1;
                return page(k);
            }
            k += 1;
            page(k - 1)
        })
        .collect()
}

/// The document with its fields as they are now. `dates`: only the dates and times, as for a file that opens.
#[uniffi::export]
pub fn doc_update_fields(doc: DocData, facts: DocFieldFacts, dates: bool) -> DocFieldsEnd {
    let sent: Vec<(String, bool)> = doc.paras.iter().map(|p| (p.runs.iter().map(|r| r.text.as_str()).collect(), p.image.is_some())).collect();
    let whole = doc_whole(doc);
    if !fields::any(&whole.paras) {
        return DocFieldsEnd { found: false, changed: 0, doc: None };
    }
    let f = facts;
    let facts = fields::Facts {
        now: f.now as f64 / 86400.0 + 25569.0,
        file: f.file,
        pages: pages_of_all(f.pages, &sent, &whole.paras),
        count: f.count,
        short_date: f.short_date,
        short_time: f.short_time,
        months: f.months,
        days: f.days,
        short_months: f.short_months,
        short_days: f.short_days,
    };
    let mut ed = WordEdit::new(whole);
    let n = if dates { ed.update_dates(&facts) } else { ed.update_fields(&facts) };
    DocFieldsEnd { found: true, changed: n as u32, doc: (n > 0).then(|| doc_out_kept(ed.doc)) }
}

#[uniffi::export]
impl DocKept {
    /// Whether the file has a date or a time of today: an app then asks for `doc_update_fields` with `dates`.
    pub fn has_dates(&self) -> bool {
        fields::any_date(&self.doc.paras)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use documents_core::doc::{docx, Code, Doc, Looks, PStyle, Run};

    #[test]
    fn fields_are_new_and_stay_fields() {
        let f = |instr: &str, old: &str| {
            let xml = format!("<w:r><w:fldChar w:fldCharType=\"begin\"/></w:r><w:r><w:instrText xml:space=\"preserve\"> {} </w:instrText></w:r>", instr.replace('"', "&quot;"));
            Run { code: Some(std::sync::Arc::new(Code { instr: instr.into(), xml, ..Default::default() })), ..Run::plain(old) }
        };
        let d = Doc::new(vec![Para::new(PStyle::Body, vec![Run::plain("On "), f("DATE \\@ \"d MMM yyyy\"", "1 May 2001"), Run::plain(" page "), f("PAGE", "9")])], Looks::default_looks());
        let file = docx::write(&d);
        let open = || doc_out_kept(docx::read_whole(&file, false, true).unwrap());
        // 2 January 2027, 12:00.
        let facts = DocFieldFacts { now: 1_798_891_200, pages: vec![3], count: 3, ..Default::default() };
        let text = |d: &DocData| d.paras[0].runs.iter().map(|r| r.text.as_str()).collect::<String>();
        assert!(open().kept.unwrap().has_dates());
        let a = doc_update_fields(open(), facts.clone(), true);
        assert_eq!((a.found, a.changed, text(a.doc.as_ref().unwrap())), (true, 1, "On 2 Jan 2027 page 9".to_string()));
        let b = doc_update_fields(a.doc.unwrap(), facts.clone(), false).doc.unwrap();
        assert_eq!(text(&b), "On 2 Jan 2027 page 3");
        assert!(doc_update_fields(b.clone(), facts.clone(), false).doc.is_none());
        let back = docx::read_whole(&docx::write(&doc_whole(b)), false, true).unwrap();
        assert_eq!(back.paras[0].runs.iter().filter_map(|r| r.code.as_ref()).map(|c| c.name()).collect::<Vec<_>>(), ["DATE", "PAGE"]);
        let p = |t: &str| Para::text_para(PStyle::Body, t);
        let pic = Para { image: Some(documents_core::doc::Image { bytes: vec![], ext: "png".into(), w: 1, h: 1, frac: 0.5, crop_l: 0.0, crop_t: 0.0, crop_r: 0.0, crop_b: 0.0, rotation: 0, wrap: 0 }), ..p("") };
        assert_eq!(pages_of_all(vec![1, 2, 3], &[("a".into(), false), ("".into(), false), ("b".into(), false)], &[p("a"), pic, p(""), p("b")]), [1, 2, 2, 3]);
        let none = doc_update_fields(doc_out_kept(Doc::new(vec![Para::text_para(PStyle::Body, "x")], Looks::default_looks())), facts, false);
        assert!(!none.found && none.doc.is_none());
    }
}
