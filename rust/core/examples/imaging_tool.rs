//! Developer tool: runs one imaging operation on a PGM/PPM file so results can be compared with OpenCV.
//! Usage: imaging_tool <op> <in.pgm|ppm> <out> [args]   (ops: gauss5 canny dilate erode close thresh otsu median adaptive resize quad magic paper paperbw contours)
use documents_core::imaging::*;
use std::io::Write;

fn read_pnm(path: &str) -> (usize, usize, usize, Vec<u8>) {
    let b = std::fs::read(path).unwrap();
    let mut pos = 0;
    let mut tok = || {
        while b[pos].is_ascii_whitespace() { pos += 1; }
        let s = pos;
        while !b[pos].is_ascii_whitespace() { pos += 1; }
        String::from_utf8_lossy(&b[s..pos]).to_string()
    };
    let magic = tok();
    let (w, h, _max) = (tok().parse().unwrap(), tok().parse().unwrap(), tok());
    pos += 1;
    (if magic == "P6" { 3 } else { 1 }, w, h, b[pos..].to_vec())
}

fn write_pgm(path: &str, g: &Gray) {
    let mut f = std::fs::File::create(path).unwrap();
    write!(f, "P5\n{} {}\n255\n", g.w, g.h).unwrap();
    f.write_all(&g.data).unwrap();
}

fn rgba_from(ch: usize, data: &[u8], w: usize, h: usize) -> Vec<u8> {
    if ch == 3 { data.chunks_exact(3).flat_map(|p| [p[0], p[1], p[2], 255]).collect() } else { data.iter().flat_map(|&v| [v, v, v, 255]).collect::<Vec<_>>()[..w * h * 4].to_vec() }
}

fn write_ppm_from_rgba(path: &str, rgba: &[u8], w: usize, h: usize) {
    let mut f = std::fs::File::create(path).unwrap();
    write!(f, "P6\n{w} {h}\n255\n").unwrap();
    f.write_all(&rgba.chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]]).collect::<Vec<_>>()).unwrap();
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let (ch, w, h, data) = read_pnm(&a[2]);
    let arg = |i: usize| a.get(i).map(|s| s.parse::<f64>().unwrap()).unwrap_or(0.0);
    let gray = || if ch == 1 { Gray::from_vec(w, h, data.clone()) } else { rgba_to_gray(&rgba_from(ch, &data, w, h), w, h) };
    match a[1].as_str() {
        "gauss5" => write_pgm(&a[3], &gaussian5(&gray())),
        "canny" => write_pgm(&a[3], &canny(&gray(), arg(4), arg(5))),
        "dilate" => write_pgm(&a[3], &dilate(&gray(), arg(4) as usize)),
        "erode" => write_pgm(&a[3], &erode(&gray(), arg(4) as usize)),
        "close" => write_pgm(&a[3], &close(&gray(), arg(4) as usize)),
        "thresh" => write_pgm(&a[3], &threshold(&gray(), arg(4) as u8)),
        "otsu" => println!("{}", otsu_threshold(&gray())),
        "median" => write_pgm(&a[3], &median_blur(&gray(), arg(4) as usize)),
        "adaptive" => write_pgm(&a[3], &adaptive_threshold_gauss(&gray(), arg(4) as usize, arg(5))),
        "resize" => write_pgm(&a[3], &resize_area(&gray(), arg(4) as usize, arg(5) as usize)),
        "quad" => {
            let g = gray();
            match find_quad(&g) { Some(q) => println!("{}", q.iter().map(|p| format!("{} {}", p.0, p.1)).collect::<Vec<_>>().join(" ")), None => println!("none") }
        }
        "contours" => {
            let cs = find_contours(&gray());
            let mut areas: Vec<f64> = cs.iter().map(|c| contour_area(c)).collect();
            areas.sort_by(|x, y| y.partial_cmp(x).unwrap());
            println!("{} {}", cs.len(), areas.iter().take(5).map(|v| v.to_string()).collect::<Vec<_>>().join(" "));
        }
        "magic" => {
            let rgba = rgba_from(ch, &data, w, h);
            let t = std::time::Instant::now();
            let out = magic_color(&rgba, w, h);
            eprintln!("magic_color: {:?}", t.elapsed());
            write_ppm_from_rgba(&a[3], &out, w, h)
        }
        "paper" | "paperbw" => {
            let o = clean_paper(&rgba_from(ch, &data, w, h), w, h, a[1] == "paperbw");
            write_ppm_from_rgba(&a[3], &o, w, h)
        }
        "kind" => println!("{:?}", scan_kind(&rgba_from(ch, &data, w, h), w, h)),
        _ => panic!("unknown op"),
    }
}
