//! Presentations: the core's in-place editors keep the whole package, so parts that Voffice does not know stay in the file.

use super::Problem;
use crate::slides::model::{Deck, DeckEditor, SlideM};
use crate::slides::odp::{self, OdpDoc};
use crate::slides::pptx::{self, PptxDoc};
use crate::slides::{layout, theme};
use crate::{legacy, office_logic, office_more};

pub struct DeckFile {
    editor: Box<dyn DeckEditor + Send>,
    /// "pptx" or "odp": the package that the editor holds.
    package: &'static str,
    /// The fonts that the file carries, for the program that draws it.
    pub fonts: std::sync::Arc<Vec<crate::doc::DocFont>>,
}

impl DeckFile {
    fn from_package(bytes: &[u8], package: &'static str) -> Result<DeckFile, Problem> {
        let mut editor: Box<dyn DeckEditor + Send> = match package {
            "odp" => Box::new(OdpDoc::from_bytes(bytes).map_err(Problem::core)?),
            _ => Box::new(PptxDoc::from_bytes(bytes).map_err(Problem::core)?),
        };
        // An empty paragraph takes its place on the slide.
        editor.set_exact(true);
        Ok(DeckFile { editor, package, fonts: Default::default() })
    }

    pub fn read(bytes: &[u8], format: &str) -> Result<DeckFile, Problem> {
        match format {
            "odp" => {
                let b = super::word::odf_package(bytes)?;
                Ok(DeckFile { fonts: crate::font_file::in_zip(&b).into(), ..DeckFile::from_package(&b, "odp")? })
            }
            // The old binary format opens as a new copy: the core makes a .pptx package from it.
            "ppt" => {
                if let Some(p) = legacy::ppt_package(bytes).map_err(Problem::core)? {
                    if let Ok(f) = DeckFile::from_package(&p, "pptx") {
                        return Ok(f);
                    }
                }
                let (deck, _) = legacy::read_ppt(bytes).map_err(Problem::core)?;
                DeckFile::from_package(&pptx::write_deck(&deck), "pptx")
            }
            _ => Ok(DeckFile { fonts: crate::font_file::in_zip(bytes).into(), ..DeckFile::from_package(bytes, "pptx")? }),
        }
    }

    /// A new 16:9 presentation from one of the core's templates ("blank", "pitch", ...), with real layouts, so that a
    /// change of theme or layout later moves its text boxes.
    pub fn template(id: &str) -> Result<DeckFile, Problem> {
        let empty = Deck { slides: vec![SlideM::default()], ..Default::default() };
        let mut f = DeckFile::from_package(&pptx::write_deck(&empty), "pptx")?;
        let (outline, look) = office_more::template_deck(id);
        let themes = theme::builtin();
        if let Some(t) = themes.get(look.max(0) as usize) {
            f.editor.apply_theme(t);
        }
        for (i, s) in outline.iter().enumerate() {
            let kind = if i == 0 && s.body.is_empty() { layout::TITLE } else { layout::CONTENT };
            let texts = if kind == layout::TITLE { vec![s.title.clone(), String::new()] } else { vec![s.title.clone(), String::new(), s.body.clone()] };
            f.editor.add_slide(i as i32, kind as i32, &texts);
            if !s.notes.is_empty() {
                f.editor.set_notes(i as i32 + 1, &s.notes);
            }
        }
        f.editor.delete(0);
        Ok(f)
    }

    /// The same presentation again, for a save while the first one stays open for edits.
    pub fn copy(&self) -> DeckFile {
        DeckFile { editor: self.editor.copy(), package: self.package, fonts: self.fonts.clone() }
    }

    pub fn editor(&mut self) -> &mut dyn DeckEditor {
        self.editor.as_mut()
    }

    /// Puts another state of the same presentation in, for Undo.
    pub fn set_editor(&mut self, e: Box<dyn DeckEditor + Send>) {
        self.editor = e;
    }

    pub fn deck(&mut self) -> Deck {
        self.editor.deck()
    }

    /// The package as it is now, for Undo.
    pub fn snapshot(&mut self) -> Vec<u8> {
        self.editor.write()
    }

    /// Puts a package from `snapshot` back.
    pub fn restore(&mut self, bytes: &[u8]) -> Result<(), Problem> {
        let fonts = std::mem::take(&mut self.fonts);
        *self = DeckFile { fonts, ..DeckFile::from_package(bytes, self.package)? };
        Ok(())
    }

    /// The bytes in the format that `name` asks for. Another package kind than the open one goes through the plain deck.
    pub fn write(&mut self, name: &str) -> Result<Vec<u8>, Problem> {
        let odp = office_logic::format_ext(name) == "odp";
        // An empty place for a picture or a table is only for the editor.
        let plain = |mut d: Deck| {
            d.slides.iter_mut().for_each(|s| s.shapes.retain(|s| s.place.is_none() || !s.lines.is_empty()));
            d
        };
        Ok(match (odp, self.package == "odp") {
            (true, false) => odp::write_deck(&plain(self.editor.deck())),
            (false, true) => pptx::write_deck(&plain(self.editor.deck())),
            _ => self.editor.write(),
        })
    }
}
