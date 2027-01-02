//! Looks of Japanese and Chinese text for the apps (`documents_core::doc::asian`): small letters over the text, two lines in one,
//! letters one over the other, a sign around a letter, and text that fits a width.

use crate::doc::DocRun;
use documents_core::doc::{asian as a, Run};

/// Where small letters stand over a text that is wider.
#[derive(uniffi::Enum, Debug, Clone, Copy, PartialEq)]
pub enum DocAsianAlign {
    Spread,
    Center,
    Left,
    Right,
}

#[derive(uniffi::Enum, Debug, Clone, PartialEq)]
pub enum DocAsianLook {
    /// Small letters over the text. `size` and `raise` (from line to line) in points; 0: half the size of the text, just over it.
    Ruby { text: String, size: f32, raise: f32, align: DocAsianAlign, below: bool },
    /// The text in two lines of half the size, in the height of one, between two signs.
    TwoLines { open: String, close: String },
    /// Two lines of small letters in the place of one; the first one has `first` letters.
    Stacked { first: u32 },
    /// The first `sign` letters are a sign around the others.
    Around { sign: u32 },
    /// The text takes this width in points.
    Fit { width: f32 },
}

/// Runs next to each other with one `group` have the look together.
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct DocAsian {
    pub group: u32,
    pub look: DocAsianLook,
}

fn look(x: a::Asian) -> DocAsianLook {
    match x {
        a::Asian::Ruby { text, size, raise, align, below } => DocAsianLook::Ruby {
            text,
            size,
            raise,
            align: match align {
                a::Align::Spread => DocAsianAlign::Spread,
                a::Align::Center => DocAsianAlign::Center,
                a::Align::Left => DocAsianAlign::Left,
                a::Align::Right => DocAsianAlign::Right,
            },
            below,
        },
        a::Asian::TwoLines { open, close } => DocAsianLook::TwoLines { open, close },
        a::Asian::Stacked { first } => DocAsianLook::Stacked { first: first as u32 },
        a::Asian::Around { sign } => DocAsianLook::Around { sign: sign as u32 },
        a::Asian::Fit { width, .. } => DocAsianLook::Fit { width },
    }
}

/// What the runs of a paragraph have of these looks.
pub(crate) fn of(l: &[Run]) -> Vec<Option<DocAsian>> {
    let (mut group, mut last) = (0, None);
    l.iter()
        .map(|r| {
            let x = a::of(r);
            let key = x.as_ref().map(|x| (r.code.as_ref().map(std::sync::Arc::as_ptr), x.clone()));
            if key.is_some() && key != last {
                group += 1;
            }
            last = key;
            Some(DocAsian { group, look: look(x?) })
        })
        .collect()
}

/// The look as one of the marks of a run, so that it goes with its letters through the work on the text, and back.
pub(crate) fn mark(x: &DocAsian) -> String {
    let (kind, rest) = match &x.look {
        DocAsianLook::Ruby { text, size, raise, align, below } => ("r", format!("{size}\u{1f}{raise}\u{1f}{}\u{1f}{}\u{1f}{text}", *align as u8, u8::from(*below))),
        DocAsianLook::TwoLines { open, close } => ("t", format!("{open}\u{1f}{close}")),
        DocAsianLook::Stacked { first } => ("s", first.to_string()),
        DocAsianLook::Around { sign } => ("a", sign.to_string()),
        DocAsianLook::Fit { width } => ("f", width.to_string()),
    };
    format!("\u{1}asian\u{1f}{}\u{1f}{kind}\u{1f}{rest}", x.group)
}

pub(crate) fn of_mark(r: &Run) -> Option<DocAsian> {
    let t = r.marks.as_ref()?.iter().find_map(|m| m.strip_prefix("\u{1}asian\u{1f}"))?;
    let p: Vec<&str> = t.split('\u{1f}').collect();
    let at = |i: usize| p.get(i).copied().unwrap_or("");
    let n = |i: usize| at(i).parse::<f32>().unwrap_or(0.0);
    let look = match at(1) {
        "r" => DocAsianLook::Ruby {
            text: p.get(6..)?.join("\u{1f}"),
            size: n(2),
            raise: n(3),
            align: [DocAsianAlign::Spread, DocAsianAlign::Center, DocAsianAlign::Left, DocAsianAlign::Right][(n(4) as usize).min(3)],
            below: at(5) == "1",
        },
        "t" => DocAsianLook::TwoLines { open: at(2).into(), close: at(3).into() },
        "s" => DocAsianLook::Stacked { first: n(2) as u32 },
        "a" => DocAsianLook::Around { sign: n(2) as u32 },
        "f" => DocAsianLook::Fit { width: n(2) },
        _ => return None,
    };
    Some(DocAsian { group: n(0) as u32, look })
}

/// A run with this look and no text. Runs of one group share it.
pub(crate) fn like(x: &DocAsian) -> Run {
    use std::sync::Arc;
    let more = |xml: String| Some(Arc::new(documents_core::doc::More { xml, ..Default::default() }));
    match &x.look {
        DocAsianLook::Ruby { text, align, below, .. } => {
            let align = match align {
                DocAsianAlign::Spread => a::Align::Spread,
                DocAsianAlign::Center => a::Align::Center,
                DocAsianAlign::Left => a::Align::Left,
                DocAsianAlign::Right => a::Align::Right,
            };
            Run { code: Some(Arc::new(documents_core::doc::Code { align, below: *below, ..documents_core::doc::Code::ruby(text) })), ..Run::default() }
        }
        DocAsianLook::TwoLines { open, close } => Run { more: more(a::two_lines_xml(open, close)), ..Run::default() },
        DocAsianLook::Fit { width } => Run { more: more(format!("<w:fitText w:val=\"{}\" w:id=\"{}\"/>", (width * 20.0).round(), x.group)), ..Run::default() },
        // Their text has the letters of both lines: there is nothing else to say.
        DocAsianLook::Stacked { .. } | DocAsianLook::Around { .. } => Run::default(),
    }
}

/// For a file of plain text, which has no small letters: they stand after their text, in brackets, as Word writes them.
pub(crate) fn in_brackets(l: &mut Vec<DocRun>) {
    let mut out: Vec<DocRun> = Vec::with_capacity(l.len());
    let old = std::mem::take(l);
    for (i, r) in old.iter().enumerate() {
        out.push(r.clone());
        if let Some(DocAsian { look: DocAsianLook::Ruby { text, .. }, .. }) = &r.asian {
            if old.get(i + 1).is_none_or(|n| n.asian != r.asian) {
                out.push(DocRun { text: format!("({text})"), asian: None, ..r.clone() });
            }
        }
    }
    *l = out;
}

#[cfg(test)]
mod tests {
    use super::*;
    use documents_core::doc::{asian::Align, docx, odt, Code, Doc, Looks, PStyle, Para};

    #[test]
    fn small_letters_go_over_and_stay_in_the_file() {
        let over = |t: &str, over: &str| Run { code: Some(std::sync::Arc::new(Code { align: Align::Center, ..Code::ruby(over) })), ..Run::plain(t) };
        let d = Doc::new(vec![Para::new(PStyle::Body, vec![Run::plain("a"), over("日本", "にほん"), Run { b: true, ..over("語", "ご") }])], Looks::default_looks());
        let mut m = crate::doc::doc_out_kept(docx::read_whole(&docx::write(&d), false, true).unwrap());
        let of = |m: &crate::DocData| m.paras[0].runs.iter().map(|r| (r.text.clone(), r.asian.clone())).collect::<Vec<_>>();
        let l = of(&m);
        let ruby = |t: &str, raise: f32| DocAsianLook::Ruby { text: t.into(), size: 5.5, raise, align: DocAsianAlign::Center, below: false };
        assert_eq!(l.iter().map(|x| x.1.as_ref().map(|a| a.group)).collect::<Vec<_>>(), [None, Some(1), Some(2)]);
        assert!(matches!(&l[1].1.as_ref().unwrap().look, DocAsianLook::Ruby { text, align: DocAsianAlign::Center, .. } if text == "にほん"), "{l:?}");
        // The work on the text in the core keeps them with their letters.
        let mut runs = m.paras[0].runs.clone();
        for t in ["a日本語", "ab日本語", "ab日国本語", "ab日国本語c"] {
            runs = crate::core_more::runs_edit(runs, t.into(), None);
        }
        assert_eq!(runs.iter().map(|r| (r.text.as_str(), r.asian.is_some())).collect::<Vec<_>>(), [("ab", false), ("日国本", true), ("語", true), ("c", false)]);
        for x in [DocAsian { group: 3, look: ruby("x", 9.5) }, DocAsian { group: 1, look: DocAsianLook::TwoLines { open: "(".into(), close: ")".into() } }, DocAsian { group: 2, look: DocAsianLook::Fit { width: 72.5 } }] {
            assert_eq!(of_mark(&Run { marks: Some(std::sync::Arc::new(vec![mark(&x)])), ..Run::default() }), Some(x));
        }
        m.paras[0].runs = runs;
        let t = String::from_utf8(crate::doc_to_text_file(m.clone(), false, 0)).unwrap();
        assert_eq!(t.trim(), "ab日国本(にほん)語(ご)c");
        for back in [docx::read(&docx::write(&crate::doc::doc_whole(m.clone())), false, true).unwrap(), odt::read(&odt::write(&crate::doc::doc_whole(m)), false).unwrap()] {
            let l: Vec<_> = back.paras[0].runs.iter().map(|r| (r.text.as_str(), r.code.as_ref().and_then(|c| c.ruby_text()))).collect();
            assert_eq!(l, [("ab", None), ("日国本", Some("にほん")), ("語", Some("ご")), ("c", None)]);
        }
    }
}
