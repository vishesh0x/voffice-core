//! Spell check with Hunspell dictionaries (the .aff and .dic files that most systems and LibreOffice bring).
//!
//! The app finds the files and gives their bytes. Here are the rules: what a word is, which words are not checked, and the
//! words that a person added.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::Mutex;
use unicode_segmentation::UnicodeSegmentation;

/// The most words whose result stays in memory.
const KNOWN: usize = 50_000;
/// A longer row of letters is no word of a person.
const LONGEST: usize = 64;

struct Language {
    code: String,
    dictionary: spellbook::Dictionary,
}

/// The dictionaries in use, and the words of the person.
#[derive(Default)]
pub struct Speller {
    languages: Vec<Language>,
    own: HashSet<String>,
    skipped: HashSet<String>,
    known: Mutex<HashMap<String, bool>>,
}

/// The text of a dictionary file. The .aff file says how the letters of both files are stored.
fn decoded(bytes: &[u8], aff: &[u8]) -> String {
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    let name = aff.split(|b| *b == b'\n').find_map(|l| std::str::from_utf8(l.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(l)).ok()?.trim().strip_prefix("SET")).unwrap_or(" UTF-8").trim().to_ascii_lowercase();
    let name = name.replace("microsoft-cp", "windows-");
    let encoding = encoding_rs::Encoding::for_label(name.as_bytes()).unwrap_or(encoding_rs::UTF_8);
    encoding.decode_without_bom_handling(bytes).0.into_owned()
}

/// The form of a word that dictionaries have: the plain apostrophe, and no soft hyphens.
fn usual(word: &str) -> String {
    word.chars().filter(|c| *c != '\u{AD}').map(|c| if matches!(c, '’' | '‘' | 'ʼ') { '\'' } else { c }).collect()
}

/// A word that a dictionary cannot know: with digits, or all in capital letters.
fn no_word(word: &str) -> bool {
    let letters = || word.chars().filter(|c| c.is_alphabetic());
    word.chars().any(char::is_numeric) || letters().count() == 0 || word.chars().count() > LONGEST || letters().count() > 1 && letters().all(|c| c.is_uppercase() && !c.is_lowercase())
}

/// The words of a text that a spell check looks at, as places in bytes. Web and mail addresses, paths and names of files are
/// left out.
pub fn words(text: &str) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let mut from = 0;
    for part in text.split_inclusive(char::is_whitespace) {
        let bare = part.trim_end();
        // A file name or an address has a dot, a slash or a sign between its letters.
        let inner = bare.trim_matches(|c: char| !c.is_alphanumeric());
        let address = inner.contains("://") || inner.contains('@') || inner.contains('\\') || inner.contains('_') || inner.matches('/').count() > 1
            || inner.split('.').count() > 1 && inner.split('.').all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')) && inner.split('.').any(|p| p.len() > 1);
        if !address {
            out.extend(part.unicode_word_indices().filter(|(_, w)| !no_word(w)).map(|(i, w)| from + i..from + i + w.len()));
        }
        from += part.len();
    }
    out
}

/// Which dictionaries to use for the languages of a person (`hi_IN`, `en`), when that person did not choose: for each language
/// the dictionary of the same country, else the most usual one. English comes in when nothing fits.
pub fn choose(there: &[String], wanted: &[String]) -> Vec<String> {
    let parts = |c: &str| -> (String, String) {
        let c = c.split(['.', '@']).next().unwrap_or("").replace('-', "_");
        let (l, r) = c.split_once('_').unwrap_or((&c, ""));
        (l.to_lowercase(), r.to_uppercase())
    };
    let best = |w: &str| -> Option<String> {
        let (l, r) = parts(w);
        let same: Vec<&String> = there.iter().filter(|t| parts(t).0 == l).collect();
        // India and most other countries write English as in Britain.
        let usual = match l.as_str() { "en" => if r.is_empty() || r == "US" { "US" } else { "GB" }, "pt" => "BR", "de" => "DE", "es" => "ES", "fr" => "FR", _ => "" };
        same.iter().find(|t| parts(t).1 == r).or_else(|| same.iter().find(|t| parts(t).1 == usual)).or(same.first()).map(|t| t.to_string())
    };
    let mut out: Vec<String> = Vec::new();
    for w in wanted.iter().filter(|w| !matches!(w.as_str(), "" | "C" | "POSIX")) {
        if let Some(b) = best(w).filter(|b| !out.contains(b)) {
            out.push(b);
        }
    }
    // Many write English beside their own language, and a wrong mark under each English word helps nobody.
    if !out.iter().any(|o| parts(o).0 == "en") {
        out.extend(best("en"));
    }
    out
}

impl Speller {
    pub fn new() -> Speller {
        Speller::default()
    }

    /// Adds a dictionary; `code` is the language, as in `en_US`. The same language takes the place of its older one.
    pub fn add_dictionary(&mut self, code: &str, aff: &[u8], dic: &[u8]) -> Result<(), String> {
        let dictionary = spellbook::Dictionary::new(&decoded(aff, aff), &decoded(dic, aff)).map_err(|e| format!("This dictionary cannot be read: {e}"))?;
        self.languages.retain(|l| l.code != code);
        self.languages.push(Language { code: code.to_string(), dictionary });
        self.forget();
        Ok(())
    }

    pub fn remove_dictionary(&mut self, code: &str) {
        self.languages.retain(|l| l.code != code);
        self.forget();
    }

    /// The languages of the dictionaries in use.
    pub fn languages(&self) -> Vec<&str> {
        self.languages.iter().map(|l| l.code.as_str()).collect()
    }

    /// Whether there is a dictionary at all.
    pub fn ready(&self) -> bool {
        !self.languages.is_empty()
    }

    /// The person's own words. A word in small letters stands for its forms with capital letters too.
    pub fn set_own(&mut self, words: impl IntoIterator<Item = String>) {
        self.own = words.into_iter().map(|w| usual(w.trim())).filter(|w| !w.is_empty()).collect();
        self.forget();
    }

    /// Adds a word of the person.
    pub fn learn(&mut self, word: &str) {
        self.own.insert(usual(word));
        self.forget();
    }

    /// The person's own words, in order.
    pub fn own(&self) -> Vec<String> {
        let mut l: Vec<String> = self.own.iter().cloned().collect();
        l.sort_by_key(|w| w.to_lowercase());
        l
    }

    /// Takes a word as right until the app closes.
    pub fn skip(&mut self, word: &str) {
        self.skipped.insert(usual(word));
        self.forget();
    }

    fn forget(&mut self) {
        if let Ok(k) = self.known.get_mut() {
            k.clear();
        }
    }

    /// Whether a word is right in one of the languages. Without a dictionary each word is.
    pub fn right(&self, word: &str) -> bool {
        if self.languages.is_empty() || no_word(word) {
            return true;
        }
        let word = usual(word);
        if let Some(r) = self.known.lock().ok().and_then(|k| k.get(&word).copied()) {
            return r;
        }
        let small = word.to_lowercase();
        let mine = |l: &HashSet<String>| l.contains(&word) || l.contains(&small);
        // The s of the owner: "Vishesh's" is right when "Vishesh" is.
        let stem = word.strip_suffix("'s").filter(|s| !s.is_empty());
        let r = mine(&self.own) || mine(&self.skipped) || stem.is_some_and(|s| self.own.contains(s) || self.skipped.contains(s)) || self.languages.iter().any(|l| l.dictionary.check(&word));
        if let Ok(mut k) = self.known.lock() {
            if k.len() >= KNOWN {
                k.clear();
            }
            k.insert(word, r);
        }
        r
    }

    /// The places of the wrong words in a text, in bytes.
    pub fn faults(&self, text: &str) -> Vec<Range<usize>> {
        if !self.ready() {
            return Vec::new();
        }
        words(text).into_iter().filter(|r| !self.right(&text[r.clone()])).collect()
    }

    /// Words that are near a wrong one, the best first. They keep the kind of apostrophe that the word has.
    pub fn suggest(&self, word: &str, most: usize) -> Vec<String> {
        let plain = usual(word);
        if plain.chars().count() > LONGEST {
            return Vec::new();
        }
        let mut out: Vec<String> = Vec::new();
        for l in &self.languages {
            let mut l2 = Vec::new();
            l.dictionary.suggest(&plain, &mut l2);
            for w in l2 {
                let w = if word.contains('’') { w.replace('\'', "’") } else { w };
                if !out.contains(&w) {
                    out.push(w);
                }
            }
        }
        out.truncate(most);
        out
    }
}
