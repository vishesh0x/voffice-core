//! The grammar check of a whole document: each paragraph in its own language, and quick. Written before the code.
use documents_core::docs::grammar::{check_document, check_tracked, show, Deleted, Issue};
use std::time::{Duration, Instant};

fn issues(texts: &[&str], language: &str) -> Vec<(usize, Issue)> {
    check_document(texts, language)
}

#[test]
fn each_problem_has_its_paragraph() {
    let v = issues(&["All is well here.", "He go to school every day.", "", "This is a apple."], "en");
    assert_eq!(v.iter().map(|(p, i)| (*p, i.suggestions[0].as_str())).collect::<Vec<_>>(), [(1, "goes"), (3, "an")]);
    // The places are places in the paragraph, not in the document.
    assert_eq!((v[1].1.start, v[1].1.end), (8, 9));
}

#[test]
fn the_text_decides_the_language_and_not_the_app() {
    // The app is in Hindi or German, the letter is in English.
    for app in ["hi", "de", "en", ""] {
        let v = issues(&["Dear Sir, he go to the school every day and the reports was late."], app);
        assert_eq!(v.len(), 2, "{app}: {v:?}");
    }
    // The app is in English, the text is not.
    for text in [
        "Das ist ein Haus, und die Kinder sind in der Schule. Man hat also gut gelernt.",
        "Le chat est sur la table et les enfants sont dans la maison. Comment allez-vous ? Très bien !",
        "El niño come a las dos y no va a la escuela. Me gusta a mi hermano.",
        "O menino foi a escola e a menina ficou em casa com os pais.",
        "Saya pergi ke sekolah dan dia tidak datang untuk makan.",
        "मैं हर रोज़ स्कूल जाता हूँ। वह धीरे धीरे चलता है।",
    ] {
        assert!(issues(&[text], "en").is_empty(), "{text}: {:?}", issues(&[text], "en"));
    }
}

#[test]
fn two_languages_in_one_document() {
    let v = issues(&["The boys was late for the school.", "Die Kinder sind in der Schule und man hat an der Tafel geschrieben.", "Its a nice day today."], "en");
    assert_eq!(v.iter().map(|x| x.0).collect::<Vec<_>>(), [0, 2]);
    // A short line goes with the rest of the document.
    let v = issues(&["The manager will come to the office with the report.", "He go."], "hi");
    assert_eq!(v.iter().map(|x| x.0).collect::<Vec<_>>(), [1]);
    // Nothing to go by: the language of the app.
    assert_eq!(issues(&["He go."], "en").len(), 1);
    assert_eq!(issues(&["He go."], "de").len(), 0);
}

#[test]
fn a_long_document_is_quick() {
    let p = "The manager want to see the report before the meeting, and everyone have a copy of it. We discussed about the budget last week.";
    let texts = vec![p; 5_000];
    let t = Instant::now();
    let v = issues(&texts, "en");
    let took = t.elapsed();
    assert_eq!(v.len(), 15_000);
    // About 120,000 words. A debug build is about 20 times slower than the app.
    assert!(took < Duration::from_secs(if cfg!(debug_assertions) { 60 } else { 3 }), "{took:?}");
}

#[test]
fn text_that_track_changes_marked_deleted_is_not_checked() {
    // "goes" is marked deleted and "go" inserted: the reader sees "He go home." The offsets are those of the shown text.
    let shown = "He goesgo home.";
    let del = |a: u32, b: u32| Deleted { paragraph: 1, start: a, end: b };
    let v = check_tracked(&["All is well here.", shown], &[del(3, 7)], "en");
    assert_eq!(v.len(), 1, "{v:?}");
    assert_eq!((v[0].0, v[0].1.start, v[0].1.end, v[0].1.suggestions[0].as_str()), (1, 7, 9, "goes"));
    assert_eq!((v[0].2.before.as_str(), v[0].2.fault.as_str(), v[0].2.after.as_str()), ("He ", "go", " home."));
    // A fault that is deleted is not a fault, and the words at its sides are not a repeated word.
    assert!(check_tracked(&["", "He have has a car."], &[del(3, 8)], "en").is_empty());
    assert!(check_tracked(&["", "It is the old the end of the day."], &[del(6, 14)], "en").is_empty());
    // A deleted part inside the problem: the problem goes from its first to its last character.
    let v = check_tracked(&["", "We like tea big  , and milk."], &[del(12, 15)], "en");
    assert_eq!(v.iter().map(|x| (x.1.start, x.1.end)).collect::<Vec<_>>(), [(11, 18)], "{v:?}");
    // Characters of two units, ranges that are out of order, too long, empty or for no paragraph.
    let v = check_tracked(&["", "😀 He xx have a car, yy he go."], &[del(21, 24), del(6, 9), del(8, 8), del(40, 99), Deleted { paragraph: 9, start: 0, end: 1 }], "en");
    assert_eq!(v.iter().map(|x| (x.1.start, x.1.end)).collect::<Vec<_>>(), [(9, 13), (27, 29)], "{v:?}");
}

/// What a screen shows for the first problem: the words before it, the problem, the words after it, and the suggestions.
fn shown(text: &str) -> (String, String, String, Vec<String>) {
    let v = check_document(&[text], "en");
    let s = show(text, &v[0].1);
    (s.before, s.fault, s.after, s.labels)
}

#[test]
fn a_problem_is_shown_with_the_words_around_it() {
    let (b, f, a, l) = shown("He go to school every day.");
    assert_eq!((b.as_str(), f.as_str(), a.as_str(), l[0].as_str()), ("He ", "go", " to school every day.", "goes"));
    // A long paragraph is cut at a space, and the cut shows.
    let long = format!("{}On Monday he go to school. {}", "All of the people here know this. ".repeat(9), "It is a good school. ".repeat(9));
    let (b, f, a, _) = shown(&long);
    assert!(b.starts_with('…') && b.ends_with(" he ") && b.chars().count() < 60, "{b}");
    assert!(a.starts_with(" to school.") && a.ends_with('…') && a.chars().count() < 60, "{a}");
    assert_eq!(f, "go");
    assert!(long.contains(b.trim_start_matches('…')) && !b.starts_with("… "), "{b}");
    // One very long word has no space to cut at.
    let (b, _, _, _) = shown(&format!("{}  end", "अ😀".repeat(300)));
    assert!(b.starts_with('…') && b.chars().count() < 60, "{b}");
}

#[test]
fn a_suggestion_without_letters_shows_with_its_words() {
    // " " or "," on a button says nothing.
    assert_eq!(shown("This is the  end of it.").3, ["the end"]);
    assert_eq!(shown("I like tea , and coffee.").3, ["tea,"]);
    assert_eq!(shown("This is a apple.").3, ["an"]);
    for text in ["This is the  end of it.", "I like tea , and coffee.", "We came home,and we slept.", "Really?? I see the the man."] {
        for (_, i) in check_document(&[text], "en") {
            let s = show(text, &i);
            assert_eq!(s.labels.len(), i.suggestions.len());
            assert!(s.labels.iter().all(|l| l.chars().any(char::is_alphanumeric)), "{text}: {:?}", s.labels);
        }
    }
}
