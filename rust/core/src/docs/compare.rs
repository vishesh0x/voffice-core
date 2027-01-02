//! Word's "Compare documents": the revised document with tracked changes that turn the original into it.
//!
//! Both documents are first read as if all their own tracked changes were accepted. Body blocks are then aligned with a
//! Myers diff on block keys (paragraph text, table text and shape, picture bytes...). Inside each changed stretch, deleted and
//! inserted blocks that are alike (paragraphs with word similarity of at least 0.5, tables of the same shape, shapes of the
//! same kind) are paired and compared at word level (or cell by cell); the rest become whole deleted or inserted blocks.
//!
//! The model has no tracked-change mark on a paragraph mark or on a picture, so this module uses these conventions:
//! - a paragraph whose runs all carry the same mark is a whole inserted (rev 1) or deleted (rev 2) paragraph; an empty one
//!   gets one empty run carrying the mark;
//! - a table or shape whose paragraphs are all whole deleted (or inserted) is a whole deleted (or inserted) block;
//! - a deleted picture or equation becomes a deleted paragraph ("[Picture]", "[Picture: alt]" or the equation text);
//!   an inserted picture, equation or section break is kept but carries no mark; a deleted section break is dropped.
//!
//! [`accept_all`] and [`reject_all`] follow the same conventions.
//!
//! Work is bounded: each diff stops after a work budget and falls back to anchoring on elements that occur once on both sides
//! (patience diff), and then to a coarse "all deleted, all inserted" result, so large or very different documents never hang.

use super::model::*;
use std::collections::hash_map::DefaultHasher;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};

/// The result of [`compare`]: the marked-up document and counts of the changes in it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct CompareResult {
    /// The revised document with tracked changes (runs with `rev` 1 inserted, 2 deleted).
    pub doc: Document,
    /// Inserted stretches (a run of inserted words, a whole inserted paragraph, table or picture).
    pub insertions: u32,
    /// Deleted stretches.
    pub deletions: u32,
    /// Paragraphs in the result (in the body, tables and text boxes) that carry at least one tracked change.
    pub changed_paragraphs: u32,
}

/// Most work one Myers diff may do before it falls back (also bounds its memory: about 4 bytes a unit).
const CALL_BUDGET: usize = 3_000_000;
/// Most diff work for one whole comparison.
const TOTAL_BUDGET: usize = 40_000_000;
/// Most token comparisons spent on pairing alike paragraphs.
const SIM_BUDGET: usize = 30_000_000;
/// Changed stretches with at most this many (deleted x inserted) block pairs are paired optimally; larger ones greedily.
const DP_PAIRS: usize = 4096;
/// Look-ahead of the greedy pairing.
const GREEDY_WINDOW: usize = 8;
/// Deepest recursion of the patience fallback.
const MAX_DEPTH: u32 = 32;

struct Ctx {
    budget: usize,
    sim_budget: usize,
    ins: u32,
    del: u32,
}

impl Ctx {
    fn new() -> Self { Ctx { budget: TOTAL_BUDGET, sim_budget: SIM_BUDGET, ins: 0, del: 0 } }
}

/// Compares `original` with `revised` and returns the revised document with tracked changes.
///
/// `author` names who made the changes. The model keeps no author on a run, so the caller stores it with the result where its
/// format has a place for it (for example as the author of each revision when it writes a .docx).
pub fn compare(original: &Document, revised: &Document, author: &str) -> CompareResult {
    let _ = author;
    let o = accept_all(original);
    let mut r = accept_all(revised);
    let mut ctx = Ctx::new();
    r.blocks = diff_blocks(&o.blocks, &r.blocks, &mut ctx);
    let changed = r.all_paragraphs().iter().filter(|p| p.runs.iter().any(|x| x.rev != 0)).count() as u32;
    CompareResult { doc: r, insertions: ctx.ins, deletions: ctx.del, changed_paragraphs: changed }
}

/// Compares two plain texts word by word. Returns pieces in order: (0 same, 1 inserted, 2 deleted, text). Within a changed
/// stretch the deleted text comes before the inserted text. Joining the 0 and 2 pieces gives `a`; the 0 and 1 pieces give `b`.
pub fn compare_text(a: &str, b: &str) -> Vec<(u8, String)> {
    let ta = tokenize(a);
    let tb = tokenize(b);
    let (ia, ib) = intern(a, &ta, b, &tb);
    let mut budget = TOTAL_BUDGET;
    let matches = lcs(&ia, &ib, &mut budget);
    let segs = cleanup_segments(segments(ta.len(), tb.len(), &matches), b, &tb);
    let mut out: Vec<(u8, String)> = Vec::new();
    let mut push = |tag: u8, s: &str| {
        if s.is_empty() { return; }
        if let Some(last) = out.last_mut() { if last.0 == tag { last.1.push_str(s); return; } }
        out.push((tag, s.to_string()));
    };
    for s in &segs {
        if s.eq {
            push(0, span(b, &tb, s.b0, s.b1));
        } else {
            push(2, span(a, &ta, s.a0, s.a1));
            push(1, span(b, &tb, s.b0, s.b1));
        }
    }
    out
}

/// Accepts every tracked change: deleted text goes, inserted text stays unmarked. Whole deleted paragraphs, tables and shapes
/// go; adjacent runs that look the same are joined and empty runs dropped.
pub fn accept_all(doc: &Document) -> Document { resolve(doc, 2) }

/// Rejects every tracked change: inserted text goes, deleted text comes back unmarked. Whole inserted paragraphs, tables and
/// shapes go; adjacent runs that look the same are joined and empty runs dropped.
pub fn reject_all(doc: &Document) -> Document { resolve(doc, 1) }

// ---------------------------------------------------------------------------------------------------------------------
// Accept / reject

fn resolve(doc: &Document, drop: u8) -> Document {
    let mut out = Document { blocks: Vec::with_capacity(doc.blocks.len()), ..doc.clone() };
    for b in &doc.blocks {
        match b {
            Block::Para(p) => {
                if let Some(p) = resolve_para(p, drop) { out.blocks.push(Block::Para(p)); }
            }
            Block::Table(t) => {
                let mut nt = t.clone();
                let (mut total, mut kept) = (0usize, 0usize);
                for row in &mut nt.rows {
                    for cell in &mut row.cells {
                        total += cell.paras.len();
                        cell.paras = cell.paras.iter().filter_map(|p| resolve_para(p, drop)).collect();
                        kept += cell.paras.len();
                    }
                }
                if total == 0 || kept > 0 { out.blocks.push(Block::Table(nt)); }
            }
            Block::Shape(s) => {
                let mut ns = s.clone();
                ns.paras = s.paras.iter().filter_map(|p| resolve_para(p, drop)).collect();
                if s.paras.is_empty() || !ns.paras.is_empty() { out.blocks.push(Block::Shape(ns)); }
            }
            other => out.blocks.push(other.clone()),
        }
    }
    out
}

fn resolve_para(p: &Paragraph, drop: u8) -> Option<Paragraph> {
    if !p.runs.is_empty() && p.runs.iter().all(|r| r.rev == drop) { return None; }
    let mut runs: Vec<Run> = Vec::with_capacity(p.runs.len());
    for r in &p.runs {
        if r.rev == drop || r.text.is_empty() { continue; }
        match runs.last_mut() {
            Some(last) if last.rev == 0 && fmt_eq_ignoring_rev(last, r) => last.text.push_str(&r.text),
            _ => {
                let mut n = r.clone();
                n.rev = 0;
                runs.push(n);
            }
        }
    }
    Some(Paragraph { runs, ..p.clone() })
}

/// True when the runs look the same, text and tracked-change mark aside.
fn fmt_eq_ignoring_rev(a: &Run, b: &Run) -> bool {
    let x = Run { text: String::new(), font: a.font.clone(), link: a.link.clone(), rev: 0, by: None, ..*a };
    let y = Run { text: String::new(), font: b.font.clone(), link: b.link.clone(), rev: 0, by: None, ..*b };
    x == y
}

// ---------------------------------------------------------------------------------------------------------------------
// Block level

fn hash_of<T: Hash + ?Sized>(t: &T) -> u64 {
    let mut h = DefaultHasher::new();
    t.hash(&mut h);
    h.finish()
}

fn block_key(b: &Block) -> u64 {
    let mut h = DefaultHasher::new();
    match b {
        Block::Para(p) => {
            0u8.hash(&mut h);
            for r in &p.runs { h.write(r.text.as_bytes()); }
            h.write_u8(0xff);
        }
        Block::Table(t) => {
            1u8.hash(&mut h);
            t.rows.len().hash(&mut h);
            for row in &t.rows {
                row.cells.len().hash(&mut h);
                for c in &row.cells {
                    c.paras.len().hash(&mut h);
                    for p in &c.paras { p.text().hash(&mut h); }
                }
            }
        }
        Block::Shape(s) => {
            2u8.hash(&mut h);
            s.kind.hash(&mut h);
            s.paras.len().hash(&mut h);
            for p in &s.paras { p.text().hash(&mut h); }
        }
        Block::Image(i) => {
            3u8.hash(&mut h);
            i.bytes.hash(&mut h);
        }
        Block::Equation(e) => {
            4u8.hash(&mut h);
            e.hash(&mut h);
        }
        Block::Section(_) => 5u8.hash(&mut h),
    }
    h.finish()
}

fn paras_text_eq(a: &[Paragraph], b: &[Paragraph]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x.text() == y.text())
}

fn same_shape(a: &Table, b: &Table) -> bool {
    a.rows.len() == b.rows.len() && a.rows.iter().zip(&b.rows).all(|(x, y)| x.cells.len() == y.cells.len())
}

/// Exact check behind an equal key (guards against hash collisions).
fn same_content(a: &Block, b: &Block) -> bool {
    match (a, b) {
        (Block::Para(x), Block::Para(y)) => x.text() == y.text(),
        (Block::Table(x), Block::Table(y)) => same_shape(x, y)
            && x.rows.iter().zip(&y.rows).all(|(r, s)| r.cells.iter().zip(&s.cells).all(|(c, d)| paras_text_eq(&c.paras, &d.paras))),
        (Block::Shape(x), Block::Shape(y)) => x.kind == y.kind && paras_text_eq(&x.paras, &y.paras),
        (Block::Image(x), Block::Image(y)) => x.bytes == y.bytes,
        (Block::Equation(x), Block::Equation(y)) => x == y,
        (Block::Section(_), Block::Section(_)) => true,
        _ => false,
    }
}

fn diff_blocks(a: &[Block], b: &[Block], ctx: &mut Ctx) -> Vec<Block> {
    let ka: Vec<u64> = a.iter().map(block_key).collect();
    let kb: Vec<u64> = b.iter().map(block_key).collect();
    let matches = lcs(&ka, &kb, &mut ctx.budget);
    let mut out = Vec::with_capacity(b.len());
    for s in segments(a.len(), b.len(), &matches) {
        if s.eq {
            for k in 0..(s.a1 - s.a0) {
                let (x, y) = (&a[s.a0 + k], &b[s.b0 + k]);
                if same_content(x, y) {
                    out.push(y.clone());
                } else {
                    hunk(std::slice::from_ref(x), std::slice::from_ref(y), ctx, &mut out);
                }
            }
        } else {
            hunk(&a[s.a0..s.a1], &b[s.b0..s.b1], ctx, &mut out);
        }
    }
    out
}

fn block_text_bag(b: &Block) -> Vec<u64> {
    match b {
        Block::Para(p) => word_bag(&p.text()),
        Block::Table(t) => {
            let mut s = String::new();
            for r in &t.rows { for c in &r.cells { for p in &c.paras { s.push_str(&p.text()); s.push(' '); } } }
            word_bag(&s)
        }
        Block::Shape(sh) => word_bag(&sh.paras.iter().map(|p| p.text()).collect::<Vec<_>>().join(" ")),
        _ => Vec::new(),
    }
}

/// Dice similarity of two sorted word bags. `filter`: give up early when the sizes alone rule out 0.5.
fn dice(a: &[u64], b: &[u64], ctx: &mut Ctx, filter: bool) -> f64 {
    if a.is_empty() && b.is_empty() { return 1.0; }
    if a.is_empty() || b.is_empty() { return 0.0; }
    let (s, l) = if a.len() < b.len() { (a.len(), b.len()) } else { (b.len(), a.len()) };
    if filter && l > 3 * s { return 0.0; }
    let cost = a.len() + b.len();
    if ctx.sim_budget < cost { return 0.0; }
    ctx.sim_budget -= cost;
    let (mut i, mut j, mut common) = (0, 0, 0usize);
    while i < a.len() && j < b.len() {
        match a[i].cmp(&b[j]) {
            std::cmp::Ordering::Less => i += 1,
            std::cmp::Ordering::Greater => j += 1,
            std::cmp::Ordering::Equal => { common += 1; i += 1; j += 1; }
        }
    }
    2.0 * common as f64 / cost as f64
}

/// Score of pairing a deleted block with an inserted one, or None when they are not compared in detail.
fn pair_score(a: &Block, b: &Block, ba: &[u64], bb: &[u64], ctx: &mut Ctx) -> Option<f64> {
    match (a, b) {
        (Block::Para(x), Block::Para(y)) => {
            if x.runs.iter().all(|r| r.text.is_empty()) || y.runs.iter().all(|r| r.text.is_empty()) { return None; }
            let s = dice(ba, bb, ctx, true);
            if s >= 0.5 { Some(s) } else { None }
        }
        (Block::Table(x), Block::Table(y)) if same_shape(x, y) => Some(0.5 + 0.5 * dice(ba, bb, ctx, false)),
        (Block::Shape(x), Block::Shape(y)) if x.kind == y.kind => Some(0.5 + 0.5 * dice(ba, bb, ctx, false)),
        (Block::Section(_), Block::Section(_)) => Some(1.0),
        _ => None,
    }
}

/// Pairs alike blocks of a changed stretch, in order.
fn pair_blocks(dels: &[Block], inss: &[Block], ctx: &mut Ctx) -> Vec<(usize, usize)> {
    let (nd, ni) = (dels.len(), inss.len());
    if nd == 0 || ni == 0 { return Vec::new(); }
    let bd: Vec<Vec<u64>> = dels.iter().map(block_text_bag).collect();
    let bi: Vec<Vec<u64>> = inss.iter().map(block_text_bag).collect();
    let mut pairs = Vec::new();
    if nd * ni <= DP_PAIRS {
        let mut score = vec![-1.0f64; nd * ni];
        for i in 0..nd {
            for j in 0..ni {
                if let Some(s) = pair_score(&dels[i], &inss[j], &bd[i], &bi[j], ctx) { score[i * ni + j] = s; }
            }
        }
        let w = ni + 1;
        let mut f = vec![0.0f64; (nd + 1) * w];
        for i in 1..=nd {
            for j in 1..=ni {
                let mut best = f[(i - 1) * w + j].max(f[i * w + j - 1]);
                let s = score[(i - 1) * ni + j - 1];
                if s >= 0.0 { best = best.max(f[(i - 1) * w + j - 1] + s); }
                f[i * w + j] = best;
            }
        }
        let (mut i, mut j) = (nd, ni);
        while i > 0 && j > 0 {
            let s = score[(i - 1) * ni + j - 1];
            if s >= 0.0 && f[i * w + j] == f[(i - 1) * w + j - 1] + s {
                pairs.push((i - 1, j - 1));
                i -= 1;
                j -= 1;
            } else if f[i * w + j] == f[(i - 1) * w + j] {
                i -= 1;
            } else {
                j -= 1;
            }
        }
        pairs.reverse();
    } else {
        let mut cd = 0;
        for j in 0..ni {
            if cd >= nd { break; }
            let mut best: Option<(usize, f64)> = None;
            for i in cd..nd.min(cd + GREEDY_WINDOW) {
                if let Some(s) = pair_score(&dels[i], &inss[j], &bd[i], &bi[j], ctx) {
                    if best.is_none_or(|(_, bs)| s > bs) { best = Some((i, s)); }
                }
            }
            if let Some((i, _)) = best {
                pairs.push((i, j));
                cd = i + 1;
            }
        }
    }
    pairs
}

fn hunk(dels: &[Block], inss: &[Block], ctx: &mut Ctx, out: &mut Vec<Block>) {
    let pairs = pair_blocks(dels, inss, ctx);
    let (mut cd, mut ci) = (0, 0);
    for (pd, pi) in pairs.into_iter().chain(std::iter::once((dels.len(), inss.len()))) {
        for d in &dels[cd..pd] {
            if let Some(b) = mark_block(d, 2) { out.push(b); }
            ctx.del += 1;
        }
        for i in &inss[ci..pi] {
            if let Some(b) = mark_block(i, 1) { out.push(b); }
            if !matches!(i, Block::Section(_)) { ctx.ins += 1; }
        }
        if pd < dels.len() && pi < inss.len() { out.push(merge_blocks(&dels[pd], &inss[pi], ctx)); }
        cd = pd + 1;
        ci = pi + 1;
    }
}

fn mark_para(p: &Paragraph, rev: u8) -> Paragraph {
    let mut n = p.clone();
    n.runs.retain(|r| !r.text.is_empty());
    if n.runs.is_empty() {
        n.runs.push(Run { rev, ..Default::default() });
    } else {
        for r in &mut n.runs { r.rev = rev; }
    }
    n
}

/// A whole deleted (rev 2) or inserted (rev 1) block, or None when it cannot be shown (a deleted section break).
fn mark_block(b: &Block, rev: u8) -> Option<Block> {
    Some(match b {
        Block::Para(p) => Block::Para(mark_para(p, rev)),
        Block::Table(t) => {
            let mut n = t.clone();
            for row in &mut n.rows { for c in &mut row.cells { for p in &mut c.paras { *p = mark_para(p, rev); } } }
            Block::Table(n)
        }
        Block::Shape(s) => {
            let mut n = s.clone();
            if n.paras.is_empty() { n.paras.push(Paragraph::default()); }
            for p in &mut n.paras { *p = mark_para(p, rev); }
            Block::Shape(n)
        }
        Block::Image(i) if rev == 2 => {
            let t = if i.alt.trim().is_empty() { "[Picture]".to_string() } else { format!("[Picture: {}]", i.alt.trim()) };
            Block::Para(Paragraph { runs: vec![Run { text: t, rev: 2, ..Default::default() }], ..Default::default() })
        }
        Block::Equation(e) if rev == 2 => {
            Block::Para(Paragraph { runs: vec![Run { text: e.clone(), rev: 2, ..Default::default() }], ..Default::default() })
        }
        Block::Section(_) if rev == 2 => return None,
        other => other.clone(),
    })
}

fn merge_blocks(a: &Block, b: &Block, ctx: &mut Ctx) -> Block {
    match (a, b) {
        (Block::Para(x), Block::Para(y)) => Block::Para(merge_para(x, y, ctx)),
        (Block::Table(x), Block::Table(y)) => {
            let mut n = y.clone();
            for (ri, row) in n.rows.iter_mut().enumerate() {
                for (ci, cell) in row.cells.iter_mut().enumerate() {
                    cell.paras = diff_paras(&x.rows[ri].cells[ci].paras, &cell.paras, ctx);
                }
            }
            Block::Table(n)
        }
        (Block::Shape(x), Block::Shape(y)) => {
            let mut n = y.clone();
            n.paras = diff_paras(&x.paras, &y.paras, ctx);
            Block::Shape(n)
        }
        _ => b.clone(),
    }
}

fn diff_paras(a: &[Paragraph], b: &[Paragraph], ctx: &mut Ctx) -> Vec<Paragraph> {
    let ba: Vec<Block> = a.iter().cloned().map(Block::Para).collect();
    let bb: Vec<Block> = b.iter().cloned().map(Block::Para).collect();
    diff_blocks(&ba, &bb, ctx).into_iter().filter_map(|x| if let Block::Para(p) = x { Some(p) } else { None }).collect()
}

// ---------------------------------------------------------------------------------------------------------------------
// Word level

fn merge_para(o: &Paragraph, r: &Paragraph, ctx: &mut Ctx) -> Paragraph {
    let to = o.text();
    let tr = r.text();
    let ko = tokenize(&to);
    let kr = tokenize(&tr);
    let (io, ir) = intern(&to, &ko, &tr, &kr);
    let matches = lcs(&io, &ir, &mut ctx.budget);
    let segs = cleanup_segments(segments(ko.len(), kr.len(), &matches), &tr, &kr);
    let so = run_starts(o);
    let sr = run_starts(r);
    let mut runs: Vec<Run> = Vec::new();
    for s in &segs {
        let (rs, re) = byte_span(&kr, s.b0, s.b1);
        if s.eq {
            emit_range(r, &sr, rs, re, 0, &mut runs);
        } else {
            let (os, oe) = byte_span(&ko, s.a0, s.a1);
            if os < oe { emit_range(o, &so, os, oe, 2, &mut runs); ctx.del += 1; }
            if rs < re { emit_range(r, &sr, rs, re, 1, &mut runs); ctx.ins += 1; }
        }
    }
    // A paired paragraph must not read as a whole inserted or deleted one: keep an unmarked empty run when needed.
    if let Some(first) = runs.first() {
        let m = first.rev;
        if m != 0 && runs.iter().all(|x| x.rev == m) { runs.push(Run::default()); }
    }
    Paragraph { runs, ..r.clone() }
}

fn run_starts(p: &Paragraph) -> Vec<usize> {
    let mut v = Vec::with_capacity(p.runs.len());
    let mut at = 0;
    for r in &p.runs { v.push(at); at += r.text.len(); }
    v
}

fn byte_span(toks: &[(usize, usize)], t0: usize, t1: usize) -> (usize, usize) {
    if t0 >= t1 { (0, 0) } else { (toks[t0].0, toks[t1 - 1].1) }
}

fn span<'a>(s: &'a str, toks: &[(usize, usize)], t0: usize, t1: usize) -> &'a str {
    let (x, y) = byte_span(toks, t0, t1);
    &s[x..y]
}

/// Appends the text of `p` in bytes `s..e` with each run's format and mark `rev`, joining with the previous run when alike.
fn emit_range(p: &Paragraph, starts: &[usize], s: usize, e: usize, rev: u8, out: &mut Vec<Run>) {
    if s >= e { return; }
    let mut idx = starts.partition_point(|&st| st <= s).saturating_sub(1);
    while idx < p.runs.len() {
        let run = &p.runs[idx];
        let rs = starts[idx];
        let re = rs + run.text.len();
        if rs >= e { break; }
        let cs = s.max(rs);
        let ce = e.min(re);
        if cs < ce {
            let piece = &run.text[cs - rs..ce - rs];
            match out.last_mut() {
                Some(last) if last.rev == rev && fmt_eq_ignoring_rev(last, run) => last.text.push_str(piece),
                _ => out.push(Run { text: piece.to_string(), font: run.font.clone(), link: run.link.clone(), rev, by: run.by.clone(), ..*run }),
            }
        }
        idx += 1;
    }
}

fn intern(a: &str, ta: &[(usize, usize)], b: &str, tb: &[(usize, usize)]) -> (Vec<u32>, Vec<u32>) {
    let mut map: HashMap<&str, u32> = HashMap::with_capacity(ta.len() + tb.len());
    let mut id = |s| {
        let n = map.len() as u32;
        *map.entry(s).or_insert(n)
    };
    let ia = ta.iter().map(|&(x, y)| id(&a[x..y])).collect();
    let ib = tb.iter().map(|&(x, y)| id(&b[x..y])).collect();
    (ia, ib)
}

fn word_bag(s: &str) -> Vec<u64> {
    let mut v: Vec<u64> = tokenize(s).into_iter().map(|(x, y)| &s[x..y]).filter(|t| !t.chars().all(char::is_whitespace))
        .map(hash_of).collect();
    v.sort_unstable();
    v
}

#[derive(PartialEq)]
enum Class {
    Space,
    Word,
    Single,
}

fn is_combining(c: char) -> bool {
    matches!(c as u32,
        0x0300..=0x036F | 0x0483..=0x0489 | 0x0591..=0x05C7 | 0x0610..=0x061A | 0x064B..=0x065F | 0x0670 | 0x06D6..=0x06ED
        | 0x0E31 | 0x0E34..=0x0E3A | 0x0E47..=0x0E4E | 0x0EB1 | 0x0EB4..=0x0EBC | 0x0EC8..=0x0ECD
        | 0x102B..=0x103E | 0x1056..=0x1059 | 0x17B4..=0x17D3 | 0x1AB0..=0x1AFF | 0x1DC0..=0x1DFF
        | 0x200C | 0x200D | 0x20D0..=0x20FF | 0x3099..=0x309A | 0xFE00..=0xFE0F | 0xFE20..=0xFE2F | 0xE0100..=0xE01EF)
}

/// Scripts written without spaces between words: each character (with its marks) is a token.
fn is_no_space(c: char) -> bool {
    matches!(c as u32,
        0x0E00..=0x0EFF | 0x1000..=0x109F | 0x1780..=0x17FF | 0x2E80..=0x2FDF | 0x3000..=0x303F | 0x3040..=0x30FF
        | 0x3100..=0x312F | 0x31A0..=0x31FF | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF | 0xFF66..=0xFF9F
        | 0x20000..=0x3FFFF)
}

/// Indic scripts (Devanagari to Sinhala): letters and vowel signs both belong to words; the danda marks end sentences.
fn is_indic(c: char) -> bool {
    let u = c as u32;
    (0x0900..=0x0DFF).contains(&u) && u != 0x0964 && u != 0x0965
}

fn class_of(c: char) -> Class {
    if c.is_whitespace() {
        Class::Space
    } else if is_no_space(c) {
        Class::Single
    } else if c.is_alphanumeric() || is_combining(c) || is_indic(c) {
        Class::Word
    } else {
        Class::Single
    }
}

/// Splits text into tokens (byte ranges): words, runs of white space, and single punctuation marks, symbols or CJK characters
/// (each with any combining marks after it). The tokens cover the text exactly.
fn tokenize(s: &str) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut it = s.char_indices().peekable();
    while let Some((i, c)) = it.next() {
        let class = class_of(c);
        let mut end = i + c.len_utf8();
        while let Some(&(j, d)) = it.peek() {
            let take = match class {
                Class::Space => d.is_whitespace(),
                Class::Word => class_of(d) == Class::Word,
                Class::Single => is_combining(d),
            };
            if !take { break; }
            end = j + d.len_utf8();
            it.next();
        }
        out.push((i, end));
    }
    out
}

// ---------------------------------------------------------------------------------------------------------------------
// Sequence diff

struct Seg {
    eq: bool,
    a0: usize,
    a1: usize,
    b0: usize,
    b1: usize,
}

/// Turns increasing matched index pairs into alternating equal and changed segments.
fn segments(n: usize, m: usize, matches: &[(usize, usize)]) -> Vec<Seg> {
    let mut out = Vec::new();
    let (mut i, mut j, mut k) = (0, 0, 0);
    while k < matches.len() {
        let (mi, mj) = matches[k];
        if mi > i || mj > j { out.push(Seg { eq: false, a0: i, a1: mi, b0: j, b1: mj }); }
        let mut len = 1;
        while k + len < matches.len() && matches[k + len] == (mi + len, mj + len) { len += 1; }
        out.push(Seg { eq: true, a0: mi, a1: mi + len, b0: mj, b1: mj + len });
        i = mi + len;
        j = mj + len;
        k += len;
    }
    if i < n || j < m { out.push(Seg { eq: false, a0: i, a1: n, b0: j, b1: m }); }
    out
}

/// Joins two changes separated only by white space into one change ("quick brown" -> "slow red" reads as one edit).
fn cleanup_segments(segs: Vec<Seg>, b: &str, tb: &[(usize, usize)]) -> Vec<Seg> {
    let mut out: Vec<Seg> = Vec::with_capacity(segs.len());
    let mut it = segs.into_iter().peekable();
    while let Some(s) = it.next() {
        if s.eq && out.last().is_some_and(|l| !l.eq) && it.peek().is_some_and(|n| !n.eq)
            && span(b, tb, s.b0, s.b1).chars().all(char::is_whitespace)
        {
            if let (Some(next), Some(last)) = (it.next(), out.last_mut()) {
                last.a1 = next.a1;
                last.b1 = next.b1;
            }
            continue;
        }
        out.push(s);
    }
    out
}

/// Matched index pairs of a common subsequence of `a` and `b` (a longest one when the work budget allows).
fn lcs<T: Copy + Eq + Hash>(a: &[T], b: &[T], budget: &mut usize) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    diff_rec(a, b, 0, 0, 0, budget, &mut out);
    out
}

fn diff_rec<T: Copy + Eq + Hash>(a: &[T], b: &[T], ao: usize, bo: usize, depth: u32, budget: &mut usize,
                                  out: &mut Vec<(usize, usize)>) {
    let mut p = 0;
    while p < a.len() && p < b.len() && a[p] == b[p] { out.push((ao + p, bo + p)); p += 1; }
    let mut s = 0;
    while s < a.len() - p && s < b.len() - p && a[a.len() - 1 - s] == b[b.len() - 1 - s] { s += 1; }
    let (ma, mb) = (&a[p..a.len() - s], &b[p..b.len() - s]);
    let (mao, mbo) = (ao + p, bo + p);
    if !ma.is_empty() && !mb.is_empty() {
        let mut done = false;
        if *budget > 0 && ma.len() + mb.len() < (i32::MAX / 4) as usize {
            let mut spent = 0;
            if let Some(ms) = myers(ma, mb, CALL_BUDGET.min(*budget), &mut spent) {
                out.extend(ms.into_iter().map(|(x, y)| (mao + x, mbo + y)));
                done = true;
            }
            *budget = budget.saturating_sub(spent);
        }
        if !done && depth < MAX_DEPTH {
            let anchors = patience_anchors(ma, mb);
            let (mut i, mut j) = (0, 0);
            for (x, y) in anchors {
                diff_rec(&ma[i..x], &mb[j..y], mao + i, mbo + j, depth + 1, budget, out);
                out.push((mao + x, mbo + y));
                i = x + 1;
                j = y + 1;
            }
            if i > 0 { diff_rec(&ma[i..], &mb[j..], mao + i, mbo + j, depth + 1, budget, out); }
        }
    }
    for k in (0..s).rev() { out.push((ao + a.len() - 1 - k, bo + b.len() - 1 - k)); }
}

/// Elements found exactly once in each sequence, kept in an order that increases on both sides (longest such chain).
fn patience_anchors<T: Copy + Eq + Hash>(a: &[T], b: &[T]) -> Vec<(usize, usize)> {
    let mut map: HashMap<T, (u32, u32, usize)> = HashMap::with_capacity(a.len());
    for x in a {
        map.entry(*x).or_insert((0, 0, 0)).0 += 1;
    }
    for (j, x) in b.iter().enumerate() {
        if let Some(e) = map.get_mut(x) {
            e.1 += 1;
            e.2 = j;
        }
    }
    let cands: Vec<(usize, usize)> = a.iter().enumerate()
        .filter_map(|(i, x)| map.get(x).filter(|e| e.0 == 1 && e.1 == 1).map(|e| (i, e.2))).collect();
    if cands.is_empty() { return cands; }
    // Longest increasing subsequence on the b positions.
    let mut tails: Vec<usize> = Vec::new();
    let mut prev = vec![usize::MAX; cands.len()];
    for (k, &(_, y)) in cands.iter().enumerate() {
        let pos = tails.partition_point(|&t| cands[t].1 < y);
        if pos > 0 { prev[k] = tails[pos - 1]; }
        if pos == tails.len() { tails.push(k); } else { tails[pos] = k; }
    }
    let mut chain = Vec::with_capacity(tails.len());
    // `cands` is not empty, so the loop above pushed at least one tail.
    let Some(&last) = tails.last() else { return chain };
    let mut k = last;
    loop {
        chain.push(cands[k]);
        if prev[k] == usize::MAX { break; }
        k = prev[k];
    }
    chain.reverse();
    chain
}

/// Myers' O(ND) diff. Returns the matched pairs, or None when the work passes `cap`.
fn myers<T: Eq>(a: &[T], b: &[T], cap: usize, spent: &mut usize) -> Option<Vec<(usize, usize)>> {
    let n = a.len() as isize;
    let m = b.len() as isize;
    let max = (n + m) as usize;
    let off = max as isize + 1;
    let mut v = vec![0i32; 2 * max + 3];
    let mut trace: Vec<Vec<i32>> = Vec::new();
    for d in 0..=max as isize {
        let mut k = -d;
        while k <= d {
            let x0 = if k == -d || (k != d && v[(off + k - 1) as usize] < v[(off + k + 1) as usize]) {
                v[(off + k + 1) as usize] as isize
            } else {
                v[(off + k - 1) as usize] as isize + 1
            };
            let mut x = x0;
            let mut y = x - k;
            while x < n && y < m && y >= 0 && a[x as usize] == b[y as usize] {
                x += 1;
                y += 1;
            }
            *spent += 1 + (x - x0) as usize;
            v[(off + k) as usize] = x as i32;
            if x >= n && y >= m {
                trace.push((0..=d).map(|i| v[(off - d + 2 * i) as usize]).collect());
                return Some(backtrack(&trace, n, m));
            }
            k += 2;
        }
        trace.push((0..=d).map(|i| v[(off - d + 2 * i) as usize]).collect());
        if *spent > cap { return None; }
    }
    None
}

fn backtrack(trace: &[Vec<i32>], n: isize, m: isize) -> Vec<(usize, usize)> {
    let (mut x, mut y) = (n, m);
    let mut out = Vec::new();
    for d in (0..trace.len() as isize).rev() {
        if d == 0 {
            while x > 0 && y > 0 {
                x -= 1;
                y -= 1;
                out.push((x as usize, y as usize));
            }
            break;
        }
        let k = x - y;
        let prev = &trace[(d - 1) as usize];
        let get = |kk: isize| prev[((kk + d - 1) / 2) as usize] as isize;
        let down = k == -d || (k != d && get(k - 1) < get(k + 1));
        let pk = if down { k + 1 } else { k - 1 };
        let px = get(pk);
        let py = px - pk;
        let (mx, my) = if down { (px, py + 1) } else { (px + 1, py) };
        while x > mx && y > my {
            x -= 1;
            y -= 1;
            out.push((x as usize, y as usize));
        }
        x = px;
        y = py;
    }
    out.reverse();
    out
}
