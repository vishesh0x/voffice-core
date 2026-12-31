//! What a person expects from the thesaurus. Written before the code (30 December 2026).
use documents_core::docs::thesaurus::{knows, lookup, replace, synonyms, word_at, Kind};
use std::time::{Duration, Instant};

fn has(word: &str, wanted: &[&str]) {
    let all: Vec<String> = lookup(word).into_iter().flat_map(|s| s.words).collect();
    for w in wanted {
        assert!(all.iter().any(|x| x == w), "{word:?} gives no {w:?}: {all:?}");
    }
}
fn has_not(word: &str, unwanted: &[&str]) {
    let all: Vec<String> = lookup(word).into_iter().flat_map(|s| s.words).collect();
    for w in unwanted {
        assert!(!all.iter().any(|x| x.eq_ignore_ascii_case(w)), "{word:?} gives {w:?}: {all:?}");
    }
}

#[test]
fn words_that_people_look_up_have_an_entry() {
    let common = "happy sad big small good bad important help show use make get give think say tell ask want need work job problem idea \
        change start stop begin end finish improve increase reduce grow buy sell pay money price cost cheap expensive fast slow quick \
        easy hard difficult simple new old young beautiful ugly nice great strong weak clean dirty hot cold angry afraid tired busy \
        rich poor smart stupid funny serious strange common rare true false right wrong possible necessary useful different similar \
        same many few often always sometimes never also however because but very really quickly carefully manager employee customer \
        company office meeting report letter document agreement contract decision result reason purpose goal plan project task \
        teacher student school exam book study learn teach explain describe discuss answer question friend family child house home \
        car road city country world food water house travel journey visit arrive leave return send receive collect create build \
        destroy break repair fix check test find search look see watch hear listen speak talk write read understand know remember \
        forget believe hope wish love hate like enjoy choose decide agree refuse accept allow prevent protect support attack \
        try fail succeed win lose achieve provide offer request require suggest recommend apologise thank beautiful";
    let missing: Vec<&str> = common.split_whitespace().filter(|w| lookup(w).is_empty()).collect();
    // "because", "but" and a few more small words have no word with the same meaning in every place.
    assert!(missing.len() <= 6, "no entry for {} words: {missing:?}", missing.len());
}

#[test]
fn the_results_are_useful() {
    has("happy", &["glad"]);
    has("important", &["crucial", "significant"]);
    has("big", &["large", "huge"]);
    has("job", &["occupation", "task"]);
    has("buy", &["purchase"]);
    has("begin", &["start", "commence"]);
    has("manager", &["director"]);
    has("journey", &["trip"]);
    has("quickly", &["rapidly"]);
    has("laptop", &["laptop computer"]);
    has("adjourn", &["recess"]);
}

#[test]
fn a_word_never_gives_itself() {
    for w in ["happy", "Happy", "jobs", "running", "organise", "organize", "colour", "color", "fast", "said", "big"] {
        for s in lookup(w) {
            assert!(!s.words.iter().any(|x| x.eq_ignore_ascii_case(w)), "{w}: {s:?}");
            let mut one = s.words.clone();
            one.sort();
            one.dedup();
            assert_eq!(one.len(), s.words.len(), "{w} has a word two times: {s:?}");
            assert!(!s.words.is_empty());
        }
    }
    // The other spelling of the same word is no synonym.
    has_not("organise", &["organize"]);
    has_not("organize", &["organise"]);
    has_not("colour", &["color"]);
}

#[test]
fn a_word_with_an_ending_gives_words_with_the_same_ending() {
    has("jobs", &["tasks", "occupations"]);
    has("companies", &["firms"]);
    has("bought", &["purchased"]);
    has("buying", &["purchasing"]);
    has("buys", &["purchases"]);
    has("started", &["began", "commenced"]);
    has("stopped", &["halted"]);
    has("children", &["kids"]);
    has("bigger", &["larger"]);
    has("biggest", &["largest"]);
    has("happier", &["gladder"]);
    has("said", &["stated"]);
    has("carried on", &["continued"]);
    has("tried", &["attempted"]);
    has("studies", &["examines"]);
    // Not the form of the dictionary.
    has_not("bought", &["purchase"]);
    has_not("jobs", &["task"]);
    has_not("started", &["begin", "beginned", "beginning"]);
}

#[test]
fn capital_letters_stay() {
    has("Happy", &["Glad"]);
    has("HAPPY", &["GLAD"]);
    has("Bought", &["Purchased"]);
    has("JOBS", &["TASKS"]);
    has("I", &[]);
    for s in lookup("Happy") {
        assert!(s.words.iter().all(|w| w.starts_with(|c: char| c.is_uppercase())), "{s:?}");
    }
}

#[test]
fn a_word_with_several_meanings_shows_each_with_its_kind_and_its_meaning() {
    let bank = lookup("bank");
    assert!(bank.len() >= 2, "{bank:?}");
    let light = lookup("light");
    let kinds: std::collections::HashSet<_> = light.iter().map(|s| s.kind).collect();
    assert!(kinds.contains(&Kind::Adjective) && kinds.contains(&Kind::Noun) && kinds.contains(&Kind::Verb), "{light:?}");
    // The meaning that people use most is first, and there are not too many to read.
    assert_eq!(lookup("job")[0].kind, Kind::Noun);
    for w in ["light", "run", "set", "take", "good", "break"] {
        let l = lookup(w);
        assert!(l.len() <= 12, "{w} has {} groups", l.len());
        assert!(l.iter().filter(|s| !s.meaning.is_empty()).count() + 1 >= l.len(), "{w}: {l:?}");
        assert!(l.iter().all(|s| s.words.len() <= 12), "{w}: {l:?}");
    }
}

#[test]
fn a_word_with_no_entry_gives_nothing() {
    for w in ["", " ", "xqzt", "floccinaucinihilipilificationx", "नमस्ते", "123", "😀", "...", "\u{0}", "Raghuvanshi"] {
        assert!(lookup(w).is_empty(), "{w:?}: {:?}", lookup(w));
        assert!(synonyms(w).is_empty());
        assert!(!knows(w));
    }
    assert!(knows(" happy "));
    assert!(knows("jobs"));
}

#[test]
fn signs_around_a_word_do_no_harm() {
    has("happy,", &["glad"]);
    has("“happy”", &["glad"]);
    has("(happy)", &["glad"]);
    has("company's", &["firm's"]);
    has("company’s", &["firm’s"]);
}

#[test]
fn no_insult_and_no_obscene_word() {
    // Words with a second, bad meaning. The groups with that meaning must not be there.
    for w in ["woman", "man", "person", "girl", "foreigner", "fool", "sex", "waste", "dog", "cat", "bottom", "behind", "black", "white", "gay"] {
        for s in lookup(w) {
            let m = s.meaning.to_lowercase();
            assert!(!["offensive term", "slur", "disparag", "obscene", "vulgar"].iter().any(|b| m.contains(b)), "{w}: {s:?}");
        }
    }
}

// --- the word at the caret, and the change in the text -----------------------------------------------------------

fn at(text: &str, start: u32, end: u32) -> String {
    let u: Vec<u16> = text.encode_utf16().collect();
    let (a, b) = word_at(text, start, end);
    String::from_utf16(&u[a as usize..b as usize]).unwrap()
}

#[test]
fn the_word_at_the_caret() {
    let t = "The happy company's well-known man can't carry on.";
    assert_eq!(at(t, 4, 4), "happy", "before its first letter");
    assert_eq!(at(t, 6, 6), "happy", "in it");
    assert_eq!(at(t, 9, 9), "happy", "after its last letter");
    assert_eq!(at(t, 12, 12), "company's");
    assert_eq!(at(t, 22, 22), "well-known");
    assert_eq!(at(t, 37, 37), "can't");
    assert_eq!(at(t, 41, 49), "carry on", "a selection stays, so a person can look up two words");
    assert_eq!(at(t, 3, 10), "happy", "a selection loses the spaces at its ends");
    assert_eq!(at(t, 50, 50), "on", "after the last sign");
    assert_eq!(at("", 0, 0), "");
    assert_eq!(at("  ", 1, 1), "");
    assert_eq!(at("one", 90, 95), "one", "a place after the end");
    assert_eq!(at("😀 happy", 4, 4), "happy");
    assert_eq!(at("मुझे खुशी है", 6, 6), "खुशी");
}

/// The text after a change of `old` (its first place) to `new`.
fn after(text: &str, old: &str, new: &str) -> String {
    let byte = text.find(old).unwrap();
    let a = text[..byte].encode_utf16().count() as u32;
    let c = replace(text, a, a + old.encode_utf16().count() as u32, new);
    let u: Vec<u16> = text.encode_utf16().collect();
    let part = |r: std::ops::Range<usize>| String::from_utf16(&u[r]).unwrap();
    format!("{}{}{}", part(0..c.start as usize), c.text, part(c.end as usize..u.len()))
}

#[test]
fn the_chosen_word_takes_the_place_of_the_right_word() {
    assert_eq!(after("I am happy, very happy.", "happy", "glad"), "I am glad, very happy.");
    assert_eq!(after("😀 A big plan.", "big", "large"), "😀 A large plan.");
    assert_eq!(after("happy", "happy", "glad"), "glad");
}

#[test]
fn a_and_an_follow_the_new_word() {
    assert_eq!(after("It was a big mistake.", "big", "enormous"), "It was an enormous mistake.");
    assert_eq!(after("It is an important day.", "important", "crucial"), "It is a crucial day.");
    assert_eq!(after("A big mistake.", "big", "enormous"), "An enormous mistake.");
    assert_eq!(after("An important day.", "important", "crucial"), "A crucial day.");
    assert_eq!(after("It is an old car.", "old", "ancient"), "It is an ancient car.");
    assert_eq!(after("Plan A big.", "big", "enormous"), "Plan A enormous.", "the name A is no article");
    assert_eq!(after("We saw the big car.", "big", "enormous"), "We saw the enormous car.");
    assert_eq!(after("a\nbig", "big", "enormous"), "a\nenormous");
}

#[test]
fn it_is_quick_and_takes_any_text() {
    let t = Instant::now();
    for _ in 0..20 {
        for w in ["happy", "running", "set", "xqzt", "companies"] {
            lookup(w);
        }
    }
    assert!(t.elapsed() < Duration::from_secs(8), "100 searches: {:?}", t.elapsed());
    let long = "a".repeat(200_000);
    assert!(lookup(&long).is_empty());
    for s in ["'", "’s", "-", "--", "a-", "-a", "\u{301}", "İ", "ß", "ﬁ", "  a  b  "] {
        lookup(s);
        for i in 0..4 {
            for j in 0..4 {
                let (a, b) = word_at(s, i, j);
                assert!(a <= b && b as usize <= s.encode_utf16().count(), "{s:?}");
                let c = replace(s, i, j, "x");
                assert!(c.start <= c.end && c.end as usize <= s.encode_utf16().count(), "{s:?}");
            }
        }
    }
}

/// Words of everyday letters and school texts. The list of WordNet gave "walk" only "take the air", and "door" only parts of a door.
#[test]
fn everyday_words_have_a_choice_of_everyday_words() {
    has("walk", &["stroll", "march"]);
    has("walked", &["strolled", "marched", "went on foot"]);
    has("walking", &["strolling"]);
    has("money", &["cash", "funds"]);
    has("eat", &["consume", "dine"]);
    has("cried", &["wept", "sobbed"]);
    has("streets", &["roads", "avenues"]);
    has("scary", &["frightening"]);
    has("however", &["nevertheless"]);
    has("teachers", &["instructors", "tutors"]);
    let poor: Vec<_> = "walk go come eat laugh cry like put pretty scary woman job money food drink sleep read hear hold play fight jump sit stand \
        cut break cook drive fly swim throw catch pull shout whisper scream hungry slow cool loud soft short tall thick heavy light early enemy \
        question story road city town home party gift book letter quickly never usually however teacher writer explanation history theory"
        .split_whitespace()
        .filter(|w| synonyms(w).len() < 3)
        .collect();
    assert!(poor.is_empty(), "{poor:?}");
}

/// The words are of the kind that the heading says.
#[test]
fn the_first_words_have_the_correct_kind() {
    for (w, k) in [("walk", Kind::Verb), ("cry", Kind::Verb), ("cook", Kind::Verb), ("question", Kind::Noun), ("never", Kind::Adverb),
        ("light", Kind::Adjective), ("slow", Kind::Adjective), ("play", Kind::Verb), ("break", Kind::Verb), ("cut", Kind::Verb), ("drink", Kind::Verb),
        ("sleep", Kind::Verb), ("experiment", Kind::Noun), ("finance", Kind::Verb), ("reply", Kind::Verb), ("smile", Kind::Verb), ("stand", Kind::Verb),
        ("pretty", Kind::Adjective), ("drug", Kind::Noun), ("ship", Kind::Noun), ("cool", Kind::Adjective), ("book", Kind::Noun), ("land", Kind::Noun), ("early", Kind::Adjective),
        ("here", Kind::Adverb), ("citizen", Kind::Noun), ("nod", Kind::Verb), ("improvement", Kind::Noun), ("agreement", Kind::Noun), ("naturally", Kind::Adverb), ("try", Kind::Verb), ("valley", Kind::Noun)] {
        assert_eq!(lookup(w)[0].kind, k, "{w}: {:?}", lookup(w)[0]);
    }
}

/// An insult for a group of people, or a word for the toilet or the body that a person does not write in a letter, is never a suggestion.
#[test]
fn no_word_gives_an_insult() {
    let insults = ["negro", "commie", "retarded", "mentally retarded", "imbecile", "gimpy", "old maid", "redneck", "tit", "boob", "titty", "knocker",
        "crap", "piss", "ca-ca", "wench", "pantywaist", "pansy", "sissy", "cissy", "sissified", "popish", "romish", "papist", "goy", "heathen",
        "infidel", "midget", "gipsy", "gypsy", "faggot", "fagot", "shit", "half-breed", "bitch", "whore", "bastard", "cripple", "moron", "darky"];
    for w in ["black", "communist", "simple", "slow", "breast", "stool", "make", "relieve oneself", "woman", "bird", "doll", "chick", "effeminate", "timid", "coward",
        "catholic", "gentile", "pagan", "unbeliever", "lame", "disabled", "unfit", "idiotic", "small", "tiny", "itinerant", "traveler", "rooster", "bundle", "unmarried",
        "fool", "stupid", "cigarette", "cracker", "dark", "white", "spinster", "bosom", "urinate", "defecate", "wet"].iter().chain(&insults) {
        for s in lookup(w) {
            assert!(!s.words.iter().any(|x| insults.contains(&x.as_str())), "{w}: {s:?}");
        }
    }
    has_not("chick", &["skirt", "dame", "doll"]);
    assert!(!lookup("black").iter().any(|s| s.meaning.contains("skin")), "{:?}", lookup("black"));
    // "cracker" is a thing to eat, not a form of "crack".
    assert!(lookup("cracker").iter().all(|s| !s.words.iter().any(|w| w.starts_with("more "))), "{:?}", lookup("cracker"));
}
