//! Sections, and the document that comes out at the end.

use super::*;

impl Reader {
    /// `\sect`: the end of a section, and of its last paragraph.
    pub(super) fn end_section_mark(&mut self) {
        if !self.body() || self.st.dest != Dest::Text {
            return self.end_para(false);
        }
        let pf = Rc::make_mut(&mut self.st.pf);
        (pf.in_table, pf.depth) = (false, 0);
        // Word needs a paragraph between a table and the end of its section; it is not a paragraph of the text.
        let s = &self.stories[0];
        if !s.no_text() || !s.blocks.is_empty() || s.levels.iter().all(|l| l.rows.is_empty()) {
            self.end_para(false);
        }
        self.stories[0].row_from = None;
        self.settle(0);
        self.end_section();
        self.ends.push((self.stories[0].out.len(), self.section_now()));
    }

    fn end_section(&mut self) {
        let heads = std::mem::take(&mut self.heads);
        if !std::mem::take(&mut self.same_section) || self.all_heads.is_empty() {
            self.all_heads.push(heads);
        }
    }

    pub(super) fn finish(mut self) -> Doc {
        while self.stories.len() > 1 {
            self.finish_story();
        }
        let left = !self.stories[0].no_text() || !self.stories[0].blocks.is_empty();
        if left {
            self.end_para(false);
        }
        self.stories[0].row_from = None;
        self.settle(0);
        self.end_section();
        let mut paras = std::mem::take(&mut self.stories[0].out);
        while paras.len() > 1 && paras.last().is_some_and(|p| blank(p) && !p.page_break) {
            paras.pop();
        }
        if paras.is_empty() {
            paras.push(Para::default());
        }
        lists::drop_needless_starts(&mut paras);
        // A section that ends where the text ends has no section after it.
        let page = match self.ends.iter().find(|e| e.0 >= paras.len()) {
            Some(e) => e.1.clone(),
            None => self.section_now(),
        };
        self.ends.retain(|e| e.0 > 0 && e.0 < paras.len());
        for (i, own) in &self.ends {
            paras[i - 1].section_break = true;
            paras[i - 1].section_page = (*own != page).then(|| Arc::new(own.clone()));
        }
        let mut looks = self.looks(page);
        if self.show_back {
            looks.page.color = self.back;
        }
        // The text says all of its format: what a bold style has and the text does not say is off.
        fn off(ps: &mut [Para], looks: &Looks) {
            for p in ps {
                if !p.runs.is_empty() && p.table.is_none() {
                    let look = looks.of(p);
                    for r in &mut p.runs {
                        r.off = if look.bold && !r.b { Run::NOT_BOLD } else { 0 } | if look.italic && !r.i { Run::NOT_ITALIC } else { 0 } | if look.color != 0 && r.color == 0 { Run::NOT_COLOR } else { 0 };
                    }
                }
                p.table.iter_mut().flat_map(|t| &mut t.rich).for_each(|(_, ps)| off(ps, looks));
            }
        }
        off(&mut paras, &looks);
        let mut doc = Doc::new(paras, looks);
        self.put_heads(&mut doc);
        doc.footnotes = std::mem::take(&mut self.footnotes);
        doc.endnotes = std::mem::take(&mut self.endnotes);
        doc.watermark = std::mem::take(&mut self.watermark);
        let last = doc.paras.len() - 1;
        for (c, id) in self.comments.iter_mut().zip(&self.comment_ids) {
            c.para = Some(c.para.unwrap_or(last).min(last));
            c.quote = self.ranges.get(id).map(|q| kt::trim(q).to_string()).unwrap_or_default();
        }
        doc.comments = self.comments;
        doc.bookmarks = self.books;
        for b in &mut doc.bookmarks {
            b.para = b.para.map(|p| p.min(last));
        }
        doc
    }

    /// The looks of the app's styles, from those of the file where it has them.
    fn looks(&self, page: PageSetup) -> Looks {
        let normal = self.styles.get(&0);
        let font = |c: &Ch| self.font_name(c.font()).unwrap_or_else(|| "Times New Roman".into());
        let mut body = Look { font: font(&Ch::default()), size_pt: 12.0, after: 0.0, line: 1.0, ..Look::default() };
        if let Some(s) = normal.filter(|s| s.ch.fs > 0) {
            body.size_pt = s.ch.fs as f32 / 2.0;
            body.font = font(&s.ch);
        }
        let heading = Look { bold: true, before: 6.0, after: 3.0, ..body.clone() };
        let mut by_style = vec![
            (PStyle::Body, body.clone()),
            (PStyle::Title, Look { size_pt: 22.0, bold: false, ..heading.clone() }),
            (PStyle::H1, Look { size_pt: 18.0, ..heading.clone() }),
            (PStyle::H2, Look { size_pt: 15.0, ..heading.clone() }),
            (PStyle::H3, Look { size_pt: 13.0, ..heading.clone() }),
            (PStyle::Quote, Look { italic: true, ..body.clone() }),
            (PStyle::H4, Look { size_pt: 12.0, italic: true, ..heading.clone() }),
            (PStyle::H5, Look { size_pt: 11.0, italic: true, ..heading.clone() }),
            (PStyle::H6, Look { size_pt: 11.0, color: 0xFF595959u32 as i32, ..heading }),
            (PStyle::Subtitle, Look { color: 0xFF5A5A5Au32 as i32, ..body.clone() }),
            (PStyle::Code, Look { font: "Courier New".into(), size_pt: 10.0, ..body.clone() }),
            (PStyle::Bullet, body.clone()),
            (PStyle::Number, body.clone()),
        ];
        let mut ids: Vec<i32> = self.styles.keys().copied().collect();
        ids.sort_unstable();
        // The first style of the file for each of the app's styles gives its look.
        for id in ids.into_iter().rev() {
            let s = &self.styles[&id];
            let kind = app_style(&s.name, s.pf.outline);
            if kind == PStyle::Body {
                continue;
            }
            let look = Look {
                font: font(&s.ch),
                size_pt: if s.ch.fs > 0 { s.ch.fs as f32 / 2.0 } else { body.size_pt },
                color: self.color(s.ch.cf),
                bold: s.ch.b,
                italic: s.ch.i,
                before: s.pf.before.unwrap_or(0.0),
                after: s.pf.after.unwrap_or(0.0),
                keep_next: s.pf.keep_next == Some(true),
                keep_lines: s.pf.keep_lines == Some(true),
                ..body.clone()
            };
            if let Some(l) = by_style.iter_mut().find(|l| l.0 == kind) {
                l.1 = look;
            }
        }
        Looks { by_style, page, add_space: true, tab: self.tab, ..Default::default() }
    }

    fn put_heads(&mut self, doc: &mut Doc) {
        let n = doc.paras.iter().filter(|p| p.section_break).count() + 1;
        let mut parts: Vec<Heads> = std::mem::take(&mut self.all_heads);
        parts.truncate(n);
        // A section that names no header goes on with that of the section before it.
        for k in 1..parts.len() {
            for kind in 0..3 {
                for f in 0..2 {
                    if parts[k][kind][f].is_none() {
                        parts[k][kind][f] = parts[k - 1][kind][f].clone();
                    }
                }
            }
        }
        let text = |p: &Option<Vec<Para>>| p.as_deref().map_or(String::new(), super::super::head_text);
        let of = |kind: usize, f: usize| parts.first().map_or(String::new(), |p| text(&p[kind][f]));
        (doc.header, doc.footer) = (of(0, 0), of(0, 1));
        (doc.first_header, doc.first_footer) = (of(1, 0), of(1, 1));
        doc.first_page = self.first_page || !doc.first_header.is_empty() || !doc.first_footer.is_empty();
        doc.even_odd = self.facing && parts.iter().any(|p| p[2].iter().any(Option::is_some));
        if doc.even_odd {
            (doc.even_header, doc.even_footer) = (of(2, 0), of(2, 1));
        }
        let titled = std::mem::take(&mut self.titled);
        doc.sections = parts
            .iter()
            .enumerate()
            .skip(1)
            .map(|(k, p)| {
                let two = |kind: usize| [text(&p[kind][0]), text(&p[kind][1])];
                let heads = SectionHeads { first_page: titled.contains(&k), first: two(1), even: two(2) };
                SectionProps { header: text(&p[0][0]), footer: text(&p[0][1]), heads: Some(Arc::new(heads)) }
            })
            .collect();
        for (section, p) in parts.into_iter().enumerate() {
            for (kind, two) in p.into_iter().enumerate() {
                for (f, ps) in two.into_iter().enumerate() {
                    let Some(paras) = ps.filter(|ps| ps.iter().any(|p| !blank(p))) else { continue };
                    if (kind == 1 && !(if section == 0 { doc.first_page } else { titled.contains(&section) })) || (kind == 2 && !doc.even_odd) {
                        continue;
                    }
                    let b = HfBody { footer: f == 1, kind: kind as u8, section, text: super::super::head_text(&paras), paras };
                    if b.text.trim().is_empty() || !doc.hf_bodies.iter().any(|o| HfBody { section: o.section, ..b.clone() } == *o) {
                        doc.hf_bodies.push(b);
                    }
                }
            }
        }
    }
}
