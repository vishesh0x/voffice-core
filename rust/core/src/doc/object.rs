//! What a file holds that the app does not change: charts, SmartArt, embedded objects, shapes, form controls, and pictures and
//! text boxes with everything that the file says about them. A save puts them back as they were.

use super::geo::ListShape;
use super::{Image, TextBox};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ObjectKind {
    Chart,
    /// SmartArt.
    Diagram,
    /// A sheet, a slide, an equation or another document in the document.
    Embedded,
    Picture,
    /// A form control of the ActiveX kind.
    Control,
    /// A field that shows nothing: an entry of an index, a question to the reader. Its XML is runs.
    Field,
    /// A bookmark with no text in it, which references and contents use: `Object::name`.
    Place,
    #[default]
    Shape,
}

/// The character in a text that stands for the object of its run ([`super::Run::object`]).
pub const MARK: char = '\u{FFFC}';

/// An object as the file has it.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Object {
    pub kind: ObjectKind,
    /// It stands at a place on the page and not in the line of text.
    pub floating: bool,
    /// Points.
    pub w: f32,
    pub h: f32,
    /// What the file says for people who cannot see it, else its name.
    pub name: String,
    /// The picture that the file has of it.
    pub picture: Option<Image>,
    /// In how many paragraphs of the model it shows: a group with two pictures is two of them.
    pub pieces: usize,
    /// Word's XML of it. `{rel:2}` stands for the name of the third of `links`, `{list:0}` for the number of the first of `lists`.
    pub xml: String,
    pub links: Vec<Link>,
    pub lists: Vec<Arc<ListShape>>,
    /// How it looks, where nothing else of the paragraph shows it (see [`super::show`]).
    pub sight: Option<Arc<super::show::Sight>>,
    /// Which object of the page it was at its paragraph, counted from 0 (see [`super::apart`]).
    pub order: usize,
}

/// A relationship of the file: its type and what it goes to.
#[derive(Clone, Debug, PartialEq)]
pub struct Link {
    pub kind: String,
    pub to: Target,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    /// The picture of the paragraph, whatever it is now.
    Picture,
    Outside(String),
    Part(Arc<Part>),
}

/// A part of the package that an object needs: the chart, the sheet with its numbers, a picture.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Part {
    pub path: String,
    pub mime: String,
    pub bytes: Vec<u8>,
    /// The part names relationships of the document itself, as `{rel:2}`.
    pub names_links: bool,
    /// Its own relationships, by name.
    pub links: Vec<(String, Link)>,
}

/// An object, or one piece of it, at a paragraph.
#[derive(Clone, Debug, PartialEq)]
pub struct Held {
    pub object: Arc<Object>,
    pub shown: Shown,
}

/// How the paragraph shows the object. As long as that is so, a save writes what the file had.
#[derive(Clone, Debug, PartialEq)]
pub enum Shown {
    /// Not at all: a shape without text that floats near the paragraph.
    Not,
    /// Width and height in pixels, share of the text width, crop, turn and wrap.
    Picture([f32; 9]),
    Text(TextBox),
}

impl Shown {
    pub fn picture(im: &Image) -> Shown {
        Shown::Picture([im.w as f32, im.h as f32, im.frac, im.crop_l, im.crop_t, im.crop_r, im.crop_b, im.rotation as f32, im.wrap as f32])
    }
}

impl Object {
    /// The chart, with the values that the file saved with it.
    pub fn chart(&self) -> Option<crate::slides::model::SChart> {
        if self.kind != ObjectKind::Chart {
            return None;
        }
        self.links.iter().find_map(|l| match &l.to {
            Target::Part(p) => crate::slides::pptx::chart_of_part(&p.bytes),
            _ => None,
        })
    }
}

impl super::Para {
    /// The object that this paragraph is a piece of, when nobody changed what it shows.
    pub fn intact(&self) -> Option<&Arc<Object>> {
        let h = self.objects.iter().find(|h| h.shown != Shown::Not)?;
        let same = match &h.shown {
            Shown::Not => false,
            s @ Shown::Picture(_) => self.image.as_ref().is_some_and(|im| Shown::picture(im) == *s),
            Shown::Text(t) => self.text_box.as_ref() == Some(t),
        };
        same.then_some(&h.object)
    }

    /// The objects that go with the paragraph and do not show.
    pub fn hidden_objects(&self) -> impl Iterator<Item = &Arc<Object>> {
        self.objects.iter().filter(|h| h.shown == Shown::Not).map(|h| &h.object)
    }
}
