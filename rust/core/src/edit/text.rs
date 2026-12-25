//! Steps in a text: the next letter as a person sees it, the next word. Offsets are bytes.

use unicode_segmentation::UnicodeSegmentation;

/// A place in a text as Kotlin, Swift and JavaScript count it (UTF-16 units), for a place in bytes.
pub fn units(text: &str, byte: usize) -> usize {
    text.char_indices().take_while(|(i, _)| *i < byte).map(|(_, c)| c.len_utf16()).sum()
}

/// The place in bytes for a place in UTF-16 units. A place inside a letter is the start of that letter.
pub fn bytes(text: &str, units: usize) -> usize {
    let mut n = 0;
    for (i, c) in text.char_indices() {
        n += c.len_utf16();
        if n > units {
            return i;
        }
    }
    text.len()
}

pub fn next(t: &str, at: usize) -> usize {
    at + t.get(at..).and_then(|s| s.graphemes(true).next()).map_or(0, str::len)
}

pub fn prev(t: &str, at: usize) -> usize {
    at - t.get(..at).and_then(|s| s.graphemes(true).next_back()).map_or(0, str::len)
}

fn is_word(s: &str) -> bool {
    s.chars().next().is_some_and(char::is_alphanumeric)
}

/// The end of this or the next word.
pub fn next_word(t: &str, at: usize) -> usize {
    let Some(s) = t.get(at..) else { return at };
    s.split_word_bound_indices().find(|(_, w)| is_word(w)).map_or(t.len(), |(i, w)| at + i + w.len())
}

/// The start of this or the word before.
pub fn prev_word(t: &str, at: usize) -> usize {
    let Some(s) = t.get(..at) else { return at };
    s.split_word_bound_indices().rev().find(|(_, w)| is_word(w)).map_or(0, |(i, _)| i)
}

/// The word, or the run of spaces or signs, at a place.
pub fn word_at(t: &str, at: usize) -> (usize, usize) {
    let mut last = (0, t.len());
    for (i, w) in t.split_word_bound_indices() {
        last = (i, i + w.len());
        if at < i + w.len() {
            break;
        }
    }
    last
}

/// The nearest place that is not inside a letter.
pub fn fit(t: &str, at: usize) -> usize {
    let mut at = at.min(t.len());
    while !t.is_char_boundary(at) {
        at -= 1;
    }
    at
}

/// Places that match, as byte ranges. Capital letters count only with `case`; `whole` asks for whole words.
pub fn find(t: &str, what: &str, case: bool, whole: bool) -> Vec<(usize, usize)> {
    if what.is_empty() {
        return Vec::new();
    }
    let same = |a: char, b: char| a == b || (!case && a.to_lowercase().eq(b.to_lowercase()));
    let letter = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
    let mut out = Vec::new();
    let mut at = 0;
    while at < t.len() {
        let rest = &t[at..];
        let mut it = rest.char_indices();
        let hit = what.chars().all(|w| it.next().is_some_and(|(_, c)| same(c, w)));
        let end = at + it.next().map_or(rest.len(), |(i, _)| i);
        if hit && (!whole || !(letter(t[..at].chars().next_back()) || letter(t[end..].chars().next()))) {
            out.push((at, end));
            at = end;
        } else {
            at += rest.chars().next().map_or(1, char::len_utf8);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_go_over_whole_letters_and_words() {
        let t = "Go 👨‍👩‍👧 é, नमस्ते!";
        let mut at = 0;
        let mut back = vec![0];
        while at < t.len() {
            at = next(t, at);
            back.push(at);
        }
        while at > 0 {
            assert_eq!(back.pop(), Some(at));
            at = prev(t, at);
        }
        assert_eq!((next_word("one two", 0), next_word("one two", 3), prev_word("one two", 7), prev_word("one two", 4)), (3, 7, 4, 0));
        assert_eq!((word_at("one two", 5), word_at("one two", 3), word_at("one", 3)), ((4, 7), (3, 4), (0, 3)));
    }

    #[test]
    fn find_obeys_case_and_whole_words() {
        assert_eq!(find("Cat concat CAT", "cat", false, false), vec![(0, 3), (7, 10), (11, 14)]);
        assert_eq!(find("Cat concat CAT", "cat", false, true), vec![(0, 3), (11, 14)]);
        assert_eq!(find("Cat concat CAT", "CAT", true, false), vec![(11, 14)]);
        assert_eq!(find("Émile émile", "émile", false, true).len(), 2);
        assert!(find("abc", "abcd", false, false).is_empty() && find("abc", "", false, false).is_empty());
    }
}
