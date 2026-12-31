//! Spell check with Hunspell dictionaries (the .aff and .dic files that most systems and LibreOffice bring), or with the
//! dictionaries of the system.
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

/// The spell check of a system for one language, such as the one of Windows.
pub trait Checker: Send + Sync {
    /// Whether one word is right.
    fn right(&self, word: &str) -> bool;
    /// Words that are near a wrong one.
    fn near(&self, word: &str) -> Vec<String>;
}

enum Dictionary {
    File(Box<spellbook::Dictionary>),
    System(Box<dyn Checker>),
}
impl Dictionary {
    fn check(&self, word: &str) -> bool {
        match self {
            Dictionary::File(d) => d.check(word),
            Dictionary::System(c) => c.right(word),
        }
    }
    fn suggest(&self, word: &str) -> Vec<String> {
        match self {
            Dictionary::File(d) => {
                let mut l = Vec::new();
                d.suggest(word, &mut l);
                l
            }
            Dictionary::System(c) => c.near(word),
        }
    }
}

struct Language {
    code: String,
    dictionary: Dictionary,
    /// The scripts that its words are written in.
    scripts: Vec<u32>,
}

/// A number for the script of a letter: Latin, Greek, Cyrillic, Devanagari and so on. Signs and digits have none.
fn script(c: char) -> Option<u32> {
    let u = c as u32;
    Some(match u {
        _ if !c.is_alphabetic() => return None,
        0..=0x2AF | 0x1D00..=0x1DBF | 0x1E00..=0x1EFF | 0xFB00..=0xFB06 | 0xFF21..=0xFF5A => 0,
        0x370..=0x3FF | 0x1F00..=0x1FFF => 1,
        0x400..=0x52F | 0x1C80..=0x1C8F | 0x2DE0..=0x2DFF | 0xA640..=0xA69F => 2,
        0x530..=0x58F => 3,
        0x590..=0x5FF | 0xFB1D..=0xFB4F => 4,
        0x600..=0x77F | 0x8A0..=0x8FF | 0xFB50..=0xFDFF | 0xFE70..=0xFEFF => 5,
        0x10A0..=0x10FF | 0x1C90..=0x1CBF | 0x2D00..=0x2D2F => 6,
        0x1100..=0x11FF | 0x3130..=0x318F | 0xAC00..=0xD7FF => 7,
        0x1200..=0x139F | 0x2D80..=0x2DDF => 8,
        // Each script of India and its neighbours has a block of 128 letters.
        0x900..=0xFFF => 100 + (u - 0x900) / 0x80,
        _ => 1000 + u / 0x100,
    })
}

/// The scripts of a dictionary: those of at least one letter in fifty. English has a few words such as "µm".
fn scripts(dic: &str) -> Vec<u32> {
    let mut count: HashMap<u32, usize> = HashMap::new();
    dic.chars().filter_map(script).for_each(|s| *count.entry(s).or_default() += 1);
    let all: usize = count.values().sum();
    count.into_iter().filter(|(_, n)| n * 50 >= all).map(|(s, _)| s).collect()
}

/// The scripts of a language, for a checker that has no list of words to count.
fn scripts_of(code: &str) -> Vec<u32> {
    let letter = match code.split(['_', '-']).next().unwrap_or(code) {
        "el" => 'α',
        "ru" | "uk" | "be" | "bg" | "mk" | "kk" | "ky" | "tg" | "mn" => 'я',
        "sr" if !code.contains("Latn") => 'я',
        "hy" => 'ա',
        "he" | "yi" => 'א',
        "ar" | "fa" | "ur" | "ps" | "sd" | "ug" | "ckb" | "ku" => 'ع',
        "ka" => 'ა',
        "ko" => '가',
        "am" | "ti" => 'አ',
        "hi" | "mr" | "ne" | "sa" | "kok" => 'क',
        "bn" | "as" => 'ক',
        "pa" => 'ਕ',
        "gu" => 'ક',
        "or" => 'କ',
        "ta" => 'க',
        "te" => 'క',
        "kn" => 'ಕ',
        "ml" => 'ക',
        "si" => 'ක',
        "th" => 'ก',
        "lo" => 'ກ',
        _ => 'a',
    };
    script(letter).into_iter().collect()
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

/// The usual words of English, the most frequent ones of letters and reports. A dictionary does not say which words are usual,
/// and "teh" is "the" much more often than "eh".
const COMMON: &str = include_str!("spell_common.txt");

/// How far a word is from a wrong one, in the mistakes that a person makes: two letters in the wrong order, one of two same
/// letters missing, a wrong letter. The first letter is wrong less often.
fn far(wrong: &str, right: &str) -> f32 {
    let (a, b): (Vec<char>, Vec<char>) = (wrong.to_lowercase().chars().collect(), right.to_lowercase().chars().collect());
    let vowel = |c: char| "aeiouy".contains(c);
    // One more letter costs less next to the same letter.
    let more = |l: &[char], i: usize| if i > 0 && l[i - 1] == l[i] || l.get(i + 1) == Some(&l[i]) { 0.6 } else if vowel(l[i]) { 0.9 } else { 1.0 };
    let mut rows = vec![vec![0f32; b.len() + 1]; a.len() + 1];
    for i in 0..=a.len() {
        for j in 0..=b.len() {
            rows[i][j] = match (i, j) {
                (0, 0) => 0.0,
                (0, _) => rows[0][j - 1] + more(&b, j - 1),
                (_, 0) => rows[i - 1][0] + more(&a, i - 1),
                _ => {
                    let (x, y) = (a[i - 1], b[j - 1]);
                    let change = if x == y { 0.0 } else if vowel(x) && vowel(y) { 0.9 } else { 1.1 };
                    let mut n = (rows[i - 1][j - 1] + change).min(rows[i - 1][j] + more(&a, i - 1)).min(rows[i][j - 1] + more(&b, j - 1));
                    if i > 1 && j > 1 && x == b[j - 2] && a[i - 2] == y && x != y {
                        n = n.min(rows[i - 2][j - 2] + 0.7);
                    }
                    n
                }
            };
        }
    }
    rows[a.len()][b.len()] + if a.first() == b.first() { 0.0 } else { 0.4 }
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
        // The name of the computer in an address: what is before the first folder.
        let host = inner.split(['/', '?', '#', ':']).next().unwrap_or("");
        let address = inner.contains("://") || inner.contains('@') || inner.contains('\\') || inner.contains('_') || inner.matches('/').count() > 1
            || host.split('.').count() > 1 && host.split('.').all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')) && host.split('.').any(|p| p.len() > 1);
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
        let dic = decoded(dic, aff);
        let dictionary = spellbook::Dictionary::new(&decoded(aff, aff), &dic).map_err(|e| format!("This dictionary cannot be read: {e}"))?;
        self.languages.retain(|l| l.code != code);
        self.languages.push(Language { code: code.to_string(), dictionary: Dictionary::File(Box::new(dictionary)), scripts: scripts(&dic) });
        self.forget();
        Ok(())
    }

    /// Adds the spell check of the system for a language. It takes the place of a dictionary of the same language.
    pub fn add_checker(&mut self, code: &str, checker: Box<dyn Checker>) {
        self.languages.retain(|l| l.code != code);
        self.languages.push(Language { code: code.to_string(), dictionary: Dictionary::System(checker), scripts: scripts_of(code) });
        self.forget();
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
        // No dictionary here can know a word in another script, such as Hindi with only English there.
        if word.chars().filter_map(script).any(|s| !self.languages.iter().any(|l| l.scripts.contains(&s))) {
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
            let mut l2 = l.dictionary.suggest(&plain);
            let english = l.code.starts_with("en");
            let small = plain.to_lowercase();
            let near = COMMON.split_whitespace().filter(|_| english).filter(|w| w.len().abs_diff(small.len()) < 2 && far(&small, w) < 1.2);
            // A capital letter at the start stays.
            let first_large = plain.chars().next().is_some_and(char::is_uppercase);
            l2.extend(near.filter(|w| l.dictionary.check(w)).map(|w| if first_large { w.chars().take(1).flat_map(char::to_uppercase).chain(w.chars().skip(1)).collect() } else { w.to_string() }));
            let usual: HashSet<&str> = if english { COMMON.split_whitespace().collect() } else { HashSet::new() };
            let mut ranked: Vec<(i32, String)> = l2.into_iter().map(|w| {
                let common = usual.contains(w.to_lowercase().as_str());
                (((far(&plain, &w) - if common { 0.4 } else { 0.0 }) * 10.0).round() as i32, w)
            }).collect();
            ranked.sort_by_key(|r| r.0);
            let l2 = ranked.into_iter().map(|r| r.1);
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
