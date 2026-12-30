//! What an English word can be (noun, verb, adjective, adverb) and its forms: "went" is the past of "go", "children" are
//! more than one "child". The grammar check and the thesaurus use it.
//!
//! The list of words (`words/classes.txt`) comes from Open English WordNet; its licence is in
//! `words/LICENSE.txt`.

use std::collections::HashMap;
use std::sync::OnceLock;

/// A word that people use as a noun, a verb, an adjective or an adverb.
pub const NOUN: u16 = 1;
pub const VERB: u16 = 2;
pub const ADJ: u16 = 4;
pub const ADV: u16 = 8;
/// The same four, for a use that is seldom ("go" as a noun).
pub const SELDOM: u16 = 4;

/// Forms of a verb.
pub const BASE: u16 = 1;
pub const THIRD: u16 = 2;
pub const PAST: u16 = 4;
pub const PARTICIPLE: u16 = 8;
pub const GERUND: u16 = 16;

static CLASSES: &str = include_str!("words/classes.txt");

fn table() -> &'static HashMap<&'static str, u16> {
    static T: OnceLock<HashMap<&'static str, u16>> = OnceLock::new();
    T.get_or_init(|| {
        CLASSES
            .lines()
            .filter_map(|l| l.split_once(' '))
            .map(|(w, k)| {
                let bit = |c: char| match c {
                    'n' => NOUN,
                    'v' => VERB,
                    'a' => ADJ,
                    'r' => ADV,
                    'N' => NOUN << SELDOM,
                    'V' => VERB << SELDOM,
                    'A' => ADJ << SELDOM,
                    _ => ADV << SELDOM,
                };
                (w, k.chars().map(bit).fold(0, |a, b| a | b))
            })
            .collect()
    })
}

/// What `word` (small letters, form of the dictionary) can be. 0 for an unknown word.
pub fn classes(word: &str) -> u16 {
    table().get(word).copied().unwrap_or(0)
}

/// Base, past and participle of the verbs with forms of their own. `/` separates two forms that are both right.
const IRREGULAR: &str = "arise arose arisen,awake awoke awoken,bear bore borne,beat beat beaten,become became become,begin began begun,\
bend bent bent,bet bet bet,bid bid bid,bind bound bound,bite bit bitten,bleed bled bled,blow blew blown,break broke broken,breed bred bred,\
bring brought brought,broadcast broadcast broadcast,build built built,burn burnt/burned burnt/burned,buy bought bought,\
cast cast cast,catch caught caught,choose chose chosen,cling clung clung,come came come,cost cost cost,creep crept crept,cut cut cut,\
deal dealt dealt,dig dug dug,do did done,draw drew drawn,dream dreamt/dreamed dreamt/dreamed,drink drank drunk,drive drove driven,\
eat ate eaten,fall fell fallen,feed fed fed,feel felt felt,fight fought fought,find found found,flee fled fled,fling flung flung,\
fly flew flown,forbid forbade forbidden,forecast forecast forecast,foresee foresaw foreseen,forget forgot forgotten,forgive forgave forgiven,\
freeze froze frozen,get got got/gotten,give gave given,go went gone,grind ground ground,grow grew grown,hang hung/hanged hung/hanged,\
have had had,hear heard heard,hide hid hidden,hit hit hit,hold held held,hurt hurt hurt,keep kept kept,kneel knelt knelt,know knew known,\
lay laid laid,lead led led,lean leant/leaned leant/leaned,leap leapt/leaped leapt/leaped,learn learnt/learned learnt/learned,leave left left,\
lend lent lent,let let let,lie lay lain,light lit/lighted lit/lighted,lose lost lost,make made made,mean meant meant,meet met met,\
mislead misled misled,mistake mistook mistaken,misunderstand misunderstood misunderstood,outgrow outgrew outgrown,overcome overcame overcome,\
overhear overheard overheard,oversee oversaw overseen,oversleep overslept overslept,overtake overtook overtaken,overthrow overthrew overthrown,\
pay paid paid,prove proved proven/proved,put put put,quit quit quit,read read read,rebuild rebuilt rebuilt,redo redid redone,\
repay repaid repaid,resell resold resold,rethink rethought rethought,rewrite rewrote rewritten,rid rid rid,ride rode ridden,ring rang rung,\
rise rose risen,run ran run,say said said,see saw seen,seek sought sought,sell sold sold,send sent sent,set set set,sew sewed sewn,\
shake shook shaken,shed shed shed,shine shone shone,shoot shot shot,show showed shown/showed,shrink shrank shrunk,shut shut shut,\
sing sang sung,sink sank sunk,sit sat sat,sleep slept slept,slide slid slid,smell smelt/smelled smelt/smelled,sow sowed sown,\
speak spoke spoken,speed sped sped,spell spelt/spelled spelt/spelled,spend spent spent,spill spilt/spilled spilt/spilled,spin spun spun,\
split split split,spoil spoilt/spoiled spoilt/spoiled,spread spread spread,spring sprang sprung,stand stood stood,steal stole stolen,\
stick stuck stuck,sting stung stung,strike struck struck,strive strove striven,swear swore sworn,sweep swept swept,swell swelled swollen,\
swim swam swum,swing swung swung,take took taken,teach taught taught,tear tore torn,tell told told,think thought thought,\
throw threw thrown,thrust thrust thrust,tread trod trodden,undergo underwent undergone,understand understood understood,\
undertake undertook undertaken,undo undid undone,uphold upheld upheld,upset upset upset,wake woke woken,wear wore worn,weave wove woven,\
weep wept wept,wet wet wet,wed wed wed,fit fit/fitted fit/fitted,knit knit/knitted knit/knitted,spit spat spat,burst burst burst,win won won,wind wound wound,withdraw withdrew withdrawn,withhold withheld withheld,withstand withstood withstood,write wrote written";

fn irregular() -> &'static [(&'static str, &'static str, &'static str)] {
    static T: OnceLock<Vec<(&'static str, &'static str, &'static str)>> = OnceLock::new();
    T.get_or_init(|| {
        IRREGULAR
            .split(',')
            .filter_map(|l| {
                let mut p = l.trim().split(' ');
                Some((p.next()?, p.next()?, p.next()?))
            })
            .collect()
    })
}

/// For each form with letters of its own: the verb and what the form can be.
fn irregular_forms() -> &'static HashMap<&'static str, Vec<(&'static str, u16)>> {
    static T: OnceLock<HashMap<&'static str, Vec<(&'static str, u16)>>> = OnceLock::new();
    T.get_or_init(|| {
        let mut m: HashMap<&'static str, Vec<(&'static str, u16)>> = HashMap::new();
        for &(base, past, part) in irregular() {
            for (list, bit) in [(base, BASE), (past, PAST), (part, PARTICIPLE)] {
                for form in list.split('/') {
                    let v = m.entry(form).or_default();
                    match v.iter_mut().find(|x| x.0 == base) {
                        Some(x) => x.1 |= bit,
                        None => v.push((base, bit)),
                    }
                }
            }
        }
        m
    })
}

/// Plurals with letters of their own.
const PLURALS: &[(&str, &str)] = &[
    ("man", "men"), ("woman", "women"), ("child", "children"), ("person", "people"), ("foot", "feet"), ("tooth", "teeth"),
    ("goose", "geese"), ("mouse", "mice"), ("ox", "oxen"), ("wife", "wives"), ("life", "lives"), ("knife", "knives"),
    ("half", "halves"), ("shelf", "shelves"), ("bookshelf", "bookshelves"), ("thief", "thieves"), ("loaf", "loaves"), ("leaf", "leaves"),
    ("wolf", "wolves"), ("calf", "calves"), ("scarf", "scarves"), ("self", "selves"), ("criterion", "criteria"), ("phenomenon", "phenomena"),
    ("analysis", "analyses"), ("basis", "bases"), ("crisis", "crises"), ("thesis", "theses"), ("hypothesis", "hypotheses"),
    ("diagnosis", "diagnoses"), ("emphasis", "emphases"), ("axis", "axes"), ("appendix", "appendices"), ("index", "indexes"), ("medium", "media"),
    ("potato", "potatoes"), ("tomato", "tomatoes"), ("hero", "heroes"), ("echo", "echoes"), ("veto", "vetoes"), ("cargo", "cargoes"),
    ("sheep", "sheep"), ("deer", "deer"), ("fish", "fish"), ("series", "series"), ("species", "species"), ("aircraft", "aircraft"),
    ("means", "means"), ("headquarters", "headquarters"), ("passerby", "passersby"), ("quiz", "quizzes"), ("policeman", "policemen"),
    ("gentleman", "gentlemen"), ("businessman", "businessmen"), ("salesman", "salesmen"), ("chairman", "chairmen"), ("workman", "workmen"),
    ("fisherman", "fishermen"), ("grandchild", "grandchildren"), ("housewife", "housewives"),
];

/// Verbs of two syllables or more that double the last letter: "referred", "travelled".
const DOUBLED: &[&str] = &[
    "begin", "prefer", "refer", "occur", "admit", "commit", "permit", "submit", "omit", "forget", "regret", "control", "patrol", "compel",
    "expel", "propel", "rebel", "equip", "transfer", "defer", "infer", "confer", "deter", "incur", "recur", "concur", "acquit", "allot",
    "upset", "forbid", "emit", "transmit", "remit", "travel", "cancel", "label", "model", "level", "fuel", "signal", "total", "quarrel",
    "marvel", "counsel", "worship", "program", "kidnap", "handicap", "format", "dial", "equal", "excel", "dispel", "repel", "impel", "abhor",
    "channel", "tunnel", "initial", "rival", "outwit", "reset", "rerun", "unplug", "enrol", "fulfil", "instil", "distil", "annul", "propel",
];

/// Adjectives of two syllables that take "-er" and "-est" and do not end in "y".
const ER_WORDS: &[&str] = &["simple", "gentle", "narrow", "clever", "quiet", "humble", "noble", "able", "shallow", "ample", "subtle", "little"];

fn vowel(c: u8) -> bool {
    matches!(c, b'a' | b'e' | b'i' | b'o' | b'u')
}

fn syllables(w: &str) -> usize {
    let mut n = 0;
    let mut before = false;
    for c in w.bytes() {
        let v = vowel(c) || c == b'y';
        if v && !before {
            n += 1;
        }
        before = v;
    }
    if n > 1 && w.ends_with('e') && !w.ends_with("le") {
        n -= 1;
    }
    n.max(1)
}

/// Whether the last letter doubles before "-ed", "-ing", "-er": "stop", "stopped".
fn doubles(w: &str) -> bool {
    let b = w.as_bytes();
    let n = b.len();
    if n < 3 || vowel(b[n - 1]) || matches!(b[n - 1], b'w' | b'x' | b'y' | b'h') || !vowel(b[n - 2]) {
        return false;
    }
    if vowel(b[n - 3]) && !(b[n - 3] == b'u' && n > 3 && b[n - 4] == b'q') {
        return false;
    }
    syllables(w) == 1 || DOUBLED.contains(&w)
}

fn with_s(w: &str) -> String {
    let b = w.as_bytes();
    let n = b.len();
    if w.ends_with('s') || w.ends_with('x') || w.ends_with('z') || w.ends_with("ch") || w.ends_with("sh") {
        return if w.ends_with("quiz") { format!("{w}zes") } else { format!("{w}es") };
    }
    if n > 1 && b[n - 1] == b'y' && !vowel(b[n - 2]) {
        return format!("{}ies", &w[..n - 1]);
    }
    format!("{w}s")
}

fn with_ed(w: &str) -> String {
    let b = w.as_bytes();
    let n = b.len();
    if n == 0 {
        String::new()
    } else if w.ends_with('e') {
        format!("{w}d")
    } else if n > 1 && b[n - 1] == b'y' && !vowel(b[n - 2]) {
        format!("{}ied", &w[..n - 1])
    } else if w.ends_with("ic") {
        format!("{w}ked")
    } else if doubles(w) {
        format!("{w}{}ed", b[n - 1] as char)
    } else {
        format!("{w}ed")
    }
}

/// "outwear" has the forms of "wear" and "retell" those of "tell". The part before the known verb, and that verb.
fn compound(base: &str) -> Option<(&str, &'static (&'static str, &'static str, &'static str))> {
    ["out", "over", "under", "re", "un", "fore", "mis"]
        .iter()
        .filter_map(|p| base.strip_prefix(p).map(|rest| (&base[..p.len()], rest)))
        .find_map(|(p, rest)| irregular().iter().find(|x| x.0 == rest && rest.len() > 2).map(|x| (p, x)))
}

/// "goes", "studies", "has".
pub fn third(base: &str) -> String {
    match base {
        "be" => "is".into(),
        "have" => "has".into(),
        "do" | "go" | "undergo" | "undo" | "redo" | "forgo" | "echo" | "veto" => format!("{base}es"),
        _ => with_s(base),
    }
}

/// "went", "studied".
pub fn past(base: &str) -> String {
    if base == "be" {
        return "was".into();
    }
    match irregular().iter().find(|x| x.0 == base) {
        Some(x) => x.1.split('/').next().unwrap_or(x.1).into(),
        None => match compound(base) {
            Some((p, x)) => format!("{p}{}", x.1.split('/').next().unwrap_or(x.1)),
            None => with_ed(base),
        },
    }
}

/// "gone", "studied".
pub fn participle(base: &str) -> String {
    if base == "be" {
        return "been".into();
    }
    match irregular().iter().find(|x| x.0 == base) {
        Some(x) => x.2.split('/').next().unwrap_or(x.2).into(),
        None => match compound(base) {
            Some((p, x)) => format!("{p}{}", x.2.split('/').next().unwrap_or(x.2)),
            None => with_ed(base),
        },
    }
}

/// "going", "studying".
pub fn gerund(base: &str) -> String {
    let n = base.len();
    match base {
        "be" => return "being".into(),
        "die" | "lie" | "tie" | "untie" | "belie" => return format!("{}ying", &base[..n - 2]),
        "singe" | "dye" => return format!("{base}ing"),
        _ => {}
    }
    if base.ends_with('e') && !base.ends_with("ee") && !base.ends_with("oe") && !base.ends_with("ye") && n > 2 {
        format!("{}ing", &base[..n - 1])
    } else if base.ends_with("ic") {
        format!("{base}king")
    } else if doubles(base) {
        format!("{base}{}ing", &base[n - 1..])
    } else {
        format!("{base}ing")
    }
}

/// "boxes", "children".
pub fn plural(noun: &str) -> String {
    if let Some(x) = PLURALS.iter().find(|x| x.0 == noun) {
        return x.1.into();
    }
    with_s(noun)
}

/// Whether "-er" and "-est" are right, and not "more" and "most".
pub fn takes_er(adj: &str) -> bool {
    matches!(adj, "good" | "bad" | "far")
        || adj.is_ascii()
            && !adj.contains([' ', '-'])
            && (syllables(adj) == 1 && !adj.ends_with("ed") && !matches!(adj, "real" | "right" | "wrong" | "just" | "like" | "worth" | "fun")
                || syllables(adj) == 2 && adj.ends_with('y') && !adj.ends_with("ly")
                || matches!(adj, "early" | "lonely" | "friendly" | "lovely" | "costly" | "lively" | "unhappy")
                || ER_WORDS.contains(&adj))
}

/// "bigger" (`est` false) or "biggest". "more useful" for a long word.
pub fn compared(adj: &str, est: bool) -> String {
    match (adj, est) {
        ("good" | "well", false) => return "better".into(),
        ("good" | "well", true) => return "best".into(),
        ("bad", false) => return "worse".into(),
        ("bad", true) => return "worst".into(),
        ("far", false) => return "farther".into(),
        ("far", true) => return "farthest".into(),
        ("little", false) => return "less".into(),
        ("little", true) => return "least".into(),
        _ => {}
    }
    if !takes_er(adj) {
        return format!("{} {adj}", if est { "most" } else { "more" });
    }
    let ed = with_ed(adj);
    let stem = &ed[..ed.len().saturating_sub(1)];
    format!("{stem}{}", if est { "st" } else { "r" })
}

/// The words without an ending such as "ed" that `w` can come from.
fn stems(w: &str, ending: &str) -> Vec<String> {
    let Some(s) = w.strip_suffix(ending) else { return Vec::new() };
    let mut v = Vec::new();
    if s.len() < 2 || !s.is_ascii() {
        return v;
    }
    v.push(s.to_string());
    v.push(format!("{s}e"));
    let b = s.as_bytes();
    let n = b.len();
    if n > 2 && b[n - 1] == b[n - 2] {
        v.push(s[..n - 1].to_string());
    }
    if let Some(p) = s.strip_suffix('i') {
        v.push(format!("{p}y"));
    }
    if ending == "ing" && s.ends_with('y') {
        v.push(format!("{}ie", &s[..n - 1]));
    }
    if s.ends_with("ick") {
        v.push(s[..n - 1].to_string());
    }
    v
}

/// The verbs that `w` is a form of, with the forms that it can be. `w` is in small letters.
pub fn verb_forms(w: &str) -> Vec<(String, u16)> {
    let mut out: Vec<(String, u16)> = Vec::new();
    match w {
        "be" => return vec![("be".into(), BASE)],
        "is" => return vec![("be".into(), THIRD)],
        "are" | "am" => return Vec::new(),
        "was" | "were" => return vec![("be".into(), PAST)],
        "been" => return vec![("be".into(), PARTICIPLE)],
        "being" => return vec![("be".into(), GERUND)],
        "has" => return vec![("have".into(), THIRD)],
        "having" => return vec![("have".into(), GERUND)],
        _ => {}
    }
    if let Some(l) = irregular_forms().get(w) {
        out.extend(l.iter().map(|(b, f)| (b.to_string(), *f)));
    }
    let is_verb = |b: &str| classes(b) & (VERB | VERB << SELDOM) != 0;
    if out.is_empty() {
        for p in ["out", "over", "under", "re", "un", "fore", "mis"] {
            for (b, f) in w.strip_prefix(p).and_then(|r| irregular_forms().get(r)).into_iter().flatten() {
                let whole = format!("{p}{b}");
                if compound(&whole).is_some() {
                    out.push((whole, *f));
                }
            }
        }
    }
    let own = |b: &str| irregular().iter().any(|x| x.0 == b);
    let mut add = |b: String, f: u16| match out.iter_mut().find(|x| x.0 == b) {
        Some(x) => x.1 |= f,
        None => out.push((b, f)),
    };
    if is_verb(w) {
        add(w.to_string(), BASE);
    }
    for b in stems(w, "ed") {
        // Both spellings are right: "travelled" and "traveled".
        if is_verb(&b) && !own(&b) && (with_ed(&b) == w || format!("{b}ed") == w && DOUBLED.contains(&b.as_str())) {
            add(b, PAST | PARTICIPLE);
        }
    }
    for b in stems(w, "ing") {
        if is_verb(&b) && (gerund(&b) == w || format!("{b}ing") == w && DOUBLED.contains(&b.as_str())) {
            add(b, GERUND);
        }
    }
    if w.ends_with('s') && w.len() > 2 && w.is_ascii() {
        for b in [w[..w.len() - 1].to_string(), w.strip_suffix("es").unwrap_or("").to_string(), w.strip_suffix("ies").map(|s| format!("{s}y")).unwrap_or_default()] {
            if !b.is_empty() && is_verb(&b) && third(&b) == w {
                add(b, THIRD);
            }
        }
    }
    out
}

/// The noun that `w` is the plural of. A word such as "sheep" is its own plural.
pub fn singular(w: &str) -> Option<String> {
    if let Some(x) = PLURALS.iter().find(|x| x.1 == w) {
        return Some(x.0.into());
    }
    if !w.ends_with('s') || w.len() < 3 || !w.is_ascii() || w.ends_with("ss") {
        return None;
    }
    let is_noun = |b: &str| classes(b) & NOUN != 0;
    [w[..w.len() - 1].to_string(), w.strip_suffix("es").unwrap_or("").to_string(), w.strip_suffix("ies").map(|s| format!("{s}y")).unwrap_or_default()]
        .into_iter()
        .find(|b| b.len() > 1 && is_noun(b) && plural(b) == w)
}

/// The adjective or adverb that `w` compares, and whether it is the highest step: "biggest" is ("big", true).
pub fn compares(w: &str) -> Option<(String, bool)> {
    match w {
        "better" => return Some(("good".into(), false)),
        "best" => return Some(("good".into(), true)),
        "worse" => return Some(("bad".into(), false)),
        "worst" => return Some(("bad".into(), true)),
        // Words that only look like one: "number" is not from "numb".
        "after" | "number" | "corner" | "master" | "tender" | "matter" | "letter" | "poster" | "former" | "layer" | "over" | "upper" | "drawer"
        | "mister" | "sweater" => return None,
        _ => {}
    }
    for (ending, est) in [("er", false), ("est", true)] {
        for b in stems(w, ending) {
            if classes(&b) & (ADJ | ADV) != 0 && takes_er(&b) && compared(&b, est) == w {
                return Some((b, est));
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forms_of_verbs() {
        for (b, t, p, q, g) in [
            ("go", "goes", "went", "gone", "going"),
            ("study", "studies", "studied", "studied", "studying"),
            ("stop", "stops", "stopped", "stopped", "stopping"),
            ("play", "plays", "played", "played", "playing"),
            ("make", "makes", "made", "made", "making"),
            ("refer", "refers", "referred", "referred", "referring"),
            ("open", "opens", "opened", "opened", "opening"),
            ("travel", "travels", "travelled", "travelled", "travelling"),
            ("see", "sees", "saw", "seen", "seeing"),
            ("die", "dies", "died", "died", "dying"),
            ("watch", "watches", "watched", "watched", "watching"),
            ("panic", "panics", "panicked", "panicked", "panicking"),
            ("fix", "fixes", "fixed", "fixed", "fixing"),
            ("wait", "waits", "waited", "waited", "waiting"),
            ("quit", "quits", "quit", "quit", "quitting"),
            ("age", "ages", "aged", "aged", "aging"),
            ("await", "awaits", "awaited", "awaited", "awaiting"),
            ("relate", "relates", "related", "related", "relating"),
        ] {
            assert_eq!((third(b), past(b), participle(b), gerund(b)), (t.into(), p.into(), q.into(), g.into()));
            for (form, bit) in [(t, THIRD), (p, PAST), (q, PARTICIPLE), (g, GERUND)] {
                assert!(verb_forms(form).iter().any(|x| x.0 == b && x.1 & bit != 0), "{form}: {:?}", verb_forms(form));
            }
        }
        assert!(verb_forms("traveled").iter().any(|x| x.0 == "travel"));
        assert!(verb_forms("table").iter().all(|x| x.1 == BASE));
        assert!(verb_forms("bed").iter().all(|x| x.1 & PAST == 0), "{:?}", verb_forms("bed"));
        assert!(verb_forms("goed").is_empty());
        assert_eq!((past("outwear").as_str(), participle("overeat").as_str()), ("outwore", "overeaten"));
    }

    #[test]
    fn more_than_one() {
        for (one, many) in [("box", "boxes"), ("city", "cities"), ("day", "days"), ("child", "children"), ("wife", "wives"), ("friend", "friends"), ("class", "classes")] {
            assert_eq!(plural(one), many);
            assert_eq!(singular(many).as_deref(), Some(one));
        }
        for w in ["is", "this", "class", "glass", "was", "always", "friend"] {
            assert_eq!(singular(w), None, "{w}");
        }
    }

    #[test]
    fn steps() {
        for (a, er, est) in [("big", "bigger", "biggest"), ("happy", "happier", "happiest"), ("nice", "nicer", "nicest"), ("good", "better", "best"), ("tall", "taller", "tallest"), ("simple", "simpler", "simplest")] {
            assert_eq!((compared(a, false), compared(a, true)), (er.into(), est.into()));
            assert_eq!(compares(er), Some((a.into(), false)));
            assert_eq!(compares(est), Some((a.into(), true)));
        }
        assert_eq!(compared("useful", false), "more useful");
        for w in ["paper", "water", "teacher", "forest", "test", "user", "after", "number"] {
            assert_eq!(compares(w), None, "{w}");
        }
    }

    #[test]
    fn the_list_is_in_order_and_has_the_small_words() {
        assert!(table().len() > 15_000);
        assert_eq!(classes("manager"), NOUN);
        assert_ne!(classes("work") & NOUN, 0);
        assert_ne!(classes("work") & VERB, 0);
        assert_eq!(classes("go") & NOUN, 0);
        assert_eq!(classes("xqzt"), 0);
    }
}
