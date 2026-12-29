//! The empty places of a layout: which one a new object fills, and the slides without them.

use super::model::{Deck, DeckEditor, SShape};

/// Whether an empty place is for a new object of this kind: "pic", "tbl", "chart" or "media".
fn is_for(s: &SShape, kind: &str) -> bool {
    s.place.as_deref().is_some_and(|p| p == kind || p == "obj" || (kind == "pic" && p == "clipArt"))
}

/// The id of the empty place that a new object of this kind goes into: the selected one, or with nothing selected the first
/// one of the slide that is for it. The editor must give the places (`DeckEditor::set_exact`).
pub fn place_for(e: &mut dyn DeckEditor, slide: i32, kind: &str, selected: &[i32]) -> Option<i32> {
    let keys: Vec<Option<i32>> = e.slide(slide)?.shapes.iter().filter(|s| s.key.is_some() && is_for(s, kind)).map(|s| s.key).collect();
    let ids: Vec<i32> = match selected {
        [] => e.objects(slide).iter().map(|o| o.id).collect(),
        [id] => vec![*id],
        _ => return None,
    };
    let of: Vec<(i32, Option<i32>)> = ids.into_iter().map(|id| (id, e.key_of(slide, id))).collect();
    keys.iter().find_map(|k| of.iter().find(|(_, key)| key == k)).map(|(id, _)| *id)
}

/// Runs `add` for a new object and puts it into the place for its kind, when there is one. Gives the id of the object.
pub fn add(e: &mut dyn DeckEditor, slide: i32, kind: &str, selected: &[i32], add: impl FnOnce(&mut dyn DeckEditor)) -> Option<i32> {
    let place = place_for(e, slide, kind, selected);
    let before: Vec<i32> = e.objects(slide).iter().map(|o| o.id).collect();
    add(e);
    let new = e.objects(slide).into_iter().rev().find(|o| !before.contains(&o.id))?.id;
    place.and_then(|p| e.take_place(slide, p, new)).or(Some(new))
}

/// The slides without the empty places for pictures and tables, which are only for the editor. An empty text stays.
pub fn without(mut d: Deck) -> Deck {
    d.slides.iter_mut().for_each(|s| s.shapes.retain(|s| s.place.is_none() || !s.lines.is_empty()));
    d
}
