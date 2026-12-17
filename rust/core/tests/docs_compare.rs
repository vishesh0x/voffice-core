//! Tests of Compare documents (docs::compare).
use documents_core::docs::compare::{accept_all, compare, compare_text, reject_all};
use documents_core::docs::*;
use std::time::Instant;

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
    fn below(&mut self, n: usize) -> usize { (self.next() % n.max(1) as u64) as usize }
    fn chance(&mut self, pct: u64) -> bool { self.next() % 100 < pct }
}

const WORDS: &[&str] = &[
    "the", "quick", "brown", "fox", "jumps", "over", "lazy", "dog", "report", "budget", "plan", "team", "review", "draft",
    "मैं", "घर", "जा", "रहा", "हूँ", "बाज़ार", "किताब", "पढ़ना", "我们", "今天", "学校", "老师", "朋友", "café", "naïve", "42", "x",
];
const PUNCT: &[&str] = &[",", ".", ";", "!", "?", "—", "。", "、"];

fn rand_text(rng: &mut Rng, words: usize) -> String {
    let mut s = String::new();
    for i in 0..words {
        if i > 0 { s.push_str(if rng.chance(5) { "  " } else { " " }); }
        s.push_str(WORDS[rng.below(WORDS.len())]);
        if rng.chance(10) { s.push_str(PUNCT[rng.below(PUNCT.len())]); }
    }
    s
}

/// Splits text into runs with random formatting (at char boundaries).
fn rand_runs(rng: &mut Rng, text: &str) -> Vec<Run> {
    let chars: Vec<char> = text.chars().collect();
    let mut runs = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let len = 1 + rng.below(12);
        let end = (i + len).min(chars.len());
        let t: String = chars[i..end].iter().collect();
        runs.push(Run { text: t, bold: rng.chance(25), italic: rng.chance(15), color: if rng.chance(10) { 0xffff0000 } else { 0 },
            ..Default::default() });
        i = end;
    }
    runs
}

fn rand_para(rng: &mut Rng) -> Paragraph {
    if rng.chance(5) { return Paragraph::default(); }
    let n = 1 + rng.below(14);
    let t = rand_text(rng, n);
    let style = if rng.chance(10) { ParaStyle::Heading(1 + rng.below(3) as u8) } else { ParaStyle::Body };
    Paragraph { style, runs: rand_runs(rng, &t), ..Default::default() }
}

fn rand_table(rng: &mut Rng, rows: usize, cols: usize) -> Table {
    Table {
        rows: (0..rows).map(|_| TableRow { cells: (0..cols).map(|_| Cell { paras: vec![rand_para(rng)], ..Default::default() }).collect(), ..Default::default() }).collect(),
        ..Default::default()
    }
}

fn rand_doc(rng: &mut Rng, n: usize) -> Document {
    let mut d = Document::default();
    for _ in 0..n {
        if rng.chance(4) { let (rows, cols) = (1 + rng.below(3), 1 + rng.below(3)); d.blocks.push(Block::Table(rand_table(rng, rows, cols))); }
        else { d.blocks.push(Block::Para(rand_para(rng))); }
    }
    d
}

/// Changes a paragraph's words: replace, insert or delete a few, or reformat a run.
fn edit_para(rng: &mut Rng, p: &mut Paragraph) {
    let text = p.text();
    let mut words: Vec<String> = text.split(' ').map(|s| s.to_string()).collect();
    match rng.below(4) {
        0 => { let i = rng.below(words.len()); words[i] = WORDS[rng.below(WORDS.len())].to_string(); }
        1 => { let i = rng.below(words.len() + 1); let k = 1 + rng.below(3); words.insert(i, rand_text(rng, k)); }
        2 => { if words.len() > 1 { let i = rng.below(words.len()); words.remove(i); } }
        _ => {
            if !p.runs.is_empty() { let i = rng.below(p.runs.len()); p.runs[i].bold = !p.runs[i].bold; p.runs[i].underline = Underline::Single; }
            return;
        }
    }
    let t = words.join(" ");
    p.runs = rand_runs(rng, &t);
}

fn edit_doc(rng: &mut Rng, d: &Document, edits: usize) -> Document {
    let mut r = d.clone();
    for _ in 0..edits {
        let n = r.blocks.len();
        match rng.below(7) {
            0 => { let i = rng.below(n + 1); let p = rand_para(rng); r.blocks.insert(i, Block::Para(p)); }
            1 => { if n > 0 { r.blocks.remove(rng.below(n)); } }
            2 => { if n > 1 { let b = r.blocks.remove(rng.below(n)); let j = rng.below(n); r.blocks.insert(j, b); } }
            3 => { let i = rng.below(n + 1); let t = rand_table(rng, 2, 2); r.blocks.insert(i, Block::Table(t)); }
            _ => {
                if n == 0 { continue; }
                let i = rng.below(n);
                match &mut r.blocks[i] {
                    Block::Para(p) => edit_para(rng, p),
                    Block::Table(t) => {
                        if rng.chance(20) {
                            t.rows.push(TableRow { cells: vec![Cell::with_text("new row")], ..Default::default() });
                        } else {
                            let ri = rng.below(t.rows.len());
                            let ci = rng.below(t.rows[ri].cells.len());
                            let cell = &mut t.rows[ri].cells[ci];
                            if rng.chance(30) { cell.paras.push(rand_para(rng)); } else { edit_para(rng, &mut cell.paras[0]); }
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    r
}

fn texts(d: &Document) -> Vec<String> { d.all_paragraphs().iter().map(|p| p.text()).collect() }

fn doc_of(paras: &[&str]) -> Document {
    Document { blocks: paras.iter().map(|t| Block::Para(Paragraph::new(ParaStyle::Body, t))).collect(), ..Default::default() }
}

fn para_at(d: &Document, i: usize) -> &Paragraph {
    match &d.blocks[i] { Block::Para(p) => p, b => panic!("block {i} is not a paragraph: {b:?}") }
}

fn runs_of(p: &Paragraph) -> Vec<(u8, &str)> { p.runs.iter().map(|r| (r.rev, r.text.as_str())).collect() }

fn check_round_trip(o: &Document, r: &Document) {
    let res = compare(o, r, "Tester");
    let acc = accept_all(&res.doc);
    assert_eq!(acc.blocks, accept_all(r).blocks, "accept all must give the revised document");
    let rej = reject_all(&res.doc);
    assert_eq!(texts(&rej), texts(o), "reject all must give the original text");
}

#[test]
fn identical_documents_have_no_changes() {
    let mut rng = Rng(7);
    let d = rand_doc(&mut rng, 40);
    let res = compare(&d, &d, "A");
    assert_eq!((res.insertions, res.deletions, res.changed_paragraphs), (0, 0, 0));
    assert!(res.doc.all_paragraphs().iter().all(|p| p.runs.iter().all(|r| r.rev == 0)));
    assert_eq!(texts(&res.doc), texts(&d));
}

#[test]
fn word_changed_in_the_middle() {
    let o = doc_of(&["Intro.", "The quick brown fox jumps over the dog.", "End."]);
    let r = doc_of(&["Intro.", "The quick red fox jumps over the dog.", "End."]);
    let res = compare(&o, &r, "A");
    assert_eq!(res.doc.blocks.len(), 3);
    assert_eq!(runs_of(para_at(&res.doc, 1)), vec![(0, "The quick "), (2, "brown"), (1, "red"), (0, " fox jumps over the dog.")]);
    assert_eq!((res.insertions, res.deletions, res.changed_paragraphs), (1, 1, 1));
    check_round_trip(&o, &r);
}

#[test]
fn neighbouring_word_changes_read_as_one_edit() {
    assert_eq!(compare_text("the quick brown fox", "the slow red fox"),
        vec![(0, "the ".into()), (2, "quick brown".into()), (1, "slow red".into()), (0, " fox".into())]);
}

#[test]
fn paragraph_inserted_deleted_and_moved() {
    let o = doc_of(&["Alpha one.", "Beta two.", "Gamma three.", "Delta four."]);
    // Inserted.
    let r = doc_of(&["Alpha one.", "New paragraph here.", "Beta two.", "Gamma three.", "Delta four."]);
    let res = compare(&o, &r, "A");
    assert_eq!(res.doc.blocks.len(), 5);
    assert_eq!(runs_of(para_at(&res.doc, 1)), vec![(1, "New paragraph here.")]);
    assert_eq!((res.insertions, res.deletions, res.changed_paragraphs), (1, 0, 1));
    check_round_trip(&o, &r);
    // Deleted.
    let r = doc_of(&["Alpha one.", "Gamma three.", "Delta four."]);
    let res = compare(&o, &r, "A");
    assert_eq!(res.doc.blocks.len(), 4);
    assert_eq!(runs_of(para_at(&res.doc, 1)), vec![(2, "Beta two.")]);
    assert_eq!((res.insertions, res.deletions, res.changed_paragraphs), (0, 1, 1));
    assert_eq!(texts(&accept_all(&res.doc)), texts(&r));
    check_round_trip(&o, &r);
    // Moved: deleted where it was, inserted where it is now.
    let r = doc_of(&["Alpha one.", "Gamma three.", "Delta four.", "Beta two."]);
    let res = compare(&o, &r, "A");
    assert_eq!(res.doc.blocks.len(), 5);
    assert_eq!(runs_of(para_at(&res.doc, 1)), vec![(2, "Beta two.")]);
    assert_eq!(runs_of(para_at(&res.doc, 4)), vec![(1, "Beta two.")]);
    check_round_trip(&o, &r);
}

#[test]
fn empty_paragraphs_inserted_and_deleted() {
    let o = doc_of(&["One.", "", "Two."]);
    let r = doc_of(&["One.", "Two.", "", ""]);
    let res = compare(&o, &r, "A");
    check_round_trip(&o, &r);
    assert_eq!(texts(&accept_all(&res.doc)), vec!["One.", "Two.", "", ""]);
    assert_eq!(texts(&reject_all(&res.doc)), vec!["One.", "", "Two."]);
}

#[test]
fn formatting_kept_from_each_side() {
    let o = Document { blocks: vec![Block::Para(Paragraph { runs: vec![
        Run::new("Hello "), Run { text: "old".into(), italic: true, ..Default::default() }, Run::new(" world"),
    ], ..Default::default() })], ..Default::default() };
    let r = Document { blocks: vec![Block::Para(Paragraph { style: ParaStyle::Heading(2), runs: vec![
        Run { text: "Hello ".into(), color: 0xff0000ff, ..Default::default() },
        Run { text: "new".into(), bold: true, ..Default::default() }, Run::new(" world"),
    ], ..Default::default() })], ..Default::default() };
    let res = compare(&o, &r, "A");
    let p = para_at(&res.doc, 0);
    assert_eq!(p.style, ParaStyle::Heading(2));
    assert_eq!(runs_of(p), vec![(0, "Hello "), (2, "old"), (1, "new"), (0, " world")]);
    assert_eq!(p.runs[0].color, 0xff0000ff, "unchanged text takes the revised format");
    assert!(p.runs[1].italic && !p.runs[1].bold, "deleted text keeps the original format");
    assert!(p.runs[2].bold && !p.runs[2].italic, "inserted text keeps the revised format");
    check_round_trip(&o, &r);
}

#[test]
fn formatting_only_change_is_not_a_text_change() {
    let o = doc_of(&["Same words here."]);
    let mut r = o.clone();
    if let Block::Para(p) = &mut r.blocks[0] { p.runs[0].bold = true; }
    let res = compare(&o, &r, "A");
    assert_eq!((res.insertions, res.deletions, res.changed_paragraphs), (0, 0, 0));
    assert!(para_at(&res.doc, 0).runs[0].bold);
}

#[test]
fn hindi_text() {
    assert_eq!(compare_text("मैं घर जा रहा हूँ।", "मैं बाज़ार जा रहा हूँ।"),
        vec![(0, "मैं ".into()), (2, "घर".into()), (1, "बाज़ार".into()), (0, " जा रहा हूँ।".into())]);
    // A vowel sign change replaces the whole word, never part of a letter.
    assert_eq!(compare_text("किताब पढ़ना", "किताबें पढ़ना"),
        vec![(2, "किताब".into()), (1, "किताबें".into()), (0, " पढ़ना".into())]);
    let o = doc_of(&["नमस्ते दुनिया", "यह पहला अनुच्छेद है।"]);
    let r = doc_of(&["नमस्ते दुनिया", "यह दूसरा अनुच्छेद है।"]);
    let res = compare(&o, &r, "A");
    assert_eq!(runs_of(para_at(&res.doc, 1)), vec![(0, "यह "), (2, "पहला"), (1, "दूसरा"), (0, " अनुच्छेद है।")]);
    check_round_trip(&o, &r);
}

#[test]
fn chinese_text() {
    assert_eq!(compare_text("我今天去学校。", "我明天去学校。"),
        vec![(0, "我".into()), (2, "今".into()), (1, "明".into()), (0, "天去学校。".into())]);
    let o = doc_of(&["我们的老师很好。"]);
    let r = doc_of(&["我们的新老师很好！"]);
    let res = compare(&o, &r, "A");
    assert_eq!(runs_of(para_at(&res.doc, 0)), vec![(0, "我们的"), (1, "新"), (0, "老师很好"), (2, "。"), (1, "！")]);
    check_round_trip(&o, &r);
}

#[test]
fn compare_text_pieces_rebuild_both_sides() {
    let mut rng = Rng(99);
    for _ in 0..200 {
        let k = rng.below(30);
        let a = rand_text(&mut rng, k);
        let mut p = Paragraph { runs: vec![Run::new(a.clone())], ..Default::default() };
        if !a.is_empty() { edit_para(&mut rng, &mut p); }
        let b = p.text();
        let pieces = compare_text(&a, &b);
        let ra: String = pieces.iter().filter(|x| x.0 != 1).map(|x| x.1.as_str()).collect();
        let rb: String = pieces.iter().filter(|x| x.0 != 2).map(|x| x.1.as_str()).collect();
        assert_eq!(ra, a);
        assert_eq!(rb, b);
        assert!(pieces.iter().all(|x| !x.1.is_empty()));
    }
    assert!(compare_text("", "").is_empty());
    assert_eq!(compare_text("", "new"), vec![(1, "new".into())]);
    assert_eq!(compare_text("old", ""), vec![(2, "old".into())]);
}

#[test]
fn tables_cell_by_cell_or_whole() {
    let t1 = Table { rows: vec![
        TableRow { cells: vec![Cell::with_text("Name"), Cell::with_text("Price")], ..Default::default() },
        TableRow { cells: vec![Cell::with_text("Apple"), Cell::with_text("10 rupees")], ..Default::default() },
    ], ..Default::default() };
    let mut t2 = t1.clone();
    t2.rows[1].cells[1] = Cell::with_text("12 rupees");
    let o = Document { blocks: vec![Block::Para(Paragraph::new(ParaStyle::Body, "Prices")), Block::Table(t1.clone())], ..Default::default() };
    let r = Document { blocks: vec![Block::Para(Paragraph::new(ParaStyle::Body, "Prices")), Block::Table(t2)], ..Default::default() };
    let res = compare(&o, &r, "A");
    assert_eq!(res.doc.blocks.len(), 2);
    let Block::Table(t) = &res.doc.blocks[1] else { panic!("table expected") };
    assert_eq!(runs_of(&t.rows[1].cells[1].paras[0]), vec![(2, "10"), (1, "12"), (0, " rupees")]);
    assert_eq!(runs_of(&t.rows[1].cells[0].paras[0]), vec![(0, "Apple")]);
    assert_eq!(res.changed_paragraphs, 1);
    check_round_trip(&o, &r);

    // A new row: different shape, so the old table is deleted and the new one inserted.
    let mut t3 = t1.clone();
    t3.rows.push(TableRow { cells: vec![Cell::with_text("Pear"), Cell::with_text("8 rupees")], ..Default::default() });
    let r = Document { blocks: vec![Block::Para(Paragraph::new(ParaStyle::Body, "Prices")), Block::Table(t3)], ..Default::default() };
    let res = compare(&o, &r, "A");
    assert_eq!(res.doc.blocks.len(), 3);
    let (Block::Table(a), Block::Table(b)) = (&res.doc.blocks[1], &res.doc.blocks[2]) else { panic!("two tables expected") };
    assert!(a.rows.iter().flat_map(|r| &r.cells).flat_map(|c| &c.paras).all(|p| p.runs.iter().all(|r| r.rev == 2)));
    assert!(b.rows.iter().flat_map(|r| &r.cells).flat_map(|c| &c.paras).all(|p| p.runs.iter().all(|r| r.rev == 1)));
    assert_eq!((res.insertions, res.deletions), (1, 1));
    check_round_trip(&o, &r);
}

#[test]
fn images_compared_by_bytes() {
    let img = |b: &[u8], frac: f32| Block::Image(Image { bytes: b.to_vec(), ext: "png".into(), frac, alt: "Logo".into(), ..Default::default() });
    let o = Document { blocks: vec![Block::Para(Paragraph::new(ParaStyle::Body, "Top")), img(&[1, 2, 3], 0.5)], ..Default::default() };
    // Same bytes, other size: no change, the revised picture is kept.
    let r = Document { blocks: vec![Block::Para(Paragraph::new(ParaStyle::Body, "Top")), img(&[1, 2, 3], 0.8)], ..Default::default() };
    let res = compare(&o, &r, "A");
    assert_eq!((res.insertions, res.deletions), (0, 0));
    assert_eq!(res.doc.blocks[1], r.blocks[1]);
    // Other bytes: a deleted placeholder and the new picture.
    let r = Document { blocks: vec![Block::Para(Paragraph::new(ParaStyle::Body, "Top")), img(&[9, 9], 0.5)], ..Default::default() };
    let res = compare(&o, &r, "A");
    assert_eq!((res.insertions, res.deletions), (1, 1));
    assert_eq!(runs_of(para_at(&res.doc, 1)), vec![(2, "[Picture: Logo]")]);
    assert_eq!(res.doc.blocks[2], r.blocks[1]);
    assert_eq!(accept_all(&res.doc).blocks, r.blocks);
}

#[test]
fn tracked_changes_in_the_inputs_count_as_accepted() {
    let o = Document { blocks: vec![Block::Para(Paragraph { runs: vec![
        Run::new("Keep "), Run { text: "gone ".into(), rev: 2, ..Default::default() }, Run { text: "this".into(), rev: 1, ..Default::default() },
    ], ..Default::default() })], ..Default::default() };
    let r = doc_of(&["Keep this"]);
    let res = compare(&o, &r, "A");
    assert_eq!((res.insertions, res.deletions, res.changed_paragraphs), (0, 0, 0));
}

#[test]
fn accept_and_reject_round_trip_over_random_edits() {
    let mut rng = Rng(0x9e3779b97f4a7c15);
    for case in 0..300 {
        let n = 1 + rng.below(30);
        let o = rand_doc(&mut rng, n);
        let edits = 1 + rng.below(8);
        let r = edit_doc(&mut rng, &o, edits);
        let res = compare(&o, &r, "A");
        let acc = accept_all(&res.doc);
        assert_eq!(acc.blocks, accept_all(&r).blocks, "case {case}: accept all");
        let rej = reject_all(&res.doc);
        assert_eq!(texts(&rej), texts(&o), "case {case}: reject all");
        if o == r { assert_eq!(res.changed_paragraphs, 0); }
    }
}

#[test]
fn large_document_is_fast() {
    let mut rng = Rng(12345);
    let o = Document { blocks: (0..5000).map(|_| {
        let n = 5 + rng.below(20);
        Block::Para(Paragraph::new(ParaStyle::Body, &rand_text(&mut rng, n)))
    }).collect(), ..Default::default() };
    let r = edit_doc(&mut rng, &o, 250);
    let t = Instant::now();
    let res = compare(&o, &r, "A");
    let took = t.elapsed();
    assert!(took.as_secs_f64() < 2.0, "5,000 paragraphs took {took:?}");
    assert!(res.insertions + res.deletions > 0);
    assert_eq!(accept_all(&res.doc).blocks, accept_all(&r).blocks);
    assert_eq!(texts(&reject_all(&res.doc)), texts(&o));
}

#[test]
fn long_paragraph_is_fast() {
    let mut rng = Rng(777);
    let a = rand_text(&mut rng, 5000);
    let mut words: Vec<String> = a.split(' ').map(String::from).collect();
    for _ in 0..50 { let i = rng.below(words.len()); words[i] = "CHANGED".into(); }
    let b = words.join(" ");
    let t = Instant::now();
    let pieces = compare_text(&a, &b);
    let res = compare(&doc_of(&[&a]), &doc_of(&[&b]), "A");
    assert!(t.elapsed().as_secs_f64() < 2.0, "5,000 words took {:?}", t.elapsed());
    assert!(pieces.iter().filter(|p| p.0 == 1).count() <= 50);
    assert_eq!(texts(&accept_all(&res.doc)), vec![b]);
    assert_eq!(texts(&reject_all(&res.doc)), vec![a]);
}

#[test]
fn very_different_documents_fall_back_quickly() {
    let mut rng = Rng(4242);
    let mk = |rng: &mut Rng, n: usize| Document { blocks: (0..n).map(|i| {
        let w = 3 + rng.below(10);
        Block::Para(Paragraph::new(ParaStyle::Body, &format!("{i} {}", rand_text(rng, w))))
    }).collect(), ..Default::default() };
    let o = mk(&mut rng, 10_000);
    let r = mk(&mut rng, 10_000);
    let t = Instant::now();
    let res = compare(&o, &r, "A");
    assert!(t.elapsed().as_secs_f64() < 10.0, "took {:?}", t.elapsed());
    assert_eq!(accept_all(&res.doc).blocks, accept_all(&r).blocks);
    assert_eq!(texts(&reject_all(&res.doc)), texts(&o));
    // Two unrelated long texts.
    let a = rand_text(&mut rng, 20_000);
    let b = rand_text(&mut rng, 20_000);
    let t = Instant::now();
    let pieces = compare_text(&a, &b);
    assert!(t.elapsed().as_secs_f64() < 10.0, "took {:?}", t.elapsed());
    let ra: String = pieces.iter().filter(|x| x.0 != 1).map(|x| x.1.as_str()).collect();
    let rb: String = pieces.iter().filter(|x| x.0 != 2).map(|x| x.1.as_str()).collect();
    assert_eq!((ra, rb), (a, b));
}

#[test]
fn diff_is_a_longest_common_subsequence() {
    // CJK characters are one token each, so the equal pieces must hold exactly the LCS of the two strings.
    let alphabet: Vec<char> = "天地人和".chars().collect();
    let mut rng = Rng(31337);
    for _ in 0..300 {
        let a: Vec<char> = (0..rng.below(40)).map(|_| alphabet[rng.below(4)]).collect();
        let b: Vec<char> = (0..rng.below(40)).map(|_| alphabet[rng.below(4)]).collect();
        let mut f = vec![vec![0usize; b.len() + 1]; a.len() + 1];
        for i in 1..=a.len() {
            for j in 1..=b.len() {
                f[i][j] = if a[i - 1] == b[j - 1] { f[i - 1][j - 1] + 1 } else { f[i - 1][j].max(f[i][j - 1]) };
            }
        }
        let (sa, sb): (String, String) = (a.iter().collect(), b.iter().collect());
        let same: usize = compare_text(&sa, &sb).iter().filter(|p| p.0 == 0).map(|p| p.1.chars().count()).sum();
        assert_eq!(same, f[a.len()][b.len()], "{sa} / {sb}");
    }
}
