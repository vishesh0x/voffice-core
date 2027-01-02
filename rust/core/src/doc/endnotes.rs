//! Endnote marks. An endnote is marked in the text by its number in superscript lowercase Roman numerals (ⁱ, ⁱⁱ, ⁱᵛ...),
//! as Word and Writer number endnotes. Footnote marks are superscript digits (`notes`), so the two kinds never mix and the
//! text needs nothing special. `Doc::endnotes` holds the endnotes in order.

use super::{lists, notes};

/// The Roman digits and the superscript letters that stand for them.
const LETTERS: [(char, char); 7] = [('i', 'ⁱ'), ('v', 'ᵛ'), ('x', 'ˣ'), ('l', 'ˡ'), ('c', 'ᶜ'), ('d', 'ᵈ'), ('m', 'ᵐ')];

pub fn is_mark_char(c: char) -> bool {
    LETTERS.iter().any(|&(_, s)| s == c)
}

/// The mark of endnote `n` (1-based): ⁱ, ⁱⁱ, ⁱⁱⁱ, ⁱᵛ...
pub fn sup(n: usize) -> String {
    lists::roman(n.min(3999) as i32).chars().map(|c| LETTERS.iter().find(|&&(r, _)| r == c).map_or(c, |&(_, s)| s)).collect()
}

/// The number a mark stands for, or 0 when it is not a Roman numeral written the usual way ("ⁱⁱⁱⁱ" is 0).
pub fn number(mark: &str) -> i64 {
    let plain: String = match mark.chars().map(|c| LETTERS.iter().find(|&&(_, s)| s == c).map(|&(r, _)| r)).collect::<Option<String>>() {
        Some(p) if !p.is_empty() && p.len() <= 15 => p,
        _ => return 0,
    };
    let val = |c: char| match c {
        'i' => 1,
        'v' => 5,
        'x' => 10,
        'l' => 50,
        'c' => 100,
        'd' => 500,
        _ => 1000,
    };
    let cs: Vec<i32> = plain.chars().map(val).collect();
    let mut n = 0i32;
    for (k, &v) in cs.iter().enumerate() {
        if cs.get(k + 1).is_some_and(|&next| next > v) {
            n -= v;
        } else {
            n += v;
        }
    }
    if n < 1 || lists::roman(n) != plain {
        return 0;
    }
    n as i64
}

/// Plain pieces and endnote marks of endnotes 1..=count (other superscript letters stay text), as (text, endnote).
pub fn split(text: &str, count: usize) -> Vec<(String, usize)> {
    if count == 0 || !text.chars().any(is_mark_char) {
        return vec![(text.to_string(), 0)];
    }
    let mut out = Vec::new();
    let b: Vec<(usize, char)> = text.char_indices().collect();
    let (mut at, mut i) = (0usize, 0usize);
    while i < b.len() {
        if !is_mark_char(b[i].1) {
            i += 1;
            continue;
        }
        let s = i;
        while i < b.len() && is_mark_char(b[i].1) {
            i += 1;
        }
        let (from, to) = (b[s].0, if i < b.len() { b[i].0 } else { text.len() });
        let n = number(&text[from..to]);
        if n < 1 || n > count as i64 {
            continue;
        }
        if from > at {
            out.push((text[at..from].to_string(), 0));
        }
        out.push((text[from..to].to_string(), n as usize));
        at = to;
    }
    if at < text.len() || out.is_empty() {
        out.push((text[at..].to_string(), 0));
    }
    out
}

/// A note mark in the text: a footnote or an endnote, by its 1-based number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoteRef {
    Text,
    Foot(usize),
    End(usize),
}

/// Plain pieces, footnote marks of footnotes 1..=foot and endnote marks of endnotes 1..=end. With no endnotes the pieces
/// are the same as `notes::split` gives.
pub fn split_all(text: &str, foot: usize, end: usize) -> Vec<(String, NoteRef)> {
    let mut out = Vec::new();
    for (t, n) in notes::split(text, foot) {
        if n > 0 {
            out.push((t, NoteRef::Foot(n)));
            continue;
        }
        for (u, e) in split(&t, end) {
            out.push((u, if e > 0 { NoteRef::End(e) } else { NoteRef::Text }));
        }
    }
    out
}

/// `split_all` for a file: nothing stands there between two marks.
pub fn split_for_file(text: &str, foot: usize, end: usize) -> Vec<(String, NoteRef)> {
    let mut all = split_all(text, foot, end);
    let lone: Vec<bool> = (0..all.len()).map(|i| all[i].1 == NoteRef::Text && all[i].0.chars().eq([notes::JOIN]) && i > 0 && i + 1 < all.len()).collect();
    let mut i = 0;
    all.retain(|_| { i += 1; !lone[i - 1] });
    all
}

/// The text with the mark of endnote `k` (of `count`) taken out and the marks of later endnotes moved down by one.
pub fn remove_mark(text: &str, count: usize, k: usize) -> String {
    split(text, count)
        .into_iter()
        .map(|(t, n)| match n {
            0 => t,
            n if n == k => String::new(),
            n if n > k => sup(n - 1),
            _ => t,
        })
        .collect()
}

/// The text with each endnote mark moved on by `by` (mail merge: the second copy's ⁱ becomes the note after the first copy's).
pub fn shift_marks(text: &str, count: usize, by: usize) -> String {
    split(text, count).into_iter().map(|(t, n)| if n == 0 { t } else { sup(n + by) }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marks_count_in_roman_numerals() {
        assert_eq!(sup(1), "ⁱ");
        assert_eq!(sup(4), "ⁱᵛ");
        assert_eq!(sup(9), "ⁱˣ");
        assert_eq!(sup(14), "ˣⁱᵛ");
        for n in 1..400 {
            assert_eq!(number(&sup(n)), n as i64, "{n}");
        }
        assert_eq!(number("ⁱⁱⁱⁱ"), 0);
        assert_eq!(number("ᵛᵛ"), 0);
        assert_eq!(number(""), 0);
        assert_eq!(number("ⁱa"), 0);
    }

    #[test]
    fn split_keeps_other_letters_and_far_numbers() {
        assert_eq!(split("aⁱ b", 1), vec![("a".to_string(), 0), ("ⁱ".to_string(), 1), (" b".to_string(), 0)]);
        assert_eq!(split("aⁱⁱ b", 1), vec![("aⁱⁱ b".to_string(), 0)]);
        assert_eq!(split("xⁱ", 0), vec![("xⁱ".to_string(), 0)]);
        let all = split_all("a¹bⁱ", 1, 1);
        assert_eq!(all, vec![("a".into(), NoteRef::Text), ("¹".into(), NoteRef::Foot(1)), ("b".into(), NoteRef::Text), ("ⁱ".into(), NoteRef::End(1))]);
    }

    #[test]
    fn remove_and_shift() {
        assert_eq!(remove_mark("aⁱ bⁱⁱ cⁱⁱⁱ", 3, 2), "aⁱ b cⁱⁱ");
        assert_eq!(shift_marks("aⁱ bⁱⁱ", 2, 2), "aⁱⁱⁱ bⁱᵛ");
    }
}
