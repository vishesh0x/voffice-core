//! An app with a sheet model of its own (Android) holds the cells, their formats and what a person can change. A file has
//! more: the look of the page in print, shapes, Excel Tables, links, the zoom, the way the workbook calculates. All of that
//! stays here in a base, and each engine that the app makes from its model starts from that base. So a save writes it back,
//! a new row moves it, and a formula can use it.

use crate::refs;
use crate::sheet::{ChartSpec, Sheet};
use std::collections::BTreeMap;

impl Sheet {
    /// The sheet as a base: what [`Sheet::start_from`] needs, without the cells and the formats of cells.
    pub fn base(&self) -> Sheet {
        let mut b = self.clone();
        b.forget_values();
        b.keep_cells(|k| self.fixed.contains_key(k));
        b
    }

    /// Takes everything that `base` has and the cells of an app cannot say. The cells and the name are those of this sheet;
    /// call the setters for formats, rules, charts and the rest after this, because each one looks at what the base has.
    pub fn start_from(&mut self, base: &Sheet) {
        let mut s = base.clone();
        // An array formula that somebody changed is a formula of its own.
        s.fixed.retain(|&(r, c), _| self.raw(r, c) == base.raw(r, c));
        s.take_cells(self);
        s.name = std::mem::take(&mut self.name);
        s.saved_values.clear();
        s.comments.clear();
        s.num_fmt_text.clear();
        *self = s;
    }

    /// What a new sheet has of the workbook that it comes into.
    pub fn join_book(&mut self, first: &Sheet) {
        self.names = first.names.clone();
        self.usual_look = first.usual_look;
        self.linked = first.linked.clone();
        self.rules = first.rules.clone();
    }

    /// The base of a copy of this sheet with the name `name`.
    pub fn base_of_copy(&self, name: &str) -> Sheet {
        let mut c = self.clone();
        c.charts_rename(&self.name, name);
        c.name = name.to_string();
        c.parts.copied();
        c.code_name.clear();
        c.active = false;
        c
    }

    /// The sheet `old` of the workbook is `new` now: what points to it follows. The cells are not changed here.
    pub fn follow_rename(&mut self, old: &str, new: &str) {
        self.charts_rename(old, new);
        let fix = |f: &str| refs::rename_sheet_refs(f, old, new);
        self.validations.iter_mut().for_each(|v| v.fix(&fix));
        self.cond.iter_mut().for_each(|c| c.fix(&fix));
        self.rename_links(&fix);
        if self.name == old {
            self.name = new.to_string();
        }
    }

    /// Rows that the app put in another order itself: the row `to[i]` has what the row `from[i]` had, in the columns
    /// `c1..=c2`. A row that is not in `from` is empty after it. Links and texts with formats go with their cells.
    pub fn rows_went(&mut self, from: &[i64], to: &[i64], c1: u32, c2: u32) {
        let old: BTreeMap<(u32, u32), _> = self.extras.iter().filter(|(k, _)| (c1..=c2).contains(&k.1)).map(|(k, v)| (*k, v.clone())).collect();
        for (&f, &t) in from.iter().zip(to) {
            let Ok(t) = u32::try_from(t) else { continue };
            for c in c1..=c2 {
                match u32::try_from(f).ok().and_then(|f| old.get(&(f, c))) {
                    Some(e) => self.extras.insert((t, c), e.clone()),
                    None => self.extras.remove(&(t, c)),
                };
            }
            // An array does not move with single rows.
            self.fixed.retain(|k, _| f == i64::from(t) || k.0 != t || !(c1..=c2).contains(&k.1));
        }
    }

    /// Puts the charts of an app in. One that the sheet had before keeps its place, its colours and the rest of its file.
    pub fn put_charts(&mut self, list: Vec<ChartSpec>) {
        let mut old: Vec<Option<ChartSpec>> = std::mem::take(&mut self.charts).into_iter().map(Some).collect();
        let same = |a: &ChartSpec, b: &ChartSpec| (a.kind, a.r1, a.c1, a.r2, a.c2, a.header, &a.title) == (b.kind, b.r1, b.c1, b.r2, b.c2, b.header, &b.title);
        let count = list.len();
        let mut out: Vec<Option<ChartSpec>> = Vec::with_capacity(count);
        for c in &list {
            out.push(old.iter_mut().find(|o| o.as_ref().is_some_and(|o| same(o, c))).and_then(Option::take));
        }
        // A chart that the user changed is at the same number in the list.
        let all = old.len() == count;
        self.charts = list
            .into_iter()
            .zip(out)
            .enumerate()
            .map(|(i, (c, found))| match found {
                Some(o) => o,
                None => match old.get_mut(i).and_then(Option::take).filter(|_| all) {
                    Some(mut o) => {
                        let (title, moved) = (c.title.clone(), (o.r1, o.c1, o.r2, o.c2, o.header, o.kind) != (c.r1, c.c1, c.r2, c.c2, c.header, c.kind));
                        if !moved {
                            o.retitle(&title);
                            return o;
                        }
                        ChartSpec { place: o.place, colors: o.colors, stack: o.stack, ..c }
                    }
                    None => c,
                },
            })
            .collect();
    }
}
