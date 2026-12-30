//! The thesaurus: words with the same or almost the same meaning as an English word, with no network.
//!
//! It has two sources. [`ENTRIES`] is a list of our own for the words that people look up most. The other is Open English
//! WordNet (`words/thesaurus.bin`, made by `tools/words/make.py`, licence in `words/LICENSE.txt`) with about 65,000 words. It
//! is in small compressed parts, and a search opens only the parts that it needs.
//!
//! A word with an ending gives words with the same ending ("bought" gives "purchased"), and capital letters stay.

use super::english::{self, ADJ, ADV, GERUND, NOUN, PARTICIPLE, PAST, THIRD, VERB};
use std::sync::OnceLock;

/// What a group of words is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Noun,
    Verb,
    Adjective,
    Adverb,
}

/// Words for one meaning.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sense {
    pub kind: Kind,
    /// The meaning in a few words. Empty for the first choices of the most common words.
    pub meaning: String,
    pub words: Vec<String>,
}

/// A change in a text. The places are UTF-16 units, as in Kotlin and Swift.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    pub start: u32,
    pub end: u32,
    pub text: String,
}

/// The most groups and the most words in a group: more is too much to read.
const GROUPS: usize = 10;
const WORDS: usize = 10;
/// No English word or phrase in the list is longer.
const LONGEST: usize = 64;

/// The words for each meaning of `word`, the most common meaning first. Empty when the thesaurus does not know the word.
pub fn lookup(word: &str) -> Vec<Sense> {
    let Some((asked, key, owner)) = clean(word) else { return Vec::new() };
    let mut out: Vec<Sense> = Vec::new();
    for (base, form) in sources(&key) {
        for s in senses(&base, form) {
            if out.len() < GROUPS && !out.iter().any(|o| o.words == s.words) {
                out.push(s);
            }
        }
    }
    let same = plain(&key);
    for s in &mut out {
        let mut seen: Vec<String> = vec![same.clone()];
        s.words.retain(|w| {
            let p = plain(w);
            let new = !seen.contains(&p);
            seen.push(p);
            new
        });
        s.words.truncate(WORDS);
        for w in &mut s.words {
            *w = format!("{}{owner}", match_case(asked, w));
        }
    }
    out.retain(|s| !s.words.is_empty());
    out
}

/// All words of [`lookup`] in one list, each one time. Not more than 20.
pub fn synonyms(word: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for w in lookup(word).into_iter().flat_map(|s| s.words) {
        if out.len() < 20 && !out.contains(&w) {
            out.push(w);
        }
    }
    out
}

/// True when the thesaurus knows `word`.
pub fn knows(word: &str) -> bool {
    !lookup(word).is_empty()
}

/// The word without the signs around it, in small letters, and its "'s".
fn clean(word: &str) -> Option<(&str, String, String)> {
    let w = word.trim_matches(|c: char| !c.is_alphanumeric());
    if w.is_empty() || w.len() > LONGEST || !w.chars().any(|c| c.is_ascii_alphabetic()) {
        return None;
    }
    let (w, owner) = match w.len().checked_sub(1).map(|n| (w.get(n..), w.get(..n))) {
        Some((Some("s" | "S"), Some(rest))) if rest.ends_with(['\'', '\u{2019}']) => {
            let n = rest.trim_end_matches(['\'', '\u{2019}']).len();
            (&w[..n], w[n..].to_string())
        }
        _ => (w, String::new()),
    };
    let key = w.to_lowercase().replace('\u{2019}', "'").split_whitespace().collect::<Vec<_>>().join(" ");
    Some((w, key, owner))
}

/// The form of a word: as it is, or with an ending.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Form {
    AsIs,
    Verb(u16),
    Plural,
    Compared(bool),
}

/// The words of the dictionary that `key` can come from, the best one first.
fn sources(key: &str) -> Vec<(String, Form)> {
    let mut l: Vec<(String, Form)> = Vec::new();
    // "carried on" is a form of "carry on".
    let (first, rest) = match key.split_once(' ') {
        Some((a, b)) => (a, format!(" {b}")),
        None => (key, String::new()),
    };
    let own = |w: &str| ENTRIES.binary_search_by(|e| e.0.cmp(w)).is_ok();
    for (base, f) in english::verb_forms(first) {
        // One form is enough: "put" is each of them, and then it is the word itself.
        if f & english::BASE == 0 {
            if let Some(bit) = [PAST, PARTICIPLE, THIRD, GERUND].into_iter().find(|b| f & b != 0) {
                l.push((format!("{base}{rest}"), Form::Verb(bit)));
            }
        }
    }
    // The most common use first: "says" is a verb, "jobs" are things.
    l.sort_by_key(|(b, _)| english::classes(b) & VERB == 0);
    let (head, last) = key.rsplit_once(' ').map_or((String::new(), key), |(a, b)| (format!("{a} "), b));
    if let Some(one) = english::singular(last).filter(|one| one != last) {
        let at = if english::classes(&one) & VERB == 0 || own(&one) && english::classes(&one) & NOUN != 0 { 0 } else { l.len() };
        l.insert(at, (format!("{head}{one}"), Form::Plural));
    }
    // "cracker" is not a form of "crack", which is seldom an adjective.
    if let Some((adj, est)) = english::compares(key).filter(|(b, _)| own(b) || english::classes(b) & (NOUN | VERB) == 0) {
        l.insert(0, (adj, Form::Compared(est)));
    }
    // "tired" is first a word of its own and then a form of "tire"; "said" is first a form of "say".
    let own_word = own(key) || key.ends_with("ed") && english::classes(key) & (ADJ | NOUN) != 0;
    l.insert(if own_word { 0 } else { l.len() }, (key.to_string(), Form::AsIs));
    l
}

/// The groups of a word of the dictionary, with each word in the form that was asked for.
fn senses(base: &str, form: Form) -> Vec<Sense> {
    let all = Data::get().map(|d| d.senses(base)).unwrap_or_default();
    let fits = |k: Kind| match form {
        Form::AsIs => true,
        Form::Verb(_) => k == Kind::Verb,
        Form::Plural => k == Kind::Noun,
        Form::Compared(_) => matches!(k, Kind::Adjective | Kind::Adverb),
    };
    let mut out = Vec::new();
    if let Ok(i) = ENTRIES.binary_search_by(|e| e.0.cmp(base)) {
        let kind = match form {
            Form::AsIs => kind_of(ENTRIES[i].1).or(all.first().map(|s| s.kind)).unwrap_or(Kind::Adjective),
            Form::Verb(_) => Kind::Verb,
            Form::Plural => Kind::Noun,
            Form::Compared(_) => Kind::Adjective,
        };
        let class = |w: &str| {
            let w = if form == Form::Plural { w.rsplit(' ').next() } else { w.split(' ').next() }.unwrap_or(w);
            english::classes(w)
        };
        let list = ENTRIES[i].1;
        let words: Vec<String> = list
            .split_once(": ")
            .map_or(list, |x| x.1)
            .split(',')
            .map(str::trim)
            .filter(|w| match form {
                Form::AsIs => true,
                Form::Verb(_) => class(w) & VERB != 0,
                Form::Plural => class(w) & NOUN != 0,
                Form::Compared(_) => class(w) & ADJ != 0 && !w.contains(' '),
            })
            .map(String::from)
            .collect();
        out.push(Sense { kind, meaning: String::new(), words });
    }
    out.extend(all.into_iter().filter(|s| fits(s.kind)));
    for s in &mut out {
        for w in &mut s.words {
            *w = shaped(w, form);
        }
    }
    out.retain(|s| !s.words.is_empty());
    out
}

/// The kind that an entry of our list gives, or what most of its words are, when one kind is clearly the first.
fn kind_of(words: &str) -> Option<Kind> {
    if let Some((k, _)) = words.split_once(": ") {
        return Some(match k {
            "n" => Kind::Noun,
            "v" => Kind::Verb,
            "a" => Kind::Adjective,
            _ => Kind::Adverb,
        });
    }
    let mut n = [(0, Kind::Noun), (0, Kind::Verb), (0, Kind::Adjective), (0, Kind::Adverb)];
    for w in words.split(',').map(str::trim) {
        // The last word of "staff member" is the noun, the first word of "go on foot" is the verb.
        let last = english::classes(w.rsplit(' ').next().unwrap_or(w));
        let first = english::classes(w.split(' ').next().unwrap_or(w));
        for (c, bit) in n.iter_mut().zip([last & NOUN, first & VERB, last & ADJ, last & ADV]) {
            c.0 += u32::from(bit != 0);
        }
    }
    n.sort_by_key(|c| std::cmp::Reverse(c.0));
    (n[0].0 > n[1].0).then_some(n[0].1)
}

fn shaped(w: &str, form: Form) -> String {
    match form {
        Form::AsIs => w.to_string(),
        Form::Verb(f) => {
            let (first, rest) = w.split_once(' ').map_or((w, String::new()), |(a, b)| (a, format!(" {b}")));
            let v = match f {
                PAST => english::past(first),
                PARTICIPLE => english::participle(first),
                THIRD => english::third(first),
                _ => english::gerund(first),
            };
            format!("{v}{rest}")
        }
        Form::Plural => {
            // "line of work" is "lines of work".
            let cut = [" of ", " in ", " to "].iter().filter_map(|p| w.find(p)).min().unwrap_or(w.len());
            let (head, tail) = w.split_at(cut);
            let (before, last) = head.rsplit_once(' ').map_or((String::new(), head), |(a, b)| (format!("{a} "), b));
            if english::singular(last).is_some() {
                return w.to_string();
            }
            format!("{before}{}{tail}", english::plural(last))
        }
        Form::Compared(est) => english::compared(w, est),
    }
}

/// A word without the differences between British and American spelling, and with no "-" or space.
fn plain(w: &str) -> String {
    let mut s: String = w.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect();
    for (a, b) in [("iz", "is"), ("yz", "ys"), ("our", "or"), ("ogue", "og"), ("ense", "ence"), ("ll", "l"), ("ae", "e"), ("grey", "gray")] {
        if s.contains(a) {
            s = s.replace(a, b);
        }
    }
    if s.ends_with("tre") {
        s.truncate(s.len() - 2);
        s.push_str("er");
    }
    s
}

/// Gives `synonym` the capital letters of `input`: "Happy" and "Glad", "HAPPY" and "GLAD".
fn match_case(input: &str, synonym: &str) -> String {
    let mut letters = input.chars().filter(|c| c.is_alphabetic());
    let first = letters.next().is_some_and(char::is_uppercase);
    let mut more = letters.peekable();
    if first && more.peek().is_some() && more.all(char::is_uppercase) {
        return synonym.to_uppercase();
    }
    if first {
        let mut chars = synonym.chars();
        return chars.next().map(|c| c.to_uppercase().chain(chars).collect()).unwrap_or_default();
    }
    synonym.to_string()
}

// --- the file of Open English WordNet ----------------------------------------------------------------------------

static FILE: &[u8] = include_bytes!("words/thesaurus.bin");

/// The places of the parts in the file.
struct Data {
    /// First word of a part, its place and its length.
    words: Vec<(&'static str, usize, usize)>,
    groups: Vec<(usize, usize)>,
    /// How many groups a part has.
    in_part: usize,
    body: &'static [u8],
}

impl Data {
    fn get() -> Option<&'static Data> {
        static D: OnceLock<Option<Data>> = OnceLock::new();
        D.get_or_init(|| Data::read(FILE)).as_ref()
    }

    fn read(file: &'static [u8]) -> Option<Data> {
        let long = |b: &[u8], at: usize| Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?) as usize);
        let short = |b: &[u8], at: usize| Some(u16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?) as usize);
        let n = long(file, 0)?;
        let (index, body) = (file.get(4..4 + n)?, file.get(4 + n..)?);
        let (w, g, in_part) = (short(index, 0)?, short(index, 2)?, short(index, 4)?.max(1));
        let mut at = 6;
        let mut words = Vec::with_capacity(w);
        for _ in 0..w {
            let len = *index.get(at + 8)? as usize;
            words.push((std::str::from_utf8(index.get(at + 9..at + 9 + len)?).ok()?, long(index, at)?, long(index, at + 4)?));
            at += 9 + len;
        }
        let mut groups = Vec::with_capacity(g);
        for _ in 0..g {
            groups.push((long(index, at)?, long(index, at + 4)?));
            at += 8;
        }
        Some(Data { words, groups, in_part, body })
    }

    fn part(&self, at: usize, len: usize) -> Option<String> {
        let raw = miniz_oxide::inflate::decompress_to_vec_with_limit(self.body.get(at..at + len)?, 1 << 20).ok()?;
        String::from_utf8(raw).ok()
    }

    fn senses(&self, word: &str) -> Vec<Sense> {
        let i = self.words.partition_point(|p| p.0 <= word);
        let Some(&(_, at, len)) = i.checked_sub(1).and_then(|i| self.words.get(i)) else { return Vec::new() };
        let Some(text) = self.part(at, len) else { return Vec::new() };
        let Some(numbers) = text.lines().find_map(|l| l.strip_prefix(word)?.strip_prefix('\t')) else { return Vec::new() };
        let mut open: Vec<(usize, String)> = Vec::new();
        let mut out = Vec::new();
        for n in numbers.split(' ').filter_map(|n| n.parse::<usize>().ok()) {
            let p = n / self.in_part;
            if !open.iter().any(|o| o.0 == p) {
                let Some(text) = self.groups.get(p).and_then(|&(at, len)| self.part(at, len)) else { continue };
                open.push((p, text));
            }
            let line = open.iter().find(|o| o.0 == p).and_then(|o| o.1.lines().nth(n % self.in_part));
            out.extend(line.and_then(|l| sense(l, word)));
        }
        out
    }
}

/// A line of the file: kind, words, words with almost the same meaning, meaning.
fn sense(line: &str, asked: &str) -> Option<Sense> {
    let mut f = line.splitn(4, '|');
    let kind = match f.next()? {
        "n" => Kind::Noun,
        "v" => Kind::Verb,
        "a" => Kind::Adjective,
        _ => Kind::Adverb,
    };
    let words = [f.next()?, f.next()?].iter().flat_map(|l| l.split(',')).filter(|w| !w.is_empty() && *w != asked).map(String::from).collect();
    Some(Sense { kind, meaning: f.next()?.to_string(), words })
}

// --- the word in the text ----------------------------------------------------------------------------------------

fn in_word(c: char) -> bool {
    c.is_alphanumeric() || super::grammar::is_mark(c)
}

/// The word that a person asks about: the selection from `start` to `end` without the spaces and signs at its ends, or the
/// word at the caret. All places are UTF-16 units. The result has no length when there is no word.
pub fn word_at(text: &str, start: u32, end: u32) -> (u32, u32) {
    let mut at = 0u32;
    let mut l: Vec<(u32, char)> = Vec::with_capacity(text.len());
    for c in text.chars() {
        l.push((at, c));
        at += c.len_utf16() as u32;
    }
    let place = |i: usize| l.get(i).map_or(at, |x| x.0);
    let index = |p: u32| l.partition_point(|x| x.0 < p);
    let (mut a, mut b) = (index(start.min(end)), index(start.max(end)));
    if a < b {
        while a < b && !in_word(l[a].1) {
            a += 1;
        }
        while b > a && !in_word(l[b - 1].1) {
            b -= 1;
        }
        return (place(a), place(b));
    }
    let word = |i: usize| l.get(i).is_some_and(|x| in_word(x.1));
    // A sign in a word: "company's", "well-known".
    let joint = |i: usize| i > 0 && matches!(l.get(i), Some((_, '\'' | '\u{2019}' | '-'))) && word(i - 1) && word(i + 1);
    // Behind the last sign of a sentence it is the word before that sign.
    while a > 0 && !word(a) && !word(a - 1) && !joint(a) && !l[a - 1].1.is_whitespace() {
        a -= 1;
    }
    b = a;
    while a > 0 && (word(a - 1) || joint(a - 1)) {
        a -= 1;
    }
    while word(b) || joint(b) {
        b += 1;
    }
    (place(a), place(b))
}

/// The change that puts `with` in the place of the word from `start` to `end`. An article before it changes too, when it
/// must: "a big mistake" is "an enormous mistake".
pub fn replace(text: &str, start: u32, end: u32, with: &str) -> Change {
    let byte = |p: u32| {
        let mut at = 0u32;
        text.char_indices().find(|(_, c)| {
            let here = at >= p;
            at += c.len_utf16() as u32;
            here
        })
        .map_or(text.len(), |(i, _)| i)
    };
    let units = |b: usize| text[..b].encode_utf16().count() as u32;
    let (a, b) = (byte(start.min(end)), byte(start.max(end)));
    let whole = Change { start: units(a), end: units(b), text: with.to_string() };
    let before = text[..a].trim_end_matches([' ', '\u{A0}']);
    let gap = &text[before.len()..a];
    let from = before.rfind(|c: char| !c.is_ascii_alphabetic()).map_or(0, |i| i + before[i..].chars().next().map_or(1, char::len_utf8));
    let article = &before[from..];
    if gap.is_empty() || !matches!(article, "a" | "an" | "A" | "An" | "AN") {
        return whole;
    }
    // "Plan A": a capital letter in a sentence is a name.
    let lead = before[..from].trim_end_matches([' ', '"', '\'', '(', '\u{201C}', '\u{2018}', '\u{A0}']);
    let starts = lead.is_empty() || lead.ends_with(['.', '!', '?', '\n', ':', '\u{2026}']);
    if article.starts_with('A') && !starts || before[..from].ends_with(['.', '-', '/', '\'', '\u{2019}']) {
        return whole;
    }
    let first = with.split(|c: char| !c.is_alphanumeric()).next().unwrap_or("");
    let after = with.chars().nth(first.chars().count());
    let right = match super::grammar::expected_an(first, after) {
        Some(true) if article.len() == 1 => if article == "A" { "An" } else { "an" },
        Some(false) if article.len() == 2 => if article.starts_with('A') { "A" } else { "a" },
        _ => return whole,
    };
    Change { start: units(from), end: whole.end, text: format!("{right}{gap}{with}") }
}

// --- our own list ------------------------------------------------------------------------------------------------

/// Word -> its synonyms. In the order of the alphabet: the search needs it. "v: " in front gives the kind (n, v, a, r) where the
/// words do not show it.
static ENTRIES: &[(&str, &str)] = &[
    ("abandon", "leave, desert, give up, drop"),
    ("ability", "skill, talent, capability, competence"),
    ("able", "capable, competent, skilled, qualified"),
    ("about", "regarding, concerning, roughly, approximately"),
    ("above", "over, overhead, beyond, exceeding"),
    ("absence", "lack, want, shortage"),
    ("accept", "receive, take, agree to, admit"),
    ("accident", "mishap, crash, collision, misfortune"),
    ("account", "report, statement, record, bill"),
    ("accurate", "correct, precise, exact, true"),
    ("achieve", "accomplish, attain, reach, fulfil"),
    ("achievement", "accomplishment, success, feat, attainment"),
    ("act", "behave, perform, operate, deed"),
    ("activity", "action, pursuit, task, movement"),
    ("actually", "really, in fact, truly"),
    ("add", "include, append, attach, increase"),
    ("address", "speak to, tackle, deal with, location"),
    ("adequate", "sufficient, enough, satisfactory, suitable"),
    ("adjust", "adapt, alter, modify, regulate"),
    ("admire", "respect, appreciate, esteem, value"),
    ("admit", "confess, acknowledge, concede, allow in"),
    ("advantage", "benefit, edge, gain, strength"),
    ("advice", "guidance, counsel, suggestion, recommendation"),
    ("advise", "counsel, recommend, suggest, guide"),
    ("affect", "influence, impact, alter, change"),
    ("afford", "manage, pay for, spare"),
    ("afraid", "scared, frightened, fearful, anxious"),
    ("again", "once more, anew, another time, afresh"),
    ("agree", "concur, consent, accept, approve"),
    ("agreement", "n: contract, deal, accord, consent"),
    ("aim", "goal, purpose, objective, target"),
    ("allow", "permit, let, enable, authorise"),
    ("almost", "nearly, virtually, practically"),
    ("alone", "solitary, single, isolated, lone"),
    ("already", "by now, previously, before now"),
    ("also", "too, as well, additionally, besides"),
    ("always", "constantly, continually, forever, invariably"),
    ("amazing", "astonishing, remarkable, wonderful, incredible"),
    ("amount", "quantity, total, sum, measure"),
    ("amuse", "entertain, delight, cheer"),
    ("analysis", "study, examination, review, investigation"),
    ("angry", "furious, cross, annoyed, irate"),
    ("announce", "declare, proclaim, make known, reveal"),
    ("annoy", "irritate, bother, vex, disturb"),
    ("annual", "yearly"),
    ("answer", "reply, response, solution, respond"),
    ("anxiety", "worry, nervousness, unease, concern"),
    ("anxious", "worried, nervous, uneasy, concerned"),
    ("apartment", "flat, home, unit, residence"),
    ("apologise", "say sorry, express regret"),
    ("apparent", "obvious, clear, evident, plain"),
    ("apparently", "seemingly, evidently"),
    ("appeal", "request, plea, attraction, charm"),
    ("appear", "seem, look, emerge, show up"),
    ("applicant", "candidate, job seeker"),
    ("apply", "use, employ, request, put on"),
    ("appoint", "name, choose, select, assign"),
    ("approach", "method, way, technique, come near"),
    ("appropriate", "suitable, proper, fitting, apt"),
    ("approve", "authorise, accept, agree to, endorse"),
    ("area", "region, zone, district, field"),
    ("argue", "debate, dispute, contend, quarrel"),
    ("argument", "debate, dispute, quarrel, reason"),
    ("army", "military, troops, forces, soldiers"),
    ("arrange", "organise, order, plan, set up"),
    ("arrangement", "plan, agreement, layout, order"),
    ("arrive", "reach, come, get to, land"),
    ("artist", "painter, creator, performer, craftsman"),
    ("ask", "inquire, question, request, demand"),
    ("assess", "evaluate, judge, estimate, appraise"),
    ("assign", "allocate, allot, appoint, give"),
    ("assist", "help, aid, support, back"),
    ("assistance", "help, aid, support"),
    ("assistant", "helper, aide, deputy"),
    ("assume", "suppose, presume, expect, believe"),
    ("attach", "fasten, join, connect, fix"),
    ("attack", "assault, strike, raid, criticise"),
    ("attempt", "try, effort, endeavour, bid"),
    ("attend", "be present at, go to, visit"),
    ("attitude", "outlook, view, manner, approach"),
    ("attractive", "appealing, pretty, handsome, charming"),
    ("audience", "spectators, listeners, viewers, crowd"),
    ("author", "writer, novelist, creator, essayist"),
    ("authority", "power, control, right, expert"),
    ("authorize", "allow, permit, approve, empower"),
    ("available", "ready, free, accessible, obtainable"),
    ("average", "ordinary, typical, usual, mean"),
    ("avoid", "evade, shun, prevent, escape"),
    ("award", "prize, grant, give, honour"),
    ("aware", "conscious, mindful, informed, alert"),
    ("awful", "terrible, dreadful, horrible, appalling"),
    ("background", "setting, history, context"),
    ("bad", "poor, awful, terrible, dreadful"),
    ("barrier", "obstacle, hurdle, block"),
    ("basic", "fundamental, essential, simple, primary"),
    ("beautiful", "lovely, pretty, attractive, gorgeous"),
    ("because", "since, as"),
    ("before", "earlier than, ahead of, prior to, previously"),
    ("begin", "start, commence, open, initiate"),
    ("behaviour", "conduct, manners, actions"),
    ("believe", "think, trust, accept, suppose"),
    ("benefit", "advantage, gain, profit, help"),
    ("big", "large, huge, enormous, vast"),
    ("bitter", "sour, resentful, harsh, acrid"),
    ("blame", "fault, accuse, criticise, reproach"),
    ("bold", "brave, daring, fearless, striking"),
    ("book", "volume, publication, title, novel"),
    ("boring", "dull, tedious, monotonous, uninteresting"),
    ("boss", "manager, supervisor, employer, chief"),
    ("boy", "lad, youngster, youth, child"),
    ("brave", "courageous, bold, fearless, heroic"),
    ("break", "smash, shatter, crack, snap"),
    ("brief", "short, concise, quick, summary"),
    ("bright", "shining, vivid, clever, cheerful"),
    ("brilliant", "excellent, outstanding, clever, bright"),
    ("bring", "carry, fetch, deliver, cause"),
    ("broad", "wide, extensive, general"),
    ("brother", "sibling"),
    ("build", "construct, create, make, erect"),
    ("business", "company, firm, trade, commerce"),
    ("busy", "occupied, active, engaged, hectic"),
    ("buy", "purchase, acquire, get, obtain"),
    ("calculate", "compute, work out, reckon, estimate"),
    ("calm", "peaceful, quiet, relaxed, serene"),
    ("cancel", "call off, withdraw, annul, scrap"),
    ("candidate", "applicant, contender, nominee, contestant"),
    ("capable", "able, competent, skilled, qualified"),
    ("career", "profession, occupation, vocation, job"),
    ("careful", "cautious, attentive, thorough, prudent"),
    ("carefully", "cautiously, attentively, with care, thoroughly"),
    ("carry", "bear, transport, hold, convey"),
    ("catch", "grab, seize, capture, trap"),
    ("cause", "reason, source, bring about, produce"),
    ("cautious", "careful, wary, prudent"),
    ("celebrate", "rejoice, honour, commemorate"),
    ("certain", "sure, definite, confident, specific"),
    ("challenge", "difficulty, obstacle, test, dispute"),
    ("chance", "opportunity, possibility, luck, risk"),
    ("change", "alter, modify, transform, convert"),
    ("cheap", "inexpensive, affordable, low-cost, shoddy"),
    ("check", "verify, inspect, examine, test"),
    ("child", "kid, youngster, infant"),
    ("choose", "select, pick, decide, opt for"),
    ("church", "chapel, cathedral, place of worship"),
    ("citizen", "n: resident, inhabitant, national"),
    ("city", "metropolis, town, municipality"),
    ("claim", "assert, maintain, allege, demand"),
    ("clean", "spotless, tidy, pure, wash"),
    ("clear", "obvious, plain, transparent, understandable"),
    ("clever", "smart, intelligent, bright, ingenious"),
    ("client", "customer, buyer, patron"),
    ("close", "shut, near, intimate, finish"),
    ("cold", "chilly, freezing, cool, frosty"),
    ("colleague", "co-worker, associate, partner"),
    ("collect", "gather, assemble, accumulate, compile"),
    ("combine", "join, merge, unite, blend"),
    ("come", "arrive, approach, appear, turn up"),
    ("comfortable", "cosy, relaxed, snug, at ease"),
    ("comment", "remark, observation, note"),
    ("common", "usual, ordinary, frequent, shared"),
    ("communicate", "convey, inform, share, express"),
    ("communication", "contact, conversation, correspondence, dialogue"),
    ("company", "firm, business, corporation, enterprise"),
    ("compare", "contrast, match, weigh"),
    ("compete", "contend, vie, rival"),
    ("competition", "contest, rivalry, match"),
    ("complain", "grumble, protest, object, moan"),
    ("complaint", "grievance, objection, criticism"),
    ("complete", "finish, entire, whole, total"),
    ("completely", "fully, entirely, totally, wholly"),
    ("complex", "complicated, intricate, elaborate"),
    ("complicated", "complex, intricate, involved"),
    ("concept", "idea, notion, theory, thought"),
    ("concern", "worry, matter, interest, anxiety"),
    ("conclude", "finish, end, infer, decide"),
    ("conclusion", "end, result, finding, inference"),
    ("condition", "state, situation, requirement, term"),
    ("conduct", "behaviour, carry out, manage, lead"),
    ("confident", "sure, certain, self-assured, positive"),
    ("confirm", "verify, prove, validate, endorse"),
    ("confront", "face, challenge, tackle, meet"),
    ("connect", "join, link, attach, unite"),
    ("connection", "link, relationship, bond"),
    ("consequence", "result, outcome, effect"),
    ("consider", "think about, regard, weigh, deem"),
    ("considerable", "substantial, significant, large, sizeable"),
    ("constantly", "always, continually, continuously"),
    ("contact", "get in touch with, reach, call"),
    ("contain", "hold, include, comprise, restrain"),
    ("content", "satisfied, pleased, happy"),
    ("continue", "carry on, persist, proceed, resume"),
    ("contract", "agreement, deal, pact"),
    ("contribute", "give, donate, add, provide"),
    ("control", "manage, direct, command, power"),
    ("convenient", "handy, suitable, useful"),
    ("conversation", "talk, chat, discussion, dialogue"),
    ("convince", "persuade, assure, win over"),
    ("cook", "prepare, bake, fry, boil"),
    ("cool", "chilly, cold, fresh, chilled"),
    ("cooperate", "collaborate, work together, join forces"),
    ("correct", "right, accurate, proper, fix"),
    ("cost", "price, charge, expense, amount"),
    ("country", "nation, state, land"),
    ("courage", "bravery, nerve, boldness"),
    ("create", "make, produce, generate, invent"),
    ("criticise", "condemn, blame, find fault with"),
    ("crucial", "vital, essential, critical, decisive"),
    ("cry", "weep, sob, wail, shed tears"),
    ("current", "present, existing, ongoing, flow"),
    ("customer", "client, buyer, shopper"),
    ("cut", "slice, chop, carve, trim"),
    ("damage", "harm, injury, hurt, impair"),
    ("danger", "risk, threat, hazard, peril"),
    ("dangerous", "risky, hazardous, unsafe, perilous"),
    ("dark", "dim, black, gloomy, shadowy"),
    ("data", "information, facts, figures"),
    ("deadline", "time limit, due date"),
    ("deal", "agreement, bargain, handle, trade"),
    ("debate", "discussion, argument, dispute"),
    ("decide", "determine, resolve, choose, settle"),
    ("decision", "choice, judgement, resolution, ruling"),
    ("declare", "announce, state, proclaim"),
    ("decline", "refuse, decrease, reject, worsen"),
    ("decrease", "reduce, lessen, drop, diminish"),
    ("deep", "profound, intense, thorough, low"),
    ("defeat", "beat, conquer, overcome, loss"),
    ("defend", "protect, guard, support"),
    ("definite", "certain, clear, precise, fixed"),
    ("delay", "postpone, put off, hold up, wait"),
    ("delighted", "pleased, thrilled, overjoyed, glad"),
    ("deliver", "bring, hand over, supply, present"),
    ("demand", "require, insist, request, claim"),
    ("demonstrate", "show, prove, display, exhibit"),
    ("deny", "reject, dispute, contradict, refuse"),
    ("department", "division, section, branch, unit"),
    ("depend", "rely, count, hinge"),
    ("describe", "explain, depict, outline, portray"),
    ("description", "account, report, explanation, portrayal"),
    ("deserve", "merit, earn, be worthy of"),
    ("design", "plan, pattern, create, intend"),
    ("desire", "wish, want, longing, craving"),
    ("destroy", "ruin, wreck, demolish, wipe out"),
    ("detail", "particular, point, element, aspect"),
    ("determine", "decide, establish, settle, find out"),
    ("develop", "grow, evolve, create, expand"),
    ("development", "growth, progress, expansion, advance"),
    ("device", "gadget, tool, instrument, appliance"),
    ("differ", "vary, disagree, contrast"),
    ("different", "distinct, varied, separate, unlike"),
    ("difficult", "hard, tough, challenging, demanding"),
    ("difficulty", "problem, trouble, hardship, obstacle"),
    ("diligent", "hard-working, industrious, careful"),
    ("dinner", "supper, meal, evening meal"),
    ("direct", "straight, immediate, guide, instruct"),
    ("director", "manager, head, chief, leader"),
    ("dirty", "filthy, soiled, grubby, unclean"),
    ("disagree", "differ, dispute, object"),
    ("disappear", "vanish, fade, go away"),
    ("disappointed", "let down, upset, dissatisfied"),
    ("discount", "reduction, rebate, cut"),
    ("discover", "find, uncover, detect, learn"),
    ("discuss", "debate, talk over, examine, consider"),
    ("discussion", "talk, conversation, debate, dialogue"),
    ("disease", "illness, sickness, ailment, disorder"),
    ("display", "show, exhibit, present, demonstrate"),
    ("distinct", "separate, clear, different, definite"),
    ("distribution", "delivery, sharing, spread, allocation"),
    ("disturb", "bother, interrupt, upset, trouble"),
    ("divide", "split, separate, share, partition"),
    ("document", "paper, record, file, form"),
    ("donate", "give, contribute, grant"),
    ("door", "entrance, doorway, gate, entry"),
    ("doubt", "uncertainty, suspicion, question, distrust"),
    ("dramatic", "striking, theatrical, sudden, impressive"),
    ("drink", "sip, swallow, gulp, consume"),
    ("drive", "steer, operate, travel, ride"),
    ("drug", "medicine, medication, remedy"),
    ("duty", "responsibility, obligation, task, job"),
    ("eager", "keen, enthusiastic, impatient"),
    ("early", "a: ahead of time, premature, in good time"),
    ("earn", "make, gain, receive, deserve"),
    ("easily", "without difficulty, effortlessly, simply, with ease"),
    ("easy", "simple, effortless, straightforward, relaxed"),
    ("eat", "consume, dine, devour, feed"),
    ("economical", "thrifty, frugal, cost-effective"),
    ("educate", "teach, train, instruct, school"),
    ("effect", "result, outcome, consequence, impact"),
    ("effective", "successful, efficient, productive, potent"),
    ("efficient", "effective, productive, capable, organised"),
    ("effort", "attempt, exertion, work, endeavour"),
    ("either", "each, both, one or the other"),
    ("election", "vote, ballot, poll"),
    ("elegant", "graceful, stylish, refined"),
    ("eliminate", "remove, get rid of, abolish, exclude"),
    ("emotion", "feeling, sentiment, passion"),
    ("emphasis", "stress, importance, weight, attention"),
    ("emphasise", "stress, highlight, underline, accentuate"),
    ("employ", "hire, engage, use, recruit"),
    ("employee", "worker, staff member"),
    ("employer", "boss, company, firm"),
    ("empty", "vacant, blank, hollow, deserted"),
    ("enable", "allow, permit, empower, facilitate"),
    ("encourage", "support, inspire, urge, promote"),
    ("end", "finish, conclusion, close, terminate"),
    ("enemy", "opponent, rival, foe, adversary"),
    ("energetic", "active, lively, vigorous"),
    ("enhance", "improve, boost, strengthen, enrich"),
    ("enjoy", "relish, appreciate, like, savour"),
    ("enormous", "huge, vast, immense, gigantic"),
    ("enough", "sufficient, adequate, ample"),
    ("enquire", "ask, inquire, question"),
    ("ensure", "make sure, guarantee, secure, confirm"),
    ("enterprise", "business, venture, project, initiative"),
    ("enthusiastic", "eager, keen, passionate"),
    ("entire", "whole, complete, total, full"),
    ("environment", "surroundings, setting, conditions"),
    ("equipment", "gear, tools, apparatus, kit"),
    ("error", "mistake, fault, slip, inaccuracy"),
    ("especially", "particularly, notably, mainly, chiefly"),
    ("essential", "vital, necessary, crucial, fundamental"),
    ("essentially", "basically, fundamentally, in essence, mainly"),
    ("establish", "set up, found, prove, create"),
    ("estimate", "calculate, assess, guess, approximate"),
    ("evaluate", "assess, judge, appraise, rate"),
    ("event", "occurrence, incident, occasion, happening"),
    ("eventually", "finally, ultimately, in the end"),
    ("evidence", "proof, facts, confirmation"),
    ("evident", "clear, obvious, apparent, plain"),
    ("exact", "precise, accurate, correct, specific"),
    ("exam", "test, examination, assessment"),
    ("examine", "inspect, study, check, investigate"),
    ("example", "instance, sample, illustration, case"),
    ("exceed", "surpass, go beyond, pass, top"),
    ("excellent", "outstanding, superb, splendid, first-rate"),
    ("except", "excluding, apart from, but, besides"),
    ("exception", "special case, exclusion, anomaly"),
    ("excited", "thrilled, eager, enthusiastic"),
    ("exciting", "thrilling, stimulating, lively, dramatic"),
    ("exhausted", "tired, worn out, drained, weary"),
    ("exist", "live, be, occur, survive"),
    ("expect", "anticipate, await, suppose, predict"),
    ("expensive", "costly, dear, high-priced, pricey"),
    ("experience", "knowledge, practice, undergo, feel"),
    ("experienced", "skilled, expert, seasoned, practised"),
    ("experiment", "test, trial, study, investigation"),
    ("expert", "specialist, authority, skilled"),
    ("explain", "clarify, describe, justify, account for"),
    ("explanation", "account, reason, clarification"),
    ("express", "state, convey, voice, articulate"),
    ("extend", "expand, lengthen, stretch, prolong"),
    ("extra", "additional, spare, surplus, supplementary"),
    ("extremely", "very, highly, exceedingly, greatly"),
    ("fact", "truth, reality, detail, certainty"),
    ("fail", "be unsuccessful, collapse, flop, neglect"),
    ("failure", "collapse, defeat, breakdown, flop"),
    ("fair", "just, reasonable, impartial, light"),
    ("fake", "false, counterfeit, bogus, artificial"),
    ("familiar", "known, recognisable, acquainted, usual"),
    ("family", "relatives, household, relations, kin"),
    ("famous", "well-known, renowned, celebrated, noted"),
    ("fantastic", "wonderful, marvellous, great, superb"),
    ("farmer", "grower, agriculturalist, rancher"),
    ("fast", "quick, rapid, swift, speedy"),
    ("fault", "defect, flaw, mistake, error"),
    ("favor", "prefer, support, back, approve of"),
    ("favour", "prefer, support, back, approve of"),
    ("fear", "dread, anxiety, fright, terror"),
    ("feature", "characteristic, aspect, quality, trait"),
    ("fee", "charge, payment, price"),
    ("feel", "sense, perceive, believe, touch"),
    ("fight", "battle, struggle, combat, brawl"),
    ("filthy", "dirty, foul, grimy"),
    ("final", "last, concluding, ultimate, decisive"),
    ("finally", "eventually, at last, lastly, in the end"),
    ("finance", "v: fund, pay for, back, sponsor"),
    ("find", "discover, locate, detect, obtain"),
    ("finish", "complete, end, conclude, terminate"),
    ("firm", "solid, strong, company, resolute"),
    ("first", "initial, earliest, foremost, primary"),
    ("fit", "suitable, healthy, match, install"),
    ("fix", "repair, mend, correct, fasten"),
    ("flee", "escape, run away, bolt, take flight"),
    ("flexible", "adaptable, elastic, adjustable"),
    ("fly", "soar, glide, wing, hover"),
    ("focus", "concentrate, centre, emphasis, aim"),
    ("follow", "pursue, obey, track, succeed"),
    ("food", "meals, nourishment, provisions, cuisine"),
    ("foolish", "silly, unwise, stupid, senseless"),
    ("force", "power, strength, compel, pressure"),
    ("forgive", "pardon, excuse, absolve, let off"),
    ("former", "previous, earlier, past, ex-"),
    ("fortunate", "lucky, blessed, favoured"),
    ("freedom", "liberty, independence, autonomy"),
    ("frequent", "common, regular, repeated, habitual"),
    ("frequently", "often, regularly, repeatedly"),
    ("fresh", "new, recent, clean, original"),
    ("friend", "companion, mate, ally, acquaintance"),
    ("friendly", "kind, warm, amiable, welcoming"),
    ("frighten", "scare, alarm, terrify"),
    ("full", "complete, filled, entire, total"),
    ("fully", "completely, entirely, wholly, totally"),
    ("fund", "finance, support, sponsor, reserve"),
    ("funny", "amusing, humorous, comic, strange"),
    ("further", "more, additional, farther, promote"),
    ("future", "coming, prospective, tomorrow, destiny"),
    ("gain", "obtain, acquire, profit, increase"),
    ("gaze", "stare, look, gape"),
    ("general", "overall, common, widespread, usual"),
    ("generate", "produce, create, cause, make"),
    ("generous", "a: kind, giving, charitable, liberal"),
    ("gentle", "mild, soft, kind, tender"),
    ("genuine", "real, authentic, sincere, true"),
    ("gesture", "sign, signal, motion, movement"),
    ("get", "obtain, receive, acquire, fetch"),
    ("gift", "present, donation, offering"),
    ("give", "provide, offer, grant, donate"),
    ("glad", "happy, pleased, delighted, grateful"),
    ("go", "travel, move, proceed, leave"),
    ("goal", "aim, objective, target, purpose"),
    ("good", "fine, excellent, beneficial, virtuous"),
    ("gradually", "slowly, steadily, step by step"),
    ("grant", "award, allow, give, allowance"),
    ("grateful", "thankful, appreciative, obliged"),
    ("great", "excellent, huge, important, grand"),
    ("grow", "expand, develop, increase, cultivate"),
    ("guarantee", "promise, assure, warrant, pledge"),
    ("guess", "estimate, suppose, surmise, conjecture"),
    ("guest", "visitor, caller"),
    ("guide", "lead, direct, handbook, mentor"),
    ("habit", "custom, routine, practice"),
    ("handle", "manage, deal with, touch, grip"),
    ("happy", "glad, pleased, joyful, content"),
    ("hard", "difficult, solid, tough, firm"),
    ("harm", "damage, injury, hurt, impair"),
    ("hat", "cap, headgear, bonnet"),
    ("hate", "detest, loathe, dislike, abhor"),
    ("healthy", "fit, well, wholesome, robust"),
    ("hear", "listen to, catch, overhear, perceive"),
    ("heavy", "weighty, hefty, massive, bulky"),
    ("help", "assist, aid, support, facilitate"),
    ("helpful", "useful, supportive, valuable, obliging"),
    ("here", "r: in this place, at this point, now"),
    ("hesitate", "pause, waver, delay"),
    ("hide", "conceal, cover, mask, obscure"),
    ("high", "tall, elevated, lofty, steep"),
    ("hill", "slope, mound, rise, hillside"),
    ("hire", "employ, recruit, rent, engage"),
    ("history", "past, background, record, chronicle"),
    ("hold", "grip, grasp, clutch, carry"),
    ("home", "house, residence, dwelling, abode"),
    ("honest", "truthful, sincere, frank, genuine"),
    ("honour", "respect, credit, privilege"),
    ("hope", "wish, expect, aspiration, optimism"),
    ("horrible", "awful, terrible, dreadful, nasty"),
    ("hospital", "clinic, infirmary, medical centre"),
    ("hot", "warm, heated, spicy, popular"),
    ("hotel", "inn, guest house, lodge, resort"),
    ("house", "home, dwelling, residence"),
    ("however", "nevertheless, nonetheless, yet, still"),
    ("huge", "enormous, vast, immense, massive"),
    ("humble", "modest, unassuming, simple"),
    ("hungry", "starving, famished, ravenous, starved"),
    ("idea", "thought, concept, notion, plan"),
    ("ideal", "perfect, model, best"),
    ("identify", "recognise, name, pinpoint, determine"),
    ("ignore", "disregard, overlook, neglect, snub"),
    ("illegal", "unlawful, illicit, prohibited"),
    ("illustrate", "show, demonstrate, explain, exemplify"),
    ("imagine", "envisage, suppose, picture, conceive"),
    ("immediate", "instant, prompt, direct, urgent"),
    ("immediately", "at once, instantly, straight away, promptly"),
    ("impact", "effect, influence, collision"),
    ("implement", "carry out, apply, put into effect"),
    ("imply", "suggest, hint, indicate"),
    ("importance", "significance, value, weight"),
    ("important", "significant, vital, crucial, major"),
    ("impossible", "unachievable, hopeless, unthinkable"),
    ("impress", "move, affect, influence, strike"),
    ("impressive", "striking, remarkable, splendid"),
    ("improve", "enhance, better, refine, upgrade"),
    ("improvement", "n: progress, advance, upgrade"),
    ("incident", "event, episode, occurrence"),
    ("include", "contain, comprise, involve, incorporate"),
    ("income", "earnings, salary, pay, revenue"),
    ("incorrect", "wrong, false, mistaken, inaccurate"),
    ("increase", "raise, grow, expand, boost"),
    ("indeed", "in fact, certainly, truly, really"),
    ("independent", "free, self-reliant, separate"),
    ("indicate", "show, point to, suggest, signal"),
    ("individual", "single, personal, separate, person"),
    ("industry", "business, trade, manufacturing, production"),
    ("influence", "affect, effect, sway, power"),
    ("inform", "tell, notify, advise, brief"),
    ("information", "facts, details, data, news"),
    ("initial", "first, original, opening, preliminary"),
    ("initially", "at first, originally, to begin with"),
    ("innocent", "blameless, guiltless, harmless"),
    ("insist", "demand, maintain, assert"),
    ("inspect", "examine, check, look over"),
    ("inspire", "encourage, motivate, stimulate"),
    ("install", "set up, fit, put in"),
    ("instead", "rather, alternatively, in place of"),
    ("instruction", "direction, order, command, guideline"),
    ("intelligent", "clever, smart, bright, wise"),
    ("intend", "plan, mean, aim, propose"),
    ("intention", "aim, plan, purpose"),
    ("interest", "curiosity, concern, appeal, hobby"),
    ("interested", "curious, keen, attentive"),
    ("interesting", "fascinating, engaging, absorbing, intriguing"),
    ("internal", "inner, inside, domestic, in-house"),
    ("interrupt", "disturb, break in, cut off"),
    ("introduce", "present, launch, insert, acquaint"),
    ("invent", "create, devise, design, make up"),
    ("invest", "put in, spend, devote"),
    ("investigate", "examine, inquire into, probe, explore"),
    ("invite", "ask, request, call"),
    ("involve", "include, entail, engage, implicate"),
    ("issue", "matter, problem, topic, publish"),
    ("jealous", "envious, resentful"),
    ("join", "connect, unite, link, enlist"),
    ("journey", "trip, voyage, tour, travel"),
    ("jump", "leap, hop, spring, bound"),
    ("just", "fair, only, merely, exactly"),
    ("keen", "eager, enthusiastic, sharp"),
    ("keep", "retain, hold, preserve, maintain"),
    ("key", "crucial, essential, main, clue"),
    ("kind", "type, sort, generous, gentle"),
    ("kitchen", "kitchenette, galley, cookhouse"),
    ("know", "understand, recognise, realise, be aware"),
    ("knowledge", "understanding, learning, information"),
    ("lack", "shortage, absence, deficiency, want"),
    ("large", "big, huge, extensive, substantial"),
    ("last", "final, previous, endure, latest"),
    ("late", "delayed, tardy, recent, deceased"),
    ("lately", "recently, of late"),
    ("later", "afterwards, subsequently, eventually"),
    ("laugh", "chuckle, giggle, chortle, burst out laughing"),
    ("lazy", "idle, inactive, slack"),
    ("lead", "guide, direct, head, conduct"),
    ("leader", "head, chief, director, guide"),
    ("learn", "discover, study, master, memorise"),
    ("leave", "depart, abandon, exit, quit"),
    ("legal", "lawful, legitimate, permitted"),
    ("length", "extent, distance, duration, span"),
    ("light", "bright, pale, lightweight, sunny"),
    ("likely", "probable, expected, plausible, apt"),
    ("limit", "restrict, boundary, cap, confine"),
    ("limited", "restricted, small, finite"),
    ("link", "connection, bond, tie, associate"),
    ("list", "catalogue, record, register"),
    ("listen", "hear, pay attention, heed"),
    ("literature", "writing, books, publications, texts"),
    ("little", "small, slight, tiny, brief"),
    ("local", "regional, neighbourhood, nearby, domestic"),
    ("location", "place, site, position, spot"),
    ("logical", "rational, sensible, reasonable"),
    ("lonely", "alone, isolated, lonesome"),
    ("long", "lengthy, extended, prolonged, yearn"),
    ("look", "see, glance, appear, search"),
    ("lose", "misplace, forfeit, drop, fail"),
    ("loud", "noisy, deafening, booming, blaring"),
    ("love", "adore, cherish, affection, fondness"),
    ("loyal", "faithful, devoted, true"),
    ("lucky", "fortunate, blessed"),
    ("luxury", "comfort, extravagance, richness"),
    ("main", "principal, chief, primary, central"),
    ("mainly", "mostly, chiefly, largely, primarily"),
    ("maintain", "keep, preserve, sustain, assert"),
    ("major", "important, significant, principal, serious"),
    ("make", "create, produce, build, cause"),
    ("manage", "handle, run, administer, cope"),
    ("management", "administration, supervision, leadership, control"),
    ("manager", "boss, director, supervisor, head"),
    ("mandatory", "compulsory, required, obligatory"),
    ("many", "numerous, several, countless, abundant"),
    ("marketing", "advertising, promotion, sales, publicity"),
    ("material", "substance, fabric, matter"),
    ("matter", "issue, subject, substance, count"),
    ("maybe", "perhaps, possibly, potentially"),
    ("mean", "signify, intend, average, unkind"),
    ("meaningful", "significant, important, relevant"),
    ("measure", "assess, gauge, quantity, step"),
    ("meet", "encounter, gather, satisfy, fulfil"),
    ("meeting", "gathering, conference, assembly, appointment"),
    ("memorable", "unforgettable, notable, remarkable"),
    ("mention", "refer to, note, cite, remark"),
    ("merge", "combine, join, unite, blend"),
    ("message", "note, letter, communication, memo"),
    ("method", "way, technique, approach, procedure"),
    ("might", "may, could, power, strength"),
    ("minimum", "least, lowest, smallest"),
    ("minor", "small, lesser, secondary, trivial"),
    ("miss", "overlook, long for, fail, skip"),
    ("mistake", "error, fault, slip, blunder"),
    ("modern", "contemporary, current, recent, new"),
    ("modify", "change, alter, adapt, adjust"),
    ("money", "cash, funds, currency, capital"),
    ("monitor", "watch, observe, track, check"),
    ("more", "additional, extra, further, greater"),
    ("moreover", "furthermore, in addition, besides, also"),
    ("mostly", "mainly, largely, chiefly"),
    ("motivate", "inspire, encourage, drive"),
    ("move", "shift, relocate, transfer, stir"),
    ("much", "a lot, greatly, considerably, plenty"),
    ("music", "melody, tune, song, harmony"),
    ("must", "have to, need to, ought to, essential"),
    ("name", "title, call, designate, label"),
    ("narrow", "slim, thin, tight"),
    ("natural", "innate, normal, organic, inherent"),
    ("naturally", "r: of course, normally, by nature"),
    ("nature", "character, essence, environment, the natural world"),
    ("near", "close, nearby, approaching, intimate"),
    ("nearly", "almost, practically, virtually"),
    ("neat", "tidy, orderly, clean"),
    ("necessary", "essential, required, needed, vital"),
    ("need", "require, want, necessity, demand"),
    ("negative", "unfavourable, bad, pessimistic"),
    ("neglect", "ignore, overlook, disregard"),
    ("negotiate", "bargain, discuss, arrange, settle"),
    ("nervous", "anxious, uneasy, tense, worried"),
    ("never", "not ever, at no time, not once, under no circumstances"),
    ("new", "fresh, novel, recent, original"),
    ("newspaper", "paper, daily, journal, gazette"),
    ("next", "following, subsequent, adjacent, coming"),
    ("nice", "pleasant, kind, agreeable, fine"),
    ("night", "evening, night-time, darkness, nightfall"),
    ("no", "not any, not one, zero"),
    ("nod", "v: signal, gesture, bow"),
    ("normal", "usual, standard, typical, regular"),
    ("note", "notice, record, remark, memo"),
    ("notice", "observe, see, announcement, warning"),
    ("notify", "inform, tell, alert, advise"),
    ("now", "currently, presently, immediately, today"),
    ("number", "figure, amount, count, numeral"),
    ("numerous", "many, countless, several"),
    ("objective", "goal, aim, target, purpose"),
    ("obligation", "duty, responsibility, commitment"),
    ("observe", "watch, notice, see, note"),
    ("obstacle", "barrier, hurdle, difficulty"),
    ("obtain", "get, acquire, gain, secure"),
    ("obvious", "clear, evident, plain, apparent"),
    ("obviously", "clearly, plainly, evidently"),
    ("occasionally", "sometimes, now and then, at times"),
    ("occur", "happen, take place, arise, appear"),
    ("occurrence", "event, incident, happening, case"),
    ("odd", "strange, unusual, peculiar"),
    ("offer", "propose, provide, present, bid"),
    ("officer", "official, agent"),
    ("often", "frequently, regularly, commonly, repeatedly"),
    ("old", "aged, ancient, former, elderly"),
    ("only", "solely, merely, just, exclusive"),
    ("open", "unlock, begin, available, frank"),
    ("operate", "run, work, function, manage"),
    ("opinion", "view, belief, judgement, assessment"),
    ("opponent", "rival, competitor, enemy"),
    ("opportunity", "chance, occasion, opening, prospect"),
    ("oppose", "resist, object to, be against"),
    ("optimistic", "hopeful, positive, confident"),
    ("option", "choice, alternative, selection, possibility"),
    ("order", "arrange, command, sequence, request"),
    ("ordinary", "normal, usual, common, standard"),
    ("organisation", "company, association, institution, body"),
    ("organise", "arrange, plan, coordinate, structure"),
    ("original", "first, authentic, novel, creative"),
    ("other", "different, additional, alternative, remaining"),
    ("otherwise", "if not, or else, differently, in other respects"),
    ("outcome", "result, consequence, effect, conclusion"),
    ("outline", "summary, sketch, plan, draft"),
    ("outside", "exterior, external, beyond, outdoors"),
    ("overcome", "defeat, conquer, beat"),
    ("own", "possess, have, personal, admit"),
    ("owner", "proprietor, holder, possessor"),
    ("page", "sheet, side, leaf"),
    ("painting", "picture, portrait, artwork, canvas"),
    ("part", "portion, section, component, role"),
    ("participate", "take part, join in, share"),
    ("particular", "specific, certain, special, detailed"),
    ("partner", "associate, colleague, companion"),
    ("party", "celebration, gathering, function, get-together"),
    ("pass", "go by, succeed, hand over, approve"),
    ("past", "previous, former, history, beyond"),
    ("patient", "tolerant, calm, enduring, case"),
    ("pattern", "design, model, arrangement, trend"),
    ("pay", "settle, remunerate, wage, fee"),
    ("payment", "fee, settlement, remittance"),
    ("penalty", "fine, punishment"),
    ("people", "persons, folk, population, public"),
    ("perceive", "notice, see, sense, recognize"),
    ("perfect", "flawless, ideal, faultless"),
    ("perform", "do, carry out, act, execute"),
    ("performance", "show, presentation, execution"),
    ("perhaps", "maybe, possibly, potentially"),
    ("period", "time, era, phase, interval"),
    ("permanent", "lasting, enduring, constant"),
    ("permission", "consent, approval, authorisation, leave"),
    ("permit", "allow, authorise, licence, let"),
    ("person", "individual, human, character, figure"),
    ("persuade", "convince, urge, influence, win over"),
    ("phase", "stage, period, step, chapter"),
    ("place", "location, position, put, site"),
    ("plan", "scheme, design, intend, programme"),
    ("play", "have fun, perform, compete, amuse oneself"),
    ("pleasant", "nice, agreeable, enjoyable, delightful"),
    ("please", "satisfy, delight, kindly, gratify"),
    ("pleased", "happy, glad, satisfied, delighted"),
    ("pleasure", "enjoyment, delight, joy, satisfaction"),
    ("point", "tip, moment, purpose, indicate"),
    ("policy", "plan, strategy, rule, guideline"),
    ("polite", "courteous, respectful, well-mannered, civil"),
    ("political", "governmental, civic, partisan"),
    ("pond", "pool, lake, puddle"),
    ("poor", "needy, inadequate, weak, unfortunate"),
    ("popular", "well-liked, fashionable, common, favoured"),
    ("population", "people, inhabitants, residents, citizens"),
    ("possess", "own, have, hold"),
    ("possible", "feasible, potential, conceivable, likely"),
    ("possibly", "perhaps, maybe"),
    ("postpone", "delay, put off, defer"),
    ("potential", "possible, likely, ability"),
    ("power", "strength, authority, energy, control"),
    ("powerful", "strong, mighty, influential"),
    ("practically", "almost, nearly, virtually, in practice"),
    ("practice", "exercise, custom, rehearse, habit"),
    ("praise", "compliment, applaud, commend"),
    ("precious", "valuable, dear, priceless"),
    ("predict", "forecast, foretell, foresee"),
    ("prefer", "favour, choose, like better, would rather"),
    ("prepare", "ready, arrange, equip, make"),
    ("present", "current, gift, introduce, show"),
    ("presently", "soon, shortly, now"),
    ("prestigious", "respected, renowned, esteemed"),
    ("pretty", "attractive, lovely, good-looking, charming"),
    ("prevent", "stop, hinder, avert, block"),
    ("previous", "prior, earlier, former, preceding"),
    ("previously", "before, earlier, formerly, in the past"),
    ("price", "cost, charge, value, rate"),
    ("primary", "main, chief, principal, first"),
    ("principle", "rule, belief, standard, law"),
    ("prior", "earlier, previous, former"),
    ("priority", "precedence, main concern"),
    ("private", "personal, confidential, secret, individual"),
    ("probability", "likelihood, chance, odds, possibility"),
    ("probably", "likely, presumably, perhaps, doubtless"),
    ("problem", "difficulty, issue, trouble, puzzle"),
    ("procedure", "process, method, practice"),
    ("process", "procedure, method, handle, course"),
    ("produce", "make, create, generate, yield"),
    ("production", "making, manufacture, creation, output"),
    ("profit", "gain, earnings, return, benefit"),
    ("progress", "advance, headway, improvement"),
    ("prohibit", "ban, forbid, prevent"),
    ("project", "plan, scheme, venture, task"),
    ("promise", "pledge, vow, assure, word"),
    ("promptly", "quickly, at once, on time"),
    ("proper", "correct, appropriate, suitable, decent"),
    ("property", "possessions, land, estate, quality"),
    ("proposal", "suggestion, plan, offer"),
    ("protect", "guard, defend, shield, preserve"),
    ("protest", "object, complain, demonstration"),
    ("proud", "pleased, honoured, arrogant"),
    ("prove", "demonstrate, verify, establish, confirm"),
    ("provide", "supply, give, furnish, offer"),
    ("public", "open, communal, civic, audience"),
    ("pull", "drag, tug, haul, tow"),
    ("punish", "penalise, discipline, fine"),
    ("purchase", "buy, acquire, obtain"),
    ("purpose", "aim, intention, goal, reason"),
    ("pursue", "follow, chase, seek"),
    ("push", "shove, press, drive, promote"),
    ("put", "place, set, lay, position"),
    ("qualified", "trained, skilled, certified, fit"),
    ("quality", "standard, calibre, attribute, excellence"),
    ("quantity", "amount, number, volume"),
    ("quarrel", "argue, row, dispute"),
    ("question", "query, inquiry, issue, problem"),
    ("quick", "fast, rapid, swift, brief"),
    ("quiet", "silent, calm, peaceful, still"),
    ("quite", "rather, fairly, completely, truly"),
    ("raise", "lift, increase, elevate, rear"),
    ("range", "variety, scope, span, series"),
    ("rapidly", "quickly, fast, swiftly"),
    ("rare", "uncommon, scarce, unusual, infrequent"),
    ("rarely", "seldom, hardly ever, infrequently"),
    ("rather", "somewhat, instead, preferably, quite"),
    ("reach", "arrive at, attain, extend, achieve"),
    ("react", "respond, answer, behave, reply"),
    ("reaction", "response, reply, answer, feedback"),
    ("read", "study, look through, browse, scan"),
    ("ready", "prepared, set, willing, available"),
    ("real", "genuine, actual, true, authentic"),
    ("realise", "understand, become aware, achieve"),
    ("realistic", "practical, sensible, lifelike"),
    ("reality", "truth, fact, real life, actuality"),
    ("really", "truly, actually, genuinely, very"),
    ("reason", "cause, motive, justification, think"),
    ("receive", "get, accept, obtain, welcome"),
    ("recent", "latest, new, current, fresh"),
    ("recently", "lately, not long ago, newly"),
    ("recognise", "identify, acknowledge, know, accept"),
    ("recommend", "suggest, advise, endorse, propose"),
    ("recommendation", "advice, suggestion, proposal"),
    ("record", "register, document, log, account"),
    ("recruit", "hire, enlist, take on"),
    ("reduce", "decrease, lessen, cut, diminish"),
    ("reflect", "mirror, consider, show, ponder"),
    ("refuse", "decline, reject, deny, turn down"),
    ("regard", "consider, respect, view, esteem"),
    ("regarding", "about, concerning, on"),
    ("region", "area, district, zone, territory"),
    ("register", "enrol, sign up, record, list"),
    ("regret", "be sorry for, remorse, sorrow"),
    ("regular", "normal, usual, routine, frequent"),
    ("regularly", "often, frequently, routinely"),
    ("relate", "connect, associate, tell, correspond"),
    ("relationship", "connection, link, bond, association"),
    ("relatively", "comparatively, fairly, rather, quite"),
    ("release", "free, let go, publish, discharge"),
    ("relevant", "pertinent, applicable, related, significant"),
    ("reliable", "dependable, trustworthy, steady"),
    ("religion", "faith, belief, creed"),
    ("reluctant", "unwilling, hesitant"),
    ("rely", "depend, count, trust"),
    ("remain", "stay, persist, continue, endure"),
    ("remarkable", "extraordinary, striking, exceptional"),
    ("remember", "recall, recollect, retain, commemorate"),
    ("remind", "prompt, jog someone's memory, nudge"),
    ("remove", "take away, delete, eliminate, extract"),
    ("rent", "hire, lease, let"),
    ("replace", "substitute, exchange, restore, supersede"),
    ("reply", "answer, respond, response"),
    ("report", "account, describe, announce, statement"),
    ("represent", "depict, symbolise, stand for, portray"),
    ("request", "ask for, appeal, demand, application"),
    ("require", "need, demand, necessitate, oblige"),
    ("requirement", "need, condition, necessity"),
    ("research", "study, investigation, inquiry, explore"),
    ("resign", "quit, step down, leave"),
    ("resolve", "settle, solve, decide, determine"),
    ("resource", "supply, asset, means"),
    ("respond", "reply, answer, react, retort"),
    ("responsibility", "duty, obligation, task"),
    ("restore", "repair, renew, return"),
    ("restrict", "limit, confine, curb"),
    ("result", "outcome, consequence, effect, product"),
    ("return", "go back, restore, yield, reply"),
    ("reveal", "disclose, show, expose, uncover"),
    ("revenue", "income, earnings, takings"),
    ("review", "assessment, examine, evaluate, survey"),
    ("revise", "change, edit, correct, update"),
    ("reward", "prize, award, bonus"),
    ("rich", "wealthy, affluent, abundant, vivid"),
    ("ridiculous", "absurd, silly, laughable"),
    ("right", "correct, proper, entitlement, suitable"),
    ("rise", "increase, ascend, climb, grow"),
    ("risk", "danger, hazard, chance, venture"),
    ("river", "stream, waterway, creek"),
    ("road", "street, highway, route, lane"),
    ("role", "part, function, position, character"),
    ("roof", "rooftop, covering, top"),
    ("room", "space, chamber, area"),
    ("rough", "uneven, coarse, approximate"),
    ("roughly", "about, approximately, around"),
    ("rude", "impolite, discourteous, bad-mannered"),
    ("rule", "regulation, govern, principle, reign"),
    ("run", "sprint, operate, manage, flow"),
    ("sad", "unhappy, sorrowful, gloomy, dejected"),
    ("safe", "secure, protected, harmless, reliable"),
    ("salary", "pay, wage, income, earnings"),
    ("sale", "deal, transaction, trade, discount"),
    ("same", "identical, equal, alike, unchanged"),
    ("satisfaction", "pleasure, contentment, fulfilment"),
    ("satisfied", "pleased, content, happy"),
    ("save", "rescue, preserve, keep, economise"),
    ("say", "state, speak, declare, remark"),
    ("scale", "size, scope, climb, balance"),
    ("scared", "afraid, frightened, fearful, alarmed"),
    ("scary", "frightening, terrifying, spooky, alarming"),
    ("schedule", "timetable, plan, programme, arrange"),
    ("scream", "shriek, yell, cry out, howl"),
    ("sea", "ocean, waves, waters"),
    ("search", "look for, seek, hunt, investigate"),
    ("secret", "hidden, private, confidential"),
    ("section", "part, segment, division, portion"),
    ("secure", "safe, obtain, fasten, guaranteed"),
    ("see", "look, observe, understand, witness"),
    ("seek", "search for, pursue, request, strive"),
    ("seem", "appear, look, sound, feel"),
    ("select", "choose, pick, elect, designate"),
    ("sell", "vend, market, trade, retail"),
    ("send", "dispatch, transmit, forward, mail"),
    ("sense", "feeling, meaning, perceive, judgement"),
    ("sensible", "reasonable, wise, practical"),
    ("sensitive", "delicate, touchy, tender"),
    ("separate", "divide, distinct, detach, apart"),
    ("series", "sequence, succession, set, string"),
    ("serious", "grave, important, earnest, severe"),
    ("serve", "assist, provide, function, attend"),
    ("set", "place, fix, group, establish"),
    ("several", "various, numerous, a few, distinct"),
    ("share", "divide, distribute, portion, partake"),
    ("ship", "vessel, boat, ferry, liner"),
    ("shocked", "stunned, horrified, astonished"),
    ("shop", "store, outlet"),
    ("short", "brief, concise, small, little"),
    ("shortage", "lack, scarcity, deficiency"),
    ("shout", "yell, call out, cry out, bellow"),
    ("show", "display, demonstrate, reveal, exhibit"),
    ("shy", "timid, bashful, reserved"),
    ("sick", "a: ill, unwell, poorly"),
    ("sigh", "groan, moan, breathe out, exhale"),
    ("significance", "importance, meaning, weight"),
    ("significant", "important, notable, meaningful, considerable"),
    ("significantly", "considerably, greatly, noticeably"),
    ("silent", "quiet, noiseless, still"),
    ("silly", "foolish, stupid, daft"),
    ("similar", "alike, comparable, analogous, related"),
    ("simple", "easy, plain, basic, straightforward"),
    ("simply", "just, merely, plainly"),
    ("since", "because, as, from, after"),
    ("sincere", "genuine, honest, heartfelt"),
    ("single", "one, sole, individual, unmarried"),
    ("sit", "take a seat, be seated, sit down"),
    ("situation", "circumstance, position, state, setting"),
    ("size", "dimension, magnitude, scale, extent"),
    ("skill", "ability, expertise, talent, proficiency"),
    ("skilled", "expert, experienced, able, trained"),
    ("sky", "heavens, atmosphere, air"),
    ("sleep", "slumber, nap, doze, rest"),
    ("sleepy", "tired, drowsy"),
    ("slow", "unhurried, sluggish, leisurely, gradual"),
    ("slowly", "gradually, unhurriedly, steadily"),
    ("small", "little, tiny, modest, minor"),
    ("smart", "clever, intelligent, neat, stylish"),
    ("smile", "grin, beam, smirk"),
    ("soft", "gentle, tender, fluffy, smooth"),
    ("soldier", "trooper, warrior, fighter"),
    ("solve", "resolve, answer, work out, crack"),
    ("sometimes", "occasionally, at times, now and then"),
    ("somewhere", "someplace, in some place"),
    ("soon", "shortly, presently, before long, early"),
    ("sort", "type, kind, arrange, classify"),
    ("source", "origin, root, supplier, cause"),
    ("special", "particular, exceptional, unique, specific"),
    ("specific", "particular, precise, definite, exact"),
    ("specify", "state, define, detail"),
    ("spend", "expend, use, pass, devote"),
    ("splendid", "magnificent, superb, grand"),
    ("spoil", "ruin, damage, go bad"),
    ("staff", "employees, workers, personnel"),
    ("stand", "rise, get up, be on one's feet, stand up"),
    ("standard", "level, norm, usual, normal"),
    ("stare", "gaze, gape, look fixedly, glare"),
    ("start", "begin, commence, launch, origin"),
    ("state", "condition, declare, nation, status"),
    ("statement", "declaration, announcement, account"),
    ("station", "stop, terminal, depot, base"),
    ("status", "position, rank, standing"),
    ("stay", "remain, continue, lodge, endure"),
    ("steady", "stable, constant, regular"),
    ("still", "yet, motionless, calm, nevertheless"),
    ("stop", "halt, cease, end, prevent"),
    ("story", "tale, narrative, account, anecdote"),
    ("strange", "odd, unusual, peculiar, unfamiliar"),
    ("strategy", "plan, policy, approach"),
    ("street", "road, avenue, lane, boulevard"),
    ("strength", "power, force, might"),
    ("strict", "stern, firm, rigid"),
    ("strong", "powerful, sturdy, robust, intense"),
    ("structure", "framework, construction, arrangement, building"),
    ("student", "pupil, learner, scholar"),
    ("study", "learn, examine, research, analyse"),
    ("stupid", "foolish, silly, unintelligent"),
    ("subject", "topic, theme, prone, citizen"),
    ("submit", "hand in, present, give in, send in"),
    ("substantial", "considerable, large, significant"),
    ("succeed", "prosper, triumph, follow, achieve"),
    ("success", "achievement, triumph, prosperity, hit"),
    ("successful", "thriving, prosperous, victorious"),
    ("such", "like this, of that kind, so great"),
    ("sudden", "abrupt, unexpected, swift, hasty"),
    ("suddenly", "abruptly, unexpectedly, all at once"),
    ("sufficient", "enough, adequate, ample, plenty"),
    ("suggest", "propose, recommend, imply, advise"),
    ("suitable", "appropriate, fitting, proper, apt"),
    ("summary", "outline, synopsis, abstract"),
    ("summer", "summertime, summer season"),
    ("supervise", "oversee, manage, direct"),
    ("supervisor", "manager, boss, overseer"),
    ("supply", "provide, furnish, stock"),
    ("support", "back, assist, uphold, sustain"),
    ("sure", "certain, confident, definite, assured"),
    ("surprise", "astonish, amazement, shock, unexpected"),
    ("surprised", "astonished, amazed, startled"),
    ("surprising", "unexpected, astonishing, amazing"),
    ("survey", "study, poll, review"),
    ("swim", "bathe, float, paddle, go swimming"),
    ("system", "method, network, scheme, structure"),
    ("take", "grasp, accept, carry, require"),
    ("talented", "gifted, skilled, able"),
    ("talk", "speak, discuss, chat, conversation"),
    ("tall", "high, lofty, towering, big"),
    ("target", "goal, aim, objective"),
    ("task", "job, duty, assignment, chore"),
    ("teach", "instruct, educate, train, coach"),
    ("teacher", "instructor, tutor, educator"),
    ("team", "group, crew, squad, side"),
    ("technique", "method, way, procedure"),
    ("tell", "inform, narrate, say, distinguish"),
    ("temperature", "heat, warmth, degree of heat"),
    ("temporary", "short-term, brief, passing"),
    ("tend", "incline, care for, lean, attend"),
    ("tense", "nervous, anxious, tight"),
    ("term", "word, period, condition, name"),
    ("terminate", "end, stop, finish, conclude"),
    ("terrible", "awful, dreadful, horrible, severe"),
    ("test", "exam, trial, check, experiment"),
    ("thank", "appreciate, acknowledge, gratitude"),
    ("thankful", "grateful, appreciative"),
    ("then", "next, after that, afterwards, at that time"),
    ("theory", "hypothesis, idea, assumption, concept"),
    ("there", "in that place, over there"),
    ("therefore", "thus, consequently, hence, so"),
    ("thick", "dense, wide, broad, chunky"),
    ("thin", "slim, slender, lean"),
    ("thing", "object, item, article, matter"),
    ("think", "believe, consider, ponder, suppose"),
    ("though", "although, however, despite, yet"),
    ("thought", "idea, reflection, notion, consideration"),
    ("threat", "danger, menace, warning, risk"),
    ("threaten", "warn, endanger, menace"),
    ("through", "via, across, throughout, by means of"),
    ("throw", "toss, hurl, fling, pitch"),
    ("thus", "therefore, consequently, hence, so"),
    ("tidy", "neat, orderly, clean"),
    ("tiny", "minute, very small, little"),
    ("tired", "exhausted, weary, fatigued, sleepy"),
    ("today", "now, this day, nowadays, at present"),
    ("together", "jointly, collectively, simultaneously, united"),
    ("tolerate", "bear, put up with, stand"),
    ("tomorrow", "the next day, the day after today"),
    ("topic", "subject, theme, matter"),
    ("total", "complete, whole, sum, entire"),
    ("tough", "hard, difficult, strong, resilient"),
    ("towards", "r: toward, in the direction of, nearing"),
    ("town", "city, municipality, village, borough"),
    ("tradition", "custom, practice, convention"),
    ("traditional", "conventional, customary, classic, established"),
    ("train", "teach, coach, prepare, locomotive"),
    ("training", "education, instruction, coaching"),
    ("transform", "change, convert, alter"),
    ("transport", "carry, move, convey, shipping"),
    ("travel", "journey, go, tour"),
    ("treat", "v: handle, regard, cure, entertainment"),
    ("tree", "sapling, shrub"),
    ("trip", "journey, tour, outing, excursion"),
    ("trouble", "difficulty, problem, bother"),
    ("true", "correct, accurate, genuine, faithful"),
    ("trust", "believe in, rely on, faith, confidence"),
    ("try", "v: attempt, endeavour, test, effort"),
    ("turn", "rotate, become, twist, opportunity"),
    ("type", "kind, sort, category, write"),
    ("typical", "usual, characteristic, normal, representative"),
    ("ugly", "unattractive, unsightly, hideous"),
    ("unable", "incapable, powerless"),
    ("uncertain", "unsure, doubtful, undecided"),
    ("understand", "comprehend, grasp, realise, appreciate"),
    ("understanding", "knowledge, grasp, sympathetic"),
    ("unfair", "unjust, biased, partial"),
    ("unfortunately", "sadly, regrettably, unluckily"),
    ("unhappy", "sad, miserable, gloomy"),
    ("unique", "sole, distinctive, exclusive, singular"),
    ("unite", "join, combine, unify"),
    ("unless", "r: except if, if not, but for"),
    ("unnecessary", "needless, pointless, uncalled-for"),
    ("until", "r: till, up to, before, pending"),
    ("unusual", "rare, uncommon, strange, exceptional"),
    ("update", "bring up to date, renew, revise"),
    ("upon", "r: on, onto, at, following"),
    ("upset", "distressed, unhappy, disturb"),
    ("urgent", "pressing, critical, immediate"),
    ("use", "employ, utilise, apply, purpose"),
    ("useful", "helpful, beneficial, practical, valuable"),
    ("usual", "normal, customary, typical, habitual"),
    ("usually", "generally, normally, typically, as a rule"),
    ("utilise", "use, employ, make use of"),
    ("vacant", "empty, free, unoccupied"),
    ("vacation", "holiday, break, time off, leave"),
    ("vague", "unclear, hazy, indefinite"),
    ("valley", "n: vale, dale, gorge"),
    ("valuable", "precious, useful, costly"),
    ("value", "worth, importance, price, esteem"),
    ("various", "diverse, assorted, several, different"),
    ("vary", "change, differ, alter"),
    ("verify", "check, confirm, prove"),
    ("version", "edition, account, form"),
    ("very", "extremely, greatly, highly, truly"),
    ("victory", "win, triumph, success"),
    ("view", "opinion, sight, perspective, consider"),
    ("village", "hamlet, settlement, small town, community"),
    ("visible", "noticeable, clear, in view"),
    ("visit", "call on, tour, stay, inspection"),
    ("visitor", "guest, caller, tourist"),
    ("vital", "essential, crucial, necessary, key"),
    ("voice", "speech, express, opinion, sound"),
    ("wait", "await, delay, pause, linger"),
    ("walk", "v: stroll, stride, march, go on foot"),
    ("want", "desire, wish, need, lack"),
    ("war", "conflict, fighting, battle, warfare"),
    ("warm", "heated, cosy, friendly, mild"),
    ("warn", "alert, caution, advise, notify"),
    ("watch", "observe, view, monitor, guard"),
    ("way", "method, manner, route, means"),
    ("weak", "feeble, frail, faint, vulnerable"),
    ("weakness", "flaw, frailty, failing"),
    ("wealthy", "rich, affluent, well-off, prosperous"),
    ("weapon", "arm, firearm, armament"),
    ("wear", "dress in, erode, attire, bear"),
    ("week", "seven days, working week"),
    ("weird", "strange, odd, peculiar"),
    ("welcome", "greet, receive, invited, pleasant"),
    ("well", "properly, healthy, thoroughly, source"),
    ("whisper", "murmur, mutter, speak softly, breathe"),
    ("whole", "entire, complete, total, intact"),
    ("wide", "broad, extensive, vast, spacious"),
    ("wife", "spouse, partner, better half"),
    ("win", "triumph, gain, earn, victory"),
    ("window", "windowpane, pane, opening"),
    ("winter", "wintertime, winter season"),
    ("wise", "sensible, prudent, clever"),
    ("wish", "desire, hope, want, aspiration"),
    ("within", "inside, in, during, under"),
    ("without", "r: lacking, minus, beyond, outside"),
    ("wonder", "marvel, curiosity, ponder, awe"),
    ("wonderful", "marvellous, great, superb, excellent"),
    ("work", "labour, function, job, operate"),
    ("worker", "employee, labourer, member of staff"),
    ("worried", "anxious, concerned, uneasy"),
    ("worry", "anxiety, concern, fret, trouble"),
    ("worth", "value, merit, deserving, price"),
    ("write", "compose, record, draft, author"),
    ("writer", "author, novelist, journalist, poet"),
    ("wrong", "incorrect, mistaken, unjust, fault"),
    ("year", "twelve months, calendar year"),
    ("yesterday", "the day before, the previous day"),
    ("yet", "still, however, nevertheless, so far"),
    ("young", "youthful, juvenile, new, immature"),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entries_are_alphabetical_and_unique() {
        let mut prev = "";
        for (word, list) in ENTRIES {
            assert!(*word > prev, "{word} out of order after {prev}");
            assert!(!list.trim().is_empty(), "{word} has no synonyms");
            prev = word;
        }
    }

    #[test]
    fn each_part_of_the_file_opens() {
        let d = Data::get().unwrap();
        let mut words = 0;
        let mut before = String::new();
        let groups: Vec<usize> = d.groups.iter().map(|&(at, len)| d.part(at, len).unwrap().lines().count()).collect();
        let last = (groups.len() - 1) * d.in_part + groups[groups.len() - 1];
        assert!(groups[..groups.len() - 1].iter().all(|n| *n == d.in_part));
        for &(first, at, len) in &d.words {
            let text = d.part(at, len).unwrap();
            assert!(text.starts_with(first));
            for l in text.lines() {
                let (w, n) = l.split_once('\t').unwrap();
                assert!(w > before.as_str(), "{w} after {before}");
                assert!(n.split(' ').all(|n| n.parse::<usize>().unwrap() < last), "{l}");
                before = w.to_string();
                words += 1;
            }
        }
        assert!(words > 60_000);
    }
}
