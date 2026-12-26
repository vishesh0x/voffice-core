//! Spell check with a small dictionary.

use documents_core::spell::{words, Speller};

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
    assert_eq!(wrong(&s, "NASA 3rd B2B a@bcd.ef https://xyzq.example/abc voffice.app C:\\Docs\\xy report_final.docx"), Vec::<&str>::new());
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
