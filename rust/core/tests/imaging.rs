use documents_core::imaging::*;

/// A light page (a rotated rectangle) on a dark table, drawn by point-in-polygon.
fn scene(w: usize, h: usize, corners: [(f64, f64); 4], shade: bool) -> Gray {
    let mut g = Gray::new(w, h);
    let inside = |x: f64, y: f64| {
        let mut sign = 0;
        for i in 0..4 {
            let (a, b) = (corners[i], corners[(i + 1) % 4]);
            let cross = (b.0 - a.0) * (y - a.1) - (b.1 - a.1) * (x - a.0);
            let s = if cross > 0.0 { 1 } else { -1 };
            if sign == 0 { sign = s } else if sign != s { return false }
        }
        true
    };
    for y in 0..h {
        for x in 0..w {
            let page = inside(x as f64 + 0.5, y as f64 + 0.5);
            let light = if shade { 1.0 - 0.35 * x as f64 / w as f64 } else { 1.0 };
            g.data[y * w + x] = if page { (225.0 * light) as u8 } else { 55 };
        }
    }
    g
}

#[test]
fn finds_a_tilted_page() {
    let c = [(120.0, 60.0), (520.0, 90.0), (500.0, 400.0), (100.0, 370.0)];
    let q = find_quad(&scene(640, 480, c, true)).expect("page found");
    for (got, want) in q.iter().zip(c) {
        assert!((got.0 - want.0).abs() < 3.0 && (got.1 - want.1).abs() < 3.0, "corner {got:?} vs {want:?}");
    }
}

#[test]
fn finds_nothing_in_an_empty_frame() {
    assert!(find_quad(&Gray::from_vec(200, 200, vec![128; 40_000])).is_none());
    assert!(find_quad(&Gray::new(4, 4)).is_none());
}

#[test]
fn rgba_detection_returns_normalised_corners() {
    let g = scene(1200, 900, [(200.0, 100.0), (1000.0, 120.0), (980.0, 800.0), (180.0, 780.0)], false);
    let rgba: Vec<u8> = g.data.iter().flat_map(|&v| [v, v, v, 255]).collect();
    let q = detect_quad(&rgba, 1200, 900).expect("page found");
    assert!((q[0].0 - 200.0 / 1200.0).abs() < 0.01 && (q[0].1 - 100.0 / 900.0).abs() < 0.01);
    assert!((q[2].0 - 980.0 / 1200.0).abs() < 0.01 && (q[2].1 - 800.0 / 900.0).abs() < 0.01);
    assert!(q.iter().all(|p| (0.0..=1.0).contains(&p.0) && (0.0..=1.0).contains(&p.1)));
}

#[test]
fn live_frame_is_rotated_and_respects_the_stride() {
    // A 400x300 sensor frame that is upright after a 90 degree turn; rows are padded to a stride of 416.
    let g = scene(400, 300, [(60.0, 40.0), (340.0, 40.0), (340.0, 260.0), (60.0, 260.0)], false);
    let stride = 416;
    let mut y = vec![7u8; stride * 300];
    for r in 0..300 {
        y[r * stride..r * stride + 400].copy_from_slice(&g.data[r * 400..(r + 1) * 400]);
    }
    let (q, w, h) = detect_quad_frame(&y, 400, 300, stride, 90).unwrap();
    assert_eq!((w, h), (240, 320)); // 300x400 turned, then scaled to 320 on the long side
    let q = q.expect("page found");
    assert!(q[0].0 < q[1].0 && q[0].1 < q[3].1, "corners stay in TL, TR, BR, BL order after rotation: {q:?}");
    assert!(detect_quad_frame(&y[..100], 400, 300, stride, 0).is_none());
}

#[test]
fn contour_of_a_filled_rectangle() {
    let mut g = Gray::new(20, 12);
    for y in 3..9 {
        for x in 4..16 {
            g.data[y * 20 + x] = 255;
        }
    }
    let cs = find_contours(&g);
    assert_eq!(cs.len(), 1);
    assert_eq!(cs[0].len(), 4, "straight runs are reduced to corners");
    assert_eq!(contour_area(&cs[0]), 55.0); // 11 x 5 between the outer pixel centres
    assert!(is_convex(&cs[0]));
}

#[test]
fn contours_report_holes_and_separate_blobs() {
    let mut g = Gray::new(30, 30);
    for y in 2..20 {
        for x in 2..20 {
            g.data[y * 30 + x] = 255;
        }
    }
    for y in 8..14 {
        for x in 8..14 {
            g.data[y * 30 + x] = 0; // hole
        }
    }
    g.data[27 * 30 + 27] = 255; // isolated pixel
    let cs = find_contours(&g);
    assert_eq!(cs.len(), 3);
    assert!(cs.iter().any(|c| c.len() == 1));
}

#[test]
fn polygon_simplification_and_convexity() {
    // A square outline with extra collinear points and a little wobble.
    let mut c: Vec<Pt> = Vec::new();
    for i in 0..50 { c.push((i * 2, if i % 7 == 0 { 1 } else { 0 })); }
    for i in 0..50 { c.push((99, i * 2)); }
    for i in 0..50 { c.push((99 - i * 2, 99)); }
    for i in 0..50 { c.push((0, 99 - i * 2)); }
    let a = approx_poly_dp_closed(&c, 0.02 * arc_length_closed(&c));
    assert_eq!(a.len(), 4);
    assert!(is_convex(&a));
    assert!(!is_convex(&[(0, 0), (10, 0), (5, 2), (10, 10), (0, 10)]));
}

#[test]
fn basic_filters() {
    let flat = Gray::from_vec(9, 9, vec![100; 81]);
    assert_eq!(gaussian5(&flat), flat);
    assert_eq!(median_blur(&flat, 5), flat);
    let mut spike = flat.clone();
    spike.data[40] = 255;
    assert_eq!(median_blur(&spike, 3), flat, "a lone spike is removed");
    assert_eq!(dilate(&spike, 3).data.iter().filter(|&&v| v == 255).count(), 9);
    assert_eq!(erode(&dilate(&spike, 3), 3).data[40], 255);
    let two = Gray::from_vec(4, 1, vec![10, 12, 200, 210]);
    let t = otsu_threshold(&two);
    assert!((12..200).contains(&t));
    assert_eq!(threshold(&two, t).data, vec![0, 0, 255, 255]);
    assert_eq!(canny(&flat, 10.0, 30.0).data.iter().filter(|&&v| v != 0).count(), 0);
}

#[test]
fn geometry_helpers() {
    let g = Gray::from_vec(3, 2, vec![1, 2, 3, 4, 5, 6]);
    assert_eq!(rotate(&g, 90).data, vec![4, 1, 5, 2, 6, 3]);
    assert_eq!(rotate(&g, 180).data, vec![6, 5, 4, 3, 2, 1]);
    assert_eq!(rotate(&g, 270).data, vec![3, 6, 2, 5, 1, 4]);
    assert_eq!((rotate(&g, 90).w, rotate(&g, 90).h), (2, 3));
    assert_eq!(rotate(&g, 0), g);
    let big = Gray::from_vec(4, 4, vec![10; 16]);
    assert_eq!(resize_area(&big, 2, 2).data, vec![10; 4]);
    assert_eq!(resize_bilinear(&big, 9, 7).data, vec![10; 63]);
    assert_eq!(convert_scale(&Gray::from_vec(3, 1, vec![0, 100, 255]), 2.0, -50.0).data, vec![0, 150, 255]);
    assert_eq!(divide255(&Gray::from_vec(2, 1, vec![50, 50]), &Gray::from_vec(2, 1, vec![100, 0])).data, vec![128, 0]);
}

#[test]
fn clean_paper_whitens_a_shadowed_page_and_keeps_ink() {
    let (w, h) = (200, 150);
    let mut g = Gray::new(w, h);
    for y in 0..h {
        for x in 0..w {
            g.data[y * w + x] = (230.0 * (1.0 - 0.4 * x as f64 / w as f64)) as u8; // shadow gradient
        }
    }
    for x in 40..160 {
        g.data[75 * w + x] = 30; // a thin dark line of "ink"
        g.data[76 * w + x] = 30;
    }
    let rgba: Vec<u8> = g.data.iter().flat_map(|&v| [v, v, v, 255]).collect();
    let paper = clean_paper(&rgba, w, h, false);
    let at = |buf: &[u8], x: usize, y: usize| buf[(y * w + x) * 4];
    assert!(at(&paper, 20, 20) > 240 && at(&paper, 180, 120) > 240, "both ends of the shadow become white");
    assert!(at(&paper, 100, 75) < 120, "ink stays dark");
    assert_eq!(paper[3], 255);
    let bw = clean_paper(&rgba, w, h, true);
    assert!(bw.chunks_exact(4).all(|p| p[0] == 0 || p[0] == 255));
    assert_eq!(at(&bw, 20, 20), 255);
    assert_eq!(at(&bw, 100, 75), 0);
    let magic = magic_color(&rgba, w, h);
    assert!(magic[(20 * w + 20) * 4] > 240 && magic[(120 * w + 180) * 4] > 240);
}

#[test]
fn large_images_use_the_fast_background_and_stay_close() {
    // 1500x1100 is above one megapixel, so the reduced-size background estimate is used.
    let (w, h) = (1500usize, 1100usize);
    let rgba: Vec<u8> = (0..w * h).flat_map(|i| {
        let x = i % w;
        let v = (220.0 * (1.0 - 0.3 * x as f64 / w as f64)) as u8;
        [v, v, v, 255]
    }).collect();
    let out = clean_paper(&rgba, w, h, false);
    let white = out.chunks_exact(4).filter(|p| p[0] >= 245).count();
    assert!(white as f64 > 0.97 * (w * h) as f64, "a plain shaded page comes out white");
}

/// A warm-lit page with a shadow, black text, a red box and faint grey print.
fn page(w: usize, h: usize, red_box: bool) -> Vec<u8> { page_with(w, h, red_box, true) }

fn page_with(w: usize, h: usize, red_box: bool, black_text: bool) -> Vec<u8> {
    let mut out = Vec::with_capacity(w * h * 4);
    for y in 0..h {
        for x in 0..w {
            let lightv = 0.9 * (1.0 - 0.45 * (x as f64 / w as f64 - 0.5).max(0.0) * 2.0);
            let (mut r, mut g, mut b) = (0.98, 0.97, 0.95);
            if red_box && (20..80).contains(&x) && (20..60).contains(&y) {
                (r, g, b) = (0.8, 0.12, 0.15);
            }
            if black_text && y % 20 == 10 && (100..280).contains(&x) {
                (r, g, b) = (0.1, 0.1, 0.1); // text lines
            }
            if y % 20 == 15 && (100..280).contains(&x) && y > 150 {
                (r, g, b) = (0.5, 0.5, 0.52); // faint receipt-like print
            }
            let warm = [1.0, 0.92, 0.78];
            out.extend([r * lightv * warm[0], g * lightv * warm[1], b * lightv * warm[2]].map(|v| (v * 255.0) as u8));
            out.push(255);
        }
    }
    out
}

#[test]
fn magic_colour_keeps_coloured_areas_and_removes_the_cast() {
    let (w, h) = (300, 240);
    let rgba = page(w, h, true);
    let out = magic_color(&rgba, w, h);
    let px = |x: usize, y: usize| { let i = (y * w + x) * 4; (out[i], out[i + 1], out[i + 2]) };
    let (r, g, b) = px(50, 40);
    assert!(r > 150 && g < 80 && b < 80, "the red box stays red, not bleached: {r} {g} {b}");
    let (r, g, b) = px(290, 230);
    assert!(r > 235 && g > 235 && b > 235, "the shadowed, warm paper becomes white: {r} {g} {b}");
    let (r, _, _) = px(150, 10);
    assert!(r < 90, "ink stays dark");
    assert_eq!(scan_kind(&rgba, w, h), ScanKind::Colour);
    assert_eq!(scan_kind(&page(w, h, false), w, h), ScanKind::Text);
}

#[test]
fn clean_paper_darkens_faint_print() {
    let (w, h) = (300, 240);
    // A receipt: only faint grey print, so that is the ink to darken.
    let out = clean_paper(&page_with(w, h, false, false), w, h, false);
    assert!(out[(195 * w + 200) * 4] < 60, "faint print becomes readable: {}", out[(195 * w + 200) * 4]);
    assert!(out[(230 * w + 295) * 4] > 245);
    let bw = clean_paper(&page_with(w, h, false, false), w, h, true);
    assert_eq!(bw[(195 * w + 200) * 4], 0);
    assert_eq!(bw[(230 * w + 295) * 4], 255);
}

#[test]
fn a_photo_is_not_taken_for_a_page() {
    let (w, h) = (320, 240);
    let rgba: Vec<u8> = (0..w * h).flat_map(|i| {
        let (x, y) = (i % w, i / w);
        [(60 + (x * 150 / w)) as u8, (140 - (y * 80 / h)) as u8, if y < 100 { 200 } else { 60 }, 255]
    }).collect();
    assert_eq!(scan_kind(&rgba, w, h), ScanKind::Photo);
    let out = magic_color(&rgba, w, h);
    let i = (200 * w + 100) * 4;
    assert!((out[i] as i32 - out[i + 2] as i32) > 20, "the scene keeps its colours");
}

/// Pathological pictures: every scanner entry point must return (no panic, no endless loop) for tiny, flat, extreme and odd-sized images.
#[test]
fn degenerate_images_do_not_panic() {
    use documents_core::imaging::{clean_paper, magic_color, scan_kind};
    use documents_core::imaging::{detect_quad, detect_quad_frame};
    let sizes = [(1usize, 1usize), (1, 300), (300, 1), (2, 2), (3, 7), (17, 5), (64, 64), (1001, 7)];
    for &(w, h) in &sizes {
        for fill in [0u8, 255, 128] {
            let px = vec![fill; w * h * 4];
            let _ = detect_quad(&px, w, h);
            let _ = scan_kind(&px, w, h);
            assert_eq!(magic_color(&px, w, h).len(), w * h * 4);
            assert_eq!(clean_paper(&px, w, h, true).len(), w * h * 4);
            assert_eq!(clean_paper(&px, w, h, false).len(), w * h * 4);
            let y = vec![fill; w * h];
            for rot in [0, 90, 180, 270, 45] {
                let _ = detect_quad_frame(&y, w, h, w, rot);
            }
        }
    }
    // A camera frame whose row stride is wider than the picture.
    let (w, h, stride) = (40usize, 30usize, 64usize);
    let y = vec![200u8; stride * h];
    let _ = detect_quad_frame(&y, w, h, stride, 0);
}

#[test]
fn noise_and_stripes_do_not_panic() {
    use documents_core::imaging::{clean_paper, magic_color, scan_kind};
    use documents_core::imaging::detect_quad;
    let (w, h) = (257usize, 193usize);
    let mut seed = 12345u32;
    let noise: Vec<u8> = (0..w * h * 4).map(|_| { seed = seed.wrapping_mul(1103515245).wrapping_add(12345); (seed >> 16) as u8 }).collect();
    let stripes: Vec<u8> = (0..w * h * 4).map(|i| if (i / 4 % w) % 2 == 0 { 0 } else { 255 }).collect();
    for px in [noise, stripes] {
        let _ = detect_quad(&px, w, h);
        let _ = scan_kind(&px, w, h);
        let _ = magic_color(&px, w, h);
        let _ = clean_paper(&px, w, h, true);
    }
}

#[test]
fn whiteboard_clears_the_board_and_keeps_marker_colour() {
    let (w, h) = (200, 150);
    let mut rgba = Vec::with_capacity(w * h * 4);
    for y in 0..h {
        for x in 0..w {
            // a grey board with glare on the left, a ghost of old marker, a blue stroke and a red stroke
            let board = 200.0 * (1.0 - 0.25 * x as f64 / w as f64) + if x < 30 { 30.0 } else { 0.0 };
            let b = board.min(255.0) as u8;
            let px = if y == 40 || y == 41 { [b - 25, b - 25, b - 22] } // ghost
                else if (70..74).contains(&y) && (20..180).contains(&x) { [40, 70, 170] } // blue marker
                else if (100..104).contains(&y) && (20..180).contains(&x) { [180, 50, 45] } // red marker
                else { [b, b, b] };
            rgba.extend_from_slice(&[px[0], px[1], px[2], 255]);
        }
    }
    let o = whiteboard(&rgba, w, h);
    let at = |x: usize, y: usize| [o[(y * w + x) * 4], o[(y * w + x) * 4 + 1], o[(y * w + x) * 4 + 2]];
    for (x, y) in [(10, 10), (190, 140), (100, 20)] {
        assert!(at(x, y).iter().all(|&v| v > 245), "board at {x},{y} is white: {:?}", at(x, y));
    }
    assert!(at(100, 40).iter().all(|&v| v > 225), "ghost is wiped: {:?}", at(100, 40));
    let blue = at(100, 72);
    assert!(blue[2] > blue[0] + 60 && blue[0] < 90, "blue stays blue and dark: {blue:?}");
    let red = at(100, 102);
    assert!(red[0] > red[2] + 60 && red[2] < 90, "red stays red: {red:?}");
}
