//! Where a page (or a newspaper column) breaks in a document: keep with next, keep lines together, and widow and orphan
//! control, as Word applies them. The platform lays out the lines; these functions decide where they go. A "frame" is one
//! column of one page; `room` is what is left of the current frame and `frame` the height of an empty one.

/// The number of lines of a paragraph that go into each frame, in order, for lines of these heights. The first count is 0
/// when the whole paragraph moves on to the next frame. Every later count is at least 1, so a line taller than a page still
/// goes somewhere.
///
/// With `keep_together` the paragraph starts on the next frame when it does not fit here but fits on an empty frame. With
/// `widow_control` no frame ends with the first line alone (an orphan) and none starts with the last line alone (a widow):
/// a line moves on with its neighbour. With neither, each frame takes as many lines as fit.
pub fn split_lines(heights: &[f32], room: f32, frame: f32, at_top: bool, keep_together: bool, widow_control: bool) -> Vec<u32> {
    let n = heights.len();
    let mut out = Vec::new();
    if n == 0 {
        return out;
    }
    let total: f32 = heights.iter().sum();
    let (mut room, mut at_top) = (room, at_top);
    if keep_together && !at_top && total > room && total <= frame {
        out.push(0);
        room = frame;
        at_top = true;
    }
    let mut at = 0usize;
    while at < n {
        // As many lines as fit.
        let mut used = 0.0f32;
        let mut k = at;
        while k < n && used + heights[k] <= room {
            used += heights[k];
            k += 1;
        }
        let mut take = k - at;
        if take < n - at && widow_control && n >= 2 {
            let left = n - at - take;
            // The last line alone on the next frame: one more line goes with it.
            if left == 1 && take > 0 {
                take -= 1;
            }
            // The first line alone at the foot of this frame: it goes on with the rest.
            if at == 0 && take == 1 {
                take = 0;
            }
        }
        if take == 0 {
            if !at_top {
                out.push(0);
                room = frame;
                at_top = true;
                continue;
            }
            // Nothing fits even on an empty frame (or widow control would leave it empty): one line goes here all the same,
            // or as many as fit.
            take = (k - at).max(1);
        }
        out.push(take as u32);
        at += take;
        room = frame;
        at_top = true;
    }
    out
}

/// The height that has to stay with the paragraph before (one that keeps with next): the first line of a paragraph, its
/// first two with widow control (one line may not stay alone), or all of it when its lines keep together.
pub fn kept_height(heights: &[f32], keep_together: bool, widow_control: bool) -> f32 {
    let lines = if keep_together {
        heights.len()
    } else if widow_control && heights.len() >= 2 {
        // Three lines cannot be parted: one of them would stand alone.
        if heights.len() == 3 { 3 } else { 2 }
    } else {
        1
    };
    heights.iter().take(lines).sum()
}

/// Whether paragraphs that keep with next, `need` high together with what has to stay with them, start on the next frame:
/// when they do not fit in `room` but fit on an empty frame. Paragraphs that do not fit on any frame stay where they are, as
/// Word lets them.
pub fn break_before(need: f32, room: f32, frame: f32, at_top: bool) -> bool {
    !at_top && need > room && need <= frame
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Lines as the old greedy pager placed them (as many as fit, at least one on an empty frame).
    fn greedy(h: &[f32], room: f32, frame: f32, at_top: bool) -> Vec<u32> {
        let (mut room, mut top) = (room, at_top);
        let mut out = Vec::new();
        let mut at = 0;
        while at < h.len() {
            let mut used = 0.0;
            let mut k = at;
            while k < h.len() && used + h[k] <= room {
                used += h[k];
                k += 1;
            }
            if k == at {
                if !top {
                    out.push(0);
                    room = frame;
                    top = true;
                    continue;
                }
                k = at + 1;
            }
            out.push((k - at) as u32);
            at = k;
            room = frame;
            top = true;
        }
        out
    }

    #[test]
    fn without_keeps_lines_fill_each_frame_as_before() {
        for n in 0..12usize {
            for room in [0.0, 5.0, 14.0, 28.0, 41.0, 100.0] {
                for top in [false, true] {
                    let h = vec![14.0; n];
                    assert_eq!(split_lines(&h, room, 70.0, top, false, false), greedy(&h, room, 70.0, top), "{n} {room} {top}");
                }
            }
        }
        // A line taller than the page still goes somewhere.
        assert_eq!(split_lines(&[900.0, 14.0], 50.0, 700.0, false, false, false), vec![0, 1, 1]);
        assert_eq!(split_lines(&[900.0], 700.0, 700.0, true, true, true), vec![1]);
    }

    #[test]
    fn keep_together_moves_a_paragraph_that_fits_a_page() {
        let h = [14.0; 4];
        assert_eq!(split_lines(&h, 30.0, 700.0, false, true, false), vec![0, 4]);
        // At the top of a page, or too tall for any page: it breaks as usual.
        assert_eq!(split_lines(&h, 30.0, 700.0, true, true, false), vec![2, 2]);
        assert_eq!(split_lines(&h, 30.0, 40.0, false, true, false), vec![2, 2]);
        assert_eq!(split_lines(&h, 100.0, 700.0, false, true, false), vec![4]);
    }

    #[test]
    fn widow_control_moves_single_lines() {
        let h = [10.0; 5];
        // Room for 4 of 5: the last would be a widow, so 3 + 2.
        assert_eq!(split_lines(&h, 40.0, 100.0, false, false, true), vec![3, 2]);
        // Room for 1: an orphan, so all go on.
        assert_eq!(split_lines(&h, 10.0, 100.0, false, false, true), vec![0, 5]);
        // Room for 2: 2 + 3 is fine.
        assert_eq!(split_lines(&h, 20.0, 100.0, false, false, true), vec![2, 3]);
        // Two lines with room for one: both move.
        assert_eq!(split_lines(&h[..2], 10.0, 100.0, false, false, true), vec![0, 2]);
        // Three lines with room for two: 1 + 2 would leave an orphan, 2 + 1 a widow: all move.
        assert_eq!(split_lines(&h[..3], 20.0, 100.0, false, false, true), vec![0, 3]);
        // A paragraph longer than two pages: no page starts or ends with a single line of it.
        let long = [10.0; 21];
        let got = split_lines(&long, 95.0, 100.0, false, false, true);
        assert_eq!(got.iter().sum::<u32>(), 21);
        assert!(got.iter().all(|&c| c != 1), "{got:?}");
        // One line: nothing to control.
        assert_eq!(split_lines(&h[..1], 5.0, 100.0, false, false, true), vec![0, 1]);
    }

    #[test]
    fn kept_height_and_break_before() {
        let h = [12.0, 10.0, 10.0];
        assert_eq!(kept_height(&h, false, false), 12.0);
        assert_eq!(kept_height(&h[..2], false, true), 22.0);
        assert_eq!(kept_height(&h, false, true), 32.0);
        assert_eq!(kept_height(&[12.0; 4], false, true), 24.0);
        assert_eq!(kept_height(&h, true, false), 32.0);
        assert_eq!(kept_height(&[], true, true), 0.0);
        assert!(break_before(50.0, 40.0, 700.0, false));
        assert!(!break_before(50.0, 40.0, 700.0, true));
        assert!(!break_before(50.0, 60.0, 700.0, false));
        assert!(!break_before(800.0, 40.0, 700.0, false));
    }
}
