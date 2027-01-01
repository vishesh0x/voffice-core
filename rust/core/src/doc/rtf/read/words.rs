//! What each control word does.

use super::*;

impl Reader {
    pub(super) fn word(&mut self, w: &str, n: Option<i32>, star: bool) {
        if self.group_word(w, n) {
            return;
        }
        // A group that this reader does not know, and that the file allows to leave out.
        if star || NO_TEXT.contains(&w) {
            self.st.dest = Dest::Skip;
            return;
        }
        match self.st.dest {
            Dest::Lists if self.lists.word(w, n, self.stack.len()) => return,
            Dest::Fonts => return self.font_word(w, n),
            Dest::Colors => {
                if let Some(k) = ["red", "green", "blue"].iter().position(|c| *c == w) {
                    self.rgb[k] = n;
                }
                return;
            }
            Dest::Pict => return self.pict_word(w, n),
            _ => {}
        }
        if let Some(s) = symbol(w) {
            return self.put(s);
        }
        if self.char_word(w, n) || self.para_word(w, n) || self.table_word(w, n) || self.page_word(w, n) {
            return;
        }
        match w {
            "u" => {
                let v = n.unwrap_or(63);
                self.unit((if v < 0 { v.saturating_add(65_536) } else { v }) as u32 & 0xFFFF);
                self.drop = self.st.uc;
            }
            "uc" => self.st.uc = n.unwrap_or(1).clamp(0, 16),
            "par" => self.end_para(false),
            // A new page or column in the middle of a paragraph: the text before it is a paragraph of its own.
            "page" | "column" if self.st.dest == Dest::Text => {
                if self.stories.last().is_some_and(|s| !s.no_text()) {
                    self.end_para(false);
                }
                if let Some(s) = self.stories.last_mut() {
                    (s.page_break, s.col_break) = (true, w == "column");
                }
            }
            "chpgn" if self.in_head() => self.put(notes::PAGE),
            // The parts of an equation as plain text.
            "mden" => self.put("/"),
            "msup" => self.put("^"),
            "msub" => self.put("_"),
            "mrad" => self.put("√"),
            _ => {}
        }
    }

    /// The words that open a group with a purpose of its own.
    fn group_word(&mut self, w: &str, n: Option<i32>) -> bool {
        let depth = self.stack.len();
        match w {
            "fonttbl" => self.st.dest = Dest::Fonts,
            "colortbl" => self.st.dest = Dest::Colors,
            "stylesheet" => self.st.dest = Dest::Styles,
            "listtable" | "listoverridetable" => {
                self.st.dest = Dest::Lists;
                self.st.ch = Ch::default();
                self.st.pf = Rc::default();
            }
            "leveltext" => self.cap(Dest::LevelText),
            "revtbl" => self.cap(Dest::RevAuthors),
            "info" => self.st.dest = Dest::Shape,
            "title" => self.cap(Dest::Title),
            "author" => self.cap(Dest::Author),
            "subject" => self.cap(Dest::Subject),
            "upr" => self.st.old_first = true,
            "ud" | "shppict" | "nesttableprops" | "shpgrp" | "moMath" | "moMathPara" => self.st.inner_row |= w == "nesttableprops",
            "header" | "headerr" => self.story(Kind::Head(0, false)),
            "headerf" => self.story(Kind::Head(1, false)),
            "headerl" => self.story(Kind::Head(2, false)),
            "footer" | "footerr" => self.story(Kind::Head(0, true)),
            "footerf" => self.story(Kind::Head(1, true)),
            "footerl" => self.story(Kind::Head(2, true)),
            "footnote" => self.story(Kind::Foot),
            "ftnalt" => {
                if let Some(s) = self.stories.last_mut().filter(|s| s.kind == Kind::Foot) {
                    s.kind = Kind::End;
                }
            }
            "annotation" => self.story(Kind::Comment),
            "atnid" => self.cap(Dest::NoteId),
            "atnauthor" => self.cap(Dest::NoteAuthor),
            "atndate" => self.cap(Dest::NoteDate),
            "atnref" => self.cap(Dest::NoteId),
            "atrfstart" => self.cap(Dest::RangeStart),
            "atrfend" => self.cap(Dest::RangeEnd),
            "atnicn" | "atnparent" | "atntime" => self.st.dest = Dest::Skip,
            "bkmkstart" => self.cap(Dest::BookStart),
            "field" => self.fields.push(Field { depth, inst: String::new(), done: false, from: 0, form: 0, value: 0, items: Vec::new() }),
            "fldinst" => self.cap(Dest::Field),
            "fldrslt" => self.field_result(),
            "formfield" => self.st.dest = Dest::Shape,
            "ffl" => self.cap(Dest::FormItem),
            "fftype" | "ffres" | "ffdefres" => {
                if let Some(f) = self.fields.last_mut() {
                    match w {
                        "fftype" => f.form = n.unwrap_or(0),
                        // 25 is "no value yet": the default counts.
                        "ffres" if n != Some(25) => f.value = n.unwrap_or(0),
                        "ffdefres" if f.value == 0 => f.value = n.unwrap_or(0),
                        _ => {}
                    }
                }
            }
            "listtext" | "pntext" => self.cap(Dest::Label),
            "pn" => {
                self.st.dest = Dest::Lists;
                self.lists.pn_open(depth);
            }
            "pntxtb" => self.cap(Dest::PnBefore),
            "pntxta" => self.cap(Dest::PnAfter),
            "pict" => {
                self.st.dest = Dest::Pict;
                self.picts.push(Pict { depth, half: None, bytes: Vec::new(), bitmap: false, w: 0.0, h: 0.0, px: (0, 0), scale: (1.0, 1.0), crop: [0.0; 4] });
            }
            "object" => self.st.dest = Dest::Shape,
            // What an embedded object shows, and the version of a shape for old programs when there is no other.
            "result" => self.st.dest = self.stack.iter().rev().map(|s| s.dest).find(|d| *d != Dest::Shape).unwrap_or(Dest::Text),
            "shprslt" => self.st.dest = Dest::Skip,
            "shpinst" | "do" => {
                self.st.dest = Dest::Shape;
                self.shapes.push(Shape { depth, ..Default::default() });
            }
            "background" => {
                self.st.dest = Dest::Shape;
                self.shapes.push(Shape { depth, page: true, ..Default::default() });
            }
            "sn" => self.cap(Dest::PropName),
            "sv" => self.cap(Dest::PropValue),
            "sp" | "shp" | "shptxt" | "dptxbxtext" => {
                if w == "shptxt" || w == "dptxbxtext" {
                    self.story(Kind::Box);
                    self.st.ch = Ch::default();
                }
            }
            _ => return false,
        }
        true
    }

    fn field_result(&mut self) {
        let (head, from) = (self.in_head(), self.length());
        let Some(f) = self.fields.last_mut() else { return };
        let word = f.inst.split_whitespace().next().unwrap_or("").to_ascii_uppercase();
        // The number of a page is counted anew; a form field shows its value.
        if (head && matches!(word.as_str(), "PAGE" | "NUMPAGES" | "SECTIONPAGES")) || matches!(word.as_str(), "FORMCHECKBOX" | "SYMBOL") || (word == "FORMDROPDOWN" && !f.items.is_empty()) {
            self.st.dest = Dest::Skip;
            return;
        }
        f.done = true;
        f.from = from;
        if let Some(l) = super::super::hyperlink(&f.inst) {
            self.st.link = Some(l.into());
        }
    }

    fn font_word(&mut self, w: &str, n: Option<i32>) {
        match w {
            "f" => {
                self.font_now = n.unwrap_or(0);
                self.fonts.insert(self.font_now, Font { name: String::new(), page: None, symbol: false });
            }
            "fcharset" => {
                if let Some(f) = self.fonts.get_mut(&self.font_now) {
                    f.page = codepage::of_charset(n.unwrap_or(0));
                    f.symbol = n == Some(2);
                }
            }
            "cpg" => {
                if let Some(f) = self.fonts.get_mut(&self.font_now) {
                    f.page = n.filter(|n| *n > 0).map(|n| n as u32);
                }
            }
            "u" => {
                self.unit(n.map_or(63, |v| v as u32 & 0xFFFF));
                self.drop = self.st.uc;
            }
            _ => {}
        }
    }

    fn pict_word(&mut self, w: &str, n: Option<i32>) {
        let Some(p) = self.picts.last_mut() else { return };
        let v = n.unwrap_or(0);
        match w {
            "picwgoal" => p.w = tw(n).clamp(0.0, 4000.0),
            "pichgoal" => p.h = tw(n).clamp(0.0, 4000.0),
            "picw" => p.px.0 = v,
            "pich" => p.px.1 = v,
            "picscalex" if v > 0 => p.scale.0 = v as f32 / 100.0,
            "picscaley" if v > 0 => p.scale.1 = v as f32 / 100.0,
            "piccropl" => p.crop[0] = tw(n),
            "piccropr" => p.crop[1] = tw(n),
            "piccropt" => p.crop[2] = tw(n),
            "piccropb" => p.crop[3] = tw(n),
            "dibitmap" => p.bitmap = true,
            _ => {}
        }
    }

    fn char_word(&mut self, w: &str, n: Option<i32>) -> bool {
        let c = &mut self.st.ch;
        let line = |c: &mut Ch, kind: i32| {
            c.u = on(n);
            c.u_style = kind;
        };
        match w {
            "plain" => *c = Ch { fs: 24, rev: c.rev, rev_by: c.rev_by, rev_at: c.rev_at, ..Ch::default() },
            "b" => c.b = on(n),
            "i" => c.i = on(n),
            "ul" | "ulw" | "ulth" => line(c, 0),
            "ulnone" => (c.u, c.u_style) = (false, 0),
            "uldb" | "ululdbwave" => line(c, 1),
            "uld" | "ulthd" => line(c, 2),
            "ulwave" | "ulhwave" => line(c, 3),
            "uldash" | "ulldash" | "ulthdash" | "ulthldash" | "uldashd" | "uldashdd" | "ulthdashd" | "ulthdashdd" => line(c, 4),
            "strike" => c.strike = on(n),
            "striked" => c.dstrike = on(n),
            "scaps" => c.small_caps = on(n),
            "caps" => c.caps = on(n),
            "v" => c.hidden = on(n),
            "expndtw" => c.spacing = tw(n).clamp(-1584.0, 1584.0),
            "expnd" => c.spacing = (n.unwrap_or(0) as f32 / 4.0).clamp(-1584.0, 1584.0),
            // Word's largest font has 1,638 points.
            "fs" => c.fs = n.unwrap_or(24).clamp(0, 3276),
            "f" => c.set_font(n.unwrap_or(self.deff)),
            "af" if c.picked => c.set_font(n.unwrap_or(self.deff)),
            "loch" => c.pick(0),
            "hich" => c.pick(1),
            "dbch" => c.pick(2),
            "ltrch" | "rtlch" => (c.slot, c.picked) = (0, false),
            "cchs" => c.page = n.and_then(codepage::of_charset).unwrap_or(0),
            "cf" => c.cf = n.unwrap_or(0),
            "highlight" | "cb" | "chcbpat" => c.hl = n.unwrap_or(0),
            "super" => c.va = 1,
            "sub" => c.va = 2,
            "nosupersub" => c.va = 0,
            "up" => c.va = i32::from(n.unwrap_or(6) > 0),
            "dn" => c.va = if n.unwrap_or(6) > 0 { 2 } else { 0 },
            "revised" | "mvt" => c.rev = i32::from(on(n)),
            "deleted" | "mvf" => c.rev = if on(n) { 2 } else { 0 },
            "revauth" if c.rev != 2 => c.rev_by = n.unwrap_or(0),
            "revdttm" if c.rev != 2 => c.rev_at = n.unwrap_or(0),
            "revauthdel" | "mvauth" => c.rev_by = n.unwrap_or(0),
            "revdttmdel" | "mvdate" => c.rev_at = n.unwrap_or(0),
            // The number of a note in the text: it is written by the app.
            "chftn" | "chatn" => {}
            _ => return false,
        }
        true
    }

    fn para_word(&mut self, w: &str, n: Option<i32>) -> bool {
        if w == "pard" {
            self.st.pf = Rc::default();
            self.st.side = Side::None;
            return true;
        }
        let far = |n: Option<i32>| tw(n).clamp(-1584.0, 1584.0);
        let v = n.unwrap_or(0);
        let p = Rc::make_mut(&mut self.st.pf);
        match w {
            "ql" => p.align = 0,
            "qc" => p.align = 1,
            "qr" => p.align = 2,
            "qj" | "qd" => p.align = 3,
            "sb" => p.before = Some(tw(n).clamp(0.0, 1584.0)),
            "sa" => p.after = Some(tw(n).clamp(0.0, 1584.0)),
            "sl" => p.line = n,
            "slmult" => p.lines = v == 1,
            "li" => p.left = Some(far(n)),
            "lin" if p.left.is_none() => p.left = Some(far(n)),
            "fi" => p.first = Some(far(n)),
            "ri" => p.right = far(n),
            "keep" => p.keep_lines = Some(on(n)),
            "keepn" => p.keep_next = Some(on(n)),
            "widctlpar" => p.widow = Some(on(n)),
            "nowidctlpar" => p.widow = Some(false),
            "pagebb" => p.page_break = on(n),
            "noline" => p.no_line_numbers = true,
            "tqr" => p.stop.kind = StopKind::Right,
            "tqc" => p.stop.kind = StopKind::Centre,
            "tqdec" => p.stop.kind = StopKind::Decimal,
            "tldot" => p.stop.lead = Some('.'),
            "tlhyph" | "tleq" => p.stop.lead = Some('-'),
            "tlul" | "tlth" => p.stop.lead = Some('_'),
            "tlmdot" => p.stop.lead = Some('·'),
            "tx" => {
                let s = std::mem::take(&mut p.stop);
                if p.stops.len() < 100 {
                    p.stops.push(Stop { at: far(n), ..s });
                }
            }
            // A line at a tab place is no stop.
            "tb" => p.stop = Stop::default(),
            "s" => p.style = n,
            // Styles of letters, sections and tables have numbers of their own.
            "cs" | "ds" | "ts" if self.st.dest == Dest::Styles => p.style = Some(-1),
            "outlinelevel" => p.outline = n,
            "ls" => p.ls = Some(v),
            "ilvl" => p.ilvl = v,
            "intbl" => p.in_table = on(n),
            "itap" => p.depth = v.clamp(0, 20),
            "cbpat" => p.shade.2 = v,
            "cfpat" => p.shade.1 = v,
            "shading" => p.shade.0 = v,
            "brdrt" => self.st.side = Side::Para(geo::TOP),
            "brdrl" => self.st.side = Side::Para(geo::LEFT),
            "brdrb" => self.st.side = Side::Para(geo::BOTTOM),
            "brdrr" => self.st.side = Side::Para(geo::RIGHT),
            "box" => self.st.side = Side::ParaAll,
            "brdrbtw" | "brdrbar" | "chbrdr" => self.st.side = Side::None,
            _ => return self.line_word(w, n),
        }
        true
    }

    /// The kind, the width and the colour of a line, for the side that was named before.
    fn line_word(&mut self, w: &str, n: Option<i32>) -> bool {
        let v = n.unwrap_or(0);
        let one = Rule { width: 0.5, ..Rule::default() };
        let f: Box<dyn Fn(&mut Rule)> = match w {
            "brdrs" | "brdrsh" | "brdrwavy" | "brdremboss" | "brdrengrave" | "brdrinset" | "brdroutset" | "brdrframe" => Box::new(|r| r.kind = 0),
            "brdrhair" => Box::new(|r| r.width = 0.25),
            "brdrth" => Box::new(|r| r.width = 1.5),
            "brdrdb" | "brdrtriple" | "brdrwavydb" | "brdrtnthsg" | "brdrthtnsg" | "brdrtnthtnsg" | "brdrtnthmg" | "brdrthtnmg" | "brdrtnthtnmg" | "brdrtnthlg" | "brdrthtnlg" | "brdrtnthtnlg" => Box::new(|r| r.kind = 1),
            "brdrdash" | "brdrdashsm" | "brdrdashd" | "brdrdashdd" | "brdrdashdotstr" => Box::new(|r| r.kind = 2),
            "brdrdot" => Box::new(|r| r.kind = 3),
            "brdrnone" | "brdrnil" | "brdrtbl" => Box::new(|r| r.width = 0.0),
            "brdrw" => Box::new(move |r| {
                if r.width > 0.0 {
                    r.width = (v as f32 / 20.0).clamp(0.25, 12.0) * if r.kind == 1 { 3.0 } else { 1.0 }
                }
            }),
            "brdrcf" => Box::new(move |r| r.color = v),
            "brsp" => Box::new(move |r| r.space = (v as f32 / 20.0).clamp(0.0, 100.0)),
            _ => return false,
        };
        let side = self.st.side;
        let def = if self.st.inner_row { &mut self.inner } else { &mut self.def };
        match side {
            Side::None => {}
            Side::Para(k) => f(Rc::make_mut(&mut self.st.pf).rules[k].get_or_insert(one)),
            Side::ParaAll => Rc::make_mut(&mut self.st.pf).rules.iter_mut().for_each(|r| f(r.get_or_insert(one))),
            Side::Page(k) => f(&mut self.borders().sides[k]),
            Side::Cell(k) => f(def.cell.lines[k].get_or_insert(one)),
            Side::Row(k) => f(def.lines[k].get_or_insert(one)),
        }
        true
    }

    fn table_word(&mut self, w: &str, n: Option<i32>) -> bool {
        let inner = self.st.inner_row;
        let text = self.st.dest == Dest::Text;
        match w {
            "cell" if text => self.end_cell(false),
            "nestcell" if text => self.end_cell(true),
            "row" if text => self.end_row(false),
            "nestrow" if text => self.end_row(true),
            "trowd" => {
                *(if inner { &mut self.inner } else { &mut self.def }) = Def::default();
                if let Some(s) = self.stories.last_mut().filter(|s| !inner && s.row_from.is_none()) {
                    s.row_from = Some(s.out.len());
                }
            }
            _ => {}
        }
        let v = n.unwrap_or(0);
        let mut side = None;
        let d = if inner { &mut self.inner } else { &mut self.def };
        let pad = |to: &mut Option<f32>| *to = Some(tw(n));
        match w {
            "cell" | "nestcell" | "row" | "nestrow" | "trowd" => {}
            "cellx" => d.cell_at(v),
            "trleft" => d.left = v.clamp(-31_680, 31_680),
            "trgaph" => d.gap = v,
            "trhdr" => d.header = on(n),
            "trkeep" => d.whole = on(n),
            "trrh" => d.height = v,
            "trql" => d.align = 0,
            "trqc" => d.align = 1,
            "trqr" => d.align = 2,
            "trpaddt" => pad(&mut d.pads[geo::TOP]),
            "trpaddl" => pad(&mut d.pads[geo::LEFT]),
            "trpaddb" => pad(&mut d.pads[geo::BOTTOM]),
            "trpaddr" => pad(&mut d.pads[geo::RIGHT]),
            // Word writes the space over and at the left of a cell under each other's names.
            "clpadt" => pad(&mut d.cell.pads[geo::LEFT]),
            "clpadl" => pad(&mut d.cell.pads[geo::TOP]),
            "clpadb" => pad(&mut d.cell.pads[geo::BOTTOM]),
            "clpadr" => pad(&mut d.cell.pads[geo::RIGHT]),
            "clmrg" => d.cell.joins = true,
            "clvmgf" => d.cell.top = true,
            "clvmrg" => d.cell.under = true,
            "clvertalt" => d.cell.v_align = 0,
            "clvertalc" => d.cell.v_align = 1,
            "clvertalb" => d.cell.v_align = 2,
            "cltxbtlr" => d.cell.dir = 1,
            "cltxtbrl" | "cltxtbrlv" => d.cell.dir = 2,
            "clcbpat" => d.cell.shade.2 = v,
            "clcfpat" => d.cell.shade.1 = v,
            "clshdng" => d.cell.shade.0 = v,
            "clbrdrt" => side = Some(Side::Cell(geo::TOP)),
            "clbrdrl" => side = Some(Side::Cell(geo::LEFT)),
            "clbrdrb" => side = Some(Side::Cell(geo::BOTTOM)),
            "clbrdrr" => side = Some(Side::Cell(geo::RIGHT)),
            "trbrdrt" => side = Some(Side::Row(geo::TOP)),
            "trbrdrl" => side = Some(Side::Row(geo::LEFT)),
            "trbrdrb" => side = Some(Side::Row(geo::BOTTOM)),
            "trbrdrr" => side = Some(Side::Row(geo::RIGHT)),
            "trbrdrh" => side = Some(Side::Row(4)),
            "trbrdrv" => side = Some(Side::Row(5)),
            "cldglu" | "cldgll" => side = Some(Side::None),
            _ => return false,
        }
        if let Some(s) = side {
            self.st.side = s;
        }
        true
    }

    /// What the section says of its columns.
    fn columns(&mut self) -> &mut Columns {
        Arc::make_mut(self.sec.columns.get_or_insert_with(Default::default))
    }

    /// The section as it is known at its end.
    pub(super) fn section_now(&self) -> PageSetup {
        let columns = self.sec.columns.as_ref().and_then(|c| Columns::of(i32::from(c.count), c.each.clone(), c.line));
        let borders = self.sec.borders.as_deref().and_then(|b| PageBorders::of(b.sides.map(|s| Rule { color: self.color(s.color), ..s }), b.of_sheet, b.pages, b.behind));
        PageSetup { columns, borders, ..self.sec.clone() }
    }

    /// The lines around the page of this section. Their colours are numbers of the colour table.
    fn borders(&mut self) -> &mut PageBorders {
        Arc::make_mut(self.sec.borders.get_or_insert_with(Default::default))
    }

    /// The document and its sections.
    fn page_word(&mut self, w: &str, n: Option<i32>) -> bool {
        let v = tw(n);
        match w {
            "sect" => self.end_section_mark(),
            "sectd" => {
                self.sec = self.page.clone();
                self.col_no = 0;
            }
            // The section goes on on the same page: the two are one here.
            "sbknone" => {
                if self.body() && self.ends.last().is_some_and(|e| e.0 == self.stories[0].out.len()) {
                    self.ends.pop();
                    self.same_section = true;
                }
            }
            "pgwsxn" => self.sec.w = v,
            "pghsxn" => self.sec.h = v,
            "marglsxn" => self.sec.left = v,
            "margrsxn" => self.sec.right = v,
            "margtsxn" => self.sec.top = v.abs(),
            "margbsxn" => self.sec.bottom = v.abs(),
            "headery" => self.sec.head_at = v,
            "footery" => self.sec.foot_at = v,
            "cols" => {
                let n = n.unwrap_or(1).clamp(1, Columns::MOST);
                self.sec.cols = n.min(4);
                self.columns().count = n as u16;
            }
            "pgbrdrt" | "pgbrdrl" | "pgbrdrb" | "pgbrdrr" => {
                let k = match w { "pgbrdrt" => geo::TOP, "pgbrdrl" => geo::LEFT, "pgbrdrb" => geo::BOTTOM, _ => geo::RIGHT };
                self.st.side = Side::Page(k);
                self.borders().sides[k] = Rule { width: 0.5, ..Rule::default() };
            }
            "pgbrdropt" => {
                let n = n.unwrap_or(0);
                let b = self.borders();
                (b.pages, b.behind, b.of_sheet) = ((n & 7).min(2) as u8, n & 8 != 0, (n >> 5) & 7 == 1);
            }
            "linebetcol" => self.columns().line = true,
            "colno" => self.col_no = n.unwrap_or(1).clamp(1, Columns::MOST) as usize - 1,
            "colw" | "colsr" => {
                let at = self.col_no;
                let c = self.columns();
                if c.each.len() <= at {
                    c.each.resize(at + 1, [0.0; 2]);
                }
                c.each[at][usize::from(w == "colsr")] = v;
            }
            "colsx" => self.sec.col_gap = v,
            "linemod" => {
                self.sec.line_numbers = n.unwrap_or(0) > 0;
                self.sec.line_step = n.unwrap_or(1).max(1);
            }
            "linecont" | "linerestart" => self.sec.line_restart = false,
            "lineppage" => self.sec.line_restart = true,
            "titlepg" => {
                self.first_page |= self.all_heads.is_empty();
                self.titled.push(self.all_heads.len());
            }
            "paperw" | "paperh" | "margl" | "margr" | "margt" | "margb" => {
                for p in [&mut self.page, &mut self.sec] {
                    match w {
                        "paperw" => p.w = v,
                        "paperh" => p.h = v,
                        "margl" => p.left = v,
                        "margr" => p.right = v,
                        "margt" => p.top = v.abs(),
                        _ => p.bottom = v.abs(),
                    }
                }
            }
            "facingp" => self.facing = true,
            "viewbksp" => self.show_back = on(n),
            "deftab" => self.tab = v.clamp(0.0, 1000.0),
            "ansicpg" => self.ansi = n.filter(|n| *n > 0).map_or(self.ansi, |n| n as u32),
            "mac" => self.ansi = 10000,
            "pc" => self.ansi = 437,
            "pca" => self.ansi = 850,
            "deff" => self.deff = n.unwrap_or(0),
            _ => return false,
        }
        true
    }
}
