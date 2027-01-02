//! Files of Word for Windows 1 and 2 (.doc): one plain stream. The files here are made by hand from what is known of the format.

use documents_core::doc::{geo, Doc, PStyle, Para};
use documents_core::legacy::read_doc;

/// One paragraph: its letters with the looks of parts of them, its style and its settings.
#[derive(Default, Clone)]
struct P {
    parts: Vec<(Vec<u8>, Vec<u8>)>,
    style: u8,
    set: Vec<u8>,
}

fn p(text: &[u8]) -> P {
    P { parts: vec![(text.to_vec(), vec![])], ..P::default() }
}

impl P {
    fn style(mut self, s: u8) -> P {
        self.style = s;
        self
    }
    fn set(mut self, s: &[u8]) -> P {
        self.set.extend_from_slice(s);
        self
    }
    fn and(mut self, text: &[u8], look: &[u8]) -> P {
        self.parts.push((text.to_vec(), look.to_vec()));
        self
    }
    fn look(mut self, look: &[u8]) -> P {
        self.parts[0].1 = look.to_vec();
        self
    }
}

/// A style: its name (None: one of the program's own), its letters, its paragraph settings, the one that it stands on.
type S = (u8, Option<&'static str>, Vec<u8>, Vec<u8>, u8);

#[derive(Default)]
struct File {
    word1: bool,
    lid: u16,
    main: Vec<P>,
    notes: Vec<Vec<P>>,
    /// The mark of each note in the main text.
    marks: Vec<i32>,
    heads: Vec<Vec<P>>,
    styles: Vec<S>,
    fonts: Vec<(&'static str, u8)>,
    /// The end of each section in the main text, and its settings.
    sections: Vec<(i32, Vec<u8>)>,
    dop: Vec<u8>,
    /// Bytes behind the text, for pictures.
    data: Vec<u8>,
    /// The order of the text in the file, for a fast save: first letter, end, short setting.
    pieces: Vec<(usize, usize, u16)>,
}

/// The place of `data` in the file.
const DATA: usize = 0x200;

impl File {
    fn build(&self) -> Vec<u8> {
        let mut w = vec![0u8; DATA];
        let put16 = |w: &mut Vec<u8>, at: usize, v: usize| w[at..at + 2].copy_from_slice(&(v as u16).to_le_bytes());
        let put32 = |w: &mut Vec<u8>, at: usize, v: usize| w[at..at + 4].copy_from_slice(&(v as u32).to_le_bytes());
        put16(&mut w, 0, if self.word1 { 0xA59B } else { 0xA5DB });
        put16(&mut w, 2, if self.word1 { 33 } else { 45 });
        put16(&mut w, 6, if self.lid == 0 { 0x409 } else { usize::from(self.lid) });
        w.extend(&self.data);
        // The stories: main, notes, headers.
        let guard = || vec![p(b"")];
        let notes: Vec<P> = if self.notes.is_empty() { vec![] } else { self.notes.concat().into_iter().chain(guard()).collect() };
        let heads: Vec<P> = if self.heads.is_empty() { vec![] } else { self.heads.concat().into_iter().chain(guard()).collect() };
        let len = |l: &[P]| l.iter().map(|q| q.parts.iter().map(|t| t.0.len()).sum::<usize>() + if ends_itself(q) { 0 } else { 2 }).sum::<usize>();
        put32(&mut w, 0x34, len(&self.main));
        put32(&mut w, 0x38, len(&notes));
        put32(&mut w, 0x3C, len(&heads));
        // The text, its letters and its paragraphs.
        let (mut text, mut letters, mut paras) = (Vec::new(), Vec::new(), Vec::new());
        for q in self.main.iter().chain(&notes).chain(&heads) {
            for (k, (t, look)) in q.parts.iter().enumerate() {
                text.extend(t);
                if k + 1 == q.parts.len() && !ends_itself(q) {
                    text.extend(b"\r\n");
                }
                letters.push((text.len(), look.clone()));
            }
            // The style, six bytes of the height, the settings; the length is in words.
            let mut s = vec![q.style, 0, 0, 0, 0, 0, 0];
            s.extend(&q.set);
            if s.len() % 2 == 1 {
                s.push(0);
            }
            paras.push((text.len(), s));
        }
        // A fast save has the text in another order.
        let at = w.len();
        put32(&mut w, 0x18, at);
        put32(&mut w, 0x1C, at + text.len());
        w.extend(&text);
        let add = |w: &mut Vec<u8>, entry: usize, b: &[u8]| {
            // Word 1 has no name of a printer and no printer settings for wide pages.
            let entry = if self.word1 { entry - usize::from(entry > 27) - usize::from(entry > 29) } else { entry };
            let from = w.len();
            put32(w, 0x58 + entry * 6, from);
            put16(w, 0x5C + entry * 6, b.len());
            w.extend(b);
        };
        for (entry, list, words) in [(12usize, &letters, false), (13, &paras, true)] {
            let (mut first, mut pages) = (vec![at], Vec::new());
            for group in list.chunks(12) {
                w.resize(w.len().div_ceil(512) * 512, 0);
                let page = w.len();
                w.resize(page + 512, 0);
                let (n, mut low, mut from) = (group.len(), 511, *first.last().unwrap());
                for (k, (end, set)) in group.iter().enumerate() {
                    put32(&mut w, page + k * 4, from);
                    from = at + end;
                    put32(&mut w, page + k * 4 + 4, from);
                    if set.is_empty() {
                        continue;
                    }
                    low = (low - 1 - set.len()) & !1;
                    w[page + low] = (if words { set.len() / 2 } else { set.len() }) as u8;
                    w[page + low + 1..page + low + 1 + set.len()].copy_from_slice(set);
                    w[page + (n + 1) * 4 + k] = (low / 2) as u8;
                }
                w[page + 511] = n as u8;
                first.push(from);
                pages.push((page / 512) as u16);
            }
            let b: Vec<u8> = first.iter().flat_map(|f| (*f as u32).to_le_bytes()).chain(pages.iter().flat_map(|p| p.to_le_bytes())).collect();
            add(&mut w, entry, &b);
        }
        // The styles: names, letters, paragraphs, then the next one and the one below.
        let low = self.styles.iter().map(|s| s.0).filter(|s| *s >= 222).min().map_or(0, |s| 256 - usize::from(s));
        let high = self.styles.iter().map(|s| s.0).filter(|s| *s < 222).max().map_or(0, |s| usize::from(s) + 1);
        let of = |k: usize| self.styles.iter().find(|s| usize::from(s.0) == (k + 256 - low) % 256);
        let (mut names, mut look, mut set, mut next) = (vec![], vec![], vec![], vec![]);
        for k in 0..low + high {
            match of(k) {
                Some(s) => {
                    names.push(s.1.map_or(0, str::len) as u8);
                    names.extend(s.1.unwrap_or("").bytes());
                    look.push(s.2.len() as u8);
                    look.extend(&s.2);
                    set.push(7 + s.3.len() as u8);
                    set.extend([s.0, 0, 0, 0, 0, 0, 0]);
                    set.extend(&s.3);
                    next.extend([0, s.4]);
                }
                None => {
                    names.push(255);
                    look.push(255);
                    set.push(255);
                    next.extend([0, 222]);
                }
            }
        }
        if low + high > 0 {
            let mut b = (low as u16).to_le_bytes().to_vec();
            for l in [&names, &look, &set] {
                b.extend((l.len() as u16 + 2).to_le_bytes());
                b.extend(l);
            }
            b.extend(((low + high) as u16).to_le_bytes());
            b.extend(&next);
            add(&mut w, 1, &b);
        }
        if !self.fonts.is_empty() {
            let mut b = vec![0u8, 0];
            for (name, set) in &self.fonts {
                let mut f = if self.word1 { vec![0x12] } else { vec![0x16, *set] };
                f.extend(name.bytes());
                f.push(0);
                if self.word1 {
                    f.push(*set);
                }
                b.push(f.len() as u8);
                b.extend(f);
            }
            let n = (b.len() as u16).to_le_bytes();
            b[..2].copy_from_slice(&n);
            add(&mut w, 15, &b);
        }
        if !self.sections.is_empty() {
            let mut b: Vec<u8> = [0i32].iter().copied().chain(self.sections.iter().map(|s| s.0)).flat_map(i32::to_le_bytes).collect();
            for (_, s) in &self.sections {
                let from = w.len() as u32;
                w.push(s.len() as u8);
                w.extend(s);
                b.extend([0, 0]);
                b.extend(if s.is_empty() { u32::MAX } else { from }.to_le_bytes());
            }
            add(&mut w, 6, &b);
        }
        let ends = |l: &[Vec<P>]| {
            let mut cps = vec![0usize];
            for s in l {
                cps.push(cps[cps.len() - 1] + len(s));
            }
            cps.push(cps[cps.len() - 1] + 2);
            cps.iter().flat_map(|c| (*c as u32).to_le_bytes()).collect::<Vec<u8>>()
        };
        if !self.notes.is_empty() {
            let b: Vec<u8> = self.marks.iter().copied().chain([len(&self.main) as i32]).flat_map(i32::to_le_bytes).chain(self.marks.iter().flat_map(|_| [1, 0])).collect();
            add(&mut w, 2, &b);
            add(&mut w, 3, &ends(&self.notes));
        }
        if !self.heads.is_empty() {
            add(&mut w, 11, &ends(&self.heads));
        }
        if !self.dop.is_empty() {
            add(&mut w, 31, &self.dop);
        }
        if !self.pieces.is_empty() {
            let (mut cps, mut rest, mut cp) = (vec![0u32], Vec::new(), 0);
            for (from, to, prm) in &self.pieces {
                cp += to - from;
                cps.push(cp as u32);
                rest.extend([0, 0]);
                rest.extend(((at + from) as u32).to_le_bytes());
                rest.extend(prm.to_le_bytes());
            }
            let list: Vec<u8> = cps.iter().flat_map(|c| c.to_le_bytes()).chain(rest).collect();
            let mut b = vec![2u8];
            b.extend((list.len() as u16).to_le_bytes());
            b.extend(list);
            add(&mut w, 33, &b);
        }
        w
    }

    fn read(&self) -> Doc {
        read_doc(&self.build()).unwrap()
    }
}

/// A cell, a row and a page break end with a sign of their own.
fn ends_itself(q: &P) -> bool {
    q.parts.last().is_some_and(|t| matches!(t.0.last(), Some(7 | 12)))
}

fn normal() -> S {
    (0, None, vec![], vec![], 222)
}

fn two(v: i16) -> [u8; 2] {
    v.to_le_bytes()
}

/// A setting of one byte number and a value of two bytes.
fn with(op: u8, v: i16) -> Vec<u8> {
    vec![op, two(v)[0], two(v)[1]]
}

fn words(d: &Doc) -> Vec<String> {
    d.paras.iter().map(Para::text).collect()
}

#[test]
fn letters_of_a_word_2_file_have_their_looks() {
    // Flags, what is told (font, size, underline, colour, place), font, size in half points, spacing, underline and colour, place.
    let f = File {
        fonts: vec![("Times New Roman", 0), ("Arial", 0)],
        styles: vec![normal()],
        main: vec![
            p(b"Plain ").and(b"bold", &[1]).and(b" ital", &[2]).and(b" big", &[0, 0, 6, 0, 1, 0, 40, 0]).and(b" red", &[0, 0, 1, 0, 0, 0, 0, 0, 0, 6]).and(b" line", &[0, 0, 8, 0, 0, 0, 0, 0, 0, 0x20]),
            p(b"x").and(b"2", &[0, 0, 16, 0, 0, 0, 0, 0, 0, 0, 6]).and(b"caps", &[0x40]).and(b"gone", &[0, 4]).and(b"secret", &[0x80]),
        ],
        ..File::default()
    };
    let d = f.read();
    assert_eq!(words(&d)[0], "Plain bold ital big red line");
    let run = |k: usize, t: &str| d.paras[k].runs.iter().find(|r| r.text.trim() == t).unwrap_or_else(|| panic!("{t}: {:?}", d.paras[k].runs)).clone();
    assert!(run(0, "bold").b && !run(0, "Plain").b && run(0, "ital").i);
    assert_eq!((run(0, "big").size, run(0, "big").font.as_deref()), (20.0, Some("Arial")));
    assert_eq!(run(0, "red").color as u32 & 0xFF_FFFF, 0xFF_0000);
    assert!(run(0, "line").u);
    assert!(run(1, "2").va > 0, "{:?}", run(1, "2"));
    assert!(run(1, "caps").caps && run(1, "gone").strike && run(1, "secret").hidden);
}

#[test]
fn styles_of_a_word_2_file_are_kept() {
    let f = File {
        fonts: vec![("Times New Roman", 0), ("Arial", 0)],
        styles: vec![normal(), (254, None, vec![1, 0, 6, 0, 1, 0, 28, 0], with(21, 240), 0), (1, Some("Address"), vec![2], with(17, 720), 0)],
        main: vec![p(b"Title").and(b" light", &[1]).style(254), p(b"Street").style(1), p(b"Text")],
        ..File::default()
    };
    let d = f.read();
    assert_eq!(words(&d), ["Title light", "Street", "Text"]);
    assert_eq!(d.paras[0].style, PStyle::H1);
    // Bold letters in a bold style are not bold.
    let light = d.paras[0].runs.iter().find(|r| r.text == " light").unwrap();
    assert!(!light.b && light.off & documents_core::doc::Run::NOT_BOLD != 0, "{light:?}");
    let h = d.looks.style(PStyle::H1).unwrap();
    assert_eq!((h.size_pt, h.bold), (14.0, true), "{h:?}");
    assert_eq!(d.paras[1].style_id.as_deref(), Some("Address"));
    let a = &d.looks.by_id.iter().find(|l| l.0 == "Address").unwrap().1;
    assert!(a.italic, "{a:?}");
    assert_eq!(d.paras[2].style, PStyle::Body);
}

#[test]
fn paragraphs_of_a_word_2_file_have_their_places_lines_and_tabs() {
    let tabs: Vec<u8> = [vec![15u8, 8, 0, 2], two(1440).to_vec(), two(4320).to_vec(), vec![0, 2]].concat();
    let f = File {
        styles: vec![normal()],
        main: vec![
            p(b"Middle").set(&[5, 1]).set(&with(17, 720)).set(&with(19, -360)).set(&with(16, 1440)).set(&with(21, 120)).set(&with(22, 240)),
            p(b"Fixed").set(&with(20, -300)),
            p(b"Least").set(&with(20, 480)),
            // A line under it, of 1.5 points, and a light background; kept with the next.
            p(b"Lined").set(&with(40, 0x000A)).set(&with(47, 0x0200)).set(&[8, 1]),
            p(b"a\tb\tc").set(&tabs),
            p(b"New page").set(&[9, 1]),
        ],
        ..File::default()
    };
    let d = f.read();
    let g = |k: usize| d.paras[k].geo.as_deref().unwrap_or_else(|| panic!("{k}: {:?}", d.paras[k]));
    assert_eq!(d.paras[0].align, 1);
    assert_eq!((g(0).left, g(0).right, d.paras[0].before, d.paras[0].after), (Some(36.0), Some(72.0), Some(6.0), Some(12.0)));
    assert!(matches!(g(1).line, Some(geo::LineRule::Exact(v)) if (v - 15.0).abs() < 0.01), "{:?}", g(1).line);
    assert!(matches!(g(2).line, Some(geo::LineRule::AtLeast(v)) if (v - 24.0).abs() < 0.01), "{:?}", g(2).line);
    assert!(g(3).rules[2].is_some_and(|r| (r.width - 1.5).abs() < 0.01), "{:?}", g(3).rules);
    let stops: Vec<f32> = g(4).stops.iter().map(|s| s.at).collect();
    assert_eq!(stops, [72.0, 216.0]);
    assert!(d.paras[5].page_break);
}

#[test]
fn a_table_of_a_word_2_file_is_a_table() {
    let line = two(0x0009);
    let cell: Vec<u8> = [vec![0, 0], line.to_vec(), line.to_vec(), line.to_vec(), line.to_vec()].concat();
    let def: Vec<u8> = [vec![2u8], [0i16, 1440, 4320].iter().flat_map(|v| v.to_le_bytes()).collect(), cell.repeat(2)].concat();
    let row = [vec![24u8, 1, 25, 1, 154], (def.len() as u16 + 1).to_le_bytes().to_vec(), def].concat();
    let c = |t: &[u8]| p(t).set(&[24, 1]);
    let f = File { styles: vec![normal()], main: vec![p(b"Before"), c(b"A\x07"), c(b"B\x07"), p(b"\x07").set(&row), c(b"C\x07"), c(b"D\x07"), p(b"\x07").set(&row), p(b"After")], ..File::default() };
    let d = f.read();
    let t = d.paras.iter().find_map(|q| q.table.as_ref()).unwrap();
    assert_eq!(t.rows, [["A", "B"], ["C", "D"]]);
let lines = &t.place.as_deref().unwrap().edges;
    assert_eq!(lines.len(), 4);
    assert!(lines.iter().all(|(_, e)| e.iter().all(|e| e.is_some_and(|e| (e.width - 0.75).abs() < 0.01))), "{lines:?}");
    assert!((t.widths[1] / t.widths[0] - 2.0).abs() < 0.01, "{:?}", t.widths);
    assert_eq!((words(&d)[0].as_str(), d.paras.last().unwrap().text().as_str()), ("Before", "After"));
}

#[test]
fn pages_headers_and_notes_of_a_word_2_file_are_there() {
    // An upper header and a footer of each page; the paper on its side.
    let page = [vec![128u8, 0x0A, 137, 2], with(139, 15840), with(140, 12240), with(141, 720), with(142, 1080), with(143, 1440), with(144, 2160)].concat();
    let f = File {
        styles: vec![normal()],
        main: vec![p(b"See").and(b"\x02", &[0, 2]).and(b" below", &[])],
        marks: vec![3],
        notes: vec![vec![p(b"\x02").look(&[0, 2]).and(b" The note", &[])]],
        heads: vec![vec![p(b"Top")], vec![p(b"Page \x13 PAGE \x141\x15")]],
        sections: vec![(12, page)],
        ..File::default()
    };
    let d = f.read();
    let s = &d.looks.page;
    assert_eq!((s.w, s.h, s.left, s.right, s.top, s.bottom), (792.0, 612.0, 36.0, 54.0, 72.0, 108.0));
    assert!(d.header.contains("Top"), "{}", d.header);
    assert!(d.footer.contains("Page"), "{}", d.footer);
    assert_eq!(d.footnotes.len(), 1);
    assert!(d.footnotes[0].contains("The note"), "{:?}", d.footnotes);
    assert!(!d.paras[0].text().contains("The note"));
    assert_eq!(d.paras.len(), 1, "{:?}", words(&d));
}

#[test]
fn a_picture_in_a_word_2_file_shows() {
    // The head of the picture: its length, the length of the head, the kind, and the size; then a drawing with one box.
    let mut drawing: Vec<u8> = vec![1, 0, 9, 0, 0, 3];
    let records: Vec<u8> = [vec![7u8, 0, 0, 0, 0x1B, 4], two(900).to_vec(), two(900).to_vec(), two(100).to_vec(), two(100).to_vec(), vec![3, 0, 0, 0, 0, 0]].concat();
    drawing.extend(((18 + records.len()) as u32 / 2).to_le_bytes());
    drawing.extend([0, 0]);
    drawing.extend(7u32.to_le_bytes());
    drawing.extend([0, 0]);
    drawing.extend(records);
    for kind in [7u8, 8] {
        let mut b = ((58 + drawing.len()) as u32).to_le_bytes().to_vec();
        b.extend([58, 0, kind, 0]);
        b.resize(0x1C, 0);
        for v in [1440i16, 720, 1000, 1000] {
            b.extend(two(v));
        }
        b.resize(58, 0);
        b.extend(&drawing);
        let look = [vec![0u8, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 9, 4], (DATA as u32).to_le_bytes().to_vec()].concat();
        let f = File { styles: vec![normal()], main: vec![p(b"\x01").look(&look), p(b"End")], data: b, ..File::default() };
        let d = f.read();
        let image = d.paras.iter().any(|q| q.image.is_some()) || d.paras.iter().any(|q| q.runs.iter().any(|r| r.art.is_some() || r.object.is_some()));
        assert!(image, "kind {kind}: {:?}", d.paras);
    }
}

#[test]
fn a_word_2_file_of_a_fast_save_has_its_text_in_order() {
    // "World\r\n" comes first in the file, and a short setting makes it bold.
    let bold = 60u16 << 1 | 1 << 8;
    let f = File { styles: vec![normal()], main: vec![p(b"World"), p(b"Hello")], pieces: vec![(7, 14, 0), (0, 7, bold)], ..File::default() };
    let d = f.read();
    assert_eq!(words(&d), ["Hello", "World"]);
    assert!(d.paras[1].runs[0].b && !d.paras[0].runs[0].b, "{:?}", d.paras);
}

#[test]
fn a_word_2_file_in_russian_shows_its_letters() {
    let ru: Vec<u8> = "Привет".chars().map(|c| 0xC0 + (c as u32 - 0x410) as u8).collect();
    let f = File { fonts: vec![("Times New Roman Cyr", 204)], styles: vec![normal()], main: vec![p(&ru)], ..File::default() };
    let told = File { main: vec![p(&ru).look(&[0, 0, 2, 0, 0, 0])], ..f };
    assert_eq!(words(&told.read()), ["Привет"]);
    let by_language = File { lid: 0x419, styles: vec![normal()], main: vec![p(&ru)], ..File::default() };
    assert_eq!(words(&by_language.read()), ["Привет"]);
}

#[test]
fn a_word_1_file_has_its_looks_and_its_page() {
    // The letters have a shorter form: flags, what is told, the font, the size. The page is a setting of the document.
    let mut dop = vec![0x22u8, 0, 2, 0, 3, 3, 4, 0, 0, 0];
    for v in [16840i16, 11907, 1418, 1134, 1134, 1134, 0, 709] {
        dop.extend(two(v));
    }
    let f = File {
        word1: true,
        fonts: vec![("Tms Rmn", 0), ("Helv", 0)],
        styles: vec![normal(), (254, None, vec![1, 0x10, 0, 0, 28], vec![], 0)],
        main: vec![p(b"Title").style(254), p(b"Plain ").look(&[0, 0x10, 0, 0, 24]).and(b"bold", &[1, 0x18, 1, 0, 32]).and(b" gone", &[4]).set(&with(20, 240))],
        sections: vec![(25, vec![])],
        dop,
        ..File::default()
    };
    let d = f.read();
    assert_eq!(words(&d), ["Title", "Plain bold gone"]);
    assert_eq!(d.paras[0].style, PStyle::H1);
    let r = &d.paras[1].runs;
    assert_eq!((r[0].size, r[1].size, r[1].b, r[1].font.as_deref()), (12.0, 16.0, true, Some("Helv")));
    assert!(r[2].strike);
    let s = &d.looks.page;
    let near = |a: f32, b: f32| (a - b).abs() < 0.1;
    assert!(near(s.w, 595.35) && near(s.h, 842.0) && near(s.top, 70.9) && near(s.left, 56.7) && near(s.bottom, 56.7) && near(s.right, 56.7), "{s:?}");
}

#[test]
fn a_damaged_word_2_file_never_stops_the_app() {
    let f = File {
        fonts: vec![("Arial", 0)],
        styles: vec![normal(), (254, None, vec![1], vec![], 0)],
        main: vec![p(b"One").style(254), p(b"Two").set(&with(17, 720))],
        heads: vec![vec![p(b"Top")]],
        sections: vec![(10, vec![128, 2])],
        pieces: vec![(0, 10, 0)],
        ..File::default()
    };
    let b = f.build();
    for n in (0..b.len()).step_by(7) {
        let _ = read_doc(&b[..n]);
    }
    // Each byte of the head and of the lists, with three bad values.
    for k in (0x18..0x160).chain(DATA..b.len()).filter(|k| *k < 0x160 || b[*k] != 0 || k % 16 == 0) {
        for v in [0xFF, 0x80, 1] {
            let mut c = b.clone();
            c[k] = v;
            let _ = read_doc(&c);
        }
    }
}
