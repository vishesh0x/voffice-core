//! New words for a paragraph of a slide, without a loss of the look of the words that stay. Both package editors turn a
//! paragraph into pieces, change the pieces here, and write them back.

/// Words with one look, or something that is not words (a line break, a field): `atom` pieces stay whole or go whole.
#[derive(Debug, Clone, PartialEq)]
pub struct Piece<T> {
    pub text: String,
    pub atom: bool,
    pub data: T,
}

/// How many bytes two texts have in common at the start and at the end, on character limits and without overlap.
fn common(a: &str, b: &str) -> (usize, usize) {
    let start: usize = a.chars().zip(b.chars()).take_while(|(x, y)| x == y).map(|(x, _)| x.len_utf8()).sum();
    let end: usize = a[start..].chars().rev().zip(b[start..].chars().rev()).take_while(|(x, y)| x == y).map(|(x, _)| x.len_utf8()).sum();
    (start, end)
}

/// The pieces with `text` as their words. Only the part that differs changes: new words get the look of the words before
/// them. `fresh` is the look for words where there is no piece to follow, `line_break` the piece for a new line break.
pub fn retext<T: Clone>(pieces: Vec<Piece<T>>, text: &str, fresh: T, line_break: impl Fn(&T) -> T) -> Vec<Piece<T>> {
    let old: String = pieces.iter().map(|p| p.text.as_str()).collect();
    if old == text {
        return pieces;
    }
    let (from, tail) = common(&old, text);
    let to = old.len() - tail;
    let mid = &text[from..text.len() - tail];
    // Which piece the new words join: the one of the character before, else the one after.
    let mut at = 0;
    let spans: Vec<(usize, usize)> = pieces
        .iter()
        .map(|p| {
            let a = at;
            at += p.text.len();
            (a, at)
        })
        .collect();
    let host = |f: &dyn Fn(usize, usize) -> bool| spans.iter().zip(&pieces).position(|(s, p)| !p.atom && f(s.0, s.1));
    let join = host(&|a, b| a < from && from <= b).or_else(|| host(&|a, b| a <= from && from <= b));
    let look = join.map_or_else(|| pieces.iter().find(|p| !p.atom).map_or(fresh, |p| p.data.clone()), |k| pieces[k].data.clone());
    let mut out: Vec<Piece<T>> = Vec::new();
    let mut put = false;
    let add = |out: &mut Vec<Piece<T>>| {
        for (k, line) in mid.split('\n').enumerate() {
            if k > 0 {
                out.push(Piece { text: "\n".into(), atom: true, data: line_break(&look) });
            }
            if !line.is_empty() {
                out.push(Piece { text: line.into(), atom: false, data: look.clone() });
            }
        }
    };
    for (k, (p, (a, b))) in pieces.into_iter().zip(spans).enumerate() {
        if !put && join.is_none() && a >= from {
            add(&mut out);
            put = true;
        }
        if p.atom {
            if b <= from || a >= to || a == b {
                out.push(p);
            }
            continue;
        }
        let left = &p.text[..from.clamp(a, b) - a];
        let right = &p.text[to.clamp(a, b) - a..];
        if join == Some(k) && !mid.contains('\n') {
            // Typing does not make a new piece for each letter.
            out.push(Piece { text: format!("{left}{mid}{right}"), atom: false, data: p.data });
            put = true;
        } else if join == Some(k) {
            out.push(Piece { text: left.into(), atom: false, data: p.data.clone() });
            add(&mut out);
            put = true;
            out.push(Piece { text: right.into(), atom: false, data: p.data });
        } else if b <= from || a >= to {
            out.push(p);
        } else {
            out.push(Piece { text: format!("{left}{right}"), atom: false, data: p.data });
        }
    }
    if !put {
        add(&mut out);
    }
    out.retain(|p| p.atom || !p.text.is_empty());
    out
}

/// The pieces cut so that `from` and `to` are between two of them, and which ones are inside.
pub fn cut<T: Clone>(pieces: Vec<Piece<T>>, from: usize, to: usize) -> Vec<(Piece<T>, bool)> {
    let mut out = Vec::new();
    let mut at = 0;
    for p in pieces {
        let (a, b) = (at, at + p.text.len());
        at = b;
        if p.atom {
            let inside = a >= from && b <= to;
            out.push((p, inside));
            continue;
        }
        let mut marks: Vec<usize> = [from, to].into_iter().filter(|m| a < *m && *m < b && p.text.is_char_boundary(m - a)).collect();
        marks.push(b);
        let mut start = a;
        for m in marks {
            if m > start || a == b {
                out.push((Piece { text: p.text[start - a..m - a].into(), atom: false, data: p.data.clone() }, start >= from && m <= to));
            }
            start = m;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(l: &[(&str, char)]) -> Vec<Piece<char>> {
        l.iter().map(|(t, d)| Piece { text: (*t).into(), atom: *d == '#', data: *d }).collect()
    }
    fn to(l: &[(&str, char)], t: &str) -> String {
        retext(p(l), t, 'x', |_| '#').iter().map(|p| format!("{}{} ", p.data, p.text.replace('\n', "/"))).collect()
    }

    #[test]
    fn words_that_stay_keep_their_look() {
        let l = [("Hello ", 'a'), ("big", 'b'), (" world", 'c')];
        assert_eq!(to(&l, "Hello bigger world"), "aHello  bbigger c world ");
        assert_eq!(to(&l, "Hello world"), "aHello  cworld ");
        assert_eq!(to(&l, "Hel"), "aHel ");
        assert_eq!(to(&l, ""), "");
        assert_eq!(to(&l, "Oh, Hello big world"), "aOh, Hello  bbig c world ");
        assert_eq!(to(&[], "new"), "xnew ");
        assert_eq!(to(&[("a", 'a'), ("\n", '#'), ("b", 'b')], "ab"), "aa bb ");
        assert_eq!(to(&[("ab", 'a')], "a\nb"), "aa #/ ab ");
        assert_eq!(to(&[("é", 'a')], "éè"), "aéè ");
        let c: Vec<(String, bool)> = cut(p(&l), 3, 8).into_iter().map(|(p, i)| (p.text, i)).collect();
        assert_eq!(c, [("Hel".into(), false), ("lo ".into(), true), ("bi".into(), true), ("g".into(), false), (" world".into(), false)]);
    }
}
