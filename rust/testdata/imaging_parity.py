#!/usr/bin/env python3
"""Compares the Rust imaging module with OpenCV on synthetic scans.
Needs: pip install opencv-python-headless numpy; and `cargo build --release --example imaging_tool` in rust/.
Run from rust/:  python3 testdata/imaging_parity.py"""
import subprocess, sys, os, numpy as np, cv2

def conv(x, alpha, beta):
    return np.clip(np.round(x.astype(np.float64) * alpha + beta), 0, 255).astype(np.uint8)

TOOL = "target/release/examples/imaging_tool"
TMP = "/tmp/par"; os.makedirs(TMP, exist_ok=True)

def run(op, img, *args):
    ext = "ppm" if img.ndim == 3 else "pgm"
    src = f"{TMP}/in.{ext}"; dst = f"{TMP}/out.{ext}"
    cv2.imwrite(src, img)  # OpenCV writes BGR arrays as RGB files, which is what the Rust tool reads
    r = subprocess.run([TOOL, op, src, dst, *map(str, args)], capture_output=True, text=True, check=True)
    if r.stdout.strip(): return r.stdout.strip()
    out = cv2.imread(dst, cv2.IMREAD_UNCHANGED)
    return out

def scene(seed, w=640, h=480, angle=8, shadow=True, paper=(235, 232, 225), table=(60, 70, 85)):
    rng = np.random.default_rng(seed)
    img = np.zeros((h, w, 3), np.uint8); img[:] = table[::-1]
    c = np.array([w / 2, h / 2]); a = np.deg2rad(angle)
    hw, hh = w * 0.34, h * 0.40
    pts = np.array([[-hw, -hh], [hw, -hh], [hw, hh], [-hw, hh]])
    R = np.array([[np.cos(a), -np.sin(a)], [np.sin(a), np.cos(a)]])
    quad = (pts @ R.T + c + rng.normal(0, 3, (4, 2))).astype(np.int32)
    cv2.fillConvexPoly(img, quad, paper[::-1])
    for i in range(40):   # fake text lines
        y = int(c[1] - hh * 0.8 + i * hh * 1.6 / 40); x0 = int(c[0] - hw * 0.7); x1 = int(c[0] + hw * 0.7 - rng.integers(0, 120))
        cv2.line(img, (x0, y), (x1, y), (40, 40, 40), 2)
    if shadow:
        g = np.linspace(1.0, 0.55, w)[None, :, None]; img = (img * g).astype(np.uint8)
    img = np.clip(img.astype(np.int16) + rng.normal(0, 4, img.shape), 0, 255).astype(np.uint8)
    return img, quad

def cv_find_quad(gray):
    h, w = gray.shape; area = w * h; best = None; best_area = 0
    def max_cos(p):
        m = 0
        for i in range(4):
            a, b, c = p[i], p[(i + 1) % 4], p[(i + 2) % 4]
            v1, v2 = a - b, c - b
            m = max(m, abs(v1 @ v2 / (np.linalg.norm(v1) * np.linalg.norm(v2) + 1e-9)))
        return m
    def consider(e):
        nonlocal best, best_area
        cs, _ = cv2.findContours(e.copy(), cv2.RETR_LIST, cv2.CHAIN_APPROX_SIMPLE)
        for c in cs:
            a = cv2.contourArea(c)
            if a < area * 0.12 or a > area * 0.985: continue
            ap = cv2.approxPolyDP(c, 0.02 * cv2.arcLength(c, True), True)
            if len(ap) != 4: continue
            pts = ap.reshape(4, 2).astype(float)
            if not cv2.isContourConvex(ap) or max_cos(pts) > 0.42: continue
            if a > best_area: best, best_area = pts, a
    blur = cv2.GaussianBlur(gray, (5, 5), 0); k3 = np.ones((3, 3), np.uint8); k7 = np.ones((7, 7), np.uint8)
    for t in (25, 55, 90): consider(cv2.dilate(cv2.Canny(blur, t, t * 3), k3))
    for th in (140, 170, 200): consider(cv2.morphologyEx(cv2.threshold(blur, th, 255, cv2.THRESH_BINARY)[1], cv2.MORPH_CLOSE, k7))
    consider(cv2.morphologyEx(cv2.threshold(blur, 0, 255, cv2.THRESH_BINARY + cv2.THRESH_OTSU)[1], cv2.MORPH_CLOSE, k7))
    if best is None: return None
    return np.array([best[np.argmin(best.sum(1))], best[np.argmin(best[:, 1] - best[:, 0])], best[np.argmax(best.sum(1))], best[np.argmax(best[:, 1] - best[:, 0])]])

def stat(name, a, b, tol_mean, tol_frac=None):
    d = np.abs(a.astype(np.int16) - b.astype(np.int16))
    ok = d.mean() <= tol_mean and (tol_frac is None or (d > 0).mean() <= tol_frac)
    print(f"{'PASS' if ok else 'FAIL'} {name}: mean|diff|={d.mean():.4f} differing={(d > 0).mean() * 100:.3f}% max={d.max()}")
    return ok

fails = 0
def check(ok):
    global fails; fails += 0 if ok else 1

for seed in (1, 2, 3):
    img, quad = scene(seed, angle=[8, -15, 25][seed - 1])
    gray = cv2.cvtColor(img, cv2.COLOR_BGR2GRAY)
    blur = cv2.GaussianBlur(gray, (5, 5), 0)
    print(f"--- scene {seed}")
    check(stat("gauss5", run("gauss5", gray), blur, 0.01))
    for lo, hi in ((25, 75), (55, 165), (90, 270)):
        check(stat(f"canny {lo}/{hi}", run("canny", blur, lo, hi), cv2.Canny(blur, lo, hi), 255, 0.01))
    k = lambda n: cv2.getStructuringElement(cv2.MORPH_RECT, (n, n))
    check(stat("dilate9", run("dilate", gray, 9), cv2.dilate(gray, k(9)), 0))
    check(stat("erode7", run("erode", gray, 7), cv2.erode(gray, k(7)), 0))
    bw = cv2.threshold(blur, 140, 255, cv2.THRESH_BINARY)[1]
    check(stat("close7", run("close", bw, 7), cv2.morphologyEx(bw, cv2.MORPH_CLOSE, k(7)), 0))
    check(stat("threshold", run("thresh", blur, 170), cv2.threshold(blur, 170, 255, cv2.THRESH_BINARY)[1], 0))
    t = int(run("otsu", blur)); tc = cv2.threshold(blur, 0, 255, cv2.THRESH_BINARY + cv2.THRESH_OTSU)[0]
    print(f"{'PASS' if t == int(tc) else 'FAIL'} otsu: rust={t} opencv={int(tc)}"); check(t == int(tc))
    check(stat("median31", run("median", gray, 31), cv2.medianBlur(gray, 31), 0))
    check(stat("adaptive35/14", run("adaptive", gray, 35, 14), cv2.adaptiveThreshold(gray, 255, cv2.ADAPTIVE_THRESH_GAUSSIAN_C, cv2.THRESH_BINARY, 35, 14), 255, 0.02))
    check(stat("resize area 320", run("resize", gray, 320, 240), cv2.resize(gray, (320, 240), interpolation=cv2.INTER_AREA), 1.0))
    check(stat("resize area 211x157", run("resize", gray, 211, 157), cv2.resize(gray, (211, 157), interpolation=cv2.INTER_AREA), 1.0))
    # contours: count and areas of the biggest ones on the dilated Canny map
    e = cv2.dilate(cv2.Canny(blur, 55, 165), k(3))
    cs, _ = cv2.findContours(e.copy(), cv2.RETR_LIST, cv2.CHAIN_APPROX_SIMPLE)
    ca = sorted((cv2.contourArea(c) for c in cs), reverse=True)[:5]
    out = run("contours", e).split(); n = int(out[0]); ra = [float(v) for v in out[1:]]
    ok = abs(n - len(cs)) <= max(2, len(cs) * 0.05) and all(abs(x - y) <= max(2.0, 0.01 * y) for x, y in zip(ra, ca))
    print(f"{'PASS' if ok else 'FAIL'} contours: rust n={n} areas={ra} | opencv n={len(cs)} areas={ca}"); check(ok)
    # quad: corners within a few pixels of the drawn page
    q = run("quad", gray).split()
    if q[0] == "none": print("FAIL quad: not found"); check(False)
    else:
        got = np.array(q, float).reshape(4, 2)
        s = quad.astype(float); order = np.array([s[np.argmin(s.sum(1))], s[np.argmin(s[:, 1] - s[:, 0])], s[np.argmax(s.sum(1))], s[np.argmax(s[:, 1] - s[:, 0])]])
        ref = cv_find_quad(gray)
        err = np.abs(got - ref).max() if ref is not None else 999
        print(f"{'PASS' if err <= 1.5 else 'FAIL'} quad vs OpenCV pipeline: max corner diff {err:.1f}px (vs drawn page: {np.abs(got - order).max():.1f}px)"); check(err <= 1.5)
    # filters
    rgb = img[:, :, ::-1].copy()
    bgr = img
    def ref_paper(bw):
        if bw: return cv2.adaptiveThreshold(gray, 255, cv2.ADAPTIVE_THRESH_GAUSSIAN_C, cv2.THRESH_BINARY, 35, 14)
        bg = cv2.medianBlur(cv2.dilate(gray, k(9)), 31); d = cv2.divide(gray, bg, scale=255)
        return conv(d, 255 / 165, -70 * 255 / 165)
    for bw in (False, True):
        o = run("paperbw" if bw else "paper", img)[:, :, 0]  # gray result, all channels equal
        check(stat(f"clean paper bw={bw}", o, ref_paper(bw), 255 if bw else 1.0, 0.02 if bw else None))
    chans = []
    for c in cv2.split(bgr):
        bg = cv2.medianBlur(cv2.dilate(c, k(9)), 31); chans.append(cv2.divide(c, bg, scale=255))
    ref = conv(cv2.merge(chans), 1.12, -8)
    check(stat("magic colour", run("magic", img), ref, 1.0))

print("\nALL PASS" if fails == 0 else f"\n{fails} FAILED"); sys.exit(1 if fails else 0)
