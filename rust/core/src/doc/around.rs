//! Text around objects on the page: where a line of text has room beside them, and where an object stands on its sheet. The
//! platform lays out the lines; these functions say where they go. Lengths are in points from the corner of the sheet.

use super::art::Spot;

/// An object that the text goes around, with the room around it.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Block {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
    pub side: Side,
}

/// Where text stands beside an object.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Hash)]
pub enum Side {
    #[default]
    Both,
    Left,
    Right,
    /// On the side with more room.
    Larger,
    /// Nowhere: it goes on under the object.
    None,
}

impl Side {
    pub fn code(self) -> u8 {
        self as u8
    }
    pub fn of(code: u8) -> Side {
        match code {
            1 => Side::Left,
            2 => Side::Right,
            3 => Side::Larger,
            4 => Side::None,
            _ => Side::Both,
        }
    }
}

/// The parts of a line that are free, from the left. None: the line has no room here and goes to `next`.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Free {
    pub parts: Vec<(f32, f32)>,
    pub next: f32,
    /// Nothing stands beside the line.
    pub whole: bool,
}

/// Word puts no text in a part that is less than an inch wide.
const LEAST: f32 = 72.0;

/// Where a line of text between `left` and `right` has room, when it is `height` high and starts at `y`.
pub fn free(blocks: &[Block], left: f32, right: f32, y: f32, height: f32) -> Free {
    let beside = |b: &&Block| b.right > b.left && b.bottom > y + 0.01 && b.top < y + height.max(0.1) - 0.01 && b.left < right - 0.01 && b.right > left + 0.01;
    let mut parts = vec![(left, right)];
    let mut next = f32::INFINITY;
    for b in blocks.iter().filter(beside) {
        next = next.min(b.bottom);
        let larger_left = b.left - left >= right - b.right;
        let (on_left, on_right) = match b.side {
            Side::Both => (true, true),
            Side::Left => (true, false),
            Side::Right => (false, true),
            Side::Larger => (larger_left, !larger_left),
            Side::None => (false, false),
        };
        parts = parts
            .into_iter()
            .flat_map(|(a, z)| {
                let l = on_left.then(|| (a, z.min(b.left)));
                let r = on_right.then(|| (a.max(b.right), z));
                [l, r]
            })
            .flatten()
            .filter(|(a, z)| z > a)
            .collect();
    }
    if next == f32::INFINITY {
        return Free { parts, next: y, whole: true };
    }
    let least = LEAST.min((right - left) * 0.5);
    parts.retain(|(a, z)| z - a >= least - 0.01);
    parts.sort_by(|a, b| a.0.total_cmp(&b.0));
    Free { parts, next: next.max(y + 0.1), whole: false }
}

/// The parts of a sheet in one direction: its whole length, the edges of the text on it, and the column or the paragraph that
/// the object belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Extent {
    pub sheet: f32,
    pub text: (f32, f32),
    pub own: (f32, f32),
}

/// The start of a thing of this size.
pub fn start(s: &Spot, size: f32, e: &Extent) -> f32 {
    let (a, b) = match s.from {
        0 => (0.0, e.sheet),
        1 => e.text,
        3 => (e.text.1, e.sheet),
        _ => e.own,
    };
    match s.align {
        0 => a + s.by,
        1 => a,
        2 => (a + b - size) / 2.0,
        _ => b - size,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block(left: f32, top: f32, right: f32, bottom: f32, side: Side) -> Block {
        Block { left, top, right, bottom, side }
    }

    #[test]
    fn a_line_has_room_at_both_sides() {
        let b = [block(200.0, 100.0, 300.0, 200.0, Side::Both)];
        assert_eq!(free(&b, 50.0, 550.0, 120.0, 12.0), Free { parts: vec![(50.0, 200.0), (300.0, 550.0)], next: 200.0, whole: false });
        // Over it and under it is nothing beside the line.
        for y in [88.0, 200.0] {
            assert_eq!(free(&b, 50.0, 550.0, y, 12.0), Free { parts: vec![(50.0, 550.0)], next: y, whole: true });
        }
        // A line that reaches into it has to go around it.
        assert!(!free(&b, 50.0, 550.0, 90.0, 12.0).whole);
    }

    #[test]
    fn a_side_can_be_closed() {
        let at = |side| free(&[block(200.0, 0.0, 300.0, 50.0, side)], 50.0, 550.0, 10.0, 12.0).parts;
        assert_eq!(at(Side::Left), [(50.0, 200.0)]);
        assert_eq!(at(Side::Right), [(300.0, 550.0)]);
        assert_eq!(at(Side::Larger), [(300.0, 550.0)]);
        assert_eq!(at(Side::None), []);
    }

    #[test]
    fn a_narrow_part_stays_empty() {
        let f = free(&[block(100.0, 0.0, 300.0, 50.0, Side::Both), block(350.0, 0.0, 540.0, 30.0, Side::Both)], 50.0, 550.0, 10.0, 12.0);
        assert_eq!(f, Free { parts: vec![], next: 30.0, whole: false });
        assert_eq!(free(&[block(100.0, 0.0, 300.0, 50.0, Side::Both)], 50.0, 550.0, 30.0, 12.0).parts, [(300.0, 550.0)]);
        // In a narrow column half of it is enough.
        assert_eq!(free(&[block(50.0, 0.0, 90.0, 50.0, Side::Both)], 50.0, 150.0, 30.0, 12.0).parts, [(90.0, 150.0)]);
    }

    #[test]
    fn an_object_in_another_column_is_not_in_the_way() {
        assert!(free(&[block(310.0, 0.0, 500.0, 50.0, Side::None)], 50.0, 300.0, 10.0, 12.0).whole);
    }

    #[test]
    fn a_place_is_from_the_sheet_the_text_or_the_paragraph() {
        let e = Extent { sheet: 600.0, text: (50.0, 550.0), own: (310.0, 550.0) };
        let at = |from, by, align| start(&Spot { from, by, align }, 100.0, &e);
        assert_eq!([at(0, 7.0, 0), at(1, 7.0, 0), at(2, 7.0, 0), at(3, 7.0, 0)], [7.0, 57.0, 317.0, 557.0]);
        assert_eq!([at(0, 7.0, 1), at(1, 7.0, 2), at(2, 7.0, 3)], [0.0, 250.0, 450.0]);
    }
}
