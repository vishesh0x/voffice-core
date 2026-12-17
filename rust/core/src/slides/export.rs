//! Export plans: how big a slide image is, and how a deck is laid out in time as a video.
//!
//! Pure planning only: nothing here renders a slide or encodes a frame. The caller renders each
//! segment's slide at its build step and repeats it for the segment's frames (MP4), or renders a
//! slide once at the planned pixel size (PNG/JPEG image export).

/// Pixel size of one exported slide image.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImageSize { pub width_px: u32, pub height_px: u32 }

/// The pixel size for a slide of `w_pt` x `h_pt` points exported with its long edge
/// `long_edge_px` pixels, keeping the slide's aspect ratio.
///
/// The long edge comes out exactly `long_edge_px` (clamped to at least 1); the short edge is the
/// aspect-correct value rounded to the nearest pixel, at least 1 and at most the long edge.
/// A non-positive or non-finite slide dimension is treated as equal to the other dimension (a
/// square when both are unusable), so the result is always a usable image size.
pub fn image_size(w_pt: f32, h_pt: f32, long_edge_px: u32) -> ImageSize {
    let long = long_edge_px.max(1);
    let ok = |v: f32| v.is_finite() && v > 0.0;
    let (w, h) = match (ok(w_pt), ok(h_pt)) {
        (true, true) => (w_pt as f64, h_pt as f64),
        (true, false) => (w_pt as f64, w_pt as f64),
        (false, true) => (h_pt as f64, h_pt as f64),
        (false, false) => (1.0, 1.0),
    };
    let short = ((long as f64 * w.min(h) / w.max(h)).round() as u32).clamp(1, long);
    if w >= h { ImageSize { width_px: long, height_px: short } } else { ImageSize { width_px: short, height_px: long } }
}

/// One slide's timing inputs for a video export.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct VideoSlide {
    /// Hidden slides are skipped (unless every slide is hidden: then all are exported).
    pub hidden: bool,
    /// Build (animation) clicks on the slide: the slide is shown in `build_clicks + 1` steps.
    pub build_clicks: u32,
    /// Duration of the transition into this slide. It is carved out of the start of the slide's
    /// first segment, never added on top of it.
    pub transition_ms: u32,
    /// Auto-advance ("advance after") time: the slide's total dwell, split across its steps.
    /// `None` uses the default seconds per step instead.
    pub auto_advance_ms: Option<u32>,
}

/// One stretch of video: one slide at one build step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VideoSegment {
    /// Index of the slide in the deck (hidden slides keep their numbering).
    pub slide_index: u32,
    /// Build step shown: 0 is the slide as it opens, then one per build click.
    pub step: u32,
    /// When the segment starts, from the beginning of the video.
    pub start_ms: u64,
    /// How long the segment lasts. Always at least one frame.
    pub duration_ms: u64,
    /// How much of the segment's start is the transition into the slide (0 except on step 0).
    /// Capped at the segment's duration, so a transition longer than the dwell simply fills it.
    pub transition_in_ms: u32,
    /// First frame of the segment at the plan's frame rate.
    pub start_frame: u64,
    /// Frames to repeat this step for: the duration at the frame rate, rounded, at least 1.
    pub frame_count: u64,
}

/// A whole deck laid out for video export.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct VideoPlan {
    pub total_duration_ms: u64,
    pub total_frames: u64,
    /// The frame rate actually used (`fps` clamped to 1..=240).
    pub fps: u32,
    pub segments: Vec<VideoSegment>,
}

/// Default seconds per build step when the caller's value is unusable.
pub const DEFAULT_SECS_PER_STEP: f32 = 5.0;
/// Most build steps one slide contributes (a guard against absurd click counts).
pub const MAX_STEPS_PER_SLIDE: u32 = 10_000;

/// Lays `slides` out as a video at `fps` frames per second.
///
/// Each included slide contributes `build_clicks + 1` consecutive segments (step 0, then one per
/// click). Hidden slides are skipped, unless every slide is hidden, in which case all are
/// included rather than exporting an empty video; an empty deck gives an empty plan.
///
/// Segment durations: a slide with `auto_advance_ms` dwells for that long in total, split as
/// evenly as possible across its steps (the remainder goes to the last step); otherwise each
/// step lasts `secs_per_step` seconds. The transition into a slide is carved from the start of
/// its first segment (`transition_in_ms`, capped at that segment's duration), not added, so
/// transitions never change the total. The first included slide's transition is kept too: the
/// renderer plays it from black.
///
/// Edge cases are clamped, never fatal: `fps` to 1..=240, an unusable `secs_per_step`
/// (non-finite or <= 0) to [`DEFAULT_SECS_PER_STEP`] and a huge one to an hour, build steps to
/// [`MAX_STEPS_PER_SLIDE`], and every segment to at least one frame — so an auto-advance shorter
/// than the transition (or than a frame, or split across many clicks) still shows each step for
/// a frame and the total can exceed the auto-advance by those frames.
pub fn video_plan(slides: &[VideoSlide], fps: u32, secs_per_step: f32) -> VideoPlan {
    let fps = fps.clamp(1, 240);
    let min_frame_ms = (1000u64).div_ceil(fps as u64);
    let secs = if secs_per_step.is_finite() && secs_per_step > 0.0 { secs_per_step.min(3600.0) } else { DEFAULT_SECS_PER_STEP };
    let default_ms = ((secs as f64 * 1000.0).round() as u64).max(min_frame_ms);

    let all_hidden = !slides.is_empty() && slides.iter().all(|s| s.hidden);
    let mut plan = VideoPlan { fps, ..Default::default() };
    for (i, s) in slides.iter().enumerate() {
        if s.hidden && !all_hidden { continue }
        let steps = s.build_clicks.saturating_add(1).min(MAX_STEPS_PER_SLIDE);
        for step in 0..steps {
            let duration_ms = match s.auto_advance_ms {
                Some(total) => {
                    let total = total as u64;
                    let share = total / steps as u64 + if step + 1 == steps { total % steps as u64 } else { 0 };
                    share.max(min_frame_ms)
                }
                None => default_ms,
            };
            let transition_in_ms = if step == 0 { (s.transition_ms as u64).min(duration_ms) as u32 } else { 0 };
            // Frames for this duration, rounded to nearest, at least one.
            let frame_count = ((duration_ms as u128 * fps as u128 + 500) / 1000).max(1) as u64;
            plan.segments.push(VideoSegment {
                slide_index: i as u32,
                step,
                start_ms: plan.total_duration_ms,
                duration_ms,
                transition_in_ms,
                start_frame: plan.total_frames,
                frame_count,
            });
            plan.total_duration_ms = plan.total_duration_ms.saturating_add(duration_ms);
            plan.total_frames = plan.total_frames.saturating_add(frame_count);
        }
    }
    plan
}

#[cfg(test)]
mod tests {
    use super::*;

    fn slide(hidden: bool, clicks: u32, transition_ms: u32, auto: Option<u32>) -> VideoSlide {
        VideoSlide { hidden, build_clicks: clicks, transition_ms, auto_advance_ms: auto }
    }

    #[test]
    fn image_size_keeps_aspect() {
        // 16:9 and 4:3 slides at a 1920 long edge.
        assert_eq!(image_size(960.0, 540.0, 1920), ImageSize { width_px: 1920, height_px: 1080 });
        assert_eq!(image_size(720.0, 540.0, 1920), ImageSize { width_px: 1920, height_px: 1440 });
        // Portrait: the long edge is the height.
        assert_eq!(image_size(540.0, 960.0, 1920), ImageSize { width_px: 1080, height_px: 1920 });
        // Rounding to the nearest pixel (1000 * 540/960 = 562.5 -> 563).
        assert_eq!(image_size(960.0, 540.0, 1000).height_px, 563);
        assert_eq!(image_size(100.0, 100.0, 800), ImageSize { width_px: 800, height_px: 800 });
    }

    #[test]
    fn image_size_edges() {
        assert_eq!(image_size(960.0, 540.0, 0), ImageSize { width_px: 1, height_px: 1 });
        // An extreme aspect still gives at least one pixel on the short edge.
        assert_eq!(image_size(10000.0, 10.0, 100), ImageSize { width_px: 100, height_px: 1 });
        // Unusable slide sizes fall back to a square at the long edge.
        assert_eq!(image_size(0.0, 0.0, 640), ImageSize { width_px: 640, height_px: 640 });
        assert_eq!(image_size(f32::NAN, 540.0, 640), ImageSize { width_px: 640, height_px: 640 });
        assert_eq!(image_size(960.0, -1.0, 640), ImageSize { width_px: 640, height_px: 640 });
    }

    #[test]
    fn video_empty_and_hidden() {
        let p = video_plan(&[], 30, 5.0);
        assert!(p.segments.is_empty() && p.total_duration_ms == 0 && p.total_frames == 0);

        let deck = [slide(false, 0, 0, None), slide(true, 2, 0, None), slide(false, 0, 0, None)];
        let p = video_plan(&deck, 30, 2.0);
        assert_eq!(p.segments.iter().map(|s| s.slide_index).collect::<Vec<_>>(), vec![0, 2]);
        assert_eq!(p.total_duration_ms, 4000);

        // All hidden: export them all rather than nothing.
        let deck = [slide(true, 0, 0, None), slide(true, 1, 0, None)];
        let p = video_plan(&deck, 30, 2.0);
        assert_eq!(p.segments.iter().map(|s| (s.slide_index, s.step)).collect::<Vec<_>>(), vec![(0, 0), (1, 0), (1, 1)]);
    }

    #[test]
    fn video_build_steps_and_defaults() {
        // Two clicks = three steps of the default length each, back to back.
        let p = video_plan(&[slide(false, 2, 0, None)], 30, 2.5);
        assert_eq!(p.segments.len(), 3);
        assert_eq!(p.segments.iter().map(|s| s.step).collect::<Vec<_>>(), vec![0, 1, 2]);
        assert_eq!(p.segments.iter().map(|s| s.start_ms).collect::<Vec<_>>(), vec![0, 2500, 5000]);
        assert!(p.segments.iter().all(|s| s.duration_ms == 2500 && s.frame_count == 75));
        assert_eq!(p.segments.iter().map(|s| s.start_frame).collect::<Vec<_>>(), vec![0, 75, 150]);
        assert_eq!((p.total_duration_ms, p.total_frames), (7500, 225));
    }

    #[test]
    fn video_auto_advance_is_the_slide_total() {
        // 10 s auto-advance over 3 steps: split evenly, remainder to the last step.
        let p = video_plan(&[slide(false, 2, 0, Some(10_000))], 30, 5.0);
        assert_eq!(p.segments.iter().map(|s| s.duration_ms).collect::<Vec<_>>(), vec![3333, 3333, 3334]);
        assert_eq!(p.total_duration_ms, 10_000);
        // No clicks: the whole auto-advance is the one segment.
        let p = video_plan(&[slide(false, 0, 0, Some(1500))], 30, 5.0);
        assert_eq!(p.segments[0].duration_ms, 1500);
    }

    #[test]
    fn video_transition_is_carved_not_added() {
        let deck = [slide(false, 0, 0, Some(4000)), slide(false, 1, 1000, Some(4000))];
        let p = video_plan(&deck, 30, 5.0);
        assert_eq!(p.total_duration_ms, 8000); // the 1 s transition adds nothing
        let s = &p.segments[1];
        assert_eq!((s.slide_index, s.step, s.start_ms, s.duration_ms, s.transition_in_ms), (1, 0, 4000, 2000, 1000));
        assert_eq!(p.segments[2].transition_in_ms, 0); // later steps have none

        // Auto-advance shorter than the transition: capped at the segment, total unchanged.
        let p = video_plan(&[slide(false, 0, 2000, Some(500))], 30, 5.0);
        assert_eq!((p.segments[0].duration_ms, p.segments[0].transition_in_ms, p.total_duration_ms), (500, 500, 500));
    }

    #[test]
    fn video_clamps() {
        // fps 0 clamps to 1: each segment is at least a (one-second) frame.
        let p = video_plan(&[slide(false, 0, 0, Some(100))], 0, 5.0);
        assert_eq!(p.fps, 1);
        assert_eq!((p.segments[0].duration_ms, p.segments[0].frame_count), (1000, 1));
        assert_eq!(video_plan(&[slide(false, 0, 0, None)], 10_000, 5.0).fps, 240);

        // Unusable default seconds fall back to 5 s per step.
        for secs in [0.0, -2.0, f32::NAN, f32::INFINITY] {
            let p = video_plan(&[slide(false, 0, 0, None)], 30, secs);
            assert_eq!(p.segments[0].duration_ms, 5000, "secs {secs}");
        }

        // A zero auto-advance split across clicks still shows every step for one frame.
        let p = video_plan(&[slide(false, 2, 0, Some(0))], 30, 5.0);
        assert_eq!(p.segments.len(), 3);
        assert!(p.segments.iter().all(|s| s.duration_ms == 34 && s.frame_count == 1));
        assert_eq!(p.total_duration_ms, 102);

        // Absurd click counts are capped.
        let p = video_plan(&[slide(false, u32::MAX, 0, None)], 30, 5.0);
        assert_eq!(p.segments.len(), MAX_STEPS_PER_SLIDE as usize);
    }

    #[test]
    fn video_totals_are_the_segment_sums() {
        let deck = [
            slide(false, 1, 500, None),
            slide(true, 0, 0, Some(1000)),
            slide(false, 0, 750, Some(3000)),
            slide(false, 3, 0, Some(2001)),
        ];
        let p = video_plan(&deck, 24, 1.25);
        assert_eq!(p.total_duration_ms, p.segments.iter().map(|s| s.duration_ms).sum::<u64>());
        assert_eq!(p.total_frames, p.segments.iter().map(|s| s.frame_count).sum::<u64>());
        let mut at = 0;
        for s in &p.segments {
            assert_eq!(s.start_ms, at);
            at += s.duration_ms;
        }
        assert_eq!(at, p.total_duration_ms);
    }
}
