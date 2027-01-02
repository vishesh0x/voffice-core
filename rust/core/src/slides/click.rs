//! Where a click on a shape or on words of a slide goes inside the show. The `link` of a shape or a part of a line is the address
//! of a page, or one of these: "#3" (the third slide), "#next", "#previous", "#first", "#last", "#back", "#end".

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Jump {
    /// Counted from 0.
    Slide(usize),
    Next,
    Previous,
    First,
    Last,
    /// The slide that showed before this one.
    Back,
    /// The end of the show.
    End,
}

/// The jumps with their names here, in a .pptx file (`ppaction://hlinkshowjump?jump=`) and in an .odp file (`presentation:action`).
const NAMES: [(Jump, &str, &str, &str); 6] = [
    (Jump::Next, "#next", "nextslide", "next-page"),
    (Jump::Previous, "#previous", "previousslide", "previous-page"),
    (Jump::First, "#first", "firstslide", "first-page"),
    (Jump::Last, "#last", "lastslide", "last-page"),
    (Jump::Back, "#back", "lastslideviewed", "last-visited-page"),
    (Jump::End, "#end", "endshow", "stop"),
];

impl Jump {
    /// The jump that a link is. None: it goes out of the file, or nowhere.
    pub fn of(link: &str) -> Option<Jump> {
        let link = link.trim();
        if let Some(j) = NAMES.iter().find(|n| n.1 == link) {
            return Some(j.0);
        }
        let n: usize = link.strip_prefix('#').filter(|t| t.bytes().all(|b| b.is_ascii_digit()))?.parse().ok()?;
        n.checked_sub(1).map(Jump::Slide)
    }

    /// The link of the jump.
    pub fn link(self) -> String {
        match self {
            Jump::Slide(i) => format!("#{}", i + 1),
            j => NAMES.iter().find(|n| n.0 == j).map_or(String::new(), |n| n.1.into()),
        }
    }

    pub(super) fn of_pptx(name: &str) -> Option<Jump> {
        NAMES.iter().find(|n| n.2.eq_ignore_ascii_case(name)).map(|n| n.0)
    }

    pub(super) fn pptx(self) -> Option<&'static str> {
        NAMES.iter().find(|n| n.0 == self).map(|n| n.2)
    }

    pub(super) fn of_odp(name: &str) -> Option<Jump> {
        NAMES.iter().find(|n| n.3 == name).map(|n| n.0)
    }

    pub(super) fn odp(self) -> Option<&'static str> {
        NAMES.iter().find(|n| n.0 == self).map(|n| n.3)
    }

    /// The slide to show next, from slide `at` of a deck whose slides are `hidden` or not. `before`: the one that showed before it.
    /// None: the show ends.
    pub fn to(self, at: usize, before: Option<usize>, hidden: &[bool]) -> Option<usize> {
        let shows = |i: &usize| !hidden[*i];
        let n = hidden.len();
        match self {
            // A link can go to a hidden slide.
            Jump::Slide(i) => Some(if i < n { i } else { at }),
            Jump::Next => (at.saturating_add(1)..n).find(shows),
            Jump::Previous => Some((0..at.min(n)).rev().find(shows).unwrap_or(at)),
            Jump::First => Some((0..n).find(shows).unwrap_or(at)),
            Jump::Last => Some((0..n).rev().find(shows).unwrap_or(at)),
            Jump::Back => Some(before.filter(|i| *i < n).unwrap_or(at)),
            Jump::End => None,
        }
    }
}
