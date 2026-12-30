//! Offline, rule-based grammar and style checker for English text, plus a few language-neutral typography rules.
//!
//! The checker is deliberately conservative: a rule fires only in patterns where it is almost always right, because a
//! false alarm costs the writer more than a missed one. Spelling is not checked here (the app has a separate spell
//! checker).
//!
//! Offsets in [`Issue`] are UTF-16 code units, because the Kotlin and Swift callers index strings that way. Each
//! suggestion replaces exactly the range `start..end`.
//!
//! Language-neutral rules (every language): `repeated_word`, `double_space`, `space_before_punct`,
//! `missing_space_after_punct`, `unbalanced_bracket`, `unbalanced_quote`.
//! English rules (`en`, `en-*`, `en_*` only): `sentence_start_lowercase`, `a_an`, `common_confusion`, `agreement`,
//! `wordy`, `capital_i`.
//!
//! All work is linear in the length of the text, and no input makes it panic.

/// One problem found in the text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Issue {
    /// Start of the range to replace, in UTF-16 code units.
    pub start: u32,
    /// End (exclusive) of the range to replace, in UTF-16 code units.
    pub end: u32,
    /// Stable rule id, for example `"a_an"`. Callers use it to look up a localised message.
    pub rule: String,
    /// Short message in plain English.
    pub message: String,
    /// Replacements for the range `start..end`, best first. Empty when there is no automatic fix.
    pub suggestions: Vec<String>,
}

/// Checks `text` and returns the issues sorted by position.
///
/// `language` is a BCP 47 tag such as `"en"`, `"en-US"` or `"en-GB"`. For any other language only the
/// language-neutral rules run.
pub fn check(text: &str, language: &str) -> Vec<Issue> {
    if text.is_empty() {
        return Vec::new();
    }
    let lang = language.trim().to_ascii_lowercase().replace('_', "-");
    let base = lang.split('-').next().unwrap_or("").to_string();
    let english = base == "en";
    let mut c = Checker::new(text, &base);

    if !REDUPLICATING.contains(&base.as_str()) {
        c.repeated_words();
    }
    c.double_spaces();
    c.space_before_punct();
    c.missing_space_after_punct();
    c.brackets_and_quotes();
    if english {
        c.sentence_start();
        c.articles();
        c.confusions();
        c.agreement();
        c.wordy();
        c.capital_i();
    }
    c.finish()
}

// ---------------------------------------------------------------------------------------------------------------
// Word lists
// ---------------------------------------------------------------------------------------------------------------

/// Languages where repeating a word is ordinary grammar (reduplication), so `repeated_word` does not run.
const REDUPLICATING: &[&str] = &[
    "hi", "mr", "ne", "bn", "gu", "pa", "ur", "ta", "te", "kn", "ml", "or", "as", "si", "sa", "id", "ms", "tl", "fil",
    "jv", "su", "th", "lo", "km", "my", "vi", "zh", "ja", "ko", "sw", "ha", "yo", "ig",
];

/// Words that are often repeated on purpose ("had had", "that that", "bye bye", German "die die", French "nous nous").
const REPEAT_OK: &[&str] = &[
    "had", "that", "is", "do", "bye", "ha", "haha", "hah", "no", "yes", "so", "very", "really", "much", "many", "far",
    "long", "knock", "tut", "boo", "la", "na", "chop", "hip", "pom", "bla", "blah", "yada", "tsk", "ho", "hee", "well",
    "now", "there", "my", "dum", "bang", "choo", "cha", "ding", "dong", "tick", "tock", "yum", "aye", "night", "never",
    "again", "more", "round", "over", "on", "out", "by", "around", "der", "die", "das", "dem", "den", "nous", "vous",
    "dat", "sie", "le", "la", "les", "que", "se",
];

/// Abbreviations after which a period does not end the sentence.
const ABBREVIATIONS: &[&str] = &[
    "mr", "mrs", "ms", "dr", "prof", "st", "jr", "sr", "vs", "etc", "eg", "ie", "cf", "al", "inc", "ltd", "co", "corp",
    "dept", "est", "approx", "fig", "figs", "no", "nos", "vol", "vols", "pp", "ch", "sec", "ed", "eds", "rev", "gen",
    "col", "lt", "sgt", "capt", "mt", "ft", "jan", "feb", "mar", "apr", "jun", "jul", "aug", "sep", "sept", "oct", "nov",
    "dec", "mon", "tue", "tues", "wed", "thu", "thur", "thurs", "fri", "sat", "sun", "viz", "ibid", "op", "cit", "ca",
    "min", "max", "hr", "hrs", "sq", "ave", "blvd", "rd", "govt", "univ", "assn", "bros", "esq", "hon", "rep", "sen",
    "pres", "gov", "supt", "cpl", "pvt", "adm", "cmdr", "maj", "messrs", "mme", "mlle", "resp", "incl", "excl", "misc",
    "ref", "refs", "eq", "eqs", "tel", "ext", "div", "orig", "trans", "abbr", "def", "pl", "var", "ver", "vers", "seq",
    "et", "re", "attn", "dist", "mi", "km", "cm", "mm", "kg", "lb", "lbs", "oz", "yd", "yds", "approx", "avg", "dept",
    "nr", "tbsp", "tsp", "pt", "qt", "gal", "mins", "secs", "wk", "wks", "yr", "yrs", "mo", "mos", "cap", "art", "para",
    "chap", "illus", "intro", "vol", "pg", "ps", "am", "pm",
];

/// Acronyms read as words (or read two ways), so the letter-name rule for "a"/"an" does not apply.
const WORD_ACRONYMS: &[&str] = &[
    "NASA", "NATO", "OPEC", "AIDS", "SARS", "FIFA", "UEFA", "ASAP", "GIF", "JPEG", "PIN", "ROM", "RAM", "LAN", "WAN",
    "SIM", "SQL", "FAQ", "LED", "LOL", "ISIS", "OSHA", "IKEA", "ESA", "IMAX", "JSON", "YAML", "AJAX", "UNIX", "ANSI",
    "MIDI", "MOOC", "SIMD", "ZIP", "OK", "URI", "GUI", "UI", "UX", "IRA", "NAND", "NOR", "XOR", "SAT", "SATA", "CAD",
    "VAT", "WASM", "MOD", "EULA", "EU", "UN", "USA", "UK", "US", "OR", "AN", "IT", "IS", "AS", "AT", "IN", "ON", "OF",
    "TO", "IF", "SO", "NO", "BE", "BY", "DO", "GO", "HE", "ME", "MY", "UP", "WE", "AM", "OH", "OX", "ONE", "ALL", "AND",
    "ANY", "ARE", "ART", "ASK", "OUR", "OUT", "OWN", "USE", "END", "EGG", "EYE", "ICE", "ILL", "INK", "OIL", "OLD",
    "ODD", "OFF", "ORE", "OAK", "ELK", "EMU", "EVE", "ERA", "ARM", "AGE", "AIM", "AIR", "APP", "API",
];

/// Words that cannot follow the article "a"/"an"; when one follows, the "a" is a letter or label ("plan A or B").
const NOT_AFTER_ARTICLE: &[&str] = &[
    "and", "or", "nor", "but", "is", "are", "was", "were", "be", "been", "in", "on", "of", "at", "as", "if", "it", "to",
    "by", "for", "so", "the", "an", "a", "has", "had", "have", "will", "can", "from", "with", "than", "then", "that",
    "this", "also", "i", "not", "into", "onto", "upon", "isn't", "wasn't", "or", "etc", "vs", "x", "plus", "minus",
    "equals", "is", "above", "below", "under", "after", "before", "until", "unless", "while", "when", "where", "which",
    "who", "whom", "whose", "how", "why", "what", "does", "did", "do", "should", "would", "could", "may", "might",
    "must", "shall", "am", "its", "it's", "he", "she", "we", "they", "you", "me", "him", "her", "us", "them", "my",
    "our", "your", "their", "his", "about", "only", "either", "neither", "each", "every",
];

/// Comparatives that take "than".
const COMPARATIVES: &[&str] = &[
    "rather", "other", "more", "less", "better", "worse", "fewer", "greater", "larger", "smaller", "bigger", "higher",
    "lower", "faster", "slower", "older", "younger", "easier", "harder", "cheaper", "stronger", "weaker", "taller",
    "shorter", "longer", "wider", "heavier", "lighter", "richer", "poorer", "happier", "smarter", "safer", "quicker",
];

const DETERMINERS: &[&str] = &[
    "a", "an", "the", "this", "that", "these", "those", "my", "your", "his", "her", "its", "our", "their", "no", "some",
    "any", "many", "much", "several", "every", "each", "enough", "two", "three", "four", "five", "ten",
];

const PARTICIPLES: &[&str] = &[
    "been", "had", "done", "gone", "seen", "made", "taken", "given", "got", "gotten", "become", "known", "written",
    "said", "eaten", "found", "left", "lost", "told", "thought", "brought", "bought", "taught", "caught", "won", "begun",
    "chosen", "driven", "forgotten", "spoken", "broken", "fallen", "felt", "kept", "met", "paid", "sent", "spent",
    "stood", "understood", "heard", "held", "built", "read", "run", "shown", "grown", "drawn", "flown", "worn",
    "already", "never", "always", "just", "not",
];

/// Words before a pronoun after which a bare "have" is correct ("does he have", "let it have", "that he have").
const HAVE_OK_BEFORE: &[&str] = &[
    "does", "did", "do", "will", "would", "can", "could", "should", "shall", "may", "might", "must", "let", "make",
    "made", "makes", "help", "helps", "helped", "see", "saw", "watch", "hear", "heard", "feel", "felt", "have", "had",
    "doesn't", "didn't", "don't", "won't", "wouldn't", "can't", "couldn't", "shouldn't", "mustn't", "mightn't",
    "shan't", "cannot", "not", "to", "that", "and", "or", "nor", "lest", "if", "whether", "why", "need", "dare",
    "bid", "bade", "rather", "sooner", "than", "neither", "nor", "but",
];

/// Wordy phrases and their plain replacements.
const WORDY: &[(&[&str], &str)] = &[
    (&["in", "order", "to"], "to"),
    (&["at", "this", "point", "in", "time"], "now"),
    (&["at", "the", "present", "time"], "now"),
    (&["due", "to", "the", "fact", "that"], "because"),
    (&["owing", "to", "the", "fact", "that"], "because"),
    (&["in", "spite", "of", "the", "fact", "that"], "although"),
    (&["despite", "the", "fact", "that"], "although"),
    (&["in", "the", "event", "that"], "if"),
    (&["for", "the", "purpose", "of"], "for"),
    (&["in", "the", "near", "future"], "soon"),
    (&["until", "such", "time", "as"], "until"),
    (&["each", "and", "every"], "each"),
    (&["a", "large", "number", "of"], "many"),
    (&["in", "close", "proximity", "to"], "near"),
];

// ---------------------------------------------------------------------------------------------------------------
// Checker
// ---------------------------------------------------------------------------------------------------------------

struct Raw {
    start: usize,
    end: usize,
    rule: &'static str,
    message: String,
    suggestions: Vec<String>,
}

struct Tok {
    start: usize,
    end: usize,
    /// Lowercase text, with the typographic apostrophe replaced by `'`.
    lower: String,
}

/// A maximal run of non-whitespace characters, with flags used to skip URLs, paths, e-mail addresses and code.
struct Chunk {
    start: usize,
    end: usize,
    codeish: bool,
    /// Narrower than `codeish`: looks like a URL, path, e-mail address or identifier (brackets alone do not count).
    urlish: bool,
    list_punct: u32,
}

struct Checker<'a> {
    text: &'a str,
    french: bool,
    chars: Vec<(usize, char)>,
    toks: Vec<Tok>,
    chunks: Vec<Chunk>,
    /// Apostrophe to use in suggestions: the typographic one when the text uses only that one.
    apos: char,
    out: Vec<Raw>,
}

pub(super) fn is_mark(c: char) -> bool {
    let u = c as u32;
    match u {
        0x0300..=0x036F | 0x0483..=0x0489 | 0x1AB0..=0x1AFF | 0x1DC0..=0x1DFF | 0x20D0..=0x20FF | 0xFE00..=0xFE0F
        | 0xFE20..=0xFE2F | 0x200C | 0x200D => true,
        0x0591..=0x05BD | 0x05BF | 0x05C1..=0x05C2 | 0x05C4..=0x05C5 | 0x05C7 => true,
        0x0610..=0x061A | 0x064B..=0x065F | 0x0670 | 0x06D6..=0x06DC | 0x06DF..=0x06E4 | 0x06E7..=0x06E8
        | 0x06EA..=0x06ED => true,
        0x0E31 | 0x0E34..=0x0E3A | 0x0E47..=0x0E4E => true,
        // Indic scripts: vowel signs, viramas and other signs inside words, but not the dandas.
        0x0900..=0x0DFF => !c.is_alphanumeric() && !matches!(u, 0x0964 | 0x0965 | 0x0970),
        _ => false,
    }
}

fn is_apostrophe(c: char) -> bool {
    c == '\'' || c == '\u{2019}'
}

/// Scripts written without spaces between words or sentences.
fn is_unspaced_script(c: char) -> bool {
    matches!(c as u32,
        0x0E00..=0x0EFF | 0x1000..=0x109F | 0x1780..=0x17FF | 0x2E80..=0x2FFF | 0x3000..=0x30FF | 0x3100..=0x31FF
        | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xAC00..=0xD7AF | 0xF900..=0xFAFF | 0xFF00..=0xFFEF | 0x20000..=0x3FFFF)
}

fn is_closer(c: char) -> bool {
    matches!(c, ')' | ']' | '}' | '"' | '\u{201D}' | '\u{2019}' | '\'' | '\u{BB}')
}

fn is_opener(c: char) -> bool {
    matches!(c, '(' | '[' | '{' | '"' | '\u{201C}' | '\u{2018}' | '\'' | '\u{AB}' | '\u{201E}')
}

fn capitalize(s: &str) -> String {
    let mut it = s.chars();
    match it.next() {
        Some(f) => f.to_uppercase().chain(it).collect(),
        None => String::new(),
    }
}

/// Gives `repl` the case pattern of `orig`: all capitals, first capital, or as is.
fn match_case(orig: &str, repl: &str) -> String {
    let mut letters = orig.chars().filter(|c| c.is_alphabetic());
    let first = letters.next();
    let rest_upper = {
        let mut any = false;
        let mut all = true;
        for c in letters {
            any = true;
            if !c.is_uppercase() {
                all = false;
            }
        }
        any && all
    };
    match first {
        Some(f) if f.is_uppercase() && rest_upper => repl.to_uppercase(),
        Some(f) if f.is_uppercase() => capitalize(repl),
        _ => repl.to_string(),
    }
}

impl<'a> Checker<'a> {
    fn new(text: &'a str, base_lang: &str) -> Self {
        let chars: Vec<(usize, char)> = text.char_indices().collect();
        let mut toks = Vec::new();
        let mut cur: Option<usize> = None;
        for k in 0..chars.len() {
            let (pos, c) = chars[k];
            let word = c.is_alphanumeric()
                || (cur.is_some()
                    && (is_mark(c)
                        || (is_apostrophe(c) && chars.get(k + 1).is_some_and(|&(_, n)| n.is_alphanumeric()))));
            match (word, cur) {
                (true, None) => cur = Some(pos),
                (false, Some(s)) => {
                    toks.push(Tok { start: s, end: pos, lower: text[s..pos].to_lowercase().replace('\u{2019}', "'") });
                    cur = None;
                }
                _ => {}
            }
        }
        if let Some(s) = cur {
            toks.push(Tok { start: s, end: text.len(), lower: text[s..].to_lowercase().replace('\u{2019}', "'") });
        }

        let mut chunks = Vec::new();
        let mut k = 0;
        while k < chars.len() {
            if chars[k].1.is_whitespace() {
                k += 1;
                continue;
            }
            let s = k;
            let mut codeish = false;
            let mut urlish = false;
            let mut list_punct = 0;
            while k < chars.len() && !chars[k].1.is_whitespace() {
                let c = chars[k].1;
                if matches!(
                    c,
                    '@' | '/' | '\\' | '=' | '<' | '>' | '{' | '}' | '[' | ']' | '_' | '|' | '&' | '(' | ')' | '`'
                        | '#' | '~' | '^' | '*' | '+' | '$' | '%'
                ) {
                    codeish = true;
                }
                if matches!(c, '@' | '/' | '\\' | '=' | '<' | '>' | '_' | '|' | '`' | '{' | '}') {
                    urlish = true;
                }
                if c == ',' || c == ';' {
                    list_punct += 1;
                }
                k += 1;
            }
            let start = chars[s].0;
            let end = if k < chars.len() { chars[k].0 } else { text.len() };
            if text[start..end].to_ascii_lowercase().starts_with("www.") {
                codeish = true;
                urlish = true;
            }
            chunks.push(Chunk { start, end, codeish, urlish, list_punct });
        }

        let apos = if text.contains('\u{2019}') && !text.contains('\'') { '\u{2019}' } else { '\'' };
        Checker { text, french: base_lang == "fr", chars, toks, chunks, apos, out: Vec::new() }
    }

    fn push(&mut self, start: usize, end: usize, rule: &'static str, message: &str, suggestions: Vec<String>) {
        self.out.push(Raw { start, end, rule, message: message.to_string(), suggestions });
    }

    fn finish(mut self) -> Vec<Issue> {
        self.out.sort_by(|a, b| (a.start, a.end, a.rule).cmp(&(b.start, b.end, b.rule)));
        self.out.dedup_by(|a, b| a.start == b.start && a.end == b.end && a.rule == b.rule);
        // Map byte offsets to UTF-16 offsets in one pass.
        let mut wanted: Vec<usize> = self.out.iter().flat_map(|r| [r.start, r.end]).collect();
        wanted.sort_unstable();
        wanted.dedup();
        let mut map = Vec::with_capacity(wanted.len());
        let mut u16pos: u32 = 0;
        let mut wi = 0;
        for (pos, c) in self.text.char_indices() {
            while wi < wanted.len() && wanted[wi] <= pos {
                map.push((wanted[wi], u16pos));
                wi += 1;
            }
            u16pos = u16pos.saturating_add(c.len_utf16() as u32);
        }
        while wi < wanted.len() {
            map.push((wanted[wi], u16pos));
            wi += 1;
        }
        let conv = |b: usize| -> u32 {
            match map.binary_search_by(|e| e.0.cmp(&b)) {
                Ok(i) => map[i].1,
                Err(_) => 0,
            }
        };
        self.out
            .into_iter()
            .map(|r| Issue {
                start: conv(r.start),
                end: conv(r.end),
                rule: r.rule.to_string(),
                message: r.message,
                suggestions: r.suggestions,
            })
            .collect()
    }

    // --- helpers -------------------------------------------------------------------------------------------------

    fn ch(&self, k: usize) -> Option<char> {
        self.chars.get(k).map(|&(_, c)| c)
    }

    fn char_before(&self, pos: usize) -> Option<char> {
        self.text[..pos].chars().next_back()
    }

    fn char_at(&self, pos: usize) -> Option<char> {
        self.text[pos..].chars().next()
    }

    fn chunk_at(&self, pos: usize) -> Option<&Chunk> {
        let i = self.chunks.partition_point(|c| c.start <= pos);
        if i == 0 {
            return None;
        }
        let c = &self.chunks[i - 1];
        (pos < c.end).then_some(c)
    }

    fn codeish(&self, pos: usize) -> bool {
        self.chunk_at(pos).is_some_and(|c| c.codeish)
    }

    fn w(&self, i: usize) -> &str {
        self.toks.get(i).map_or("", |t| t.lower.as_str())
    }

    fn orig(&self, i: usize) -> &str {
        let t = &self.toks[i];
        &self.text[t.start..t.end]
    }

    fn is_lowercase_tok(&self, i: usize) -> bool {
        !self.orig(i).chars().any(|c| c.is_uppercase())
    }

    /// Tokens `i` and `i + 1` exist and are separated by spaces or tabs only.
    fn adj(&self, i: usize) -> bool {
        if i + 1 >= self.toks.len() {
            return false;
        }
        let gap = &self.text[self.toks[i].end..self.toks[i + 1].start];
        !gap.is_empty() && gap.chars().all(|c| c == ' ' || c == '\t' || c == '\u{A0}')
    }

    /// Token `i + 1` is the word `word`, right after token `i`, and is not the start of a hyphenated compound.
    fn next_is(&self, i: usize, word: &str) -> bool {
        self.adj(i) && self.w(i + 1) == word && self.char_at(self.toks[i + 1].end) != Some('-')
    }

    fn next_in(&self, i: usize, words: &[&str]) -> bool {
        self.adj(i) && words.contains(&self.w(i + 1)) && self.char_at(self.toks[i + 1].end) != Some('-')
    }

    /// Token `i` is followed by the end of the text, a line break or punctuation that ends a clause.
    fn ends_clause(&self, i: usize) -> bool {
        let rest = &self.text[self.toks[i].end..];
        match rest.trim_start_matches([' ', '\t']).chars().next() {
            None => true,
            Some(c) => matches!(c, '.' | '!' | '?' | ',' | ';' | ':' | ')' | '"' | '\u{201D}' | '\n' | '\r' | '\u{2026}'),
        }
    }

    fn with_apos(&self, i: usize, s: &str) -> String {
        let a = if self.orig(i).contains('\u{2019}') { '\u{2019}' } else { self.apos };
        s.replace('\'', &a.to_string())
    }

    /// Token `i` follows a clear sentence end: `.`, `!` or `?` and then whitespace (opening quotes allowed).
    fn after_sentence_end(&self, i: usize) -> bool {
        if i == 0 || i >= self.toks.len() {
            return false;
        }
        let prev = &self.toks[i - 1];
        let gap = &self.text[prev.end..self.toks[i].start];
        let mut has_end = false;
        let mut dots = 0;
        let mut closer_after = false;
        let mut in_space = false;
        let first = gap.chars().next();
        for c in gap.chars() {
            if !in_space {
                match c {
                    '.' => {
                        has_end = true;
                        dots += 1;
                    }
                    '!' | '?' => has_end = true,
                    c if c.is_whitespace() => {
                        if !has_end {
                            return false;
                        }
                        in_space = true;
                    }
                    c if is_closer(c) => {
                        if has_end {
                            closer_after = true;
                        }
                    }
                    _ => return false,
                }
            } else if !(c.is_whitespace() || is_opener(c)) {
                return false;
            }
        }
        if !has_end || !in_space || dots >= 2 || closer_after {
            return false;
        }
        if first == Some('.') {
            let p = prev.lower.as_str();
            if ABBREVIATIONS.contains(&p)
                || p.chars().count() == 1
                || p.chars().any(|c| c.is_ascii_digit())
                || self.char_before(prev.start) == Some('.')
            {
                return false;
            }
        }
        true
    }

    /// Token `i` starts the text, a line or a sentence.
    fn starts_sentence(&self, i: usize) -> bool {
        if i >= self.toks.len() {
            return false;
        }
        let before = if i == 0 { &self.text[..self.toks[0].start] } else { &self.text[self.toks[i - 1].end..self.toks[i].start] };
        if i == 0 || before.contains('\n') {
            let tail = before.rsplit('\n').next().unwrap_or("");
            return tail.chars().all(|c| c.is_whitespace() || is_opener(c));
        }
        self.after_sentence_end(i)
    }

    // --- language-neutral rules ----------------------------------------------------------------------------------

    fn repeated_words(&mut self) {
        for i in 0..self.toks.len().saturating_sub(1) {
            if !self.adj(i) || self.w(i) != self.w(i + 1) {
                continue;
            }
            let w = self.w(i);
            if w.chars().next().is_none_or(|c| !c.is_alphabetic()) || REPEAT_OK.contains(&w) {
                continue;
            }
            if self.char_before(self.toks[i].start) == Some('-') || self.char_at(self.toks[i + 1].end) == Some('-') {
                continue;
            }
            let (s, e) = (self.toks[i].start, self.toks[i + 1].end);
            let first = self.orig(i).to_string();
            self.push(s, e, "repeated_word", "Repeated word.", vec![first]);
        }
    }

    fn double_spaces(&mut self) {
        let n = self.chars.len();
        let mut k = 0;
        while k < n {
            if self.chars[k].1 != ' ' {
                k += 1;
                continue;
            }
            let s = k;
            while k < n && self.chars[k].1 == ' ' {
                k += 1;
            }
            if k - s < 2 || s == 0 || k >= n {
                continue;
            }
            let before = self.chars[s - 1].1;
            let after = self.chars[k].1;
            if before.is_whitespace() || after.is_whitespace() || matches!(after, ',' | '.' | ';' | ':' | '!' | '?') {
                continue;
            }
            let (bs, be) = (self.chars[s].0, self.chars[k].0);
            self.push(bs, be, "double_space", "Use one space.", vec![" ".to_string()]);
        }
    }

    fn space_before_punct(&mut self) {
        let n = self.chars.len();
        for k in 1..n {
            let c = self.chars[k].1;
            if !matches!(c, ',' | '.' | ';' | ':' | '!' | '?') {
                continue;
            }
            if self.french && matches!(c, ';' | ':' | '!' | '?') {
                continue;
            }
            let mut j = k;
            while j > 0 && matches!(self.chars[j - 1].1, ' ' | '\t') {
                j -= 1;
            }
            if j == k || j == 0 {
                continue;
            }
            let before = self.chars[j - 1].1;
            if !(before.is_alphanumeric() || is_mark(before) || matches!(before, ')' | ']' | '"' | '\u{201D}' | '\u{2019}'))
            {
                continue;
            }
            if c == ':' && before.is_ascii_digit() {
                continue;
            }
            match self.ch(k + 1) {
                None => {}
                Some(nc) if nc.is_whitespace() => {}
                _ => continue,
            }
            let (bs, be) = (self.chars[j].0, self.chars[k].0 + c.len_utf8());
            self.push(bs, be, "space_before_punct", "Remove the space before the punctuation mark.", vec![c.to_string()]);
        }
    }

    fn missing_space_after_punct(&mut self) {
        let n = self.chars.len();
        if n < 3 {
            return;
        }
        for k in 1..n - 1 {
            let c = self.chars[k].1;
            if !matches!(c, ',' | ';' | '.' | '!' | '?' | ':') {
                continue;
            }
            let prev = self.chars[k - 1].1;
            let next = self.chars[k + 1].1;
            if !prev.is_alphabetic() || !next.is_alphabetic() || is_unspaced_script(prev) || is_unspaced_script(next) {
                continue;
            }
            let pos = self.chars[k].0;
            let Some(chunk) = self.chunk_at(pos) else { continue };
            if chunk.codeish {
                continue;
            }
            let left2 = k >= 2 && self.ch(k - 2).is_some_and(|c| c.is_alphabetic());
            let right2 = self.ch(k + 2).is_some_and(|c| c.is_alphabetic());
            let right2_lower = self.ch(k + 2).is_some_and(|c| c.is_lowercase());
            let ok = match c {
                ',' | ';' => left2 && right2 && chunk.list_punct <= 1,
                '.' | ':' => {
                    let camel = {
                        let mut m = k + 3;
                        let mut found = false;
                        while m < n && m < k + 64 {
                            let ch = self.chars[m].1;
                            if !ch.is_alphabetic() {
                                break;
                            }
                            if ch.is_uppercase() {
                                found = true;
                                break;
                            }
                            m += 1;
                        }
                        found
                    };
                    (c == ':' || prev.is_lowercase()) && left2 && next.is_uppercase() && right2_lower && !camel
                }
                _ => prev.is_lowercase() && next.is_uppercase() && (right2_lower || !right2),
            };
            if ok {
                self.push(
                    pos,
                    pos + c.len_utf8(),
                    "missing_space_after_punct",
                    "Add a space after the punctuation mark.",
                    vec![format!("{c} ")],
                );
            }
        }
    }

    fn brackets_and_quotes(&mut self) {
        // Split into paragraphs (lines) over the char vector.
        let n = self.chars.len();
        let mut paras: Vec<(usize, usize)> = Vec::new();
        let mut s = 0;
        for k in 0..n {
            if matches!(self.chars[k].1, '\n' | '\u{2029}') {
                paras.push((s, k));
                s = k + 1;
            }
        }
        paras.push((s, n));
        for (pi, &(a, b)) in paras.iter().enumerate() {
            self.brackets_in(a, b);
            // First visible character of the next non-blank paragraph (looked up only when a count is odd, so the
            // total work stays linear).
            let next_first = || {
                paras[pi + 1..]
                    .iter()
                    .find_map(|&(x, y)| (x..y).map(|k| self.chars[k].1).find(|c| !c.is_whitespace()))
            };
            // Double quotes of any style, by parity (works for “…”, „…“, ”…” and "…"). Inch marks are skipped.
            let mut last: Option<usize> = None;
            let mut count = 0usize;
            let mut g_last: Option<usize> = None;
            let mut g_count = 0usize;
            for k in a..b {
                let c = self.chars[k].1;
                match c {
                    '"' => {
                        if k > 0 && self.chars[k - 1].1.is_ascii_digit() {
                            continue;
                        }
                        count += 1;
                        last = Some(k);
                    }
                    '\u{201C}' | '\u{201D}' | '\u{201E}' | '\u{201F}' => {
                        count += 1;
                        last = Some(k);
                    }
                    '\u{AB}' | '\u{BB}' => {
                        g_count += 1;
                        g_last = Some(k);
                    }
                    _ => {}
                }
            }
            let quote_open = count % 2 == 1
                && !next_first().is_some_and(|c| matches!(c, '"' | '\u{201C}' | '\u{201E}' | '\u{201D}'));
            let guillemet_open =
                g_count % 2 == 1 && !next_first().is_some_and(|c| matches!(c, '\u{AB}' | '\u{BB}'));
            if quote_open {
                if let Some(k) = last {
                    let (p, c) = self.chars[k];
                    self.push(p, p + c.len_utf8(), "unbalanced_quote", "This quotation mark has no matching pair.", vec![]);
                }
            }
            if guillemet_open {
                if let Some(k) = g_last {
                    let (p, c) = self.chars[k];
                    self.push(p, p + c.len_utf8(), "unbalanced_quote", "This quotation mark has no matching pair.", vec![]);
                }
            }
        }
    }

    fn brackets_in(&mut self, a: usize, b: usize) {
        let mut stack: Vec<(usize, char)> = Vec::new();
        let mut counts = [0usize; 3];
        let idx = |c: char| match c {
            '(' | ')' => 0,
            '[' | ']' => 1,
            _ => 2,
        };
        let mut bad: Vec<usize> = Vec::new();
        for k in a..b {
            let c = self.chars[k].1;
            let prev = if k > a { Some(self.chars[k - 1].1) } else { None };
            let prev2 = if k > a + 1 { Some(self.chars[k - 2].1) } else { None };
            match c {
                '(' | '[' | '{' => {
                    // Sad face ":(" is not a bracket.
                    if c == '(' && matches!(prev, Some(':' | ';' | '='))
                        || c == '(' && matches!(prev, Some('-' | '\'' | '^')) && matches!(prev2, Some(':' | ';' | '='))
                    {
                        continue;
                    }
                    stack.push((k, c));
                    counts[idx(c)] += 1;
                }
                ')' | ']' | '}' => {
                    let open = match c {
                        ')' => '(',
                        ']' => '[',
                        _ => '{',
                    };
                    let top = stack.last().map(|x| x.1);
                    if top == Some(open) {
                        stack.pop();
                        counts[idx(c)] -= 1;
                    } else if counts[idx(c)] == 0 && matches!((top, c), (Some('['), ')') | (Some('('), ']')) {
                        // Half-open interval such as [0, 1).
                        let (_, o) = stack.pop().unwrap_or((0, '('));
                        counts[idx(o)] -= 1;
                    } else if counts[idx(c)] > 0 {
                        while let Some((pk, pc)) = stack.pop() {
                            counts[idx(pc)] -= 1;
                            if pc == open {
                                break;
                            }
                            bad.push(pk);
                        }
                    } else {
                        // Smileys such as :) ;-) and list markers such as "1)" "a)" "iv)".
                        if c == ')' {
                            if matches!(prev, Some(':' | ';' | '='))
                                || matches!(prev, Some('-' | '\'' | '^' | 'D' | 'P')) && matches!(prev2, Some(':' | ';' | '='))
                            {
                                continue;
                            }
                            let mut m = k;
                            while m > a && k - m < 4 && self.chars[m - 1].1.is_alphanumeric() {
                                m -= 1;
                            }
                            let len = k - m;
                            if (1..=3).contains(&len) && (m == a || self.chars[m - 1].1.is_whitespace()) {
                                continue;
                            }
                        }
                        bad.push(k);
                    }
                }
                _ => {}
            }
        }
        bad.extend(stack.iter().map(|x| x.0));
        bad.sort_unstable();
        for k in bad {
            let (p, c) = self.chars[k];
            self.push(p, p + c.len_utf8(), "unbalanced_bracket", "This bracket has no matching pair.", vec![]);
        }
    }

    // --- English rules ---------------------------------------------------------------------------------------------

    fn sentence_start(&mut self) {
        for i in 0..self.toks.len() {
            let start = if i == 0 {
                let before = &self.text[..self.toks[0].start];
                if !before.chars().all(|c| c.is_whitespace() || is_opener(c)) {
                    continue;
                }
                // At the very start, only flag when the first line reads as a sentence: more words, and it ends
                // with sentence punctuation.
                let rest = &self.text[self.toks[0].end..];
                let line = rest.split('\n').next().unwrap_or("");
                self.adj(0) && line.contains(['.', '!', '?'])
            } else {
                self.after_sentence_end(i)
            };
            if !start {
                continue;
            }
            let orig = self.orig(i);
            let mut cs = orig.chars();
            let Some(first) = cs.next() else { continue };
            if !first.is_lowercase() || cs.any(|c| c.is_uppercase()) {
                continue;
            }
            let w = self.w(i);
            if matches!(w, "i" | "i'm" | "i've" | "i'll" | "i'd")
                || self.chunk_at(self.toks[i].start).is_some_and(|c| c.urlish)
            {
                continue;
            }
            // File names and domains: "config.json", "example.com".
            let rest = &self.text[self.toks[i].end..];
            let mut rc = rest.chars();
            let dot_after = rc.next() == Some('.');
            if dot_after && (rc.next().is_some_and(|c| c.is_alphanumeric()) || ABBREVIATIONS.contains(&w)) {
                continue; // "config.json", "e.g.", "vs."
            }
            let (s, e) = (self.toks[i].start, self.toks[i].end);
            let fixed = capitalize(orig);
            self.push(s, e, "sentence_start_lowercase", "Start the sentence with a capital letter.", vec![fixed]);
        }
    }

    fn articles(&mut self) {
        for i in 0..self.toks.len().saturating_sub(1) {
            let art = self.w(i);
            if art != "a" && art != "an" {
                continue;
            }
            if !self.adj(i) {
                continue;
            }
            let orig_art = self.orig(i).to_string();
            if orig_art.starts_with(|c: char| c.is_uppercase()) && !self.starts_sentence(i) {
                continue; // "Plan A", "vitamin A", "Grade A eggs"
            }
            let next = self.orig(i + 1);
            if NOT_AFTER_ARTICLE.contains(&self.w(i + 1)) {
                continue;
            }
            let after = self.char_at(self.toks[i + 1].end);
            let Some(want_an) = expected_an(next, after) else { continue };
            // Shouting: "A ONE-TIME OFFER".
            if next.len() >= 2 && next.chars().all(|c| c.is_ascii_uppercase()) {
                let shout = |j: usize| {
                    j < self.toks.len() && {
                        let o = self.orig(j);
                        o.chars().count() >= 2 && o.chars().all(|c| !c.is_lowercase()) && o.chars().any(|c| c.is_alphabetic())
                    }
                };
                if (i > 0 && shout(i - 1)) || shout(i + 2) {
                    continue;
                }
            }
            if self.codeish(self.toks[i + 1].start) {
                continue;
            }
            let (s, e) = (self.toks[i].start, self.toks[i].end);
            if want_an && art == "a" {
                self.push(s, e, "a_an", "Use \"an\" before a vowel sound.", vec![match_case(&orig_art, "an")]);
            } else if !want_an && art == "an" {
                self.push(s, e, "a_an", "Use \"a\" before a consonant sound.", vec![match_case(&orig_art, "a")]);
            }
        }
    }

    fn confusion(&mut self, i: usize, repl: &str, message: &str) {
        let orig = self.orig(i).to_string();
        let fixed = self.with_apos(i, &match_case(&orig, repl));
        let (s, e) = (self.toks[i].start, self.toks[i].end);
        self.push(s, e, "common_confusion", message, vec![fixed]);
    }

    fn confusions(&mut self) {
        const ITS_NEXT: &[&str] = &["a", "an", "the", "not", "been", "gonna", "getting", "alright", "okay", "raining", "snowing"];
        const YOURE_NEXT: &[&str] = &["a", "an", "the", "not", "gonna"];
        for i in 0..self.toks.len() {
            let w = self.w(i).to_string();
            let next_lower = i + 1 < self.toks.len() && self.is_lowercase_tok(i + 1);
            match w.as_str() {
                "its" if next_lower
                    && (self.next_in(i, ITS_NEXT) || (self.next_is(i, "going") && self.next_is(i + 1, "to"))) =>
                {
                    self.confusion(i, "it's", "Did you mean \"it's\" (it is)?");
                }
                "it's" if self.next_is(i, "own") => {
                    self.confusion(i, "its", "Did you mean \"its\" (belonging to it)?");
                }
                "your" if next_lower
                    && (self.next_in(i, YOURE_NEXT)
                        || (self.next_is(i, "going") && self.next_is(i + 1, "to"))
                        || (self.next_is(i, "welcome") && self.ends_clause(i + 1))) =>
                {
                    self.confusion(i, "you're", "Did you mean \"you're\" (you are)?");
                }
                "you're" if self.next_is(i, "own") => {
                    self.confusion(i, "your", "Did you mean \"your\" (belonging to you)?");
                }
                "their" if next_lower && self.next_in(i, &["is", "are", "was", "were"]) => {
                    self.confusion(i, "there", "Did you mean \"there\"?");
                }
                "their" if next_lower && self.next_is(i, "going") && self.next_is(i + 1, "to") => {
                    self.confusion(i, "they're", "Did you mean \"they're\" (they are)?");
                }
                "there" | "they're" if self.next_is(i, "own") => {
                    self.confusion(i, "their", "Did you mean \"their\" (belonging to them)?");
                }
                "they're" if self.next_in(i, &["is", "are"]) => {
                    self.confusion(i, "there", "Did you mean \"there\"?");
                }
                "then" if i > 0
                    && self.adj(i - 1)
                    && COMPARATIVES.contains(&self.w(i - 1))
                    && self.adj(i)
                    && self.toks[i + 1..].first().is_some_and(|t| t.lower.starts_with(|c: char| c.is_alphanumeric())) =>
                {
                    self.confusion(i, "than", "Use \"than\" in comparisons.");
                }
                "of" if i > 0
                    && self.adj(i - 1)
                    && matches!(self.w(i - 1), "could" | "should" | "would")
                    && !self.next_is(i, "course") =>
                {
                    self.confusion(i, "have", "Use \"have\" after could, should or would.");
                }
                "alot" => {
                    self.confusion(i, "a lot", "Write \"a lot\" as two words.");
                }
                "loose" if i > 0 && self.adj(i - 1) && self.w(i - 1) == "to" && self.is_lowercase_tok(i) => {
                    self.confusion(i, "lose", "Did you mean \"lose\" (not win, misplace)?");
                }
                "affect" | "affects"
                    if (i > 0 && self.adj(i - 1) && self.w(i - 1) == "side")
                        || (i > 0
                            && self.adj(i - 1)
                            && matches!(self.w(i - 1), "a" | "an" | "the" | "no" | "any")
                            && self.next_in(i, &["on", "of", "upon"])) =>
                {
                    let repl = if w == "affects" { "effects" } else { "effect" };
                    self.confusion(i, repl, "Did you mean \"effect\" (the result)?");
                }
                _ => {}
            }
        }
    }

    fn agreement(&mut self) {
        const TAG: &[&str] = &["you", "i", "we", "they", "he", "she", "it"];
        for i in 0..self.toks.len().saturating_sub(1) {
            if !self.adj(i) {
                continue;
            }
            let subj = self.w(i).to_string();
            let verb = self.w(i + 1).to_string();
            let j = i + 1;
            let repl = match (subj.as_str(), verb.as_str()) {
                ("he" | "she" | "it", "don't") if !self.next_in(j, TAG) => Some("doesn't"),
                ("we" | "they", "doesn't") if !self.next_in(j, TAG) => Some("don't"),
                ("i", "doesn't") if self.orig(i) == "I" && !self.next_in(j, TAG) => Some("don't"),
                ("we" | "they", "was") => Some("were"),
                ("he" | "she" | "it", "have") => {
                    let blocked = i > 0 && HAVE_OK_BEFORE.contains(&self.w(i - 1));
                    let follows = self.next_in(j, DETERMINERS) || self.next_in(j, PARTICIPLES);
                    (!blocked && follows).then_some("has")
                }
                _ => None,
            };
            if let Some(r) = repl {
                let orig = self.orig(j).to_string();
                let fixed = self.with_apos(j, &match_case(&orig, r));
                let (s, e) = (self.toks[j].start, self.toks[j].end);
                self.push(s, e, "agreement", "The verb does not agree with the subject.", vec![fixed]);
            }
        }
    }

    fn wordy(&mut self) {
        for i in 0..self.toks.len() {
            for &(phrase, repl) in WORDY {
                if self.w(i) != phrase[0] || i + phrase.len() > self.toks.len() {
                    continue;
                }
                let ok = phrase.iter().enumerate().skip(1).all(|(k, p)| self.adj(i + k - 1) && self.w(i + k) == *p);
                if !ok {
                    continue;
                }
                let last = i + phrase.len() - 1;
                let (s, e) = (self.toks[i].start, self.toks[last].end);
                let orig = self.orig(i).to_string();
                let msg = format!("Wordy phrase. Consider \"{repl}\".");
                self.push(s, e, "wordy", &msg, vec![match_case(&orig, repl)]);
                break;
            }
        }
    }

    fn capital_i(&mut self) {
        for i in 0..self.toks.len() {
            let orig = self.orig(i);
            let lower = self.w(i);
            if !orig.starts_with('i') || !matches!(lower, "i" | "i'm" | "i've" | "i'll" | "i'd") {
                continue;
            }
            let (s, e) = (self.toks[i].start, self.toks[i].end);
            let before = self.char_before(s);
            let after = self.char_at(e);
            if matches!(
                before,
                Some('.' | '/' | '\\' | '-' | '_' | '@' | '#' | '$' | '&' | '\'' | '\u{2019}' | '`' | '~' | '^' | '*' | '+' | '=' | '<' | '>' | '[' | '{' | '(')
            ) {
                continue;
            }
            if matches!(after, Some(')' | '-' | '_' | '/' | '\\' | ']' | '}' | '=' | '+' | '*' | '<' | '>' | '[' | '(' | '`' | '\'' | '\u{2019}')) {
                continue;
            }
            if after == Some('.') {
                // "i.e." or a roman-numeral list item "i." at the start of a line.
                let mut rc = self.text[e..].chars();
                rc.next();
                let at_line_start = before.is_none_or(|c| c == '\n');
                if rc.next().is_some_and(|c| c.is_alphanumeric()) || at_line_start {
                    continue;
                }
            }
            if self.codeish(s) {
                continue;
            }
            // Code in prose: "for i in", "let i = 0", "i + 1".
            let next_sig = self.text[e..].trim_start_matches([' ', '\t']).chars().next();
            if matches!(next_sig, Some('=' | '+' | '-' | '*' | '/' | '<' | '>' | '[' | '%')) {
                continue;
            }
            if i > 0 && matches!(self.w(i - 1), "for" | "let" | "var" | "int" | "letter" | "variable" | "index" | "vowel") {
                continue;
            }
            let fixed = capitalize(orig);
            self.push(s, e, "capital_i", "Write the pronoun \"I\" with a capital letter.", vec![fixed]);
        }
    }
}

/// Whether `word` takes "an" (`Some(true)`), "a" (`Some(false)`), or is unclear (`None`).
pub(super) fn expected_an(word: &str, after: Option<char>) -> Option<bool> {
    let first = word.chars().next()?;
    if !first.is_ascii_alphabetic() || word.chars().any(|c| c.is_ascii_digit()) || word.chars().count() < 2 {
        return None;
    }
    let all_upper = word.chars().all(|c| c.is_ascii_uppercase());
    if all_upper {
        // Initialism: the article follows the name of the first letter ("an FBI agent", "a URL").
        if word.len() > 4 || WORD_ACRONYMS.contains(&word) {
            return None;
        }
        return Some("AEFHILMNORSX".contains(first));
    }
    if word.chars().skip(1).any(|c| c.is_uppercase()) && first.is_uppercase() {
        return None; // "PhD", "McDonald's", "MSc"
    }
    if !word.chars().all(|c| c.is_ascii_alphabetic() || is_apostrophe(c)) {
        return None;
    }
    let lower = word.to_ascii_lowercase();
    let l = lower.as_str();
    if !l.chars().any(|c| "aeiouy".contains(c)) {
        return None; // lowercase initialisms such as "hr", "sms"
    }
    let starts = |ps: &[&str]| ps.iter().any(|p| l.starts_with(p));
    if starts(&["hour", "honest", "honor", "honour", "heir"]) {
        return Some(true);
    }
    match first.to_ascii_lowercase() {
        'h' => {
            // Words where "an" is an accepted older style, or the sound varies.
            if starts(&["histor", "hotel", "herb", "homage", "habitu", "hyster", "heredit", "heroic", "hypothe", "halluc", "horrend", "humbl"]) {
                None
            } else {
                Some(false)
            }
        }
        'x' => None,
        'y' => {
            let second = l.chars().nth(1)?;
            if "aeiou".contains(second) { Some(false) } else { None }
        }
        'u' => {
            if let Some(rest) = l.strip_prefix("uni") {
                return match rest.chars().next() {
                    Some('c' | 'f' | 'o' | 'q' | 's' | 't' | 'v' | 'x' | 'b' | 'p' | 'k' | 'g') => Some(false),
                    Some('m' | 'n') => Some(true),
                    None if after != Some('-') => Some(false),
                    _ => None,
                };
            }
            if starts(&["use", "usu", "usa", "usur", "uti", "ute", "uto", "uri", "ura", "uro", "ure", "uk", "ubiq", "ufo", "unan", "unar", "uvu", "ural"]) {
                Some(false)
            } else {
                Some(true)
            }
        }
        'e' => {
            if l == "euler" || l.starts_with("euler'") {
                None
            } else if starts(&["eu", "ewe"]) {
                Some(false)
            } else {
                Some(true)
            }
        }
        'o' => {
            if matches!(l, "one" | "once" | "onesie" | "one's") {
                Some(false)
            } else if starts(&["ouija", "oaxaca"]) {
                None
            } else {
                Some(true)
            }
        }
        'a' | 'i' => Some(true),
        _ => Some(false),
    }
}
