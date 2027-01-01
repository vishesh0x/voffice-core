//! What lies over the cells of an .xlsx sheet besides plain charts and pictures: shapes, text boxes, groups, SmartArt, newer
//! charts, form controls and embedded documents. The apps show them and do not change them. A save puts each one back at the
//! place that it has now, with the parts of the file that it needs.

use crate::doc::docx::objects::Source;
use crate::doc::object::{Link, Part, Target};
use crate::macros::press::Press;
use crate::sheet::{Place, Sheet};
use crate::slides::model::SShape;
use crate::xml::{self, esc, Node};
use std::collections::HashMap;
use std::sync::Arc;

const MC: &str = "http://schemas.openxmlformats.org/markup-compatibility/2006";
const XDR: &str = "http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing";

/// Something over the cells of a sheet, by its number in `pictures`, in the charts (see [`Sheet::chart_count`]) or in `objects`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Over {
    Picture(usize),
    Chart(usize),
    Object(usize),
}

/// What is over the cells, from the bottom to the top. `pictures`: how many pictures the sheet has now. Objects that do not
/// show are left out.
pub fn over_cells(s: &Sheet, pictures: usize) -> Vec<Over> {
    let (mut p, mut c) = (0, 0);
    let mut out = Vec::new();
    for k in 0..=s.objects.len() {
        let object = s.objects.get(k);
        let (under_p, under_c) = object.map_or((usize::MAX, usize::MAX), |o| o.over);
        out.extend((p..pictures.min(under_p)).map(Over::Picture));
        out.extend((c..s.chart_count().min(under_c)).map(Over::Chart));
        (p, c) = (p.max(pictures.min(under_p)), c.max(s.chart_count().min(under_c)));
        out.extend(object.filter(|o| o.shows()).map(|_| Over::Object(k)));
    }
    out
}

/// An object of a sheet.
#[derive(Clone, Debug, Default)]
pub struct SheetObject {
    pub place: Place,
    /// What the file says for people who cannot see it, else its name.
    pub name: String,
    /// How it looks. The boxes of the shapes are shares of the place.
    pub shapes: Arc<Vec<SShape>>,
    /// How many of the pictures and of the charts of the sheet the file has under it.
    pub over: (usize, usize),
    /// It shows on the screen and not on paper.
    pub screen_only: bool,
    /// The macro that a press on it starts, after a yes for the file.
    pub press: Option<Press>,
    /// The name that macros know it by.
    pub own_name: String,
    file: Arc<Filed>,
}

impl SheetObject {
    /// Whether there is something to draw: its shapes, or a box with its words.
    pub fn shows(&self) -> bool {
        self.place.cx > 0 && self.place.cy > 0 && (!self.shapes.is_empty() || !self.name.is_empty())
    }

    pub(crate) fn of_odf(place: Place, name: String, shapes: Vec<SShape>, over: (usize, usize), raw: crate::ods_objects::Raw) -> SheetObject {
        SheetObject { place, name, shapes: Arc::new(shapes), over, screen_only: false, press: None, own_name: String::new(), file: Arc::new(Filed { odf: Some(raw), ..Default::default() }) }
    }

    pub(crate) fn odf(&self) -> Option<&crate::ods_objects::Raw> {
        self.file.odf.as_ref()
    }
}

/// A column, the distance in it, a row, and the distance in it.
type Corner = (u32, i64, u32, i64);

/// What a sheet has around its cells that is no object.
#[derive(Clone, Debug, Default)]
pub struct Around {
    pieces: Vec<Piece>,
    /// The kinds of shapes that the older drawing part names.
    types: Vec<String>,
    /// The list of controls stands in a choice for newer programs.
    choice: bool,
}

/// The box of a note as the file has it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NoteBox {
    shape: Piece,
    /// The cell that it had.
    cell: (u32, u32),
}

#[derive(Debug, Default)]
struct Filed {
    /// The content of its anchor in the drawing part.
    drawing: Option<Piece>,
    /// The start tag of the anchor and what follows the content.
    anchor: Anchor,
    /// Its element in the list of controls or of embedded documents.
    control: Option<Piece>,
    embedded: bool,
    /// Its shape in the older drawing part, and the elements that all shapes there use.
    old: Option<Piece>,
    id: u32,
    /// Where it was in the file. As long as it is there, its corners go back as they were.
    was: Option<(Place, Corner)>,
    /// Its element in an OpenDocument sheet.
    odf: Option<crate::ods_objects::Raw>,
}

#[derive(Debug, Default, Clone, PartialEq)]
struct Anchor {
    /// It has the size of the cells under it.
    two: bool,
    edit_as: Option<String>,
    data: String,
    /// The elements that say where it is, as the file has them.
    corners: String,
    absolute: bool,
    /// The anchor stands in a choice for programs that know these names.
    needs: Option<(String, String)>,
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Piece {
    /// `{rel:2}` stands for the name of the third of `links`.
    xml: String,
    links: Vec<Link>,
}

fn local(n: &Node) -> &str {
    n.name.rsplit(':').next().unwrap_or("")
}

fn find<'a>(n: &'a Node, name: &str) -> Option<&'a Node> {
    n.children.iter().find(|c| local(c) == name)
}

/// What the file says about a picture: its crop, frame, effects, link and words, and how it goes with the cells.
#[derive(Debug, PartialEq)]
pub struct PictureFile {
    piece: Piece,
    anchor: Anchor,
    was: (Place, Corner),
    odf: Option<crate::ods_objects::Raw>,
    press: Option<Press>,
}

impl PictureFile {
    pub(crate) fn of_odf(raw: crate::ods_objects::Raw, press: Option<Press>) -> PictureFile {
        PictureFile { piece: Piece::default(), anchor: Anchor::default(), was: Default::default(), odf: Some(raw), press }
    }

    /// The macro that a press on the picture starts, after a yes for the file.
    pub fn press(&self) -> Option<&Press> {
        self.press.as_ref()
    }

    pub(crate) fn odf(&self) -> Option<&crate::ods_objects::Raw> {
        self.odf.as_ref()
    }
}

/// Makes a piece of elements of one part.
struct Taker<'a> {
    /// The picture of the element is that of the app.
    own_picture: bool,
    src: &'a Source<'a>,
    ids: Vec<String>,
    links: Vec<Link>,
    broken: bool,
}

impl Taker<'_> {
    fn link(&mut self, id: &str) -> Option<usize> {
        if let Some(i) = self.ids.iter().position(|o| o == id) {
            return Some(i);
        }
        let l = self.src.link(id)?;
        self.ids.push(id.to_string());
        self.links.push(l);
        Some(self.links.len() - 1)
    }

    fn walk(&mut self, n: &mut Node, depth: usize) {
        if depth > 300 {
            self.broken = true;
            return;
        }
        let picture = n.name.contains("link") || n.name.ends_with("blip");
        n.attrs.retain_mut(|(k, v)| {
            if self.own_picture && n.name.ends_with(":blip") && k == "r:embed" {
                *v = "{pic}".into();
            } else if (k.starts_with("r:") || k == "o:relid") && !v.is_empty() {
                match self.link(v) {
                    Some(i) => *v = format!("{{rel:{i}}}"),
                    None => {
                        self.broken |= !picture;
                        return false;
                    }
                }
            } else if v.contains("{rel:") {
                *v = v.replace("{rel:", "{ rel:");
            }
            true
        });
        n.children.iter_mut().for_each(|c| self.walk(c, depth + 1));
    }

    fn piece(mut self, nodes: &[&Node]) -> Option<Piece> {
        let mut xml = String::new();
        for n in nodes {
            let mut n = (*n).clone();
            self.walk(&mut n, 0);
            self.src.declare(&mut n);
            n.to_mixed_xml(&mut xml);
        }
        // The data of SmartArt names the drawing that shows it, which is a relationship of the drawing part.
        for i in 0..self.links.len() {
            let Target::Part(p) = self.links[i].to.clone() else { continue };
            if !self.links[i].kind.ends_with("/diagramData") {
                continue;
            }
            let text = String::from_utf8_lossy(&p.bytes).into_owned();
            let Some(id) = text.split("relId=\"").nth(1).and_then(|t| t.split('"').next()).map(str::to_string) else { continue };
            let Some(k) = self.link(&id) else { continue };
            let new = text.replace(&format!("relId=\"{id}\""), &format!("relId=\"{{rel:{k}}}\""));
            self.links[i].to = Target::Part(Arc::new(Part { bytes: new.into_bytes(), names_links: true, ..(*p).clone() }));
        }
        (!self.broken && !xml.is_empty()).then_some(Piece { xml, links: self.links })
    }
}

fn piece(src: &Source, nodes: &[&Node]) -> Option<Piece> {
    Taker { own_picture: false, src, ids: Vec::new(), links: Vec::new(), broken: false }.piece(nodes)
}

impl Anchor {
    fn of(src: &Source, n: &Node) -> Anchor {
        Anchor {
            two: local(n) == "twoCellAnchor",
            edit_as: n.attr("editAs").map(str::to_string),
            data: find(n, "clientData").map(|c| c.attrs.iter().filter(|a| !a.0.contains(':')).map(|(k, v)| format!(" {k}=\"{}\"", esc(v))).collect()).unwrap_or_default(),
            corners: n.children.iter().filter(|c| matches!(local(c), "from" | "to" | "pos" | "ext")).fold(String::new(), |mut t, c| {
                let mut c = c.clone();
                src.declare(&mut c);
                c.to_xml(&mut t);
                t
            }),
            absolute: local(n) == "absoluteAnchor",
            needs: None,
        }
    }

    /// The anchor around its content, at a place.
    fn write(&self, s: &Sheet, p: &Place, was: &Option<(Place, Corner)>, content: &str) -> String {
        if *was == Some((*p, end(s, p))) && !self.corners.is_empty() {
            let tag = if self.two { "twoCellAnchor" } else if self.absolute { "absoluteAnchor" } else { "oneCellAnchor" };
            let edit = self.edit_as.as_ref().map(|e| format!(" editAs=\"{}\"", esc(e))).unwrap_or_default();
            return self.choice(format!("<xdr:{tag}{edit}>{}{content}<xdr:clientData{}/></xdr:{tag}>", self.corners, self.data));
        }
        let from = cell("from", (p.col, p.dx, p.row, p.dy));
        let anchor = if self.two {
            let edit = self.edit_as.as_ref().map(|e| format!(" editAs=\"{}\"", esc(e))).unwrap_or_default();
            format!("<xdr:twoCellAnchor{edit}>{from}{}{content}<xdr:clientData{}/></xdr:twoCellAnchor>", cell("to", end(s, p)), self.data)
        } else {
            format!("<xdr:oneCellAnchor>{from}<xdr:ext cx=\"{}\" cy=\"{}\"/>{content}<xdr:clientData{}/></xdr:oneCellAnchor>", p.cx, p.cy, self.data)
        };
        self.choice(anchor)
    }

    fn choice(&self, anchor: String) -> String {
        match &self.needs {
            Some((n, space)) => format!("<mc:AlternateContent xmlns:mc=\"{MC}\"><mc:Choice xmlns:{n}=\"{}\" Requires=\"{n}\">{anchor}</mc:Choice><mc:Fallback/></mc:AlternateContent>", esc(space)),
            None => anchor,
        }
    }
}

// -------------------------------------------------------------------- reading

/// Whether the reader of charts or of pictures takes this anchor: a chart or a picture that stands alone.
pub(crate) fn is_plain(anchor: &Node) -> bool {
    let one = |n: &Node| matches!(local(n), "sp" | "pic" | "graphicFrame" | "grpSp" | "cxnSp" | "contentPart" | "AlternateContent");
    let mut it = anchor.children.iter().filter(|c| one(c));
    let (Some(n), None) = (it.next(), it.next()) else { return false };
    match local(n) {
        "graphicFrame" => n.all_local("chart").iter().any(|c| !c.name.starts_with("cx")),
        "pic" => true,
        _ => false,
    }
}

/// Whether the sheet part names something that [`read`] looks for.
pub(crate) fn has_any(sheet: &Node) -> bool {
    ["drawing", "legacyDrawing", "legacyDrawingHF", "picture"].iter().any(|k| find(sheet, k).is_some())
}

/// Whether the objects of sheets can need a part of the package.
pub(crate) fn needs_part(name: &str) -> bool {
    name.starts_with("xl/") && !["xl/worksheets/sheet", "xl/sharedStrings", "xl/styles", "xl/calcChain", "xl/pivotCache"].iter().any(|p| name.starts_with(p)) || name == "[Content_Types].xml"
}

/// Reads the objects of a sheet. `z` holds the parts of the package.
pub(crate) fn read(z: &HashMap<String, Vec<u8>>, path: &str, sheet: &Node, sh: &mut Sheet) {
    let src = Source::of(z, path, sheet);
    let part = |n: Option<&Node>| -> Option<String> {
        let id = n?.attrs.iter().find(|(k, _)| k.ends_with(":id"))?;
        match src.link(&id.1)?.to {
            Target::Part(p) => Some(p.path.clone()),
            _ => None,
        }
    };

    let mut around = Around { pieces: ["legacyDrawingHF", "picture"].iter().filter_map(|k| piece(&src, &[find(sheet, k)?])).collect(), ..Default::default() };

    // The controls and the embedded documents by the number of their shape.
    let mut controls: Vec<(u32, bool, Piece, Option<Place>)> = Vec::new();
    for (list, one) in [("controls", "control"), ("oleObjects", "oleObject")] {
        around.choice |= list == "controls" && find(sheet, list).is_none();
        for e in sheet.all_local(list).first().iter().flat_map(|l| &l.children) {
            let Some(c) = e.all_local(one).first().copied().or((local(e) == one).then_some(e)) else { continue };
            let Some(id) = c.attr("shapeId").and_then(|v| v.trim().parse().ok()) else { continue };
            let place = c.all_local("anchor").first().and_then(|a| crate::xlsx::anchor_place(a, None, sh));
            controls.extend(piece(&src, &[e]).map(|p| (id, one == "oleObject", p, place)));
        }
    }
    let off = |v: Option<&str>| v.is_some_and(|v| matches!(v.trim(), "0" | "false" | "False" | "f"));
    // The controls that do not print.
    let mut unprinted: Vec<u32> = sheet.all_local("control").iter().filter(|c| c.all_local("controlPr").iter().any(|p| off(p.attr("print")))).filter_map(|c| c.attr("shapeId")?.trim().parse().ok()).collect();
    // The macros of the controls. An ActiveX control has its procedures in the module of the sheet.
    let mut presses: HashMap<u32, Press> = HashMap::new();
    let mut names: HashMap<u32, String> = HashMap::new();
    let mut active: HashMap<u32, crate::sheet_controls::Control> = HashMap::new();
    for c in sheet.all_local("control") {
        let Some(id) = c.attr("shapeId").and_then(|v| v.trim().parse().ok()) else { continue };
        names.extend(c.attr("name").map(|n| (id, n.to_string())));
        let named = c.all_local("controlPr").iter().find_map(|p| Press::named(p.attr("macro")?));
        let of_x = c.attr("r:id").and_then(|r| src.link(r)).filter(|l| l.kind.ends_with("/control"));
        if let Some(p) = named.or_else(|| c.attr("name").filter(|_| of_x.is_some()).map(|n| Press::Control(n.to_string()))) {
            presses.entry(id).or_insert(p);
        }
        if let Some(Link { to: Target::Part(p), .. }) = of_x {
            if let Some(mut look) = crate::macros::dialog::of_active_x(&p).and_then(|c| crate::sheet_controls::of_active(&c)) {
                if let Some(r) = c.all_local("controlPr").iter().find_map(|p| p.attr("listFillRange")) {
                    look.list(r, 0, sh);
                }
                active.insert(id, look);
            }
        }
    }
    // The shapes of the older drawing part, by their numbers.
    let older = part(find(sheet, "legacyDrawing")).unwrap_or_default();
    let mut old: Vec<Old> = Vec::new();
    {
        if let Some(vml) = z.get(&older).and_then(|b| xml::parse_lenient(b).ok()) {
            let vs = Source::of(z, &older, &vml);
            for n in vml.children.iter().filter(|n| !matches!(local(n), "shapelayout")) {
                let Some(shape) = piece(&vs, &[n]) else { continue };
                if local(n) == "shapetype" {
                    // The writer makes that of notes.
                    if n.attr("id") != Some("_x0000_t202") {
                        around.types.push(shape.xml);
                    }
                    continue;
                }
                let data = n.all_local("ClientData").first().copied();
                let num = |k: &str| data.and_then(|d| find(d, k)).and_then(|v| v.text.trim().parse::<u32>().ok());
                if data.is_some_and(|d| d.attr("ObjectType") == Some("Note")) {
                    let Some(at) = num("Row").zip(num("Column")) else { continue };
                    if let Some(note) = sh.extras.get_mut(&at).and_then(|e| e.note.as_mut()) {
                        Arc::make_mut(note).shape = Some(NoteBox { shape, cell: at });
                    }
                    continue;
                }
                let id = [n.attr("o:spid"), n.attr("id")].into_iter().flatten().find_map(|t| t.strip_prefix("_x0000_s")?.parse::<u32>().ok()).unwrap_or(0);
                let place = data.and_then(|d| find(d, "Anchor")).and_then(|a| old_place(&a.text, sh));
                if off(data.and_then(|d| find(d, "PrintObject")).map(|p| p.text.as_str())) {
                    unprinted.push(id);
                }
                let text: Vec<String> = n.all_local("textbox").iter().map(|t| words(t)).collect();
                let text = text.join(" ").trim().to_string();
                let hidden = n.attr("style").is_some_and(|s| s.split(';').any(|p| p.split_once(':').is_some_and(|(k, v)| k.trim() == "visibility" && v.trim() == "hidden")));
                let control = data.filter(|_| !hidden).and_then(|d| crate::sheet_controls::of_vml(d, &text, sh)).map(|c| crate::sheet_controls::Control { body: old_words(n, data), ..c }).or_else(|| active.remove(&id).filter(|_| !hidden));
                let picture = n.all_local("imagedata").first().filter(|_| !hidden).and_then(|i| i.attr("o:relid").or(i.attr("r:id"))).map(str::to_string);
                let press = data.and_then(|d| find(d, "FmlaMacro")).and_then(|m| Press::named(&m.text));
                old.push(Old { id, shape, place, text, control, picture, press });
            }
        }
    }
    sh.around = Arc::new(around);
    let mut old_of = |id: u32| old.iter().position(|o| o.id == id && id > 0).map(|k| old.remove(k));

    let drawing = part(find(sheet, "drawing")).and_then(|p| Some((xml::parse(z.get(&p)?).ok()?, p)));
    if let Some((root, path)) = &drawing {
        let ds = Source::of(z, path, root);
        let mut pictures = 0;
        let mut charts = 0;
        for child in &root.children {
            let (needs, anchor) = match local(child) {
                "AlternateContent" => {
                    let Some(choice) = find(child, "Choice") else { continue };
                    let Some(a) = choice.children.iter().find(|c| local(c).ends_with("Anchor")) else { continue };
                    let needs = choice.attr("Requires").unwrap_or("a14").to_string();
                    let space = ds.space(&needs).or_else(|| choice.attr(&format!("xmlns:{needs}")).map(str::to_string));
                    (space.map(|s| (needs, s)), a)
                }
                "twoCellAnchor" | "oneCellAnchor" | "absoluteAnchor" => (None, child),
                _ => continue,
            };
            if is_plain(anchor) && needs.is_none() {
                if let Some(pic) = anchor.children.iter().find(|c| local(c) == "pic") {
                    keep_picture(&ds, anchor, pic, sh, &mut pictures);
                } else {
                    charts += 1;
                }
                continue;
            }
            let content: Vec<&Node> = anchor.children.iter().filter(|c| !matches!(local(c), "from" | "to" | "pos" | "ext" | "clientData")).collect();
            // Slicers need lists of the workbook that a save does not keep: without them the file is damaged.
            let slicer = |n: &&Node| n.all_local("graphicData").iter().any(|g| g.attr("uri").is_some_and(|u| u.contains("slicer")));
            if content.is_empty() || content.iter().any(slicer) {
                continue;
            }
            let xfrm = content[0].all_local("xfrm").first().and_then(|x| find(x, "ext")).cloned();
            let Some(place) = crate::xlsx::anchor_place(anchor, xfrm.as_ref(), sh) else { continue };
            let Some(drawn) = piece(&ds, &content) else { continue };
            let id = content.iter().flat_map(|c| c.all_local("compatExt")).find_map(|c| c.attr("spid")?.strip_prefix("_x0000_s")?.parse::<u32>().ok());
            // LibreOffice gives the number of the control to the shape itself, and no size.
            let id = id.or_else(|| content[0].all_local("cNvPr").first()?.attr("id")?.parse().ok().filter(|id| needs.is_some() && controls.iter().any(|c| c.0 == *id)));
            let place = if place.cx > 1 && place.cy > 1 { place } else { id.and_then(|id| controls.iter().find(|c| c.0 == id)?.3).unwrap_or(place) };
            let control = id.and_then(|id| controls.iter().position(|c| c.0 == id)).map(|k| controls.remove(k));
            let props = content[0].all_local("cNvPr");
            let named = |k: &str| props.first().and_then(|p| p.attr(k)).filter(|v| !v.is_empty());
            // A hidden object stays in the file and does not show. A control is always hidden here: the older part has its look.
            let was = id.and_then(&mut old_of);
            let look = was.as_ref().filter(|o| o.control.is_some() || o.picture.is_some());
            let hidden = matches!(named("hidden"), Some("1" | "true")) && look.is_none();
            let own = || content[0].all_local("txBody").first().map(|b| { let mut s = String::new(); b.to_xml(&mut s); s });
            let mut o = SheetObject {
                place,
                name: named("descr").or(named("name")).filter(|_| !hidden).unwrap_or("").to_string(),
                shapes: match look {
                    _ if hidden => Arc::default(),
                    Some(l) => Arc::new(l.look(z, &older, place, own())),
                    None => Arc::new(shapes(z, path, &content, place)),
                },
                over: (pictures, charts),
                screen_only: id.is_some_and(|id| unprinted.contains(&id)) || off(find(anchor, "clientData").and_then(|c| c.attr("fPrintsWithSheet"))),
                press: content.iter().find_map(|c| pressed(c)).or_else(|| presses.get(&id?).cloned()).or_else(|| was.as_ref()?.press.clone()),
                own_name: named("name").unwrap_or("").to_string(),
                file: Arc::default(),
            };
            let mut f = Filed {
                drawing: Some(drawn),
                anchor: Anchor { needs, ..Anchor::of(&ds, anchor) },
                id: id.unwrap_or(0),
                ..Default::default()
            };
            if let Some((_, embedded, p, _)) = control {
                (f.control, f.embedded) = (Some(p), embedded);
            }
            if let Some(Old { shape, text, .. }) = was {
                if o.shapes.iter().all(|s| s.lines.iter().all(|l| l.text.trim().is_empty())) && !text.is_empty() && !hidden {
                    o.name = text;
                }
                f.old = Some(shape);
            }
            f.was = Some((place, end(sh, &place)));
            o.file = Arc::new(f);
            sh.objects.push(o);
        }
    }
    // Controls that only the older drawing part shows.
    let left = std::mem::take(&mut controls);
    let mut alone = |place: Place, was: Option<Old>, id: u32, file: Filed| {
        let shapes = was.as_ref().map(|o| o.look(z, &older, place, None)).unwrap_or_default();
        let press = presses.get(&id).cloned().or_else(|| was.as_ref()?.press.clone());
        let name = was.as_ref().map(|o| o.text.clone()).unwrap_or_default();
        let file = Filed { old: was.map(|o| o.shape), id, was: Some((place, end(sh, &place))), ..file };
        sh.objects.push(SheetObject { place, name, shapes: Arc::new(shapes), over: (usize::MAX, usize::MAX), screen_only: unprinted.contains(&id), press, own_name: names.get(&id).cloned().unwrap_or_default(), file: Arc::new(file) });
    };
    for (id, embedded, p, place) in left {
        let was = old_of(id);
        let Some(place) = place.or_else(|| was.as_ref()?.place) else { continue };
        alone(place, was, id, Filed { control: Some(p), embedded, ..Default::default() });
    }
    for o in old {
        alone(o.place.unwrap_or_default(), Some(o.clone()), o.id, Filed::default());
    }
}

/// A shape of the older drawing part.
#[derive(Clone)]
struct Old {
    id: u32,
    shape: Piece,
    place: Option<Place>,
    text: String,
    /// What it is, when it is a control that shows.
    control: Option<crate::sheet_controls::Control>,
    /// The picture that the file has of an ActiveX control: its name in the relationships.
    picture: Option<String>,
    press: Option<Press>,
}

impl Old {
    /// `path`: the older drawing part. `body`: the words with their fonts, from the newer part.
    fn look(&self, z: &HashMap<String, Vec<u8>>, path: &str, place: Place, body: Option<String>) -> Vec<SShape> {
        let xml = match (&self.control, &self.picture) {
            (Some(c), _) => return control(&crate::sheet_controls::Control { body: body.or_else(|| c.body.clone()), ..c.clone() }, place),
            (None, Some(id)) => format!("<xdr:pic><xdr:nvPicPr><xdr:cNvPr id=\"2\" name=\"\"/><xdr:cNvPicPr/></xdr:nvPicPr><xdr:blipFill><a:blip r:embed=\"{}\"/><a:stretch><a:fillRect/></a:stretch></xdr:blipFill><xdr:spPr><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></xdr:spPr></xdr:pic>", esc(id)),
            _ => return Vec::new(),
        };
        xml::parse(xml.as_bytes()).map(|n| shapes(z, path, &[&n], place)).unwrap_or_default()
    }
}

/// The shapes of a control.
pub(crate) fn control(c: &crate::sheet_controls::Control, place: Place) -> Vec<SShape> {
    xml::parse(c.xml(&place).as_bytes()).map(|n| shapes(&HashMap::new(), "", &[&n], place)).unwrap_or_default()
}

/// The words of a control in the older drawing part, which are HTML, with their font.
fn old_words(n: &Node, data: Option<&Node>) -> Option<String> {
    let boxed = *n.all_local("textbox").first()?;
    let font = boxed.all_local("font").first().copied();
    let text = words(boxed);
    if text.trim().is_empty() {
        return None;
    }
    let align = match data.and_then(|d| find(d, "TextHAlign")).map(|t| t.text.trim()) { Some("Center") => "ctr", Some("Right") => "r", _ => "l" };
    // Twentieths of a point.
    let size = font.and_then(|f| f.attr("size")?.parse::<f64>().ok()).map_or(10.0, |s| (s / 20.0).clamp(1.0, 400.0));
    let color = font.and_then(|f| f.attr("color")?.strip_prefix('#')).filter(|c| c.len() == 6 && c.bytes().all(|b| b.is_ascii_hexdigit())).unwrap_or("000000");
    Some(crate::sheet_controls::body_in(&text, align, "ctr", size, color, font.and_then(|f| f.attr("face"))))
}

/// Gives the picture that the reader of pictures made of this anchor what the file says about it. `next`: the first picture
/// that no anchor has taken yet, as the two readers go through the anchors in one order.
fn keep_picture(src: &Source, anchor: &Node, pic: &Node, sh: &mut Sheet, next: &mut usize) {
    let xfrm = pic.all_local("xfrm").first().and_then(|x| find(x, "ext")).cloned();
    let Some(place) = crate::xlsx::anchor_place(anchor, xfrm.as_ref(), sh) else { return };
    let taker = Taker { own_picture: true, src, ids: Vec::new(), links: Vec::new(), broken: false };
    let from = (*next).min(sh.pictures.len());
    let was = (place, end(sh, &place));
    let rest = &mut sh.pictures[from..];
    let Some(k) = rest.iter().position(|p| (p.row, p.col, p.dx, p.dy, p.cx, p.cy) == (place.row, place.col, place.dx, place.dy, place.cx, place.cy)) else { return };
    if let Some(piece) = taker.piece(&[pic]).filter(|p| p.xml.contains("\"{pic}\"")) {
        rest[k].file = Some(Arc::new(PictureFile { piece, anchor: Anchor::of(src, anchor), was, odf: None, press: pressed(pic) }));
    }
    *next += k + 1;
}

/// The macro in the `macro` attribute of an element of a drawing, or of the first part of a group that has one.
fn pressed(n: &Node) -> Option<Press> {
    n.attr("macro").and_then(Press::named).or_else(|| n.children.iter().filter(|c| matches!(local(c), "sp" | "pic" | "cxnSp" | "grpSp" | "graphicFrame")).find_map(pressed))
}

/// The words of an old text box, whose content is HTML.
fn words(n: &Node) -> String {
    let mut s = n.text.split_whitespace().collect::<Vec<_>>().join(" ");
    for c in &n.children {
        let t = words(c);
        if !s.is_empty() && !t.is_empty() {
            s.push(' ');
        }
        s += &t;
    }
    s
}

/// "col, dx, row, dy, col, dx, row, dy" with the distances in pixels.
fn old_place(t: &str, sh: &Sheet) -> Option<Place> {
    let v: Vec<i64> = t.split(',').filter_map(|v| v.trim().parse().ok()).collect();
    let [c1, x1, r1, y1, c2, x2, r2, y2] = v[..] else { return None };
    if [c1, r1, c2, r2].iter().any(|n| *n < 0) || c2 < c1 || r2 < r1 || c2 > 16_384 || r2 > 1_048_576 || r2 - r1 > 100_000 {
        return None;
    }
    const PX: i64 = 9_525;
    let cx = (c1..c2).map(|c| crate::xlsx::col_emu(sh, c as u32)).sum::<i64>() + (x2 - x1) * PX;
    let cy = (r1..r2).map(|r| crate::xlsx::row_emu(sh, r as u32)).sum::<i64>() + (y2 - y1) * PX;
    Some(Place { row: r1 as u32, col: c1 as u32, dx: x1 * PX, dy: y1 * PX, cx: cx.max(0), cy: cy.max(0) })
}

/// The look of the elements of an anchor, made by the reader of slides.
fn shapes(z: &HashMap<String, Vec<u8>>, path: &str, content: &[&Node], place: Place) -> Vec<SShape> {
    fn renamed(n: &Node, top: bool, size: (i64, i64)) -> Node {
        let mut n = n.clone();
        if let Some(l) = n.name.strip_prefix("xdr:") {
            n.name = format!("p:{l}");
        }
        n.children = n.children.iter().map(|c| renamed(c, false, size)).collect();
        if top {
            // The box of the object is the whole drawing here.
            let holder = if n.child("p:xfrm").is_some() { Some(&mut n) } else { n.children.iter_mut().find(|c| matches!(c.name.as_str(), "p:spPr" | "p:grpSpPr")) };
            if let Some(h) = holder {
                let (cx, cy) = (size.0.to_string(), size.1.to_string());
                let name = if h.child("p:xfrm").is_some() { "p:xfrm" } else { "a:xfrm" };
                let (off, ext) = (Node::new("a:off", &[("x", "0"), ("y", "0")]), Node::new("a:ext", &[("cx", &cx), ("cy", &cy)]));
                let mut x = h.child(name).cloned().unwrap_or_else(|| Node::new(name, &[]));
                // A shape that stands on its side has the anchor of its turned box.
                let turned = x.attr("rot").and_then(|r| r.parse::<i64>().ok()).is_some_and(|r| (2_700_000..8_100_000).contains(&r.rem_euclid(10_800_000)));
                x.children.retain(|c| !matches!(c.name.as_str(), "a:off" | "a:ext"));
                if turned {
                    let d = (size.0 - size.1) / 2;
                    x.children.insert(0, Node::new("a:ext", &[("cx", &cy), ("cy", &cx)]));
                    x.children.insert(0, Node::new("a:off", &[("x", &d.to_string()), ("y", &(-d).to_string())]));
                } else {
                    x.children.insert(0, ext);
                    x.children.insert(0, off);
                }
                h.children.retain(|c| c.name != name);
                h.children.insert(0, x);
            }
        }
        n
    }
    if place.cx <= 0 || place.cy <= 0 {
        return Vec::new();
    }
    let tree = Node { name: "p:spTree".into(), children: content.iter().map(|c| renamed(c, true, (place.cx, place.cy))).collect(), ..Default::default() };
    // The parts that the drawing names, and the theme of the workbook.
    let dir = path.rsplit_once('/').map_or("", |p| p.0);
    let file = path.rsplit_once('/').map_or(path, |p| p.1);
    let rels_at = format!("{dir}/_rels/{file}.rels");
    let mut rels = z.get(&rels_at).map(|b| String::from_utf8_lossy(b).into_owned()).unwrap_or_else(|| "<Relationships></Relationships>".into());
    if let Some(i) = rels.rfind("</Relationships>") {
        rels.insert_str(i, "<Relationship Id=\"rIdTheme0\" Type=\"/theme\" Target=\"/xl/theme/theme1.xml\"/>");
    }
    let near = |n: &str| n.starts_with("xl/media/") || n.starts_with("xl/charts/") || n.starts_with("xl/diagrams/") || n.starts_with("xl/theme/");
    let mut entries: Vec<(String, Vec<u8>)> = Vec::new();
    // Only the parts that this object can need: a sheet can have many pictures.
    let xml = { let mut s = String::new(); tree.to_xml(&mut s); s };
    let wanted: Vec<String> = xml::parse(rels.as_bytes())
        .map(|r| {
            r.all_local("Relationship")
                .iter()
                .filter(|r| r.attr("Id").is_some_and(|i| i == "rIdTheme0" || xml.contains(&format!("\"{i}\""))) || r.attr("Type").is_some_and(|t| t.contains("diagram")))
                .filter_map(|r| Some(crate::xlsx::resolve_path(dir, r.attr("Target")?)))
                .collect()
        })
        .unwrap_or_default();
    entries.extend(z.iter().filter(|(k, _)| near(k) && (wanted.contains(k) || k.contains("/_rels/") || k.starts_with("xl/diagrams/"))).map(|(k, v)| (k.clone(), v.clone())));
    entries.push((rels_at, rels.into_bytes()));
    crate::slides::pptx::drawing_shapes(&entries, path, &tree, place.cx as f32, place.cy as f32)
}

// -------------------------------------------------------------------- writing

/// The parts and the relationships of the objects of a workbook in the new file.
#[derive(Default)]
pub(crate) struct Out {
    at: HashMap<usize, String>,
    pub files: Vec<(String, Vec<u8>)>,
    pub types: String,
}

impl Out {
    /// A part with links to others, and its relationships.
    pub(crate) fn linked(&mut self, xml: &str, links: &[Link]) -> (String, String) {
        let mut rels = String::new();
        let x = self.piece(&Piece { xml: xml.to_string(), links: links.to_vec() }, "rId", &mut rels);
        (x, rels)
    }

    /// Fills the names of the relationships into a piece, and adds them to `rels`.
    fn piece(&mut self, p: &Piece, prefix: &str, rels: &mut String) -> String {
        let from = rels.matches("<Relationship ").count() + usize::from(prefix == "rId");
        let names: Vec<String> = (0..p.links.len()).map(|i| format!("{prefix}{}", from + i)).collect();
        let fill = |t: &str| names.iter().enumerate().fold(t.to_string(), |t, (i, n)| t.replace(&format!("{{rel:{i}}}"), n));
        for (l, name) in p.links.iter().zip(&names) {
            let (target, mode) = self.target(l, &fill);
            *rels += &format!("<Relationship Id=\"{name}\" Type=\"{}\" Target=\"{}\"{mode}/>", esc(&l.kind), esc(&target));
        }
        fill(&p.xml)
    }

    fn target(&mut self, l: &Link, fill: &dyn Fn(&str) -> String) -> (String, &'static str) {
        match &l.to {
            Target::Outside(t) => (t.clone(), " TargetMode=\"External\""),
            Target::Part(p) => (format!("/{}", self.part(p, fill)), ""),
            Target::Picture => (String::new(), ""),
        }
    }

    /// Writes a part once and gives its place.
    fn part(&mut self, p: &Arc<Part>, fill: &dyn Fn(&str) -> String) -> String {
        let key = Arc::as_ptr(p) as usize;
        if let Some(at) = self.at.get(&key) {
            return at.clone();
        }
        let (dir, file) = p.path.rsplit_once('/').unwrap_or(("xl", &p.path));
        let at = format!("{dir}/k{}_{file}", self.at.len() + 1);
        self.at.insert(key, at.clone());
        let bytes = if p.names_links { fill(&String::from_utf8_lossy(&p.bytes)).into_bytes() } else { p.bytes.clone() };
        self.types += &format!("<Override PartName=\"/{}\" ContentType=\"{}\"/>", esc(&at), esc(&p.mime));
        self.files.push((at.clone(), bytes));
        if !p.links.is_empty() {
            let mut rels = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">");
            for (id, l) in &p.links {
                let (target, mode) = self.target(l, fill);
                rels += &format!("<Relationship Id=\"{}\" Type=\"{}\" Target=\"{}\"{mode}/>", esc(id), esc(&l.kind), esc(&target));
            }
            let (dir, file) = at.rsplit_once('/').unwrap_or(("", &at));
            self.files.push((format!("{dir}/_rels/{file}.rels"), (rels + "</Relationships>").into_bytes()));
        }
        at
    }
}

fn cell(tag: &str, (c, dx, r, dy): (u32, i64, u32, i64)) -> String {
    format!("<xdr:{tag}><xdr:col>{c}</xdr:col><xdr:colOff>{dx}</xdr:colOff><xdr:row>{r}</xdr:row><xdr:rowOff>{dy}</xdr:rowOff></xdr:{tag}>")
}

/// Where the lower right corner is: column, distance, row, distance.
pub(crate) fn end(s: &Sheet, p: &Place) -> (u32, i64, u32, i64) {
    let x = (0..p.col).map(|c| crate::xlsx::col_emu(s, c)).sum::<i64>() + p.dx + p.cx;
    let y = (0..p.row).map(|r| crate::xlsx::row_emu(s, r)).sum::<i64>() + p.dy + p.cy;
    crate::xlsx::walk_to(s, x, y)
}

/// Whether the sheet has objects in its drawing part.
pub(crate) fn drawn(s: &Sheet) -> bool {
    s.objects.iter().any(|o| o.file.drawing.is_some())
}

/// Whether the sheet has shapes in its older drawing part, besides those of notes.
pub(crate) fn old(s: &Sheet) -> bool {
    s.objects.iter().any(|o| o.file.old.is_some())
}

/// The anchors of the drawing part of a sheet, and their relationships.
pub(crate) fn drawing(s: &Sheet, out: &mut Out) -> (String, String) {
    let (mut x, mut rels) = (String::new(), String::new());
    for o in &s.objects {
        let Some(p) = &o.file.drawing else { continue };
        let content = out.piece(p, "rIdO", &mut rels);
        x += &o.file.anchor.write(s, &o.place, &o.file.was, &content);
    }
    (x, rels)
}

/// The anchor of a picture as its file had it. `id`: the relationship of the picture.
pub(crate) fn picture(s: &Sheet, p: &crate::sheet::SheetPic, id: &str, out: &mut Out, rels: &mut String) -> Option<String> {
    let f = p.file.as_ref().filter(|f| f.odf.is_none())?;
    let mut x = out.piece(&f.piece, "rIdP", rels).replace("\"{pic}\"", &format!("\"{id}\""));
    if (p.cx, p.cy) != (f.was.0.cx, f.was.0.cy) {
        // The size also stands in the picture itself.
        if let Some((a, b)) = x.find("<a:ext cx=").and_then(|a| Some((a, a + x[a..].find("/>")? + 2))) {
            x.replace_range(a..b, &format!("<a:ext cx=\"{}\" cy=\"{}\"/>", p.cx, p.cy));
        }
    }
    Some(f.anchor.write(s, &Place { row: p.row, col: p.col, dx: p.dx, dy: p.dy, cx: p.cx, cy: p.cy }, &Some(f.was), &x))
}

/// The lists of controls and embedded documents of the sheet part, and their relationships.
pub(crate) fn controls(s: &Sheet, out: &mut Out) -> (String, String) {
    let (mut lists, mut rels) = ([String::new(), String::new()], String::new());
    for o in &s.objects {
        let Some(p) = &o.file.control else { continue };
        let x = out.piece(p, "rIdC", &mut rels);
        lists[usize::from(!o.file.embedded)] += &placed(&x, o, s);
    }
    let [ole, controls] = lists;
    let mut x = String::new();
    if !ole.is_empty() {
        x += &format!("<oleObjects>{ole}</oleObjects>");
    }
    if !controls.is_empty() {
        let list = format!("<controls>{controls}</controls>");
        // Controls of the newer form stand in a choice.
        x += &if s.around.choice { format!("<mc:AlternateContent xmlns:mc=\"{MC}\"><mc:Choice Requires=\"x14\" xmlns:x14=\"http://schemas.microsoft.com/office/spreadsheetml/2009/9/main\">{list}</mc:Choice></mc:AlternateContent>") } else { list };
    }
    (x, rels)
}

/// The element of a control with the place that the object has now.
fn placed(x: &str, o: &SheetObject, s: &Sheet) -> String {
    if o.file.was == Some((o.place, end(s, &o.place))) {
        return x.to_string();
    }
    let Some((a, b)) = x.find("<anchor").and_then(|a| Some((a + x[a..].find('>')? + 1, a + x[a..].find("</anchor>")?))) else { return x.to_string() };
    let p = &o.place;
    // The tags of the corners have no prefix of their own.
    let mut now = cell("from", (p.col, p.dx, p.row, p.dy)) + &cell("to", end(s, p));
    for k in ["from", "to"] {
        now = now.replace(&format!("<xdr:{k}>"), &format!("<{k} xmlns:xdr=\"{XDR}\">")).replace(&format!("</xdr:{k}>"), &format!("</{k}>"));
    }
    format!("{}{now}{}", &x[..a], &x[b..])
}

/// The shapes of the older drawing part, its relationships, and the first number that is free after them.
pub(crate) fn old_shapes(s: &Sheet, out: &mut Out) -> (String, String, u32) {
    let (mut x, mut rels, mut last) = (s.around.types.concat(), String::new(), 1024);
    for o in &s.objects {
        let Some(p) = &o.file.old else { continue };
        let mut shape = out.piece(p, "rId", &mut rels);
        if o.file.was != Some((o.place, end(s, &o.place))) {
            let (p, e) = (&o.place, end(s, &o.place));
            set_text(&mut shape, "Anchor", &corners(&[(p.col, p.dx, p.row, p.dy), e]));
        }
        x += &shape;
        last = last.max(o.file.id);
    }
    (x, rels, last + 1)
}

fn corners(c: &[Corner]) -> String {
    c.iter().map(|c| format!("{}, {}, {}, {}", c.0, c.1 / 9_525, c.2, c.3 / 9_525)).collect::<Vec<_>>().join(", ")
}

/// Puts another text into the element x:`name` of an old shape.
fn set_text(shape: &mut String, name: &str, text: &str) {
    let (open, close) = (format!("<x:{name}>"), format!("</x:{name}>"));
    if let Some((a, b)) = shape.find(&open).map(|a| a + open.len()).and_then(|a| Some((a, a + shape[a..].find(&close)?))) {
        shape.replace_range(a..b, text);
    }
}

/// The box of the note of a cell as the file had it, with the number `id`.
pub(crate) fn note_box(s: &Sheet, (r, c): (u32, u32), id: u32, out: &mut Out, rels: &mut String) -> Option<String> {
    let b = s.extras.get(&(r, c))?.note.as_ref()?.shape.as_ref()?;
    let mut x = out.piece(&b.shape, "rId", rels);
    let old = x.split("_x0000_s").nth(1).map(|t| t.chars().take_while(char::is_ascii_digit).collect::<String>())?;
    x = x.replacen(&format!("_x0000_s{old}\""), &format!("_x0000_s{id}\""), 1);
    if (r, c) != b.cell {
        // The box goes with its cell.
        let at = x.find("<x:Anchor>").map(|a| a + 10).and_then(|a| Some(x[a..a + x[a..].find('<')?].to_string()))?;
        let mut v: Vec<i64> = at.split(',').filter_map(|v| v.trim().parse().ok()).collect();
        if v.len() == 8 {
            let (dc, dr) = (i64::from(c) - i64::from(b.cell.1), i64::from(r) - i64::from(b.cell.0));
            for (k, d) in [(0, dc), (2, dr), (4, dc), (6, dr)] {
                v[k] = (v[k] + d).max(0);
            }
            set_text(&mut x, "Anchor", &v.iter().map(i64::to_string).collect::<Vec<_>>().join(", "));
        }
        set_text(&mut x, "Row", &r.to_string());
        set_text(&mut x, "Column", &c.to_string());
    }
    Some(x)
}

/// The pictures in the header and the footer of the printed page, and the picture behind the cells.
pub(crate) fn around(s: &Sheet, out: &mut Out) -> (String, String) {
    let mut rels = String::new();
    let x = s.around.pieces.iter().map(|p| out.piece(p, "rIdA", &mut rels)).collect();
    (x, rels)
}
