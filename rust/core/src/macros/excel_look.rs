//! Fonts, colours, borders, notes and rules of cells for a macro.

use super::excel::*;
use super::run::{Args, Machine};
use super::value::*;
use crate::edit::sheet::Range;
use crate::{Border, CellFmt, Sheet};

/// The colour of a cell (ARGB) as a macro counts it (blue first).
pub(super) fn to_long(argb: u32) -> i32 {
    ((argb & 0xFF) << 16 | argb & 0xFF00 | argb >> 16 & 0xFF) as i32
}

pub(super) fn to_argb(c: i32) -> u32 {
    let c = c as u32;
    0xFF00_0000 | (c & 0xFF) << 16 | c & 0xFF00 | c >> 16 & 0xFF
}


/// The usual theme colours: background 1, text 1, background 2, text 2, accents 1 to 6, links.
fn theme(i: i32) -> u32 {
    const T: [u32; 12] = [0xFFFFFF, 0x000000, 0xE7E6E6, 0x44546A, 0x4472C4, 0xED7D31, 0xA5A5A5, 0xFFC000, 0x5B9BD5, 0x70AD47, 0x0563C1, 0x954F72];
    0xFF00_0000 | usize::try_from(i64::from(i) - 1).ok().and_then(|i| T.get(i)).copied().unwrap_or(0)
}

/// Lighter (above 0) or darker.
fn tint(argb: u32, t: f64) -> u32 {
    let one = |s: u32| {
        let v = f64::from(argb >> s & 0xFF);
        let v = if t < 0.0 { v * (1.0 + t.max(-1.0)) } else { v + (255.0 - v) * t.min(1.0) };
        (v.round() as u32) << s
    };
    0xFF00_0000 | one(16) | one(8) | one(0)
}


/// The kinds and the comparisons of Excel, in the numbers of `Validation`.
const KINDS: [u8; 7] = [1, 2, 0, 4, 5, 3, 6];
const OPS: [u8; 8] = [6, 7, 4, 5, 0, 1, 2, 3];

fn area(v: &crate::Validation) -> Range {
    Range { r1: v.r1, c1: v.c1, r2: v.r2, c2: v.c2 }
}

impl State {
    /// The 56 colours that a macro can name by a number.
    fn palette(&self, i: i32) -> u32 {
        usize::try_from(i64::from(i) - 1).ok().and_then(|i| self.colors.borrow().get(i).copied()).map_or(0, |c| 0xFF00_0000 | c)
    }

    fn palette_index(&self, argb: u32) -> i32 {
        self.colors.borrow().iter().position(|c| *c == argb & 0xFF_FFFF).map_or(-4142, |i| i as i32 + 1)
    }

    /// A colour from one of the three members that set it.
    fn color_of(&self, n: &str, v: &Value) -> Res<u32> {
        let v = v.to_i32()?;
        Ok(match n {
            "color" => to_argb(v),
            "colorindex" => self.palette(v),
            _ => theme(v),
        })
    }
}

impl Item {
    pub fn interior(&self, c: &Cells, n: &str) -> Res<Value> {
        let fill = |s: &Sheet, r: u32, c: u32| s.fmt_of(r, c).fill;
        match n {
            "" | "color" => c.same(&self.st, fill, |v| Value::Double(if v == 0 { 16_777_215.0 } else { f64::from(to_long(v)) })),
            "colorindex" => c.same(&self.st, fill, |v| Value::Long(if v == 0 { -4142 } else { self.st.palette_index(v) })),
            "pattern" => c.same(&self.st, fill, |v| Value::Long(if v != 0 { 1 } else { -4142 })),
            "tintandshade" | "patterntintandshade" => Ok(Value::Double(0.0)),
            _ => fault(438),
        }
    }

    pub fn set_interior(&self, c: &Cells, n: &str, v: Value) -> Res<()> {
        let fill = match n {
            "color" | "colorindex" | "themecolor" => self.st.color_of(n, &v)?,
            "pattern" if v.to_i32()? != -4142 => return Ok(()),
            "pattern" => 0,
            "tintandshade" => {
                let t = v.to_f64()?;
                return c.format(&self.st, |f| f.fill = if f.fill == 0 { 0 } else { tint(f.fill, t) });
            }
            "patterncolorindex" | "patterncolor" | "patterntintandshade" | "patternthemecolor" => return Ok(()),
            _ => return fault(438),
        };
        c.format(&self.st, |f| f.fill = fill)
    }

    pub fn tab(&self, id: u32, n: &str) -> Res<Value> {
        let c = self.st.sheet(id, |s| s.tab_color)?;
        match (n, c) {
            ("color", 0) => Ok(Value::Bool(false)),
            ("color", c) => Ok(Value::Long(to_long(c))),
            ("colorindex", 0) => Ok(Value::Long(-4142)),
            ("colorindex", c) => Ok(Value::Long(self.st.palette_index(c))),
            _ => fault(438),
        }
    }

    pub fn set_tab(&self, id: u32, n: &str, v: Value) -> Res<()> {
        let c = match (n, &v) {
            ("color", Value::Bool(_)) => 0,
            ("color" | "colorindex" | "themecolor", v) => self.st.color_of(n, v)?,
            ("tintandshade", _) => return Ok(()),
            _ => return fault(438),
        };
        self.st.change(id, |s| s.tab_color = c)
    }

    pub fn font(&self, c: &Cells, n: &str) -> Res<Value> {
        let st = &self.st;
        let yes = |f: fn(&CellFmt) -> bool| c.same(st, move |s, r, c| f(&s.fmt_of(r, c)), Value::Bool);
        match n {
            "bold" => yes(|f| f.bold),
            "italic" => yes(|f| f.italic),
            "strikethrough" => yes(|f| more_of(f).strike),
            "superscript" => yes(|f| more_of(f).raised > 0),
            "subscript" => yes(|f| more_of(f).raised < 0),
            "underline" => c.same(
                st,
                |s, r, c| {
                    let f = s.fmt_of(r, c);
                    (f.underline, f.underline && more_of(&f).double_underline)
                },
                |v| {
                    Value::Long(match v {
                        (_, true) => -4119,
                        (true, _) => 2,
                        _ => -4142,
                    })
                },
            ),
            "size" => c.same(
                st,
                |s, r, c| match s.drawn(s.fmt_of(r, c)).size {
                    0 => s.usual_font().1,
                    n => n,
                },
                |v| Value::Double(f64::from(v) / 2.0),
            ),
            "" | "name" => c.same(st, |s, r, c| more_of(&s.drawn(s.fmt_of(r, c))).font.unwrap_or_else(|| s.usual_font().0), Value::text),
            "color" => c.same(st, |s, r, c| s.fmt_of(r, c).color, |v| Value::Double(f64::from(to_long(v)))),
            "colorindex" => c.same(st, |s, r, c| s.fmt_of(r, c).color, |v| Value::Long(if v == 0 { -4105 } else { self.st.palette_index(v) })),
            "fontstyle" => c.same(
                st,
                |s, r, c| (s.fmt_of(r, c).bold, s.fmt_of(r, c).italic),
                |v| {
                    Value::text(match v {
                        (true, true) => "Bold Italic",
                        (true, _) => "Bold",
                        (_, true) => "Italic",
                        _ => "Regular",
                    })
                },
            ),
            "tintandshade" => Ok(Value::Double(0.0)),
            "outlinefont" | "shadow" => Ok(self.kept(n).unwrap_or(Value::Bool(false))),
            "background" => Ok(Value::Long(-4105)),
            _ => fault(438),
        }
    }

    pub fn set_font(&self, c: &Cells, n: &str, v: Value) -> Res<()> {
        let st = &self.st;
        match n {
            "bold" | "italic" => {
                let v = v.to_bool()?;
                c.format(st, |f| if n == "bold" { f.bold = v } else { f.italic = v })
            }
            "underline" => {
                let k = match v {
                    Value::Bool(b) => if b { 2 } else { -4142 },
                    v => v.to_i32()?,
                };
                c.format(st, |f| f.underline = k != -4142)?;
                c.look(st, |m| m.double_underline = k == -4119 || k == 5)
            }
            "size" => {
                let v = v.to_f64()?;
                if !(1.0..=409.0).contains(&v) {
                    return fail("The size of the letters must be 1 to 409");
                }
                c.format(st, |f| f.size = (v * 2.0).round() as u16)
            }
            "" | "name" => {
                let t = v.to_text()?.to_string();
                c.look(st, |m| m.font = Some(t.clone()))
            }
            "strikethrough" => {
                let v = v.to_bool()?;
                c.look(st, |m| m.strike = v)
            }
            "superscript" | "subscript" => {
                let k = if !v.to_bool()? { 0 } else if n == "superscript" { 1 } else { -1 };
                c.look(st, |m| m.raised = k)
            }
            "color" | "colorindex" | "themecolor" => {
                let v = self.st.color_of(n, &v)?;
                c.format(st, |f| f.color = v)
            }
            "fontstyle" => {
                let t = v.to_text()?.to_lowercase();
                c.format(st, |f| (f.bold, f.italic) = (t.contains("bold"), t.contains("italic")))
            }
            "tintandshade" | "themefont" => Ok(()),
            "outlinefont" | "shadow" | "background" => {
                self.keep(n, v);
                Ok(())
            }
            _ => fault(438),
        }
    }

    pub fn border(&self, c: &Cells, side: i32, n: &str) -> Res<Value> {
        // [left, right, top, bottom]
        let k = match side {
            7 => 0,
            10 => 1,
            8 => 2,
            _ => 3,
        };
        let get = |s: &Sheet, r: u32, c: u32| s.fmt_of(r, c).border[k];
        let value: Box<dyn Fn(Border) -> Value> = match n {
            "" | "linestyle" => Box::new(|b| {
                Value::Long(match b.style {
                    0 => -4142,
                    4 => -4119,
                    5 => -4115,
                    6 => -4118,
                    _ => 1,
                })
            }),
            "weight" => Box::new(|b| {
                Value::Long(match b.style {
                    2 => -4138,
                    3 | 4 => 4,
                    7 => 1,
                    _ => 2,
                })
            }),
            "color" => Box::new(|b| Value::Double(f64::from(to_long(b.color)))),
            "colorindex" => Box::new(|b| Value::Long(if b.color == 0 { -4105 } else { self.st.palette_index(b.color) })),
            _ => return fault(438),
        };
        c.same(&self.st, get, value)
    }

    /// `all`: the side of each cell; else the side of the whole range.
    pub fn set_border(&self, c: &Cells, side: i32, all: bool, n: &str, v: &Value) -> Res<()> {
        self.st.guard(c)?;
        let color = match n {
            "color" | "colorindex" | "themecolor" => Some(self.st.color_of(n, v)?),
            "tintandshade" => return Ok(()),
            "" | "linestyle" | "weight" => None,
            _ => return fault(438),
        };
        let (dash, k) = (n != "weight", if color.is_none() { v.to_i32()? } else { 0 });
        let edit = |b: &mut Border| {
            if let Some(c) = color {
                (b.color, b.style) = (c, b.style.max(1));
            } else if dash {
                b.style = match k {
                    -4142 | 0 => 0,
                    -4119 => 4,
                    -4115 | 4 | 5 | 13 => 5,
                    -4118 => 6,
                    _ if matches!(b.style, 2 | 3) => b.style,
                    _ => 1,
                };
                if b.style == 0 {
                    b.color = 0;
                }
            } else {
                b.style = match k {
                    1 => 7,
                    -4138 => 2,
                    4 => 3,
                    _ => 1,
                };
            }
        };
        for g in c.areas.iter() {
            let one = Cells::one(c.sheet, *g);
            if side == 5 || side == 6 {
                one.look(&self.st, |m| {
                    let (down, up, mut b) = m.diagonal.unwrap_or_default();
                    edit(&mut b);
                    let on = b.style != 0;
                    m.diagonal = Some((if side == 5 { on } else { down }, if side == 6 { on } else { up }, b)).filter(|d| d.0 || d.1);
                })?;
                continue;
            }
            one.each(&self.st, |s, r, c| {
                // [left, right, top, bottom]
                let on: [bool; 4] = match side {
                    7 => [all || c == g.c1, false, false, false],
                    10 => [false, all || c == g.c2, false, false],
                    8 => [false, false, all || r == g.r1, false],
                    9 => [false, false, false, all || r == g.r2],
                    11 => [c > g.c1, c < g.c2, false, false],
                    12 => [false, false, r > g.r1, r < g.r2],
                    1 => [true, false, false, false],
                    2 => [false, true, false, false],
                    3 => [false, false, true, false],
                    4 => [false, false, false, true],
                    _ => [true; 4],
                };
                if on.contains(&true) {
                    let code = s.num_text(r, c).cloned();
                    let mut f = s.fmt_of(r, c);
                    (0..4).filter(|k| on[*k]).for_each(|k| edit(&mut f.border[k]));
                    set_format(s, r, c, f, code);
                }
            })?;
        }
        Ok(())
    }

    pub fn note(&self, m: &mut Machine, c: &Cells, n: &str, a: &Args) -> Res<Value> {
        let at = (c.first().r1, c.first().c1);
        match n {
            "text" => {
                if let Some(t) = text_at(m, a, 0, "text")? {
                    self.st.change(c.sheet, |s| s.comments.insert(at, t))?;
                }
                Ok(Value::text(self.st.sheet(c.sheet, |s| s.comments.get(&at).cloned().unwrap_or_default())?))
            }
            "delete" => {
                self.st.change(c.sheet, |s| s.comments.remove(&at))?;
                Ok(Value::Empty)
            }
            "visible" => Ok(Value::Bool(false)),
            "parent" => Ok(self.cells(c.clone())),
            "author" => Ok(Value::text("")),
            "shape" => Ok(self.give(What::Quiet("Shape"))),
            _ => fault(438),
        }
    }

    pub fn validation(&self, m: &mut Machine, c: &Cells, n: &str, a: &Args) -> Res<Value> {
        let g = c.first();
        let find = |f: &dyn Fn(&crate::Validation) -> Value| self.st.sheet(c.sheet, |s| s.validations.iter().find(|v| cross(area(v), g).is_some()).map(f))?.map_or_else(|| fault(1004), Ok);
        match n {
            "delete" => {
                self.st.change(c.sheet, |s| s.validations.retain(|v| !c.areas.iter().any(|g| cross(area(v), *g).is_some())))?;
                Ok(Value::Empty)
            }
            "add" => {
                let kind = int_at(m, a, 0, "type")?.unwrap_or(0);
                let op = int_at(m, a, 2, "operator")?.unwrap_or(1);
                let style = match int_at(m, a, 1, "alertstyle")? { Some(2) => "warning", Some(3) => "information", _ => "" };
                let one = text_at(m, a, 3, "formula1")?.unwrap_or_default();
                let two = text_at(m, a, 4, "formula2")?.unwrap_or_default();
                let pick = |l: &[u8], i: i32| usize::try_from(i64::from(i) - 1).ok().and_then(|i| l.get(i)).copied();
                let Some(k) = pick(&KINDS, kind) else { return Ok(Value::Empty) };
                let items = if k == 0 && !one.starts_with('=') { one.split(',').map(|t| t.trim().to_string()).collect() } else { Vec::new() };
                let (v1, v2) = if items.is_empty() { (one, two) } else { Default::default() };
                self.st.change(c.sheet, |s| {
                    s.validations.retain(|v| !c.areas.iter().any(|g| cross(area(v), *g).is_some()));
                    for g in c.areas.iter() {
                        let (items, v1, v2) = (items.clone(), v1.clone(), v2.clone());
                        let mut v = crate::Validation { r1: g.r1, c1: g.c1, r2: g.r2, c2: g.c2, allow_blank: true, kind: k, op: pick(&OPS, op).unwrap_or(6), items, v1, v2, ..Default::default() };
                        v.say("showInputMessage", "1");
                        v.say("errorStyle", style);
                        s.validations.push(v);
                    }
                })?;
                Ok(Value::Empty)
            }
            "type" => find(&|v| Value::Long(KINDS.iter().position(|k| *k == v.kind).map_or(0, |i| i as i32 + 1))),
            "operator" => find(&|v| Value::Long(OPS.iter().position(|k| *k == v.op).map_or(1, |i| i as i32 + 1))),
            "formula1" => find(&|v| Value::text(if v.items.is_empty() { v.v1.clone() } else { v.items.join(",") })),
            "formula2" => find(&|v| Value::text(&*v.v2)),
            "errormessage" => find(&|v| Value::text(&*v.error)),
            "errortitle" => find(&|v| Value::text(&*v.error_title)),
            "ignoreblank" => find(&|v| Value::Bool(v.allow_blank)),
            "inputtitle" => find(&|v| Value::text(v.said("promptTitle").unwrap_or(""))),
            "inputmessage" => find(&|v| Value::text(v.said("prompt").unwrap_or(""))),
            // The word in the file says the opposite.
            "incelldropdown" => find(&|v| Value::Bool(!matches!(v.said("showDropDown"), Some("1" | "true")))),
            "showinput" => find(&|v| Value::Bool(matches!(v.said("showInputMessage"), Some("1" | "true")))),
            "showerror" => find(&|v| Value::Bool(v.said("showErrorMessage").is_none_or(|t| t == "1" || t == "true"))),
            "alertstyle" => find(&|v| Value::Long(match v.said("errorStyle") { Some("warning") => 2, Some("information") => 3, _ => 1 })),
            "modify" => fail("\"Validation.Modify\" does not work in Voffice: use Delete and Add"),
            n => self.quiet(n),
        }
    }

    pub fn set_validation(&self, c: &Cells, n: &str, v: Value) -> Res<()> {
        let (yes, text) = (v.to_bool().unwrap_or(false), v.to_text().map(|t| t.to_string()).unwrap_or_default());
        self.st.change(c.sheet, |s| {
            for r in s.validations.iter_mut().filter(|v| c.areas.iter().any(|g| cross(area(v), *g).is_some())) {
                match n {
                    "ignoreblank" => r.say("allowBlank", if yes { "1" } else { "" }),
                    "errortitle" => r.say("errorTitle", &text),
                    "errormessage" => r.say("error", &text),
                    "inputtitle" => r.say("promptTitle", &text),
                    "inputmessage" => r.say("prompt", &text),
                    "incelldropdown" => r.say("showDropDown", if yes { "" } else { "1" }),
                    "showinput" => r.say("showInputMessage", if yes { "1" } else { "0" }),
                    "showerror" => r.say("showErrorMessage", if yes { "1" } else { "0" }),
                    _ => {}
                }
            }
        })
    }

    pub fn conditions(&self, c: &Cells, n: &str) -> Res<Value> {
        let hit = |v: &crate::CondRule| c.areas.iter().any(|g| cross(Range { r1: v.r1, c1: v.c1, r2: v.r2, c2: v.c2 }, *g).is_some());
        match n {
            "delete" => {
                self.st.change(c.sheet, |s| s.cond.retain(|v| !hit(v)))?;
                Ok(Value::Empty)
            }
            "count" => Ok(Value::Long(self.st.sheet(c.sheet, |s| s.cond.iter().filter(|v| hit(v)).count())? as i32)),
            _ => fail("Macros in Voffice cannot add conditional formats yet"),
        }
    }
}
