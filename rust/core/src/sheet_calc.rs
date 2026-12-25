//! How a workbook calculates: formulas that go round in a circle, and what a criterion of SUMIF and the like may hold.

use crate::funcs::search::Search;
use crate::parser::Val;
use crate::sheet::Sheet;
use crate::xml::Node;
use std::sync::Arc;

/// The rules of a workbook for its calculation; each sheet has the same ones.
#[derive(Debug, Clone, Default)]
pub struct CalcRules {
    /// Formulas may go round in a circle: at most this many rounds, until a round changes the values by less than this.
    pub rounds: Option<(u32, f64)>,
    /// What a condition and a search value may hold.
    pub(crate) search: Search,
    /// What an OpenDocument file says, to write it again.
    odf: Option<Node>,
}

impl CalcRules {
    /// From the calcPr element of an Excel file.
    pub(crate) fn of_excel(calc: Option<&Node>) -> CalcRules {
        let on = |k: &str| calc.and_then(|c| c.attr(k)).is_some_and(|v| matches!(v.trim(), "1" | "true"));
        let num = |k: &str, usual: f64| calc.and_then(|c| c.attr(k)).and_then(|v| v.trim().parse::<f64>().ok()).filter(|v| v.is_finite()).unwrap_or(usual);
        CalcRules { rounds: on("iterate").then(|| (num("iterateCount", 100.0).clamp(1.0, 32_767.0) as u32, num("iterateDelta", 0.001).abs())), ..Default::default() }
    }

    /// From the calculation settings of an OpenDocument file.
    pub(crate) fn of_odf(n: Option<&Node>) -> CalcRules {
        // A file with no settings at all comes from an app that has no such choices: they are the ones of Excel.
        let Some(n) = n else { return CalcRules { search: Search { odf: true, ..Search::default() }, ..Default::default() } };
        let on = |k: &str, usual: bool| n.attr(k).map_or(usual, |v| v.trim() == "true");
        // Without a word on it, a text is a regular expression and "a" is not "A".
        let wild = on("table:use-wildcards", false);
        let search = Search {
            wild,
            regex: !wild && on("table:use-regular-expressions", true),
            whole: on("table:search-criteria-must-apply-to-whole-cell", true),
            case: on("table:case-sensitive", true),
            odf: true,
        };
        let round = n.child("table:iteration").filter(|i| i.attr("table:status") == Some("enable"));
        let num = |k: &str, usual: f64| round.and_then(|c| c.attr(k)).and_then(|v| v.trim().parse::<f64>().ok()).filter(|v| v.is_finite()).unwrap_or(usual);
        CalcRules { rounds: round.map(|_| (num("table:steps", 100.0).clamp(1.0, 32_767.0) as u32, num("table:maximum-difference", 0.001).abs())), search, odf: Some(n.clone()) }
    }

    /// The attributes that an Excel file needs for the rules, when it did not come with them.
    pub(crate) fn excel(&self, calc: &mut Node) {
        if let (Some((n, d)), None) = (self.rounds, calc.attr("iterate")) {
            calc.set_attr("iterate", Some("1"));
            calc.set_attr("iterateCount", Some(&n.to_string()));
            calc.set_attr("iterateDelta", Some(&d.to_string()));
        }
    }

    /// The element for an OpenDocument file.
    pub(crate) fn odf(&self) -> String {
        let mut n = self.odf.clone().unwrap_or_else(|| {
            let s = self.search;
            let mut n = Node::new("table:calculation-settings", &[]);
            // Each word that is not the usual one of the format.
            for (k, v) in [
                ("table:case-sensitive", (!s.case).then_some("false")),
                ("table:search-criteria-must-apply-to-whole-cell", (!s.whole).then_some("false")),
                ("table:use-regular-expressions", (!s.regex).then_some("false")),
                ("table:use-wildcards", s.wild.then_some("true")),
            ] {
                n.set_attr(k, v);
            }
            n
        });
        // The writer gives dates from 1899-12-30, and the values of the cells as they are.
        n.children.retain(|c| !matches!(c.name.as_str(), "table:null-date" | "table:iteration"));
        if let Some((k, d)) = self.rounds {
            n.children.push(Node::new("table:iteration", &[("table:status", "enable"), ("table:steps", &k.to_string()), ("table:maximum-difference", &d.to_string())]));
        }
        if n.children.is_empty() && n.attrs.is_empty() {
            return String::new();
        }
        let mut t = String::new();
        n.to_xml(&mut t);
        t
    }
}

/// How much two values of a cell differ: a text that changes is a large step.
fn step(a: &Val, b: &Val) -> f64 {
    match (a, b) {
        (Val::Num(a), Val::Num(b)) => (a - b).abs(),
        (Val::Blank, Val::Num(b)) | (Val::Num(b), Val::Blank) => b.abs(),
        (Val::Text(a), Val::Text(b)) if a == b => 0.0,
        (Val::Bool(a), Val::Bool(b)) if a == b => 0.0,
        (Val::Err(a), Val::Err(b)) if a == b => 0.0,
        (Val::Blank, Val::Blank) => 0.0,
        _ => f64::MAX,
    }
}

/// Calculates `keys` again and again while a circle changes its values. `s` was calculated once.
pub(crate) fn go_round(s: &Sheet, keys: &[(u32, u32)], book: Option<&[Sheet]>) {
    let Some((rounds, least)) = s.rules.rounds else { return };
    // A round costs all formulas; a large workbook gets fewer.
    let most = (4_000_000 / keys.len().max(1)).clamp(2, 32_767) as u32;
    let all: Vec<&Sheet> = match book {
        Some(b) => b.iter().filter(|o| o.name != s.name).chain([s]).collect(),
        None => vec![s],
    };
    for _ in 1..rounds.min(most) {
        // The values of this round are what the next one starts from.
        let moved = all.iter().map(|o| o.next_round(step)).fold(None, |m: Option<f64>, d| match (m, d) {
            (Some(a), Some(b)) => Some(a.max(b)),
            (a, b) => a.or(b),
        });
        if moved.is_none_or(|m| m < least.max(f64::MIN_POSITIVE)) {
            break;
        }
        all.iter().filter(|o| o.goes_round()).for_each(|o| o.drop_round());
        s.drop_round();
        for &(r, c) in keys {
            s.eval_in(r, c, book);
        }
    }
}

pub(crate) type Shared = Arc<CalcRules>;
