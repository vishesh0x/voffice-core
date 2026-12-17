use documents_core::docs::grammar::{check, Issue};
use std::time::{Duration, Instant};

fn en(text: &str) -> Vec<Issue> {
    check(text, "en-US")
}

fn rule(text: &str, lang: &str, id: &str) -> Vec<Issue> {
    check(text, lang).into_iter().filter(|i| i.rule == id).collect()
}

/// Range text of an issue (offsets are UTF-16).
fn span(text: &str, i: &Issue) -> String {
    let u: Vec<u16> = text.encode_utf16().collect();
    String::from_utf16(&u[i.start as usize..i.end as usize]).unwrap()
}

/// Applies the first suggestion of every issue of `id` (non-overlapping, from the end).
fn fix(text: &str, id: &str) -> String {
    let mut u: Vec<u16> = text.encode_utf16().collect();
    let mut issues = rule(text, "en", id);
    issues.sort_by_key(|i| std::cmp::Reverse(i.start));
    for i in issues {
        let s: Vec<u16> = i.suggestions[0].encode_utf16().collect();
        u.splice(i.start as usize..i.end as usize, s);
    }
    String::from_utf16(&u).unwrap()
}

fn none(id: &str, cases: &[&str]) {
    for t in cases {
        let found = rule(t, "en", id);
        assert!(found.is_empty(), "{id} false positive in {t:?}: {found:?}");
    }
}

fn fixes(id: &str, cases: &[(&str, &str)]) {
    for (t, want) in cases {
        assert_eq!(fix(t, id), *want, "{id} on {t:?}: {:?}", rule(t, "en", id));
    }
}

// --- basics ----------------------------------------------------------------------------------------------------

#[test]
fn empty_and_clean_text() {
    assert!(check("", "en").is_empty());
    assert!(check("   ", "en").is_empty());
    assert!(en("This is a clean sentence. It has no problems at all.").is_empty());
    assert!(en("I think an hour is enough, and a university is a good place to study.").is_empty());
}

#[test]
fn issues_are_sorted_and_carry_messages() {
    let t = "i saw a apple  there.";
    let v = en(t);
    assert!(v.windows(2).all(|w| w[0].start <= w[1].start));
    for i in &v {
        assert!(!i.message.is_empty());
        assert!(i.end > i.start);
    }
}

// --- repeated_word ---------------------------------------------------------------------------------------------

#[test]
fn repeated_word() {
    let t = "Put it on the the table.";
    let v = rule(t, "en", "repeated_word");
    assert_eq!(v.len(), 1);
    assert_eq!(span(t, &v[0]), "the the");
    assert_eq!(v[0].suggestions, vec!["the"]);
    fixes("repeated_word", &[("The the cat sat.", "The cat sat."), ("I am am here.", "I am here.")]);
    none(
        "repeated_word",
        &[
            "He had had enough.",
            "I said that that was fine.",
            "What it is is a problem.",
            "Bye bye, see you.",
            "It was very very cold.",
            "The value is 1 1 here.",
            "the\nthe start of a new line",
            "the, the",
            "Knock knock.",
            "a well-well known fact",
        ],
    );
    // Language-neutral: German text with a real repeat is flagged, but "die die" is a normal relative clause.
    assert_eq!(rule("Das ist ist gut.", "de", "repeated_word").len(), 1);
    assert!(rule("Die Frau, die die Zeitung liest.", "de", "repeated_word").is_empty());
    // Hindi uses reduplication ("धीरे धीरे" = slowly), so the rule does not run there.
    assert!(rule("वह धीरे धीरे चलता है।", "hi", "repeated_word").is_empty());
}

// --- double_space ----------------------------------------------------------------------------------------------

#[test]
fn double_space() {
    let t = "One  two.";
    let v = rule(t, "en", "double_space");
    assert_eq!(v.len(), 1);
    assert_eq!((v[0].start, v[0].end), (3, 5));
    assert_eq!(v[0].suggestions, vec![" "]);
    fixes("double_space", &[("End.  Next one.", "End. Next one."), ("a   b", "a b")]);
    none("double_space", &["  Indented line.", "Trailing spaces.   ", "Line one.\n  Line two.", "Tab\t\tseparated", "Single space."]);
}

// --- space_before_punct ----------------------------------------------------------------------------------------

#[test]
fn space_before_punct() {
    let t = "Hello , world .";
    let v = rule(t, "en", "space_before_punct");
    assert_eq!(v.len(), 2);
    assert_eq!(span(t, &v[0]), " ,");
    assert_eq!(v[0].suggestions, vec![","]);
    fixes("space_before_punct", &[("Really ?", "Really?"), ("Note : this", "Note: this")]);
    none(
        "space_before_punct",
        &[
            "Wait ... what",
            "The ratio is 3 : 1.",
            "Smile :)",
            "Wink ;) ok",
            "Use .NET here.",
            "Pi is .5 of one.",
            "\n, starts a line",
            "Fine, good.",
        ],
    );
    // French puts a space before ; : ! ? but not before , or .
    assert!(rule("Bonjour ! Comment ça va ? Bien : oui ; non", "fr", "space_before_punct").is_empty());
    assert_eq!(rule("Bonjour , ami .", "fr-FR", "space_before_punct").len(), 2);
}

// --- missing_space_after_punct ---------------------------------------------------------------------------------

#[test]
fn missing_space_after_punct() {
    let t = "It ended.Then we left.";
    let v = rule(t, "en", "missing_space_after_punct");
    assert_eq!(v.len(), 1);
    assert_eq!(span(t, &v[0]), ".");
    assert_eq!(v[0].suggestions, vec![". "]);
    fixes(
        "missing_space_after_punct",
        &[
            ("Hello,world and more.", "Hello, world and more."),
            ("Really?Yes.", "Really? Yes."),
            ("Note:This is it.", "Note: This is it."),
            ("Stop!Now.", "Stop! Now."),
            ("first;second part", "first; second part"),
        ],
    );
    none(
        "missing_space_after_punct",
        &[
            "Pi is 3.14 and 1,000 people came.",
            "See https://example.com/a.Page?x=1,y=2 now.",
            "Visit www.Example.com today.",
            "Mail me at john.Smith@example.com today.",
            "Use e.g. and i.e. correctly.",
            "He lives in the U.S. now.",
            "The U.S.A. is big.",
            "Open a.txt or notes.md now.",
            "Wait...What happened?",
            "It costs $1,50.",
            "The time is 10:30.",
            "Call Console.WriteLine here.",
            "The ASP.NET site.",
            "A list: x,y and z.",
            "Colors red,green,blue are nice.",
            "The Ph.D thesis.",
            "C:Windows folder.",
            "Use f(a,b) here.",
            "Use &amp;nbsp; here.",
            "你好,世界",
        ],
    );
}

// --- sentence_start_lowercase ----------------------------------------------------------------------------------

#[test]
fn sentence_start_lowercase() {
    let t = "This is fine. this is not.";
    let v = rule(t, "en", "sentence_start_lowercase");
    assert_eq!(v.len(), 1);
    assert_eq!(span(t, &v[0]), "this");
    assert_eq!(v[0].suggestions, vec!["This"]);
    fixes(
        "sentence_start_lowercase",
        &[
            ("the start is lowercase.", "The start is lowercase."),
            ("Wow! that was fast.", "Wow! That was fast."),
            ("Why? because I said so.", "Why? Because I said so."),
            ("Done. (then it began.)", "Done. (Then it began.)"),
        ],
    );
    none(
        "sentence_start_lowercase",
        &[
            "Use tools, e.g. hammers and saws.",
            "Fruit, i.e. apples, etc. and more.",
            "Mr. smith came.",
            "We met Dr. jones.",
            "It is approx. ten meters.",
            "Version 2. then more.",
            "See fig. three.",
            "J. r. r. tolkien wrote it.",
            "We met at 5 p.m. yesterday.",
            "Wait... what happened?",
            "\"Really?\" he asked.",
            "\"Stop!\" she said.",
            "I bought an iPhone. iPhones are nice.",
            "Saved. config.json was updated.",
            "Done. eBay sells it.",
            "ok",
            "hello world",
            "lowercase heading\nAnother line.",
            "It works. i think so.",
            "Ok. https://example.com is the site.",
            "Old style. vs. new style.",
        ],
    );
}

// --- a_an --------------------------------------------------------------------------------------------------------

#[test]
fn a_an() {
    let t = "I ate a apple.";
    let v = rule(t, "en", "a_an");
    assert_eq!(v.len(), 1);
    assert_eq!(span(t, &v[0]), "a");
    assert_eq!(v[0].suggestions, vec!["an"]);
    fixes(
        "a_an",
        &[
            ("He drove an car.", "He drove a car."),
            ("Wait a hour.", "Wait an hour."),
            ("He is a honest man.", "He is an honest man."),
            ("She is a heir to it.", "She is an heir to it."),
            ("It is an university.", "It is a university."),
            ("I saw an unicorn.", "I saw a unicorn."),
            ("He is an European.", "He is a European."),
            ("It is an one-time deal.", "It is a one-time deal."),
            ("It was an once-great city.", "It was a once-great city."),
            ("Ask an user.", "Ask a user."),
            ("It is an useful tool.", "It is a useful tool."),
            ("He is a FBI agent.", "He is an FBI agent."),
            ("Send an URL.", "Send a URL."),
            ("Get a MRI scan.", "Get an MRI scan."),
            ("A apple fell.", "An apple fell."),
            ("An car came.", "A car came."),
            ("It is a unimportant detail.", "It is an unimportant detail."),
            ("It was a uphill fight.", "It was an uphill fight."),
            ("He is a umpire.", "He is an umpire."),
        ],
    );
    none(
        "a_an",
        &[
            "An hour passed.",
            "A university, a unicorn, a European, a one-day trip, once a user.",
            "A useful tool and a uniform.",
            "An honest man and an heir.",
            "An FBI agent and a URL and an MRI.",
            "A NASA rocket.",
            "An historic day.",
            "A historic day.",
            "An herb and a herb.",
            "Plan A or plan B.",
            "Take vitamin A every day.",
            "Grade A eggs are big.",
            "I got an A in maths.",
            "Choose a or b.",
            "It is an 8-hour day.",
            "It is a 11-year-old car.",
            "It is a x-ray.",
            "A yellow car and a year.",
            "An LED and a LED.",
            "A PhD and an MSc.",
            "A ONE-TIME OFFER",
            "A Ouija board.",
            "A unanimous vote.",
            "A eulogy and a ewe.",
            "An Euler path.",
            "A UFO.",
            "a.b c",
            "An usher came.",
            "An utter mess.",
            "An Ugandan citizen.",
            "A Ukrainian citizen.",
        ],
    );
}

// --- common_confusion ------------------------------------------------------------------------------------------

#[test]
fn common_confusion() {
    fixes(
        "common_confusion",
        &[
            ("I think its a good idea.", "I think it's a good idea."),
            ("Its not fair.", "It's not fair."),
            ("Its going to rain.", "It's going to rain."),
            ("The dog wagged it's own tail.", "The dog wagged its own tail."),
            ("Thanks! Your welcome.", "Thanks! You're welcome."),
            ("I know your going to win.", "I know you're going to win."),
            ("I think your a star.", "I think you're a star."),
            ("Do it on you're own.", "Do it on your own."),
            ("Their is a cat.", "There is a cat."),
            ("I hope their going to come.", "I hope they're going to come."),
            ("They did it on there own.", "They did it on their own."),
            ("This is more then enough.", "This is more than enough."),
            ("It is better then nothing.", "It is better than nothing."),
            ("I would rather walk then drive.", "I would rather walk then drive."),
            ("I could of done it.", "I could have done it."),
            ("You should of asked.", "You should have asked."),
            ("Thanks alot.", "Thanks a lot."),
            ("Alot of people came.", "A lot of people came."),
            ("I do not want to loose it.", "I do not want to lose it."),
            ("It had an affect on me.", "It had an effect on me."),
            ("Watch for side affects.", "Watch for side effects."),
        ],
    );
    none(
        "common_confusion",
        &[
            "The company and its going rate.",
            "The dog lost its collar.",
            "It's a good day.",
            "It's not mine.",
            "Your welcome message is ready.",
            "You're welcome.",
            "Your being here helps.",
            "Your car is red.",
            "Their car is red.",
            "There is a cat over there.",
            "They're here.",
            "Is there going to be a party?",
            "We ate, then we left.",
            "Life was better then.",
            "Things were better then, but not now.",
            "It will, of course, work.",
            "You could, of course, ask.",
            "He would of course agree.",
            "A lot of people.",
            "The knot came loose.",
            "Tie up loose ends.",
            "Stress can affect you.",
            "How does it affect the result?",
            "The effect of the drug.",
            "Its A-side was popular.",
            "The might of the army.",
        ],
    );
}

// --- agreement -----------------------------------------------------------------------------------------------

#[test]
fn agreement() {
    fixes(
        "agreement",
        &[
            ("He don't know.", "He doesn't know."),
            ("It don't matter.", "It doesn't matter."),
            ("She don’t care.", "She doesn’t care."),
            ("They doesn't care.", "They don't care."),
            ("I doesn't like it.", "I don't like it."),
            ("We doesn't know.", "We don't know."),
            ("He have a car.", "He has a car."),
            ("She have been there.", "She has been there."),
            ("It have done the job.", "It has done the job."),
            ("They was late.", "They were late."),
        ],
    );
    none(
        "agreement",
        &[
            "He doesn't know.",
            "They don't care.",
            "Does he have a car?",
            "Did she have the key?",
            "Will it have the space?",
            "Let him have it. Let it have a rest.",
            "I insist that he have a lawyer.",
            "You and he have a deal.",
            "He'd have a fit.",
            "He would have a fit.",
            "Doesn't he have a car?",
            "You like it don't you?",
            "He has a car.",
            "Whatever I tell you doesn't matter.",
            "They were late.",
            "He have.",
            "Why should she have to go?",
        ],
    );
}

// --- wordy -------------------------------------------------------------------------------------------------------

#[test]
fn wordy() {
    let t = "We left early in order to win.";
    let v = rule(t, "en", "wordy");
    assert_eq!(v.len(), 1);
    assert_eq!(span(t, &v[0]), "in order to");
    assert_eq!(v[0].suggestions, vec!["to"]);
    fixes(
        "wordy",
        &[
            ("At this point in time we wait.", "Now we wait."),
            ("We stayed due to the fact that it rained.", "We stayed because it rained."),
            ("In order to win, train.", "To win, train."),
        ],
    );
    none("wordy", &["The books are in order.", "In order, to be clear.", "Due to rain we stayed.", "At this point we stop."]);
}

// --- unbalanced_bracket ------------------------------------------------------------------------------------------

#[test]
fn unbalanced_bracket() {
    let t = "This (is open.";
    let v = rule(t, "en", "unbalanced_bracket");
    assert_eq!(v.len(), 1);
    assert_eq!(span(t, &v[0]), "(");
    assert!(v[0].suggestions.is_empty());
    let t = "This is closed) twice).";
    assert_eq!(rule(t, "en", "unbalanced_bracket").len(), 2);
    let t = "Mixed ( [ here ).";
    let v = rule(t, "en", "unbalanced_bracket");
    assert_eq!(v.len(), 1);
    assert_eq!(span(t, &v[0]), "[");
    assert_eq!(rule("A {b} c}", "de", "unbalanced_bracket").len(), 1);
    none(
        "unbalanced_bracket",
        &[
            "This (is) fine [really] {yes}.",
            "Nested ([{ok}]) here.",
            "Pick a) red or b) blue.",
            "1) first\n2) second\niv) fourth",
            "I am happy :) and sad :( and winking ;-) now :-(",
            "The interval [0, 1) is half open.",
            "No brackets here.",
        ],
    );
    // Brackets are checked per paragraph.
    assert_eq!(rule("Open (here\nclosed) there", "en", "unbalanced_bracket").len(), 2);
}

// --- unbalanced_quote --------------------------------------------------------------------------------------------

#[test]
fn unbalanced_quote() {
    let t = "He said \"hello and left.";
    let v = rule(t, "en", "unbalanced_quote");
    assert_eq!(v.len(), 1);
    assert_eq!(span(t, &v[0]), "\"");
    assert_eq!(rule("She said “hi and left.", "en", "unbalanced_quote").len(), 1);
    assert_eq!(rule("Il a dit « bonjour.", "fr", "unbalanced_quote").len(), 1);
    none(
        "unbalanced_quote",
        &[
            "He said \"hello\" and left.",
            "She said “hi” and left.",
            "Er sagte „Hallo“ und ging.",
            "Hon sa ”hej” och gick.",
            "The screen is 15\" wide and 6'2\" tall.",
            "“First paragraph of a quote.\n“Second paragraph ends it.”",
            "It's John's book and the dogs' bowls.",
            "Il a dit « bonjour ».",
        ],
    );
}

// --- capital_i -----------------------------------------------------------------------------------------------

#[test]
fn capital_i() {
    let t = "Yesterday i went home.";
    let v = rule(t, "en", "capital_i");
    assert_eq!(v.len(), 1);
    assert_eq!(span(t, &v[0]), "i");
    assert_eq!(v[0].suggestions, vec!["I"]);
    fixes(
        "capital_i",
        &[("Then i'm sure.", "Then I'm sure."), ("i think so.", "I think so."), ("So do i.", "So do I."), ("Yes i’ve seen it.", "Yes I’ve seen it.")],
    );
    none(
        "capital_i",
        &[
            "I went home.",
            "Use i.e. here.",
            "Options: (i) first and (ii) second.",
            "i) first item",
            "i. first item",
            "for i in range(10)",
            "Let i = 0 and i + 1.",
            "The array a[i] is set.",
            "Open http://example.com/i/path now.",
            "The iPhone is new.",
            "The letter i is a vowel.",
        ],
    );
}

// --- languages -----------------------------------------------------------------------------------------------

#[test]
fn other_languages_get_only_neutral_rules() {
    const NEUTRAL: &[&str] =
        &["repeated_word", "double_space", "space_before_punct", "missing_space_after_punct", "unbalanced_bracket", "unbalanced_quote"];
    let t = "i saw a apple. he don't care. this is it's own alot, your welcome. In order to go  there (now.";
    for lang in ["hi", "de", "fr", "es", "", "xx", "english"] {
        let v = check(t, lang);
        assert!(v.iter().all(|i| NEUTRAL.contains(&i.rule.as_str())), "{lang}: {v:?}");
        assert!(v.iter().any(|i| i.rule == "double_space"), "{lang}");
        assert!(v.iter().any(|i| i.rule == "unbalanced_bracket"), "{lang}");
    }
    let rules: Vec<String> = check(t, "en-GB").into_iter().map(|i| i.rule).collect();
    for r in ["capital_i", "a_an", "sentence_start_lowercase", "common_confusion", "wordy", "agreement"] {
        assert!(rules.iter().any(|x| x == r), "en-GB misses {r}: {rules:?}");
    }
    assert!(!check(t, "EN_us").iter().all(|i| NEUTRAL.contains(&i.rule.as_str())));
    // Hindi text: only neutral rules, offsets in UTF-16.
    let t = "यह  अच्छा है ।";
    let v = check(t, "hi");
    assert!(v.iter().any(|i| i.rule == "double_space" && span(t, i) == "  "));
}

// --- UTF-16 offsets ----------------------------------------------------------------------------------------------

#[test]
fn utf16_offsets_after_emoji_and_devanagari() {
    let t = "😀👍🏽 नमस्ते दुनिया! I ate a apple.";
    let v = rule(t, "en", "a_an");
    assert_eq!(v.len(), 1);
    assert_eq!(span(t, &v[0]), "a");
    let prefix: Vec<u16> = "😀👍🏽 नमस्ते दुनिया! I ate ".encode_utf16().collect();
    assert_eq!(v[0].start as usize, prefix.len());
    assert_eq!(v[0].end, v[0].start + 1);

    let t = "👨‍👩‍👧 family  time";
    let v = rule(t, "en", "double_space");
    assert_eq!(v.len(), 1);
    assert_eq!(span(t, &v[0]), "  ");

    let t = "مرحبا the the עולם";
    let v = rule(t, "en", "repeated_word");
    assert_eq!(span(t, &v[0]), "the the");

    let t = "e\u{301}e\u{301} done. i went";
    let v = rule(t, "en", "capital_i");
    assert_eq!(span(t, &v[0]), "i");
    // Devanagari words with vowel signs are whole words.
    let t = "नमस्ते नमस्ते";
    let v = rule(t, "de", "repeated_word");
    assert_eq!(v.len(), 1);
    assert_eq!(span(t, &v[0]), t);
}

// --- robustness ----------------------------------------------------------------------------------------------

#[test]
fn odd_inputs_do_not_panic() {
    let samples = [
        "", " ", "\n", "a", "I", "i", ".", "..", "...", "?!", "((((", "))))", "\"", "«", "“", "a a", "an", "a\u{301}",
        "\u{200D}\u{200D}", "\u{FEFF}text", "\r\n\r\n", "\u{2029}", "x.Y", ",a", "a,", "a ,", " ,", "\u{0301}",
        "😀", "😀 😀", "😀  😀", "١٢٣ ٤٥٦", "ـــ", "a\u{0}b", "\u{10FFFF}", "an \u{1F600}", "its", "it's own",
        "a hour", "I\tdoesn't", "he have", "the the", "in order", "in order to", "e.g.", "U.S.", ":)", "(:", ")(",
    ];
    for s in samples {
        for lang in ["en", "hi", "fr", "", "en-GB"] {
            let v = check(s, lang);
            let n = s.encode_utf16().count() as u32;
            for i in &v {
                assert!(i.start <= i.end && i.end <= n, "{s:?} {i:?}");
            }
        }
    }
}

/// Simple deterministic generator (no external crates).
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn pick<'a>(&mut self, v: &[&'a str]) -> &'a str {
        v[(self.next() % v.len() as u64) as usize]
    }
}

#[test]
fn fuzz_100k_words_is_fast_and_safe() {
    let words = [
        "the", "a", "an", "apple", "hour", "its", "it's", "your", "you're", "their", "there", "then", "than", "i", "I",
        "he", "don't", "have", "has", "in", "order", "to", "e.g.", "U.S.", "3.14", "😀", "नमस्ते", "मुझे", "(", ")", "[",
        "]", "\"", "“", "”", "«", "»", ",", ".", "!", "?", ":", ";", "...", "  ", "\n", "\t", "x.Y", "end.The", "word,word",
        "https://x.y/z", "a.txt", "e\u{301}", "\u{200D}", "Mr.", "etc.", "could", "of", "alot", "loose", "side", "affect",
        "university", "FBI", "URL", "honest", "one", "\u{2019}", "'", "’s", "you", "they", "doesn't", "was", "שלום", "مرحبا",
    ];
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    let mut text = String::new();
    for _ in 0..100_000 {
        text.push_str(rng.pick(&words));
        if !rng.next().is_multiple_of(4) {
            text.push(' ');
        }
    }
    let n = text.encode_utf16().count() as u32;
    for lang in ["en", "hi"] {
        let t0 = Instant::now();
        let v = check(&text, lang);
        let took = t0.elapsed();
        assert!(!v.is_empty());
        assert!(v.iter().all(|i| i.start <= i.end && i.end <= n));
        assert!(v.windows(2).all(|w| w[0].start <= w[1].start));
        assert!(took < Duration::from_secs(10), "{lang}: {took:?}");
    }

    // Adversarial shapes: long runs without spaces, deep brackets, many blank lines.
    let shapes = [
        "(".repeat(200_000),
        ")".repeat(200_000),
        "a.B".repeat(100_000),
        "\n".repeat(200_000) + "\"",
        "\"\n\n\n".repeat(50_000),
        "a ".repeat(200_000),
        "x".repeat(300_000),
        " ".repeat(300_000),
        "😀".repeat(100_000),
    ];
    for s in &shapes {
        let t0 = Instant::now();
        let _ = check(s, "en");
        assert!(t0.elapsed() < Duration::from_secs(10));
    }
}
