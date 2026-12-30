//! The grammar check of a whole document: each paragraph in its own language, and quick. Written before the code.
use documents_core::docs::grammar::{check_document, Issue};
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
