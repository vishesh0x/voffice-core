//! Slide decks across the boundary: the deck model as plain records and the in-place `.pptx` / `.odp` editors as one
//! object (the Kotlin `DeckDoc`). The Kotlin `PptxDoc` / `OdpDoc` wrappers delegate every call here; a line's
//! `ref_id` names its paragraph inside the editor so text edits land in the right place.

use crate::slides::{
    anim_in, anim_out, fill_in, style_in, style_out, theme_in, theme_out, transition_in, transition_out, SlideAnim,
    SlideFill, SlideShapeStyle, SlideTheme, SlideTransition,
};
use crate::CoreError;
use documents_core::slides::model as m;
use documents_core::slides::{odp, pptx};
use std::sync::{Arc, Mutex};

#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct DeckEntry {
    pub name: String,
    pub bytes: Vec<u8>,
}

#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct DeckPicture {
    pub bytes: Vec<u8>,
    pub width: i32,
    pub height: i32,
}

#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct DeckImage {
    pub bytes: Vec<u8>,
    pub ext: String,
    pub w_px: i32,
    pub h_px: i32,
}

#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct DeckLine {
    pub text: String,
    pub size_pt: f32,
    pub bold: bool,
    pub bullet: bool,
    pub color: Option<i32>,
    pub ref_id: Option<i64>,
    pub italic: bool,
    pub align: i32,
    pub level: i32,
    pub bullet_char: String,
    pub underline: bool,
    pub prefix: String,
    pub font: Option<String>,
    pub spacing: f32,
    /// Space before / after the paragraph in points; -1: not given.
    pub space_before: f32,
    pub space_after: f32,
}

#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct DeckSeries {
    pub name: String,
    pub values: Vec<f64>,
}

#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct DeckChart {
    pub kind: i32,
    pub categories: Vec<String>,
    pub series: Vec<DeckSeries>,
    pub title: String,
}

#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct DeckMedia {
    pub kind: i32,
    pub mime: String,
    pub bytes: Vec<u8>,
    pub poster: Option<DeckPicture>,
    pub name: String,
}

#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct DeckCrop {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct DeckConnector {
    pub start_id: Option<i32>,
    pub start_side: i32,
    pub end_id: Option<i32>,
    pub end_side: i32,
}

#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct DeckTable {
    pub rows: Vec<Vec<String>>,
    /// Each cell's own fill, row by row; empty when the file gives none.
    pub fills: Vec<Vec<Option<i32>>>,
}

#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct DeckShape {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub lines: Vec<DeckLine>,
    pub fill: Option<i32>,
    pub image: Option<DeckPicture>,
    pub center: bool,
    pub geom: String,
    pub anchor: i32,
    pub line: Option<i32>,
    pub table: Option<DeckTable>,
    pub chart: Option<DeckChart>,
    pub rotation: f32,
    pub look: Option<SlideShapeStyle>,
    pub key: Option<i32>,
    pub build: i32,
    pub effect: i32,
    pub flip_h: bool,
    pub flip_v: bool,
    pub adj: Vec<f32>,
    pub head: i32,
    pub tail: i32,
    pub line_w: f32,
    pub name: Option<String>,
    pub link: Option<String>,
    pub media: Option<DeckMedia>,
    pub alt_text: Option<String>,
    pub crop: Option<DeckCrop>,
    pub connector: Option<DeckConnector>,
    /// 0 to 1: how opaque the shape is drawn (a picture's transparency).
    pub opacity: f32,
    /// -1 not known (shrink to fit), 0 text runs over the box, 1 the file shrinks it (already in the sizes), 2 the box grows.
    pub text_fit: i32,
    /// Text insets in points: left, top, right, bottom; empty: the defaults.
    pub insets: Vec<f32>,
    /// Text wraps at the box's width; false: one line per paragraph.
    pub wrap: bool,
}

#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct DeckObject {
    pub id: i32,
    pub kind: String,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub color: Option<i32>,
    pub aspect: f32,
    pub outline: Option<i32>,
    pub rotation: f32,
    pub from_file: bool,
    pub label: String,
    pub flip_h: bool,
    pub flip_v: bool,
    pub head: i32,
    pub tail: i32,
    pub link: Option<String>,
    pub media: Option<DeckMedia>,
    pub alt_text: Option<String>,
    pub crop: Option<DeckCrop>,
    pub connector: Option<DeckConnector>,
}

#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct DeckSlide {
    pub shapes: Vec<DeckShape>,
    pub bg: Option<i32>,
    pub notes: String,
    pub transition: i32,
    pub hidden: bool,
    pub fx: Option<SlideTransition>,
    pub anims: Vec<SlideAnim>,
}

#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct SlideDeck {
    pub slides: Vec<DeckSlide>,
    pub w_pt: f32,
    pub h_pt: f32,
}

#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct DeckLineFmt {
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    pub underline: Option<bool>,
    pub size_pt: Option<f32>,
    pub color: Option<i32>,
    pub align: Option<i32>,
    pub font: Option<String>,
    pub list: Option<i32>,
    pub level: Option<i32>,
    pub spacing: Option<f32>,
}

/// What an editor can do (the `supports*` flags of the Kotlin `DeckDoc`).
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct DeckCaps {
    pub supports_objects: bool,
    pub edits_all_objects: bool,
    pub supports_rotation: bool,
    pub supports_builds: bool,
    pub has_slide_numbers: bool,
    pub supports_tables: bool,
    pub supports_links: bool,
    pub supports_charts: bool,
    pub supports_flip: bool,
    pub supports_groups: bool,
    pub supports_styles: bool,
    pub supports_media: bool,
    pub supports_connectors: bool,
    pub supports_chart_edit: bool,
    pub supports_layout_change: bool,
}

// ---------------------------------------------------------------------------------------------------------------- conversions

fn picture_out(p: m::Picture) -> DeckPicture {
    DeckPicture { bytes: p.bytes, width: p.width, height: p.height }
}
fn picture_in(p: &DeckPicture) -> m::Picture {
    m::Picture { bytes: p.bytes.clone(), width: p.width, height: p.height }
}
fn image_in(i: &DeckImage) -> m::ImageInput {
    m::ImageInput { bytes: i.bytes.clone(), ext: i.ext.clone(), w_px: i.w_px, h_px: i.h_px }
}
fn line_out(l: m::SLine) -> DeckLine {
    DeckLine {
        text: l.text,
        size_pt: l.size_pt,
        bold: l.bold,
        bullet: l.bullet,
        color: l.color,
        ref_id: l.ref_id,
        italic: l.italic,
        align: l.align,
        level: l.level,
        bullet_char: l.bullet_char,
        underline: l.underline,
        prefix: l.prefix,
        font: l.font,
        spacing: l.spacing,
        space_before: l.space_before,
        space_after: l.space_after,
    }
}
fn line_in(l: &DeckLine) -> m::SLine {
    m::SLine {
        text: l.text.clone(),
        size_pt: l.size_pt,
        bold: l.bold,
        bullet: l.bullet,
        color: l.color,
        ref_id: l.ref_id,
        italic: l.italic,
        align: l.align,
        level: l.level,
        bullet_char: l.bullet_char.clone(),
        underline: l.underline,
        prefix: l.prefix.clone(),
        font: l.font.clone(),
        spacing: l.spacing,
        space_before: l.space_before,
        space_after: l.space_after,
    }
}
fn chart_out(c: m::SChart) -> DeckChart {
    DeckChart {
        kind: c.kind,
        categories: c.categories,
        series: c.series.into_iter().map(|(name, values)| DeckSeries { name, values }).collect(),
        title: c.title,
    }
}
fn chart_in(c: &DeckChart) -> m::SChart {
    m::SChart {
        kind: c.kind,
        categories: c.categories.clone(),
        series: c.series.iter().map(|s| (s.name.clone(), s.values.clone())).collect(),
        title: c.title.clone(),
    }
}
fn media_out(v: m::SMedia) -> DeckMedia {
    DeckMedia { kind: v.kind, mime: v.mime, bytes: v.bytes, poster: v.poster.map(picture_out), name: v.name }
}
fn media_in(v: &DeckMedia) -> m::SMedia {
    m::SMedia {
        kind: v.kind,
        mime: v.mime.clone(),
        bytes: v.bytes.clone(),
        poster: v.poster.as_ref().map(picture_in),
        name: v.name.clone(),
    }
}
fn crop_out(c: m::SCrop) -> DeckCrop {
    DeckCrop { left: c.left, top: c.top, right: c.right, bottom: c.bottom }
}
fn crop_in(c: &DeckCrop) -> m::SCrop {
    m::SCrop { left: c.left, top: c.top, right: c.right, bottom: c.bottom }
}
fn connector_out(c: m::SConnector) -> DeckConnector {
    DeckConnector { start_id: c.start_id, start_side: c.start_side, end_id: c.end_id, end_side: c.end_side }
}
fn connector_in(c: &DeckConnector) -> m::SConnector {
    m::SConnector { start_id: c.start_id, start_side: c.start_side, end_id: c.end_id, end_side: c.end_side }
}

fn shape_out(s: m::SShape) -> DeckShape {
    DeckShape {
        x: s.x,
        y: s.y,
        w: s.w,
        h: s.h,
        lines: s.lines.into_iter().map(line_out).collect(),
        fill: s.fill,
        image: s.image.map(picture_out),
        center: s.center,
        geom: s.geom,
        anchor: s.anchor,
        line: s.line,
        table: s.table.map(|rows| DeckTable { rows, fills: s.table_fill.unwrap_or_default() }),
        chart: s.chart.map(chart_out),
        rotation: s.rotation,
        look: s.look.map(style_out),
        key: s.key,
        build: s.build,
        effect: s.effect,
        flip_h: s.flip_h,
        flip_v: s.flip_v,
        adj: s.adj,
        head: s.head,
        tail: s.tail,
        line_w: s.line_w,
        name: s.name,
        link: s.link,
        media: s.media.map(media_out),
        alt_text: s.alt_text,
        crop: s.crop.map(crop_out),
        connector: s.connector.map(connector_out),
        opacity: s.opacity,
        text_fit: s.text_fit,
        insets: s.insets,
        wrap: s.wrap,
    }
}
fn shape_in(s: &DeckShape) -> m::SShape {
    m::SShape {
        x: s.x,
        y: s.y,
        w: s.w,
        h: s.h,
        lines: s.lines.iter().map(line_in).collect(),
        fill: s.fill,
        image: s.image.as_ref().map(picture_in),
        center: s.center,
        geom: s.geom.clone(),
        anchor: s.anchor,
        line: s.line,
        table: s.table.as_ref().map(|t| t.rows.clone()),
        chart: s.chart.as_ref().map(chart_in),
        rotation: s.rotation,
        table_fill: s.table.as_ref().and_then(|t| if t.fills.is_empty() { None } else { Some(t.fills.clone()) }),
        look: s.look.as_ref().map(style_in),
        key: s.key,
        build: s.build,
        effect: s.effect,
        flip_h: s.flip_h,
        flip_v: s.flip_v,
        adj: s.adj.clone(),
        head: s.head,
        tail: s.tail,
        line_w: s.line_w,
        name: s.name.clone(),
        link: s.link.clone(),
        media: s.media.as_ref().map(media_in),
        alt_text: s.alt_text.clone(),
        crop: s.crop.as_ref().map(crop_in),
        connector: s.connector.as_ref().map(connector_in),
        opacity: s.opacity,
        text_fit: s.text_fit,
        insets: s.insets.clone(),
        wrap: s.wrap,
    }
}

fn object_out(o: m::SObject) -> DeckObject {
    DeckObject {
        id: o.id,
        kind: o.kind,
        x: o.x,
        y: o.y,
        w: o.w,
        h: o.h,
        color: o.color,
        aspect: o.aspect,
        outline: o.outline,
        rotation: o.rotation,
        from_file: o.from_file,
        label: o.label,
        flip_h: o.flip_h,
        flip_v: o.flip_v,
        head: o.head,
        tail: o.tail,
        link: o.link,
        media: o.media.map(media_out),
        alt_text: o.alt_text,
        crop: o.crop.map(crop_out),
        connector: o.connector.map(connector_out),
    }
}

fn deck_out(d: m::Deck) -> SlideDeck {
    SlideDeck {
        slides: d
            .slides
            .into_iter()
            .map(|s| DeckSlide {
                shapes: s.shapes.into_iter().map(shape_out).collect(),
                bg: s.bg,
                notes: s.notes,
                transition: s.transition,
                hidden: s.hidden,
                fx: s.fx.map(transition_out),
                anims: s.anims.into_iter().map(anim_out).collect(),
            })
            .collect(),
        w_pt: d.w_pt,
        h_pt: d.h_pt,
    }
}
fn deck_in(d: &SlideDeck) -> m::Deck {
    m::Deck {
        slides: d
            .slides
            .iter()
            .map(|s| m::SlideM {
                shapes: s.shapes.iter().map(shape_in).collect(),
                bg: s.bg,
                notes: s.notes.clone(),
                transition: s.transition,
                hidden: s.hidden,
                fx: s.fx.as_ref().map(transition_in),
                anims: s.anims.iter().map(anim_in).collect(),
            })
            .collect(),
        w_pt: d.w_pt,
        h_pt: d.h_pt,
    }
}

fn entries_in(entries: Vec<DeckEntry>) -> m::Entries {
    entries.into_iter().map(|e| (e.name, e.bytes)).collect()
}

// ---------------------------------------------------------------------------------------------------------------- whole decks

/// The parts of a slide package, read by the core when the app's own zip reader failed: a truncated file, no list of
/// parts at the end, stored parts with data descriptors. A password-protected file gets a message that says so.
#[uniffi::export]
pub fn deck_package_entries(data: Vec<u8>) -> Result<Vec<DeckEntry>, CoreError> {
    m::package_entries(&data)
        .map(|e| e.into_iter().map(|(name, bytes)| DeckEntry { name, bytes }).collect())
        .map_err(|message| CoreError::Invalid { message })
}

/// Reads a `.pptx` (or variant) package into a deck.
#[uniffi::export]
pub fn pptx_read(data: Vec<u8>) -> Result<SlideDeck, CoreError> {
    pptx::read(&data).map(deck_out).map_err(|message| CoreError::Invalid { message })
}

/// Writes a deck as a new `.pptx` package from scratch.
#[uniffi::export]
pub fn pptx_write_deck(deck: SlideDeck) -> Vec<u8> {
    pptx::write_deck(&deck_in(&deck))
}

/// Reads an `.odp` package into a deck (flat `.fodp` is converted by the caller, as before).
#[uniffi::export]
pub fn odp_read(data: Vec<u8>) -> Result<SlideDeck, CoreError> {
    odp::read(&data).map(deck_out).map_err(|message| CoreError::Invalid { message })
}

/// Writes a deck as a new `.odp` package from scratch.
#[uniffi::export]
pub fn odp_write_deck(deck: SlideDeck) -> Vec<u8> {
    odp::write_deck(&deck_in(&deck))
}

// ---------------------------------------------------------------------------------------------------------------- the editor

/// An opened slide package edited in place (`.pptx` or `.odp`): the Kotlin `DeckDoc`.
#[derive(uniffi::Object)]
pub struct DeckHandle {
    inner: Mutex<Box<dyn m::DeckEditor + Send>>,
}

#[uniffi::export]
impl DeckHandle {
    /// Opens a `.pptx` package from its entries, in file order.
    #[uniffi::constructor]
    pub fn pptx(entries: Vec<DeckEntry>) -> Result<Arc<Self>, CoreError> {
        let doc = pptx::PptxDoc::try_new(entries_in(entries)).map_err(|message| CoreError::Invalid { message })?;
        Ok(Arc::new(DeckHandle { inner: Mutex::new(Box::new(doc)) }))
    }

    /// Opens an `.odp` package from its entries, in file order.
    #[uniffi::constructor]
    pub fn odp(entries: Vec<DeckEntry>) -> Result<Arc<Self>, CoreError> {
        let doc = odp::OdpDoc::try_new(entries_in(entries)).map_err(|message| CoreError::Invalid { message })?;
        Ok(Arc::new(DeckHandle { inner: Mutex::new(Box::new(doc)) }))
    }

    pub fn version(&self) -> i32 {
        self.inner.lock().unwrap().version()
    }
    pub fn changed(&self) -> bool {
        self.inner.lock().unwrap().changed()
    }
    pub fn caps(&self) -> DeckCaps {
        let c = self.inner.lock().unwrap().caps();
        DeckCaps {
            supports_objects: c.supports_objects,
            edits_all_objects: c.edits_all_objects,
            supports_rotation: c.supports_rotation,
            supports_builds: c.supports_builds,
            has_slide_numbers: c.has_slide_numbers,
            supports_tables: c.supports_tables,
            supports_links: c.supports_links,
            supports_charts: c.supports_charts,
            supports_flip: c.supports_flip,
            supports_groups: c.supports_groups,
            supports_styles: c.supports_styles,
            supports_media: c.supports_media,
            supports_connectors: c.supports_connectors,
            supports_chart_edit: c.supports_chart_edit,
            supports_layout_change: c.supports_layout_change,
        }
    }
    pub fn deck(&self) -> SlideDeck {
        deck_out(self.inner.lock().unwrap().deck())
    }
    pub fn set_text(&self, ref_id: i64, text: String) {
        self.inner.lock().unwrap().set_text(ref_id, &text)
    }
    pub fn move_slide(&self, i: i32, to: i32) {
        self.inner.lock().unwrap().move_slide(i, to)
    }
    pub fn delete(&self, i: i32) {
        self.inner.lock().unwrap().delete(i)
    }
    pub fn duplicate(&self, i: i32) {
        self.inner.lock().unwrap().duplicate(i)
    }
    pub fn write(&self) -> Vec<u8> {
        self.inner.lock().unwrap().write()
    }
    pub fn objects(&self, slide: i32) -> Vec<DeckObject> {
        self.inner.lock().unwrap().objects(slide).into_iter().map(object_out).collect()
    }
    pub fn add_picture(&self, slide: i32, img: DeckImage) -> bool {
        self.inner.lock().unwrap().add_picture(slide, &image_in(&img))
    }
    pub fn add_shape(&self, slide: i32, kind: String, color: i32) -> bool {
        self.inner.lock().unwrap().add_shape(slide, &kind, color)
    }
    pub fn update_object(&self, slide: i32, id: i32, x: f32, y: f32, w: f32, h: f32, color: Option<i32>) {
        self.inner.lock().unwrap().update_object(slide, id, x, y, w, h, color)
    }
    pub fn remove_object(&self, slide: i32, id: i32) {
        self.inner.lock().unwrap().remove_object(slide, id)
    }
    pub fn add_slide(&self, after: i32, layout: i32, texts: Vec<String>) -> bool {
        self.inner.lock().unwrap().add_slide(after, layout, &texts)
    }
    pub fn add_text_box(&self, slide: i32, text: String) -> bool {
        self.inner.lock().unwrap().add_text_box(slide, &text)
    }
    pub fn format_line(&self, ref_id: i64, f: DeckLineFmt) {
        let fmt = m::LineFmt {
            bold: f.bold,
            italic: f.italic,
            underline: f.underline,
            size_pt: f.size_pt,
            color: f.color,
            align: f.align,
            font: f.font,
            list: f.list,
            level: f.level,
            spacing: f.spacing,
        };
        self.inner.lock().unwrap().format_line(ref_id, &fmt)
    }
    pub fn set_background(&self, slide: i32, color: Option<i32>) {
        self.inner.lock().unwrap().set_background(slide, color)
    }
    pub fn set_notes(&self, slide: i32, text: String) {
        self.inner.lock().unwrap().set_notes(slide, &text)
    }
    pub fn reorder_object(&self, slide: i32, id: i32, forward: bool) {
        self.inner.lock().unwrap().reorder_object(slide, id, forward)
    }
    pub fn duplicate_object(&self, slide: i32, id: i32) -> Option<i32> {
        self.inner.lock().unwrap().duplicate_object(slide, id)
    }
    pub fn set_fill(&self, slide: i32, id: i32, color: Option<i32>) {
        self.inner.lock().unwrap().set_fill(slide, id, color)
    }
    pub fn set_outline(&self, slide: i32, id: i32, color: Option<i32>, width_pt: f32) {
        self.inner.lock().unwrap().set_outline(slide, id, color, width_pt)
    }
    pub fn set_rotation(&self, slide: i32, id: i32, degrees: f32) {
        self.inner.lock().unwrap().set_rotation(slide, id, degrees)
    }
    pub fn set_transition(&self, slide: i32, kind: i32) {
        self.inner.lock().unwrap().set_transition(slide, kind)
    }
    pub fn set_builds(&self, slide: i32, keys: Vec<i32>, effects: Vec<i32>) {
        self.inner.lock().unwrap().set_builds(slide, &keys, &effects)
    }
    pub fn set_transition_fx(&self, slide: i32, t: SlideTransition) {
        self.inner.lock().unwrap().set_transition_fx(slide, &transition_in(&t))
    }
    pub fn set_anims(&self, slide: i32, anims: Vec<SlideAnim>) {
        let anims: Vec<_> = anims.iter().map(anim_in).collect();
        self.inner.lock().unwrap().set_anims(slide, &anims)
    }
    pub fn set_hidden(&self, slide: i32, hidden: bool) {
        self.inner.lock().unwrap().set_hidden(slide, hidden)
    }
    pub fn set_slide_numbers(&self, on: bool) {
        self.inner.lock().unwrap().set_slide_numbers(on)
    }
    pub fn add_table(&self, slide: i32, rows: i32, cols: i32) -> Option<i32> {
        self.inner.lock().unwrap().add_table(slide, rows, cols)
    }
    pub fn table_cells(&self, slide: i32, id: i32) -> Option<Vec<Vec<String>>> {
        self.inner.lock().unwrap().table_cells(slide, id)
    }
    pub fn set_table(&self, slide: i32, id: i32, cells: Vec<Vec<String>>) -> bool {
        self.inner.lock().unwrap().set_table(slide, id, &cells)
    }
    pub fn table_has_merged_cells(&self, slide: i32, id: i32) -> bool {
        self.inner.lock().unwrap().table_has_merged_cells(slide, id)
    }
    pub fn link_of(&self, slide: i32, id: i32) -> Option<String> {
        self.inner.lock().unwrap().link_of(slide, id)
    }
    pub fn set_link(&self, slide: i32, id: i32, url: Option<String>) {
        self.inner.lock().unwrap().set_link(slide, id, url.as_deref())
    }
    pub fn add_chart(&self, slide: i32, kind: i32, categories: Vec<String>, series: Vec<DeckSeries>, title: String) -> Option<i32> {
        let series: Vec<(String, Vec<f64>)> = series.into_iter().map(|s| (s.name, s.values)).collect();
        self.inner.lock().unwrap().add_chart(slide, kind, &categories, &series, &title)
    }
    pub fn add_line(&self, slide: i32, kind: String, color: i32, head: i32, tail: i32) -> Option<i32> {
        self.inner.lock().unwrap().add_line(slide, &kind, color, head, tail)
    }
    pub fn set_line_ends(&self, slide: i32, id: i32, head: i32, tail: i32) {
        self.inner.lock().unwrap().set_line_ends(slide, id, head, tail)
    }
    pub fn flip_object(&self, slide: i32, id: i32, horizontal: bool) {
        self.inner.lock().unwrap().flip_object(slide, id, horizontal)
    }
    pub fn order_objects(&self, slide: i32, ids: Vec<i32>, how: i32) {
        self.inner.lock().unwrap().order_objects(slide, &ids, how)
    }
    pub fn group_objects(&self, slide: i32, ids: Vec<i32>) -> Option<i32> {
        self.inner.lock().unwrap().group_objects(slide, &ids)
    }
    pub fn ungroup_object(&self, slide: i32, id: i32) -> Vec<i32> {
        self.inner.lock().unwrap().ungroup_object(slide, id)
    }
    pub fn shape_style(&self, slide: i32, id: i32) -> Option<SlideShapeStyle> {
        self.inner.lock().unwrap().shape_style(slide, id).map(style_out)
    }
    pub fn set_shape_style(&self, slide: i32, id: i32, style: SlideShapeStyle) {
        self.inner.lock().unwrap().set_shape_style(slide, id, &style_in(&style))
    }
    pub fn set_background_fill(&self, slide: i32, fill: Option<SlideFill>) {
        let fill = fill.as_ref().map(fill_in);
        self.inner.lock().unwrap().set_background_fill(slide, fill.as_ref())
    }
    pub fn set_background_picture(&self, slide: i32, img: DeckImage) -> bool {
        self.inner.lock().unwrap().set_background_picture(slide, &image_in(&img))
    }
    pub fn apply_background_to_all(&self, from: i32) {
        self.inner.lock().unwrap().apply_background_to_all(from)
    }
    pub fn theme(&self) -> Option<SlideTheme> {
        self.inner.lock().unwrap().theme().map(theme_out)
    }
    pub fn apply_theme(&self, theme: SlideTheme) {
        self.inner.lock().unwrap().apply_theme(&theme_in(&theme))
    }
    pub fn set_slide_size(&self, w_pt: f32, h_pt: f32, fit: i32) {
        self.inner.lock().unwrap().set_slide_size(w_pt, h_pt, fit)
    }
    pub fn add_media(&self, slide: i32, bytes: Vec<u8>, mime: String, kind: i32, poster: Option<DeckImage>, name: String) -> Option<i32> {
        let poster = poster.as_ref().map(image_in);
        self.inner.lock().unwrap().add_media(slide, &bytes, &mime, kind, poster.as_ref(), &name)
    }
    pub fn media_of(&self, slide: i32, id: i32) -> Option<DeckMedia> {
        self.inner.lock().unwrap().media_of(slide, id).map(media_out)
    }
    pub fn connect_shapes(&self, slide: i32, start_id: i32, end_id: i32, start_side: i32, end_side: i32, color: i32, kind: String) -> Option<i32> {
        self.inner.lock().unwrap().connect_shapes(slide, start_id, end_id, start_side, end_side, color, &kind)
    }
    pub fn connector_of(&self, slide: i32, id: i32) -> Option<DeckConnector> {
        self.inner.lock().unwrap().connector_of(slide, id).map(connector_out)
    }
    pub fn set_connector_ends(&self, slide: i32, id: i32, start_id: Option<i32>, start_side: i32, end_id: Option<i32>, end_side: i32) -> bool {
        self.inner.lock().unwrap().set_connector_ends(slide, id, start_id, start_side, end_id, end_side)
    }
    pub fn alt_text_of(&self, slide: i32, id: i32) -> Option<String> {
        self.inner.lock().unwrap().alt_text_of(slide, id)
    }
    pub fn set_alt_text(&self, slide: i32, id: i32, text: Option<String>) {
        self.inner.lock().unwrap().set_alt_text(slide, id, text.as_deref())
    }
    pub fn crop_of(&self, slide: i32, id: i32) -> Option<DeckCrop> {
        self.inner.lock().unwrap().crop_of(slide, id).map(crop_out)
    }
    pub fn set_crop(&self, slide: i32, id: i32, crop: Option<DeckCrop>) -> bool {
        self.inner.lock().unwrap().set_crop(slide, id, crop.as_ref().map(crop_in))
    }
    pub fn replace_picture(&self, slide: i32, id: i32, img: DeckImage) -> bool {
        self.inner.lock().unwrap().replace_picture(slide, id, &image_in(&img))
    }
    pub fn chart_of(&self, slide: i32, id: i32) -> Option<DeckChart> {
        self.inner.lock().unwrap().chart_of(slide, id).map(chart_out)
    }
    pub fn update_chart(&self, slide: i32, id: i32, categories: Vec<String>, series: Vec<DeckSeries>, title: String) -> bool {
        let series: Vec<(String, Vec<f64>)> = series.into_iter().map(|s| (s.name, s.values)).collect();
        self.inner.lock().unwrap().update_chart(slide, id, &categories, &series, &title)
    }
    pub fn change_layout(&self, slide: i32, layout: i32) -> bool {
        self.inner.lock().unwrap().change_layout(slide, layout)
    }
    pub fn merge_table_cells(&self, slide: i32, id: i32, r1: i32, c1: i32, r2: i32, c2: i32) -> bool {
        self.inner.lock().unwrap().merge_table_cells(slide, id, r1, c1, r2, c2)
    }
    pub fn split_table_cell(&self, slide: i32, id: i32, row: i32, col: i32) -> bool {
        self.inner.lock().unwrap().split_table_cell(slide, id, row, col)
    }
    pub fn table_style_of(&self, slide: i32, id: i32) -> Option<String> {
        self.inner.lock().unwrap().table_style_of(slide, id)
    }
    pub fn set_table_style(&self, slide: i32, id: i32, style: String) -> bool {
        self.inner.lock().unwrap().set_table_style(slide, id, &style)
    }
}
