//! Reads `grammar_rules.txt` and finds the places in a text that fit a rule. The file says how a rule is written.

use super::english::{self, ADJ, BASE, GERUND, NOUN, PARTICIPLE, PAST, SELDOM, THIRD, VERB};
use std::collections::HashMap;
use std::sync::OnceLock;

static TEXT: &str = include_str!("grammar_rules.txt");

/// A word of the text, as the rules see it.
pub struct Word<'a> {
    pub lower: &'a str,
    /// What the word can be: the bits of [`kind`].
    pub kinds: u64,
    /// Only spaces are between this word and the next one.
    pub joined: bool,
    /// Part of an address, of code or of a word with a hyphen: no rule reads it.
    pub closed: bool,
    pub starts: bool,
    pub ends: bool,
    /// Has a capital letter at its start and is not the first word of a sentence.
    pub name: bool,
    pub capital: bool,
}

/// A place that fits a rule: words `from..to`, and what to put there.
pub struct Hit {
    pub from: usize,
    pub to: usize,
    pub rule: &'static str,
    pub message: &'static str,
    pub order: usize,
    pub with: Vec<String>,
}

// --- kinds of words ------------------------------------------------------------------------------------------------

const K_BASE: u64 = 1;
const K_S: u64 = 1 << 1;
const K_PAST: u64 = 1 << 2;
const K_PART: u64 = 1 << 3;
const K_ING: u64 = 1 << 4;
const K_PASTONLY: u64 = 1 << 5;
const K_N: u64 = 1 << 6;
const K_NP: u64 = 1 << 7;
const K_ANYN: u64 = 1 << 8;
const K_ADJ: u64 = 1 << 9;
const K_COMP: u64 = 1 << 10;
const K_SUP: u64 = 1 << 11;
const K_LIST: u32 = 12;
const K_NAME: u64 = 1 << 62;
const K_CAP: u64 = 1 << 63;

/// Small words, by kind. A word can be in more than one.
const LISTS: &[(&str, &str)] = &[
    ("det", "a an the my your his her its our their this that these those some any no every each"),
    ("pron", "i you he she it we they"),
    ("obj", "me you him her it us them"),
    ("num", "two three four five six seven eight nine ten eleven twelve fifteen twenty thirty forty fifty hundred thousand"),
    ("be", "am is are was were be been being"),
    ("have", "have has had"),
    ("had", "have has had having haven't hasn't hadn't"),
    ("modal", "can could will would shall should may might must cannot can't won't couldn't wouldn't shouldn't"),
    ("prep", "in on at of for to from with by about into over under after before between through during without near behind above below \
      beside inside outside against among around across along until since than as like per off up down out"),
    // After these the simple form of a verb is right: "does he go", "let him go", "I suggest he go".
    ("bareok", "does did do will would can could should shall may might must let make made makes making help helps helped see saw seen \
      watch watched hear heard feel felt have had doesn't didn't don't won't wouldn't can't couldn't shouldn't cannot not to that and or nor \
      lest if whether need dare bid rather than neither but suggest suggested suggests recommend recommended insist insisted demand \
      demanded request requested propose proposed ask asked require required essential important necessary vital with of for before until \
      unless as though did both"),
    // Nouns that the rules on one and more than one do not judge.
    ("odd", "data media news series species means mathematics physics economics politics athletics headquarters statistics thanks works \
      goods fish sheep deer aircraft people police staff rest lot lots number majority half most kind sort type bit pair couple way least best \
      one other others same own offspring aspirin bacteria cattle dice dead blind rich poor clothes informations advices equipments furnitures homeworks luggages softwares feedbacks trousers scissors glasses jeans pants congratulations little following latter former last first second third next past present future left right good bad past more less \
      minutes hours days weeks months years rupees dollars pounds miles kilometres percent times states nations lens gas bus this his us"),
    ("coll", "team staff family government police committee board group class crew audience public council couple pair band club \
      party union army navy press jury majority minority faculty youth generation opposition crowd set"),
    ("mass", "advice information furniture equipment homework luggage baggage software hardware news music water money time work rice \
      sugar milk bread air traffic weather knowledge progress research evidence help food health education electricity power land space \
      coffee tea paper gold silver cotton wood love peace life trust energy experience history business"),
    ("quantity", "lot few number couple dozen hundred thousand million billion lakh crore variety range handful series host bunch pair \
      total group set majority minority plenty wealth good great large small wide huge long fair considerable limited growing few"),
    ("unitlike", "year month week day hour minute second foot inch mile metre meter kilometre kilometer kilo kilogram gram litre liter ton \
      rupee dollar pound euro cent percent degree star phase room bedroom storey story man woman person member way part piece point page step \
      stage lane door seater car time fold plus dozen hundred thousand million billion lakh crore ply x o'clock past minutes hours days weeks \
      months years rupees dollars miles kilometres points times stone head"),
];

/// Small words that a dictionary also has as a noun or a verb ("does" as more than one "doe"). For the rules they are only small
/// words.
const SMALL: &str = "a an the i you he she it we they me him her us them my your his its our their this that these those and or but nor \
    so if as at by for from in into of off on onto out over to up with within without about above after against all along also although \
    am among any anything are because been before being below between both can cannot could did do does doing done down during each either \
    enough even ever every everyone everybody everything except few had has have having here how however i'm is just least less many may might \
    more most much must neither never no nobody none not nothing now often only other others ought own per perhaps quite rather same shall \
    should since some somebody someone something such than then there therefore though through thus till too under unless until upon very was \
    were what whatever when where whether which while who whom whose why will would yes yet one two three four five six seven eight nine ten \
    please today tomorrow yesterday anyone anybody again already always almost maybe soon still else etc next last let's back like well";

fn lists() -> &'static HashMap<&'static str, u64> {
    static T: OnceLock<HashMap<&'static str, u64>> = OnceLock::new();
    T.get_or_init(|| {
        let mut m = HashMap::new();
        for (i, (_, words)) in LISTS.iter().enumerate() {
            for w in words.split_whitespace() {
                *m.entry(w).or_insert(0) |= 1u64 << (K_LIST + i as u32);
            }
        }
        m
    })
}

fn small(w: &str) -> bool {
    static T: OnceLock<std::collections::HashSet<&'static str>> = OnceLock::new();
    T.get_or_init(|| SMALL.split_whitespace().collect()).contains(w)
}

/// The kinds of a word in small letters.
pub fn kinds(w: &str) -> u64 {
    let mut k = lists().get(w).copied().unwrap_or(0);
    // "How've you been", "He'd gone".
    if w.ends_with("'ve") || w.ends_with("'d") {
        k |= kind("had").unwrap_or(0);
    }
    if w.len() < 2 || !w.is_ascii() || w.contains('\'') {
        return k;
    }
    // "like", "back" and "well" are verbs or nouns only in a few places; a verb form of "be", "have" and "do" has its own rules.
    if small(w) {
        return match w {
            "like" => k | K_BASE,
            "do" | "have" => k | K_BASE,
            "did" | "had" => k | K_PAST,
            "done" => k | K_PART,
            "does" | "has" | "is" => k | K_S,
            _ => k,
        };
    }
    let c = english::classes(w);
    // The past of a common verb, and seldom a verb of its own ("to saw wood").
    let past = matches!(w, "saw" | "felt" | "fell" | "wound" | "ground" | "bore" | "rose" | "left" | "wove");
    let mut forms = 0;
    for (base, f) in english::verb_forms(w) {
        if english::classes(&base) & VERB != 0 || f & BASE == 0 {
            forms |= f;
        }
    }
    if past {
        forms &= !BASE;
    }
    for (bit, kind) in [(BASE, K_BASE), (THIRD, K_S), (PAST, K_PAST), (PARTICIPLE, K_PART), (GERUND, K_ING)] {
        if forms & bit != 0 {
            k |= kind;
        }
    }
    if forms & PAST != 0 && forms & (PARTICIPLE | BASE) == 0 {
        k |= K_PASTONLY;
    }
    let many = english::singular(w);
    if many.is_some() {
        k |= K_NP | K_ANYN;
    }
    if c & NOUN != 0 && many.is_none() {
        k |= K_N;
    }
    if c & (NOUN | NOUN << SELDOM) != 0 {
        k |= K_ANYN;
    }
    if c & ADJ != 0 {
        k |= K_ADJ;
    }
    if let Some((_, est)) = english::compares(w) {
        k |= if est { K_SUP } else { K_COMP };
    }
    k
}

fn kind(name: &str) -> Option<u64> {
    Some(match name {
        "base" => K_BASE,
        "s" => K_S,
        "past" => K_PAST,
        "part" => K_PART,
        "ing" => K_ING,
        "pastonly" => K_PASTONLY,
        "v" => K_BASE | K_S | K_PAST | K_PART | K_ING,
        "n" => K_N,
        "np" => K_NP,
        "anyn" => K_ANYN | K_NP,
        "adj" => K_ADJ,
        "comp" => K_COMP,
        "sup" => K_SUP,
        "name" => K_NAME,
        "cap" => K_CAP,
        "any" => u64::MAX,
        _ => 1 << (K_LIST + LISTS.iter().position(|l| l.0 == name)? as u32),
    })
}

// --- the rules -------------------------------------------------------------------------------------------------------

/// One part of "a&!b": a word or a kind, and whether it must not fit.
struct Atom {
    not: bool,
    /// One word, or a few in brackets: "!(is,was)".
    words: Vec<&'static str>,
    kinds: u64,
}
struct Spec {
    not: bool,
    any: Vec<Vec<Atom>>,
}
enum Item {
    Word(Spec),
    Maybe(Spec),
    Next(Spec),
    Before(Spec),
    Start,
    /// The start of a part, and whether "and" is before it too.
    Part(bool),
    End,
    Open,
    Close,
    Asks(&'static str),
}
struct Rule {
    items: Vec<Item>,
    with: Vec<&'static str>,
    id: &'static str,
    message: &'static str,
}
struct Rules {
    all: Vec<Rule>,
    /// The rules whose first word is one of a few words, by that word.
    by_word: HashMap<&'static str, Vec<usize>>,
    others: Vec<usize>,
}

fn spec(t: &'static str) -> Result<Spec, String> {
    let (not, t) = t.strip_prefix('!').map_or((false, t), |r| (true, r));
    let mut any = Vec::new();
    for a in t.split('|') {
        let mut all = Vec::new();
        for b in a.split('&') {
            let (not, b) = b.strip_prefix('!').map_or((false, b), |r| (true, r));
            all.push(match b.strip_prefix('@') {
                Some(n) => Atom { not, words: Vec::new(), kinds: kind(n).ok_or_else(|| format!("no kind {n}"))? },
                None if b.is_empty() => return Err(format!("an empty word in {t}")),
                None => Atom { not, words: b.trim_matches(['(', ')']).split(',').collect(), kinds: 0 },
            });
        }
        any.push(all);
    }
    Ok(Spec { not, any })
}

fn read(line: &'static str) -> Result<Rule, String> {
    let (pattern, rest) = line.split_once(" => ").ok_or("no =>")?;
    let mut f = rest.splitn(3, " | ");
    let with = f.next().ok_or("no replacement")?.split(" / ").map(str::trim).collect();
    let (id, message) = (f.next().ok_or("no id")?.trim(), f.next().ok_or("no message")?.trim());
    let mut items = Vec::new();
    for t in pattern.split_whitespace() {
        let mut t = t;
        if let Some(r) = t.strip_prefix('[') {
            items.push(Item::Open);
            t = r;
        }
        let close = t.ends_with(']');
        t = t.trim_end_matches(']');
        items.push(match t {
            "^" => Item::Start,
            "%" => Item::Part(false),
            "%+" => Item::Part(true),
            "$" => Item::End,
            _ => match t.as_bytes().first() {
                Some(b'#') => Item::Asks(&t[1..]),
                Some(b'>') => Item::Next(spec(&t[1..])?),
                Some(b'<') => Item::Before(spec(&t[1..])?),
                Some(b'?') => Item::Maybe(spec(&t[1..])?),
                _ => Item::Word(spec(t)?),
            },
        });
        if close {
            items.push(Item::Close);
        }
    }
    let n = |f: fn(&Item) -> bool| items.iter().filter(|i| f(i)).count();
    if n(|i| matches!(i, Item::Open)) != 1 || n(|i| matches!(i, Item::Close)) != 1 {
        return Err("a rule needs one [ and one ]".into());
    }
    Ok(Rule { items, with, id, message })
}

fn rules() -> &'static Rules {
    static T: OnceLock<Rules> = OnceLock::new();
    T.get_or_init(|| {
        let mut r = Rules { all: Vec::new(), by_word: HashMap::new(), others: Vec::new() };
        // A test reads each line, so a wrong line never comes here in an app.
        for rule in TEXT.lines().filter(|l| l.contains(" => ") && !l.starts_with("# ")).filter_map(|l| read(l).ok()) {
            let i = r.all.len();
            let first = rule.items.iter().find_map(|x| match x {
                Item::Word(s) => Some(s.any.iter().map(|a| a.iter().find(|a| !a.not && a.kinds == 0).and_then(|a| a.words.first().copied())).collect::<Option<Vec<_>>>().filter(|_| !s.not)),
                Item::Maybe(_) => Some(None),
                _ => None,
            });
            match first.flatten() {
                Some(words) => words.into_iter().for_each(|w| {
                    let l = r.by_word.entry(w).or_default();
                    if l.last() != Some(&i) {
                        l.push(i);
                    }
                }),
                None => r.others.push(i),
            }
            r.all.push(rule);
        }
        r
    })
}

/// Words after which a new part of a sentence starts.
const PART_AFTER: &[&str] = &[
    "because", "but", "so", "although", "though", "while", "whereas", "think", "know", "believe", "hope", "say", "says", "said", "when", "if", "unless",
    "sure", "guess", "feel",
];

struct Reader<'a, 'b> {
    words: &'b [Word<'a>],
}

impl Reader<'_, '_> {
    fn fits(&self, s: &Spec, i: usize) -> bool {
        let Some(w) = self.words.get(i) else { return false };
        if w.closed {
            return false;
        }
        let kinds = w.kinds | if w.name { K_NAME } else { 0 } | if w.capital { K_CAP } else { 0 };
        // A name is no noun or verb: "Mark was here", "in Rose Street".
        let kinds = if w.name { kinds & (K_NAME | K_CAP) | lists().get(w.lower).copied().unwrap_or(0) } else { kinds };
        s.any.iter().any(|all| all.iter().all(|a| a.not != if a.kinds == u64::MAX { true } else if a.kinds != 0 { kinds & a.kinds != 0 } else { a.words.contains(&w.lower) })) != s.not
    }

    /// Goes through the items of a rule from word `i`. `got` has the word for each part of the pattern.
    fn go(&self, items: &[Item], i: usize, open: Option<usize>, close: Option<usize>, got: &mut Vec<Option<usize>>) -> Option<(usize, usize)> {
        let Some((item, rest)) = items.split_first() else {
            return Some((open?, close?));
        };
        // Word i is right after the word before it.
        let next = i < self.words.len() && (got.iter().all(Option::is_none) || i > 0 && self.words[i - 1].joined);
        let before = i > 0 && self.words[i - 1].joined;
        match item {
            Item::Open => self.go(rest, i, Some(i), close, got),
            Item::Close => self.go(rest, i, open, Some(i), got),
            Item::Start => self.words.get(i).filter(|w| w.starts).and_then(|_| self.go(rest, i, open, close, got)),
            Item::Part(and) => {
                let ok = self.words.get(i).is_some_and(|w| w.starts) || before && (PART_AFTER.contains(&self.words[i - 1].lower) || *and && self.words[i - 1].lower == "and");
                ok.then(|| self.go(rest, i, open, close, got)).flatten()
            }
            Item::End => (i > 0 && self.words[i - 1].ends).then(|| self.go(rest, i, open, close, got)).flatten(),
            Item::Next(s) => {
                // A word with a hyphen or an address comes: nobody can say what it is.
                if s.not && i > 0 && self.words[i - 1].joined && self.words.get(i).is_some_and(|w| w.closed) {
                    return None;
                }
                let fits = i > 0 && self.words[i - 1].joined && self.fits_plain(s, i);
                (fits != s.not).then(|| self.go(rest, i, open, close, got)).flatten()
            }
            Item::Before(s) => {
                let fits = before && self.fits_plain(s, i - 1);
                (fits != s.not).then(|| self.go(rest, i, open, close, got)).flatten()
            }
            Item::Asks(q) => self.asks(q, i).then(|| self.go(rest, i, open, close, got)).flatten(),
            Item::Word(s) => {
                if !next || !self.fits(s, i) {
                    return None;
                }
                got.push(Some(i));
                let r = self.go(rest, i + 1, open, close, got);
                if r.is_none() {
                    got.pop();
                }
                r
            }
            Item::Maybe(s) => {
                if next && self.fits(s, i) {
                    got.push(Some(i));
                    if let Some(r) = self.go(rest, i + 1, open, close, got) {
                        return Some(r);
                    }
                    got.pop();
                }
                got.push(None);
                let r = self.go(rest, i, open, close, got);
                if r.is_none() {
                    got.pop();
                }
                r
            }
        }
    }

    /// [`Reader::fits`] without the "!" of the whole: the caller looks at it.
    fn fits_plain(&self, s: &Spec, i: usize) -> bool {
        self.words.get(i).is_some_and(|w| !w.closed) && self.fits(s, i) != s.not
    }

    fn asks(&self, q: &str, i: usize) -> bool {
        // Not more than 40 words to each side, so a text with no full stop stays quick.
        let start = (i.saturating_sub(40)..=i.min(self.words.len().saturating_sub(1))).rev().find(|&j| self.words[j].starts).unwrap_or(i);
        let after = || self.words[i.min(self.words.len())..].iter().take(40).enumerate().take_while(|(n, w)| *n == 0 || !w.starts).map(|(_, w)| w);
        match q {
            "nowh" => !self.words[start..i.min(self.words.len())].iter().any(|w| {
                matches!(w.lower, "what" | "where" | "which" | "who" | "whom" | "whose" | "how" | "when" | "that" | "place" | "something" | "someone" | "anything" | "nothing" | "it" | "this")
            }),
            "noand" => !after().take(8).any(|w| w.lower == "and"),
            "nocomma" => self.comma_free(i),
            "past" => {
                let all: Vec<&str> = self.words[start..i.min(self.words.len())].iter().chain(after()).map(|w| w.lower).collect();
                all.iter().any(|w| matches!(*w, "yesterday" | "ago"))
                    || all.windows(2).any(|p| p[0] == "last" && matches!(p[1], "year" | "week" | "month" | "night" | "summer" | "winter" | "time" | "monday" | "tuesday" | "wednesday" | "thursday" | "friday" | "saturday" | "sunday"))
            }
            _ => false,
        }
    }

    /// No sign inside the sentence after word `i`: the first word that has a sign after it is the last one of the sentence.
    fn comma_free(&self, i: usize) -> bool {
        for j in i..self.words.len().min(i + 60) {
            if !self.words[j].joined {
                return self.words.get(j + 1).is_none_or(|w| w.starts);
            }
        }
        true
    }
}

/// `{2:past}` and so on: word `w` in the form `form`.
fn form(w: &str, form: &str) -> String {
    let base = |want: u16| {
        let l = english::verb_forms(w);
        let common = |b: &str| english::classes(b) & VERB != 0;
        l.iter().find(|(b, f)| f & want != 0 && common(b)).or_else(|| l.iter().find(|(b, _)| common(b))).or(l.first()).map_or(w.to_string(), |x| x.0.clone())
    };
    let any = PAST | PARTICIPLE | THIRD | GERUND | BASE;
    let pair = |l: &[(&str, &str)], back: bool| l.iter().find_map(|&(a, b)| if back { (b == w).then_some(a) } else { (a == w).then_some(b) }).unwrap_or(w).to_string();
    const NUMBER: &[(&str, &str)] = &[
        ("is", "are"), ("was", "were"), ("has", "have"), ("does", "do"), ("doesn't", "don't"), ("isn't", "aren't"), ("wasn't", "weren't"), ("hasn't", "haven't"),
    ];
    let before_last = |n: usize| format!("{}'{}", &w[..w.len() - n], &w[w.len() - n..]);
    match form {
        "" => w.to_string(),
        "base" => base(any),
        "s" => english::third(&base(BASE)),
        "past" => if w == "been" || w == "be" { "was".into() } else { english::past(&base(any)) },
        "part" => english::participle(&base(any)),
        "ing" => english::gerund(&base(any)),
        "pl" => match w {
            "foots" => "feet".into(),
            "tooths" => "teeth".into(),
            "gooses" => "geese".into(),
            "oxes" => "oxen".into(),
            "criterias" => "criteria".into(),
            "phenomenas" => "phenomena".into(),
            _ => english::plural(w),
        },
        "sg" => english::singular(w).or_else(|| w.strip_suffix("ies").map(|s| format!("{s}y"))).or_else(|| w.strip_suffix('s').map(String::from)).unwrap_or(w.into()),
        "many" => pair(NUMBER, false),
        "one" => pair(NUMBER, true),
        "not" if w.len() > 2 => before_last(1),
        "are" | "have" if w.len() > 3 => before_last(2),
        "will" if w.len() > 3 => before_last(2),
        "is" if w.len() > 2 => before_last(1),
        "ves" => format!("{}ves", w.trim_end_matches("fes").trim_end_matches("fs")),
        "any" => pair(&[("nothing", "anything"), ("nobody", "anybody"), ("nowhere", "anywhere"), ("none", "any")], false),
        "yes" => pair(&[("can't", "can"), ("cannot", "can"), ("couldn't", "could")], false),
        "obj" => pair(&[("i", "me"), ("he", "him"), ("she", "her"), ("they", "them"), ("we", "us")], false),
        "the" => "the".into(),
        "cap" => super::grammar::capitalize(w),
        _ => w.to_string(),
    }
}

/// All places that fit a rule, in the order of the text. Places do not overlap: the rule that is first in the file wins.
pub fn find(words: &[Word], original: impl Fn(usize) -> String) -> Vec<Hit> {
    let r = rules();
    let reader = Reader { words };
    let mut hits: Vec<Hit> = Vec::new();
    let mut got = Vec::new();
    for (i, w) in words.iter().enumerate() {
        if w.closed {
            continue;
        }
        let some = r.by_word.get(w.lower).map(Vec::as_slice).unwrap_or(&[]);
        for &n in some.iter().chain(&r.others) {
            let rule = &r.all[n];
            got.clear();
            let Some((from, to)) = reader.go(&rule.items, i, None, None, &mut got) else { continue };
            if from >= to {
                continue;
            }
            let with = rule.with.iter().map(|t| fill(t, &got, words, &original)).collect();
            hits.push(Hit { from, to, rule: rule.id, message: rule.message, order: n, with });
        }
    }
    hits.sort_by_key(|h| h.order);
    let mut taken = vec![false; words.len()];
    hits.retain(|h| {
        let free = !taken[h.from..h.to].contains(&true);
        if free {
            taken[h.from..h.to].fill(true);
        }
        free
    });
    hits.sort_by_key(|h| h.from);
    hits
}

fn fill(t: &str, got: &[Option<usize>], words: &[Word], original: &impl Fn(usize) -> String) -> String {
    let mut out = String::new();
    let mut rest = t;
    while let Some(a) = rest.find('{') {
        out.push_str(&rest[..a]);
        let Some(b) = rest[a..].find('}') else { break };
        let (n, f) = rest[a + 1..a + b].split_once(':').unwrap_or((&rest[a + 1..a + b], ""));
        if let Some(w) = n.parse::<usize>().ok().and_then(|n| *got.get(n.checked_sub(1)?)?) {
            if f.is_empty() {
                out.push_str(&original(w));
            } else {
                out.push_str(&form(words[w].lower, f));
            }
        }
        rest = &rest[a + b + 1..];
    }
    out.push_str(rest);
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_line_is_a_rule() {
        let mut n = 0;
        for l in TEXT.lines().filter(|l| !l.starts_with("# ") && *l != "#" && !l.trim().is_empty()) {
            let r = read(l).unwrap_or_else(|e| panic!("{e} in {l}"));
            assert!(r.message.ends_with(['.', '?']), "{l}");
            for i in &r.items {
                if let Item::Asks(q) = i {
                    assert!(["nowh", "noand", "nocomma", "past"].contains(q), "{l}");
                }
            }
            n += 1;
        }
        assert_eq!(n, rules().all.len());
        assert!(n > 200, "{n}");
    }
}
