//! PowerPoint 97 to 2003 files (.ppt): what a slide has from its masters and styles, beside its words.

use documents_core::file::deck::DeckFile;
use documents_core::legacy::read_ppt;
use documents_core::slides::model::Deck;

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(format!("{}/tests/fixtures/{name}.ppt", env!("CARGO_MANIFEST_DIR"))).unwrap()
}

fn check(d: &Deck) {
    let line = |s: usize, t: &str| d.slides[s].shapes.iter().flat_map(|s| &s.lines).find(|l| l.text.contains(t)).unwrap_or_else(|| panic!("{t}"));
    assert_eq!((d.slides.len(), d.w_pt, d.h_pt), (2, 720.0, 540.0));
    let title = line(0, "Title of the first slide");
    // The size, the font and the place come from the style of titles.
    assert_eq!((title.size_pt, title.align, title.bullet), (44.0, 1, false));
    assert_eq!(title.font.as_deref(), Some("Calibri"));
    let green = line(0, "italic green");
    assert!(green.italic || green.runs.iter().any(|r| r.italic), "{green:?}");
    // A list has the bullet and the size of its level.
    let point = line(1, "It has bullet points on it");
    assert_eq!((point.size_pt, point.bullet, point.level), (32.0, true, 0));
    assert!(point.para.as_ref().is_some_and(|p| p.margin > 0.0 && p.indent < 0.0), "{point:?}");
    assert!(d.slides[0].notes.contains("I am the notes of the first slide"), "{:?}", d.slides[0].notes);
    assert!(d.slides[1].notes.contains("THIS LINE IS BOLD"));
}

#[test]
fn an_old_presentation_has_its_styles_and_notes() {
    let b = fixture("corpus/poi-sampleshow");
    check(&read_ppt(&b).unwrap().0);
    // The program opens it as a new kind of file with real masters, and a save keeps all of it.
    let mut f = DeckFile::read(&b, "ppt").unwrap_or_else(|_| panic!("opens"));
    let saved = f.write("show.pptx").unwrap_or_else(|_| panic!("saves"));
    let mut again = DeckFile::read(&saved, "pptx").unwrap_or_else(|_| panic!("opens again"));
    check(&again.deck());
}

#[test]
fn the_words_and_shapes_of_old_presentations_are_there() {
    for (name, slides, words) in [("corpus/launch", 5, "launch"), ("corpus/lo-shapes", 5, ""), ("corpus/lo-notes", 2, ""), ("complex/complex", 25, "COMPLEX")] {
        let d = read_ppt(&fixture(name)).unwrap().0;
        assert_eq!(d.slides.len(), slides, "{name}");
        let text: String = d.slides.iter().flat_map(|s| &s.shapes).flat_map(|s| &s.lines).map(|l| l.text.as_str()).collect();
        assert!(text.to_lowercase().contains(&words.to_lowercase()), "{name}: {text}");
    }
}

#[test]
fn a_png_with_a_wrong_check_sum_is_mended() {
    use documents_core::doc::picture::mended_png;
    // A picture of 1 × 2 points in grey, with its data cut in the second row.
    let rows = miniz_oxide::deflate::compress_to_vec_zlib(&[0, 9, 0, 200], 0);
    let part = |k: &[u8], d: &[u8]| [&(d.len() as u32).to_be_bytes()[..], k, d, &[0; 4]].concat();
    let cut = [&b"\x89PNG\r\n\x1A\n"[..], &part(b"IHDR", &[0, 0, 0, 1, 0, 0, 0, 2, 8, 0, 0, 0, 0]), &part(b"IDAT", &rows[..9])].concat();
    let whole = documents_core::doc::picture::rest_of_png(&cut).unwrap();
    assert!(whole.ends_with(b"\0\0\0\0IEND\xAE\x42\x60\x82") && documents_core::doc::picture::size_of(&whole) == Some((1, 2)));
    assert!(documents_core::doc::picture::rest_of_png(b"\x89PNG").is_none());
    let good = b"\x89PNG\r\n\x1A\n\0\0\0\rIHDR\0\0\0\x01\0\0\0\x01\x08\x06\0\0\0\x1F\x15\xC4\x89\0\0\0\0IEND\xAE\x42\x60\x82".to_vec();
    assert_eq!(mended_png(&good), None);
    let mut bad = good.clone();
    // The sum of the first part, the header of 13 bytes.
    bad[8 + 8 + 13] ^= 0x55;
    assert_eq!(mended_png(&bad), Some(good));
    assert_eq!(mended_png(b"no picture"), None);
}

#[test]
fn damaged_old_presentations_do_no_harm() {
    for name in ["corpus/poi-sampleshow", "corpus/lo-shapes"] {
        let b = fixture(name);
        for k in (0..b.len()).step_by(b.len() / 60) {
            let mut c = b.clone();
            for (i, x) in c[k..].iter_mut().take(40).enumerate() {
                *x = [0xFF, 0, 0x7F, 1, 0x80][i % 5];
            }
            let _ = read_ppt(&c);
            let _ = read_ppt(&b[..k]);
        }
    }
}
