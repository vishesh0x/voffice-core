//! The order of letters in the text of a PDF page. A page draws letters, each at a place, mostly from left to right also in Arabic and
//! Hebrew; a reader wants them in the order of the text.

use unicode_bidi::BidiClass::{self, *};
use unicode_normalization::UnicodeNormalization;

/// Letters that stand at one place (a letter with its marks, a joined pair), with their extent along the line.
#[derive(Debug, Clone)]
pub(crate) struct Cluster {
    pub text: String,
    /// The glyph that it came from.
    pub glyph: usize,
    pub from: f64,
    pub to: f64,
}

/// What a sign does in the order of a line.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    Left,
    Right,
    Digit,
    /// Between two digits: in every number, and only in numbers that do not follow Arabic letters.
    Joins,
    JoinsWeak,
    /// A percent or money sign at a number, where that does not follow Arabic letters.
    Unit,
    Other,
}

fn class(c: char) -> BidiClass {
    unicode_bidi::bidi_class(c)
}

/// A letter that goes from right to left.
pub(crate) fn is_right(c: char) -> bool {
    matches!(class(c), R | AL)
}

pub(crate) fn has_right(t: &str) -> bool {
    !t.is_ascii() && t.chars().any(is_right)
}

pub(crate) fn is_mark(t: &str) -> bool {
    !t.is_empty() && t.chars().all(|c| class(c) == NSM)
}

fn kind(t: &str) -> Kind {
    let of = |c: char| match class(c) {
        L => Kind::Left,
        R | AL => Kind::Right,
        EN | AN => Kind::Digit,
        CS => Kind::Joins,
        ES => Kind::JoinsWeak,
        ET => Kind::Unit,
        _ => Kind::Other,
    };
    t.chars().map(of).find(|k| matches!(k, Kind::Left | Kind::Right)).or_else(|| t.chars().next().map(of)).unwrap_or(Kind::Other)
}

/// The signs that turn over in text from right to left.
fn turned(c: char) -> Option<char> {
    const PAIRS: [(char, char); 14] = [
        ('(', ')'), ('[', ']'), ('{', '}'), ('<', '>'), ('«', '»'), ('‹', '›'), ('≤', '≥'), ('⟨', '⟩'), ('⟪', '⟫'), ('⟦', '⟧'), ('⁅', '⁆'), ('⁽', '⁾'), ('₍', '₎'), ('﴾', '﴿'),
    ];
    PAIRS.iter().find_map(|(a, b)| if c == *a { Some(*b) } else { Some(*a).filter(|_| c == *b) })
}

fn opens(c: char) -> bool {
    matches!(c, '(' | '[' | '{' | '<' | '«' | '‹' | '⟨' | '⟪' | '⟦' | '⁅' | '⁽' | '₍' | '﴿')
}

/// Which way a line goes, `rights` and `lefts`: how many letters of the page go each way.
pub(crate) fn goes_left(line: &[Cluster], rights: usize, lefts: usize) -> bool {
    let strong = |c: &Cluster| Some(kind(&c.text)).filter(|k| matches!(k, Kind::Left | Kind::Right));
    let ends = |c: Option<&Cluster>| c.is_some_and(|c| matches!(c.text.chars().next(), Some('.' | '!' | '?' | '؟' | ':' | '،')));
    let mut seen = line.iter().filter(|c| !c.text.trim().is_empty());
    // A full stop stands at the end of a line, and no line starts with one.
    let (left_stop, right_stop) = (ends(seen.clone().next()), ends(seen.next_back()));
    match (line.iter().find_map(strong), line.iter().rev().find_map(strong)) {
        (None, None) => false,
        (Some(Kind::Right), Some(Kind::Right)) => left_stop || !right_stop || !line.iter().filter_map(strong).any(|k| k == Kind::Left),
        (Some(Kind::Left), Some(Kind::Left)) => {
            let more: i32 = line.iter().filter_map(strong).map(|k| if k == Kind::Right { 1 } else { -1 }).sum();
            !right_stop && more > 0 && rights > lefts * 3
        }
        _ => if left_stop != right_stop { left_stop } else { rights > lefts },
    }
}

/// Puts a line that is sorted from left to right into the order of its text. With each part: whether it goes to the left.
pub(crate) fn in_order(line: Vec<Cluster>, left: bool) -> Vec<(Cluster, bool)> {
    let kinds: Vec<Kind> = line.iter().map(|c| kind(&c.text)).collect();
    let n = kinds.len();
    // Arabic letters change what belongs to a number. The letter before the number in the text counts: for most lines, any will do.
    let arabic = line.iter().any(|c| c.text.chars().any(|c| class(c) == AL));
    // Numbers first: each goes from left to right.
    let mut blocks: Vec<(Kind, usize, usize)> = Vec::new();
    let mut i = 0;
    while i < n {
        if kinds[i] != Kind::Digit {
            blocks.push((kinds[i], i, i + 1));
            i += 1;
            continue;
        }
        let mut end = i + 1;
        loop {
            let digit = kinds[end - 1] == Kind::Digit && kinds.get(end + 1) == Some(&Kind::Digit);
            match kinds.get(end) {
                Some(Kind::Digit) => end += 1,
                Some(Kind::Joins) if digit => end += 2,
                Some(Kind::JoinsWeak) if digit && !arabic => end += 2,
                Some(Kind::Unit) if !arabic => end += 1,
                _ => break,
            }
        }
        let mut from = i;
        while !arabic && blocks.last().is_some_and(|b| b.0 == Kind::Unit) {
            blocks.pop();
            from -= 1;
        }
        blocks.push((Kind::Digit, from, end));
        i = end;
    }
    // Then the pieces that go against the line: from a letter to the last letter or number that goes the same way.
    let (own, other) = if left { (Kind::Right, Kind::Left) } else { (Kind::Left, Kind::Right) };
    let mut pieces: Vec<(bool, usize, usize)> = Vec::new();
    let mut i = 0;
    while i < blocks.len() {
        // In a line that goes to the left, a number that stands left of such letters can only belong to them.
        let begins = left && blocks[i].0 == Kind::Digit && blocks[i..].iter().map(|b| b.0).find(|k| matches!(k, Kind::Left | Kind::Right)) == Some(other);
        if blocks[i].0 != other && !begins {
            pieces.push((false, i, i + 1));
            i += 1;
            continue;
        }
        let (mut last, mut k) = (i, i + 1);
        while k < blocks.len() && blocks[k].0 != own {
            if blocks[k].0 == other || blocks[k].0 == Kind::Digit {
                last = k;
            }
            k += 1;
        }
        // In a line that goes to the right, a number at the end of the piece is the next word of the line.
        if !left {
            while blocks[last].0 == Kind::Digit {
                last -= 1;
                while blocks[last].0 != other && blocks[last].0 != Kind::Digit {
                    last -= 1;
                }
            }
        }
        pieces.push((true, i, last + 1));
        i = last + 1;
    }
    // (cluster, whether it goes to the left)
    let mut order: Vec<(usize, bool)> = Vec::with_capacity(n);
    let list: Box<dyn Iterator<Item = &(bool, usize, usize)>> = if left { Box::new(pieces.iter().rev()) } else { Box::new(pieces.iter()) };
    for (against, a, b) in list {
        let to_left = left != *against;
        let inner: Box<dyn Iterator<Item = &(Kind, usize, usize)>> = if to_left { Box::new(blocks[*a..*b].iter().rev()) } else { Box::new(blocks[*a..*b].iter()) };
        for (k, from, to) in inner {
            order.extend((*from..*to).map(|c| (c, to_left && *k != Kind::Digit)));
        }
    }
    let mut slots: Vec<Option<Cluster>> = line.into_iter().map(Some).collect();
    order.into_iter().filter_map(|(k, l)| Some((slots[k].take()?, l))).collect()
}

/// Brackets in letters that go to the left: some files name the shape on the page, and some the sign of the text, which is the other
/// one. In the text, a bracket opens before it closes. Where a line does not say it, the other lines of the page do.
pub(crate) fn turn_brackets(lines: &mut [Vec<(Cluster, bool)>]) {
    let pairs = |line: &[(Cluster, bool)], turn: bool| {
        let (mut open, mut n) = (Vec::new(), 0i32);
        for c in line.iter().filter(|(_, l)| *l).filter_map(|(c, _)| c.text.chars().next()) {
            let Some(other) = turned(c) else { continue };
            let (c, other) = if turn { (other, c) } else { (c, other) };
            if opens(c) {
                open.push(other);
            } else if open.pop() == Some(c) {
                n += 1;
            }
        }
        n
    };
    let says: Vec<i32> = lines.iter().map(|l| pairs(l, true) - pairs(l, false)).collect();
    let page: i32 = says.iter().sum();
    for (line, own) in lines.iter_mut().zip(says) {
        if own > 0 || own == 0 && page >= 0 {
            for (c, _) in line.iter_mut().filter(|(_, l)| *l) {
                c.text = c.text.chars().map(|c| turned(c).unwrap_or(c)).collect();
            }
        }
    }
}

/// The letters behind shapes such as "ﬁ", a joined Arabic letter or a Hebrew letter with its point.
pub(crate) fn plain(t: String) -> String {
    let shape = |c: char| matches!(c, '\u{FB00}'..='\u{FB06}' | '\u{FB13}'..='\u{FB17}' | '\u{FB1D}'..='\u{FDFC}' | '\u{FE70}'..='\u{FEFC}') && !matches!(c, '\u{FD3E}' | '\u{FD3F}');
    if t.is_ascii() || !t.chars().any(shape) {
        return t;
    }
    let mut out = String::new();
    for c in t.chars() {
        if shape(c) {
            // A vowel sign without a letter has a space in front of it there.
            out.extend(c.nfkc().filter(|c| *c != ' '));
        } else {
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn drawn(line: &str, left: bool) -> String {
        let level = if left { unicode_bidi::Level::rtl() } else { unicode_bidi::Level::ltr() };
        let info = unicode_bidi::BidiInfo::new(line, Some(level));
        info.reorder_line(&info.paragraphs[0], 0..line.len()).into_owned()
    }

    fn read(shapes: &str, left: bool) -> String {
        let line = shapes.chars().enumerate().map(|(k, c)| Cluster { text: c.into(), glyph: k, from: k as f64, to: k as f64 + 1.0 }).collect();
        in_order(line, left).into_iter().map(|c| c.0.text).collect()
    }

    /// A line that is read from the page and drawn again looks the same, for any mix of words, numbers and signs.
    #[test]
    fn a_line_that_is_drawn_again_looks_the_same() {
        let parts = ["שלום", "עולם", "word", "PDF", "12", "3.50", "1,250", "12/05", " ", " ", " ", " ", ".", ",", "!", "50%"];
        let (mut seed, mut wrong, mut all) = (7u32, Vec::new(), 0);
        for _ in 0..20_000 {
            let mut next = || {
                seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                seed as usize >> 16
            };
            let n = 1 + next() % 8;
            let line: String = (0..n).map(|_| parts[next() % parts.len()]).collect();
            for left in [true, false] {
                let shapes = drawn(&line, left);
                let again = drawn(&read(&shapes, left), left);
                all += 1;
                if again != shapes {
                    wrong.push(format!("{left} [{line}] {shapes:?} {:?} {again:?}", read(&shapes, left)));
                }
            }
        }
        assert!(wrong.is_empty(), "{} of {all}:\n{}", wrong.len(), wrong[..wrong.len().min(25)].join("\n"));
    }
}
