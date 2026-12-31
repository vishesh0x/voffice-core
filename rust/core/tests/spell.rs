//! Spell check with a small dictionary.

use documents_core::spell::{choose, words, Speller};

const AFF: &str = "SET UTF-8\nTRY esianrtolcdugmphbyfvkwz'\nSFX S Y 2\nSFX S y ies [^aeiou]y\nSFX S 0 s [^sxzhy]\n";
const DIC: &str = "8\nhouse/S\ncity/S\nIndia\ndon't\nthe\nin\nred\nis\n";

fn speller() -> Speller {
    let mut s = Speller::new();
    s.add_dictionary("en_US", AFF.as_bytes(), DIC.as_bytes()).unwrap();
    s
}

fn wrong<'a>(s: &Speller, t: &'a str) -> Vec<&'a str> {
    s.faults(t).into_iter().map(|r| &t[r]).collect()
}

#[test]
fn wrong_words_are_found_and_right_ones_not() {
    let s = speller();
    assert_eq!(wrong(&s, "The red houses in the cities of Indiia."), ["of", "Indiia"]);
    assert_eq!(wrong(&s, "Don’t, don't: dont"), ["dont"]);
    assert!(Speller::new().faults("nothing iz checked").is_empty());
}

#[test]
fn numbers_addresses_and_short_forms_are_no_words() {
    let s = speller();
    assert_eq!(wrong(&s, "NASA 3rd B2B a@bcd.ef https://xyzq.example/abc voffice.app www.exampel.com/abcd?q=xyzz C:\\Docs\\xy report_final.docx"), Vec::<&str>::new());
    // A missing space after a full stop does not hide a fault.
    assert_eq!(wrong(&s, "red (wroong), wroong."), ["wroong", "wroong"]);
    assert_eq!(words("एक शब्द").len(), 2);
}

#[test]
fn a_person_adds_words_and_gets_help() {
    let mut s = speller();
    assert_eq!(wrong(&s, "Voffice voffice Voffice's"), ["Voffice", "voffice", "Voffice's"]);
    s.learn("Voffice");
    assert_eq!(wrong(&s, "Voffice voffice Voffice's"), ["voffice"]);
    s.skip("voffice");
    assert!(wrong(&s, "Voffice voffice").is_empty());
    assert_eq!(s.own(), ["Voffice"]);
    assert_eq!(s.suggest("hous", 5).first().map(String::as_str), Some("house"));
    assert!(s.suggest("don’tt", 5).contains(&"don’t".to_string()));
}

#[test]
fn an_older_dictionary_with_other_letters_works() {
    let aff = b"SET ISO8859-1\nTRY e\n";
    let dic = b"2\nf\xFCr\ngr\xF6\xDFe\n";
    let mut s = Speller::new();
    s.add_dictionary("de_DE", aff, dic).unwrap();
    assert_eq!(wrong(&s, "für Größe fur"), ["fur"]);
    assert_eq!(s.languages(), ["de_DE"]);
    s.remove_dictionary("de_DE");
    assert!(!s.ready());
}

#[test]
fn the_languages_of_the_person_choose_the_dictionaries() {
    let l = |s: &str| -> Vec<String> { s.split_whitespace().map(String::from).collect() };
    let there = l("de_AT de_DE en_GB en_US fr hi_IN");
    assert_eq!(choose(&there, &l("en_IN.UTF-8 en")), ["en_GB", "en_US"]);
    assert_eq!(choose(&there, &l("de_CH")), ["de_DE", "en_US"]);
    assert_eq!(choose(&there, &l("hi_IN C")), ["hi_IN", "en_US"]);
    assert_eq!(choose(&there, &l("ja_JP")), ["en_US"]);
    assert_eq!(choose(&l("fr"), &l("fr_CA")), ["fr"]);
    assert!(choose(&[], &l("en_US")).is_empty());
}

#[test]
fn the_most_usual_word_comes_first() {
    let dic = "14\nthe\neh\nTeheran\nletter\nleer\nlever\nwrong\nwring\nwrung\nover\nor\nword\nrod\nhappy\n";
    let mut s = Speller::new();
    s.add_dictionary("en_US", AFF.as_bytes(), dic.as_bytes()).unwrap();
    for (wrong, right) in [("teh", "the"), ("Teh", "The"), ("leter", "letter"), ("wrng", "wrong"), ("ovr", "over"), ("wrod", "word"), ("hapy", "happy")] {
        assert_eq!(s.suggest(wrong, 3).first().map(String::as_str), Some(right), "{wrong}: {:?}", s.suggest(wrong, 9));
    }
}

#[test]
fn words_in_a_script_without_a_dictionary_are_not_marked() {
    let mut s = speller();
    assert_eq!(wrong(&s, "The red हिंदी पाठ, Привет and wroong"), ["and", "wroong"]);
    s.add_dictionary("hi_IN", b"SET UTF-8\n", "2\nपाठ\nघर\n".as_bytes()).unwrap();
    assert_eq!(wrong(&s, "The red हिंदी पाठ"), ["हिंदी"]);
}

#[test]
fn the_spell_check_of_the_system_works_as_a_dictionary() {
    struct Two;
    impl documents_core::spell::Checker for Two {
        fn right(&self, w: &str) -> bool {
            matches!(w, "red" | "letter")
        }
        fn near(&self, _: &str) -> Vec<String> {
            vec!["red".into(), "letter".into()]
        }
    }
    let mut s = Speller::new();
    s.add_checker("en_US", Box::new(Two));
    assert!(s.ready());
    assert_eq!(wrong(&s, "red leter Привет ABC x1"), ["leter"]);
    assert_eq!(s.suggest("leter", 5)[0], "letter");
    s.learn("leter");
    assert!(wrong(&s, "red leter").is_empty());
}
