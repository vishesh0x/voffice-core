//! What a frame on a slide holds beside tables and charts: SmartArt and objects of other programs.

use super::*;

/// The most boxes of a SmartArt that has no drawing in its file.
const MOST_BOXES: usize = 200;

fn with_prefix(n: &mut Node, from: &str, to: &str) {
    if let Some(l) = n.name.strip_prefix(from) {
        n.name = format!("{to}{l}");
    }
    n.children.iter_mut().for_each(|c| with_prefix(c, from, to));
}

/// The text of a shape has the colour that the colours of the SmartArt give its kind: the saved drawing always says white.
fn text_colors(n: &mut Node, data: &Node, colors: &Node, depth: usize) {
    if depth > 50 {
        return;
    }
    if n.name == "p:sp" {
        let point = n.attr("modelId").and_then(|id| data.all_local("pt").into_iter().find(|p| p.attr("modelId") == Some(id)));
        let kind = point.and_then(|p| p.children.iter().find(|c| c.name.ends_with(":prSet"))).and_then(|s| s.attr("presStyleLbl"));
        let label = kind.and_then(|k| colors.all_local("styleLbl").into_iter().find(|l| l.attr("name") == Some(k)));
        let color = label.and_then(|l| l.all_local("txFillClrLst").first().and_then(|l| l.children.first()).cloned());
        let font = n.children.iter_mut().find(|c| c.name == "p:style").and_then(|s| s.children.iter_mut().find(|c| c.name == "a:fontRef"));
        if let (Some(color), Some(font)) = (color, font) {
            font.children = vec![color];
            font.order.clear();
        }
        return;
    }
    n.children.iter_mut().for_each(|c| text_colors(c, data, colors, depth + 1));
}

impl Reader<'_> {
    /// A SmartArt: the drawing that PowerPoint saved with it, or a box for each of its texts when there is none.
    pub(super) fn smart_art(&mut self, ids: &Node, part: &str, th: &ThemeInfo, b: [f32; 5], out: &mut Vec<SShape>) {
        let data_key = self.rel_target(part, ids.attr("r:dm"));
        let data = self.xml(data_key.as_deref());
        // The ground of the whole drawing, and the line around it.
        let mut ground = Node::new("p:spPr", &[]);
        for c in data.iter().flat_map(|d| &d.children).filter(|c| c.name.ends_with(":bg") || c.name.ends_with(":whole")) {
            c.children.iter().for_each(|c| ground.add(c.clone()));
        }
        if let Some(p) = self.pic_fill_of(&ground, data_key.as_deref().unwrap_or(part), th) {
            let mut sh = SShape { x: b[0], y: b[1], w: b[2], h: b[3], ..Default::default() };
            p.put(&mut sh);
            out.push(sh);
        } else if ground.children.iter().any(|c| matches!(c.name.as_str(), "a:solidFill" | "a:gradFill")) || ground.child("a:ln").is_some_and(|l| has_fill_spec(Some(l)) && l.child("a:noFill").is_none()) {
            out.push(SShape { x: b[0], y: b[1], w: b[2], h: b[3], fill: fill_color_of(Some(&ground), th), line: fill_color_of(ground.child("a:ln"), th), look: look_of(Some(&ground), th, None), ..Default::default() });
        }
        let rels = self.rels(part);
        let named = data.as_ref().and_then(|d| d.all_local("dataModelExt").first().and_then(|e| e.attr("relId").map(str::to_string)));
        let is_drawing = |r: &&Rel| r.ty.ends_with("/diagramDrawing");
        let key = named
            .and_then(|id| rels.iter().find(|r| r.id == id))
            .or_else(|| rels.iter().find(is_drawing).filter(|_| rels.iter().filter(is_drawing).count() == 1))
            .map(|r| r.target.clone());
        let at = Xf { ox: b[0] * self.w_e, oy: b[1] * self.h_e, sx: 1.0, sy: 1.0 };
        if let Some(mut d) = self.xml(key.as_deref()) {
            with_prefix(&mut d, "dsp:", "p:");
            let colors = self.rel_target(part, ids.attr("r:cs"));
            if let (Some(data), Some(colors)) = (&data, self.xml(colors.as_deref())) {
                text_colors(&mut d, data, &colors, 0);
            }
            if let (Some(tree), Some(key), true) = (d.child("p:spTree"), key, self.group_depth < MAX_GROUP_DEPTH) {
                let from = out.len();
                self.group_depth += 1;
                self.tree(tree, &key, th, at, out, true, &TreeMode::Artwork, None);
                self.group_depth -= 1;
                if out.len() > from {
                    return;
                }
            }
        }
        let texts: Vec<String> = data
            .iter()
            .flat_map(|d| d.all_local("pt"))
            .filter(|p| matches!(p.attr("type"), None | Some("node")))
            .filter_map(|p| p.children.iter().find(|c| c.name.ends_with(":t")))
            .map(|t| t.kids("a:p").map(|p| p.all("a:t").iter().map(|t| t.text.as_str()).collect::<String>()).collect::<Vec<_>>().join("\n"))
            .filter(|t| !t.trim().is_empty())
            .take(MOST_BOXES)
            .collect();
        if texts.is_empty() {
            return;
        }
        // Boxes in rows, about as wide as a row of cards.
        let (w, h) = ((b[2] * self.w_e).max(1.0), (b[3] * self.h_e).max(1.0));
        let cols = ((texts.len() as f32 * w / h / 1.6).sqrt().ceil() as usize).clamp(1, texts.len());
        let rows = texts.len().div_ceil(cols);
        let (cw, ch) = (b[2] / cols as f32, b[3] / rows as f32);
        let color = th.scheme.get("accent1").copied().unwrap_or(0xFF44_72C4u32 as i32);
        for (i, t) in texts.into_iter().enumerate() {
            let lines = t.split('\n').map(|t| SLine { align: 1, color: Some(if theme::white_on(color as u32) { -1 } else { 0xFF00_0000u32 as i32 }), ..SLine::new(t, 18.0) }).collect();
            out.push(SShape {
                x: b[0] + cw * ((i % cols) as f32 + 0.04),
                y: b[1] + ch * ((i / cols) as f32 + 0.06),
                w: cw * 0.92,
                h: ch * 0.88,
                geom: "roundRect".into(),
                fill: Some(color),
                lines,
                anchor: 1,
                ..Default::default()
            });
        }
    }

    /// An object of another program (a sheet, an equation): the picture that the file has of it.
    pub(super) fn object(&mut self, n: &Node, data: &Node, part: &str, b: [f32; 5], out: &mut Vec<SShape>) {
        let pic = data.all("p:pic").into_iter().next();
        let image = match pic {
            Some(p) => {
                let rid = first_all(p, "a:blip").and_then(|bl| bl.attr("r:embed")).map(|s| s.to_string());
                self.picture(part, rid.as_deref())
            }
            None => {
                // An older file has the picture in a drawing of its own (VML), under the name of the shape.
                let id = data.all("p:oleObj").iter().find_map(|o| o.attr("spid")).map(str::to_string);
                id.and_then(|id| {
                    let key = self.rel_of_type(part, "vmlDrawing")?;
                    let vml = self.xml(Some(&key))?;
                    let shape = vml.all_local("shape").into_iter().find(|s| s.attr("id") == Some(&id) || s.attr("o:spid") == Some(&id))?;
                    let rid = shape.all_local("imagedata").first().and_then(|i| i.attr("o:relid").or_else(|| i.attr("r:id"))).map(str::to_string);
                    self.picture(&key, rid.as_deref())
                })
            }
        };
        match image {
            Some(p) => out.push(SShape { x: b[0], y: b[1], w: b[2], h: b[3], image: Some(p), crop: pic.and_then(crop_of_node), alt_text: alt_of(n), ..Default::default() }),
            None if b[2] > 0.0 && b[3] > 0.0 => out.push(picture_gap(b, n)),
            None => {}
        }
    }

    /// Turns and mirrors the shapes of a group as the group says; `x` is its a:xfrm and `on` the place of the group around it.
    pub(super) fn turn_group(&self, x: Option<&Node>, on: Xf, shapes: &mut [SShape]) {
        let Some(x) = x else { return };
        let flag = |a: &str| matches!(x.attr(a), Some("1" | "true"));
        let (flip_h, flip_v) = (flag("flipH"), flag("flipV"));
        let turn = attr_f(x, "rot").unwrap_or(0.0) / 60_000.0;
        if !turn.is_finite() || (turn == 0.0 && !flip_h && !flip_v) {
            return;
        }
        let (Some(off), Some(ext)) = (x.child("a:off"), x.child("a:ext")) else { return };
        let v = |n: &Node, a: &str| attr_f(n, a).unwrap_or(0.0);
        let mid = (on.x(v(off, "x") + v(ext, "cx") / 2.0), on.y(v(off, "y") + v(ext, "cy") / 2.0));
        let (sin, cos) = turn.to_radians().sin_cos();
        for s in shapes {
            let (w, h) = (s.w * self.w_e, s.h * self.h_e);
            let (mut dx, mut dy) = (s.x * self.w_e + w / 2.0 - mid.0, s.y * self.h_e + h / 2.0 - mid.1);
            // A shape first gets the mirror of the group, which also changes the direction of its own turn, then its turn.
            if flip_h {
                dx = -dx;
                s.flip_h = !s.flip_h;
                s.rotation = -s.rotation;
            }
            if flip_v {
                dy = -dy;
                s.flip_v = !s.flip_v;
                s.rotation = -s.rotation;
            }
            let (px, py) = (dx * cos - dy * sin, dx * sin + dy * cos);
            s.rotation += turn;
            s.x = (mid.0 + px - w / 2.0) / self.w_e;
            s.y = (mid.1 + py - h / 2.0) / self.h_e;
        }
    }
}
