#!/usr/bin/env python3
"""Makes the PDF test files for Voffice's robustness tests: one small file per way a PDF can go wrong.

Every file is written by this script (no third-party content), so the files have the same licence as the repository.
Run: python3 make_pdfs.py OUTDIR
"""
import sys, os, zlib

OUT = sys.argv[1]
os.makedirs(OUT, exist_ok=True)
FILES = {}

def stream(dict_body, data, compress=False):
    if compress:
        data = zlib.compress(data)
        dict_body += b" /Filter /FlateDecode"
    return b"<< " + dict_body + b" /Length %d >>\nstream\n" % len(data) + data + b"\nendstream"

def build(objs, root=1, extra_trailer=b"", header=b"%PDF-1.7\n%\xe2\xe3\xcf\xd3\n", size=None, xref=True):
    """objs: dict num -> body bytes. Returns a file with a correct classic xref table."""
    out = bytearray(header)
    offs = {}
    for n in sorted(objs):
        offs[n] = len(out)
        out += b"%d 0 obj\n" % n + objs[n] + b"\nendobj\n"
    top = max(objs) if objs else 0
    if not xref:
        out += b"trailer\n<< /Size %d /Root %d 0 R %s>>\n%%%%EOF\n" % (top + 1, root, extra_trailer)
        return bytes(out)
    x = len(out)
    out += b"xref\n0 %d\n0000000000 65535 f \n" % (top + 1)
    for n in range(1, top + 1):
        out += (b"%010d 00000 n \n" % offs[n]) if n in offs else b"0000000000 65535 f \n"
    out += b"trailer\n<< /Size %d /Root %d 0 R %s>>\nstartxref\n%d\n%%%%EOF\n" % (size or top + 1, root, extra_trailer, x)
    return bytes(out)

TEXT = b"BT /F1 24 Tf 72 700 Td (Hello Voffice) Tj ET"
FONT = b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>"

def basic(content=TEXT, page_extra=b"", cat_extra=b"", more=None, mediabox=b"[0 0 612 792]", font=FONT):
    objs = {
        1: b"<< /Type /Catalog /Pages 2 0 R " + cat_extra + b">>",
        2: b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        3: b"<< /Type /Page /Parent 2 0 R /MediaBox " + mediabox + b" /Resources << /Font << /F1 5 0 R >> >> /Contents 4 0 R " + page_extra + b">>",
        4: stream(b"", content),
        5: font,
    }
    if more:
        objs.update(more)
    return objs

def add(name, data, why):
    FILES[name] = why
    with open(os.path.join(OUT, name), "wb") as f:
        f.write(data)

# ---------- 1. File structure ----------
good = build(basic())
add("good_minimal.pdf", good, "A small correct file (the reference).")
add("empty.pdf", b"", "A file with no bytes.")
add("header_only.pdf", b"%PDF-1.7\n", "Only the header line.")
add("random_bytes.pdf", bytes((i * 7919 + 13) % 256 for i in range(4096)), "Random bytes with a .pdf name.")
add("not_pdf_html.pdf", b"<html><body>404 Not Found</body></html>", "A web page saved with a .pdf name.")
add("junk_before_header.pdf", b"\x00JUNK" * 200 + good, "1000 bytes of junk before %PDF.")
add("junk_after_eof.pdf", good + b"\x00\xff garbage" * 500, "Junk after %%EOF.")
add("truncated_half.pdf", good[: len(good) // 2], "Cut in the middle (download stopped).")
add("truncated_no_xref.pdf", good[: good.index(b"xref")], "Cut just before the xref table.")
add("no_eof_marker.pdf", good.replace(b"%%EOF", b""), "No %%EOF.")
add("xref_offsets_wrong.pdf", good.replace(b"0000000015 00000 n", b"0000000099 00000 n").replace(b" 00000 n \n", b" 00000 n \n"), "")
# shift all offsets by +7
def shift_offsets(data, d):
    head, sep, tail = data.partition(b"xref\n")
    lines = tail.split(b"\n")
    for i, l in enumerate(lines):
        if l.endswith(b" 00000 n "):
            lines[i] = b"%010d 00000 n " % (int(l[:10]) + d)
    return head + sep + b"\n".join(lines)
add("xref_offsets_wrong.pdf", shift_offsets(good, 7), "Every xref offset is 7 bytes off.")
add("xref_missing.pdf", build(basic(), xref=False), "No xref table and no startxref.")
add("startxref_bad.pdf", good.replace(b"startxref\n%d" % good.index(b"xref\n"), b"startxref\n999999"), "startxref points past the end.")
add("startxref_zero.pdf", good.replace(b"startxref\n%d" % good.index(b"xref\n"), b"startxref\n0"), "startxref is 0.")
add("trailer_no_root.pdf", good.replace(b"/Root 1 0 R ", b""), "The trailer has no /Root.")
add("root_not_catalog.pdf", build(basic(), root=4), "/Root points at a stream.")
add("root_missing_object.pdf", build(basic(), root=77), "/Root points at an object that does not exist.")
add("xref_size_huge.pdf", build(basic(), size=2**31 - 1), "/Size is 2^31-1.")
o = basic(); o[1] = b"<< /Type /Catalog /Pages 2 0 R >>"
d = build(o).replace(b"1 0 obj", b"1 0 obj", 1)
add("duplicate_objects.pdf", build(basic(), extra_trailer=b"") .replace(b"5 0 obj\n", b"5 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /Courier >>\nendobj\n5 0 obj\n", 1), "Object 5 is written twice.")
add("object_number_huge.pdf", build(basic()).replace(b"5 0 obj", b"999999999 0 obj").replace(b"/F1 5 0 R", b"/F1 999999999 0 R"), "An object number near 10^9 (the xref is then wrong).")
add("version_2_0.pdf", build(basic(), header=b"%PDF-2.0\n%\xe2\xe3\xcf\xd3\n"), "PDF 2.0 header.")
add("version_9_9.pdf", build(basic(), header=b"%PDF-9.9\n"), "Unknown version 9.9.")

# stream /Length faults
def len_variant(lenval):
    o = basic(); o[4] = b"<< /Length " + lenval + b" >>\nstream\n" + TEXT + b"\nendstream"
    return build(o)
add("length_too_big.pdf", len_variant(b"99999"), "Stream /Length larger than the file.")
add("length_too_small.pdf", len_variant(b"3"), "Stream /Length too small.")
add("length_negative.pdf", len_variant(b"-5"), "Stream /Length is negative.")
add("length_missing_ref.pdf", len_variant(b"50 0 R"), "/Length points at a missing object.")
add("length_self_ref.pdf", len_variant(b"4 0 R"), "/Length points at the stream itself.")
o = basic(); o[4] = b"<< /Length 44 >>\nstream\n" + TEXT
add("endstream_missing.pdf", build(o), "No endstream and no endobj.")

# incremental updates
def incremental(base, prev_value=None, extra_objs=None):
    start = base.rindex(b"startxref\n") + 10
    prev = int(base[start:base.index(b"\n", start)]) if prev_value is None else prev_value
    out = bytearray(base)
    offs = {}
    objs = extra_objs or {4: stream(b"", b"BT /F1 24 Tf 72 600 Td (Second revision) Tj ET")}
    for n in sorted(objs):
        offs[n] = len(out); out += b"%d 0 obj\n" % n + objs[n] + b"\nendobj\n"
    x = len(out)
    out += b"xref\n"
    for n in sorted(objs):
        out += b"%d 1\n%010d 00000 n \n" % (n, offs[n])
    out += b"trailer\n<< /Size 6 /Root 1 0 R /Prev %d >>\nstartxref\n%d\n%%%%EOF\n" % (prev, x)
    return bytes(out)
inc = incremental(good)
add("incremental_good.pdf", inc, "Two revisions; the second one changes the page text.")
add("incremental_prev_loop.pdf", incremental(good, prev_value=len(good)), "/Prev points at its own xref (a loop).")
add("incremental_prev_beyond.pdf", incremental(good, prev_value=10**9), "/Prev points past the end.")
add("incremental_three.pdf", incremental(inc, extra_objs={6: b"<< /Producer (rev3) >>"}), "Three revisions.")

# xref stream + object stream (PDF 1.5)
def xref_stream_file(objstm_n=None, w=b"[1 4 2]", index=None, size=None, break_first=False):
    o = basic()
    # put objects 3 (page) and 5 (font) in an object stream 6
    inner = [(3, o.pop(3)), (5, o.pop(5))]
    hdr = b""; body = b""
    for n, b_ in inner:
        hdr += b"%d %d " % (n, len(body)); body += b_ + b"\n"
    first = len(hdr) if not break_first else 10**6
    o[6] = stream(b"/Type /ObjStm /N %d /First %d" % (objstm_n if objstm_n is not None else len(inner), first), hdr + body, compress=True)
    out = bytearray(b"%PDF-1.7\n%\xe2\xe3\xcf\xd3\n"); offs = {}
    for n in sorted(o):
        offs[n] = len(out); out += b"%d 0 obj\n" % n + o[n] + b"\nendobj\n"
    xn = 7; xoff = len(out)
    rows = b""
    import struct
    for n in range(0, 8):
        if n == 0: rows += b"\x00" + struct.pack(">I", 0) + b"\xff\xff"
        elif n in offs: rows += b"\x01" + struct.pack(">I", offs[n]) + b"\x00\x00"
        elif n in (3, 5): rows += b"\x02" + struct.pack(">I", 6) + struct.pack(">H", 0 if n == 3 else 1)
        elif n == xn: rows += b"\x01" + struct.pack(">I", xoff) + b"\x00\x00"
        else: rows += b"\x00" + struct.pack(">I", 0) + b"\x00\x00"
    d = b"/Type /XRef /Size %d /W %s /Root 1 0 R" % (size or 8, w)
    if index: d += b" /Index " + index
    out += b"%d 0 obj\n" % xn + stream(d, rows, compress=True) + b"\nendobj\nstartxref\n%d\n%%%%EOF\n" % xoff
    return bytes(out)
add("xref_stream_good.pdf", xref_stream_file(), "Cross-reference stream and object stream (PDF 1.5).")
add("xref_stream_bad_w.pdf", xref_stream_file(w=b"[1 0 99]"), "Cross-reference stream with /W [1 0 99].")
add("xref_stream_w_negative.pdf", xref_stream_file(w=b"[1 -4 2]"), "Cross-reference stream with a negative /W.")
add("xref_stream_index_huge.pdf", xref_stream_file(index=b"[0 2000000000]"), "Cross-reference stream /Index asks for 2 billion entries.")
add("objstm_n_huge.pdf", xref_stream_file(objstm_n=2**31 - 1), "Object stream /N is 2^31-1.")
add("objstm_first_beyond.pdf", xref_stream_file(break_first=True), "Object stream /First is past its end.")

# ---------- 2. Page tree ----------
def pages_variant(pages_body, page_body=None):
    o = basic()
    o[2] = pages_body
    if page_body: o[3] = page_body
    return build(o)
add("pages_kids_cycle.pdf", pages_variant(b"<< /Type /Pages /Kids [3 0 R 2 0 R] /Count 2 >>"), "The page tree lists itself as a kid (a loop).")
add("page_parent_self.pdf", pages_variant(b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>", b"<< /Type /Page /Parent 3 0 R /Resources << /Font << /F1 5 0 R >> >> /Contents 4 0 R >>"), "A page is its own parent, no MediaBox.")
add("pages_kids_bad_items.pdf", pages_variant(b"<< /Type /Pages /Kids [null 42 0 R (text) 3 0 R 4 0 R] /Count 5 >>"), "Kids holds null, a missing object, a string and a stream.")
add("pages_count_huge.pdf", pages_variant(b"<< /Type /Pages /Kids [3 0 R] /Count 2000000000 >>"), "/Count says 2 billion pages.")
add("pages_count_negative.pdf", pages_variant(b"<< /Type /Pages /Kids [3 0 R] /Count -3 >>"), "/Count is negative.")
add("pages_empty.pdf", pages_variant(b"<< /Type /Pages /Kids [] /Count 0 >>"), "No pages at all.")
add("pages_kids_not_array.pdf", pages_variant(b"<< /Type /Pages /Kids 3 0 R /Count 1 >>"), "/Kids is a reference, not an array.")
add("page_type_missing.pdf", pages_variant(b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>", b"<< /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 5 0 R >> >> /Contents 4 0 R >>"), "The page has no /Type.")
# deep page tree
def deep_tree(depth):
    o = {1: b"<< /Type /Catalog /Pages 2 0 R >>", 4: stream(b"", TEXT), 5: FONT}
    n = 10
    prev = 2
    ids = [2] + list(range(n, n + depth))
    for i, nid in enumerate(ids):
        kid = ids[i + 1] if i + 1 < len(ids) else 3
        par = b" /Parent %d 0 R" % ids[i - 1] if i else b""
        o[nid] = b"<< /Type /Pages /Kids [%d 0 R] /Count 1%s >>" % (kid, par)
    o[3] = b"<< /Type /Page /Parent %d 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 5 0 R >> >> /Contents 4 0 R >>" % ids[-1]
    return build(o)
add("pages_deep_100.pdf", deep_tree(100), "Page tree 100 levels deep.")
add("pages_deep_20000.pdf", deep_tree(20000), "Page tree 20,000 levels deep (stack).")
# many pages
def many_pages(n, shared_content=True):
    o = {1: b"<< /Type /Catalog /Pages 2 0 R >>", 4: stream(b"", TEXT), 5: FONT}
    kids = []
    for i in range(n):
        oid = 10 + i; kids.append(b"%d 0 R" % oid)
        o[oid] = b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 5 0 R >> >> /Contents 4 0 R >>"
    o[2] = b"<< /Type /Pages /Kids [" + b" ".join(kids) + b"] /Count %d >>" % n
    return build(o)
add("pages_5000.pdf", many_pages(5000), "5,000 pages.")

# boxes and rotation
for nm, mb, why in [
    ("box_missing.pdf", None, "No MediaBox anywhere."),
    ("box_inverted.pdf", b"[612 792 0 0]", "MediaBox corners in reverse order."),
    ("box_zero.pdf", b"[0 0 0 0]", "MediaBox of size zero."),
    ("box_huge.pdf", b"[0 0 14400 14400]", "The largest page PDF allows (200 inches)."),
    ("box_giant.pdf", b"[0 0 3000000 3000000]", "A page 3 million points wide."),
    ("box_tiny.pdf", b"[0 0 1 1]", "A page 1 point wide."),
    ("box_thin.pdf", b"[0 0 612 0.5]", "A page 0.5 point high."),
    ("box_negative_origin.pdf", b"[-300 -400 312 392]", "MediaBox with a negative origin."),
    ("box_short.pdf", b"[0 0 612]", "MediaBox with three numbers."),
    ("box_not_numbers.pdf", b"[/a (b) null true]", "MediaBox holds no numbers."),
    ("box_overflow.pdf", b"[0 0 1e400 99999999999999999999999]", "MediaBox numbers that overflow."),
    ("box_reals.pdf", b"[0.5 0.25 595.276 841.89]", "MediaBox with real numbers (A4)."),
]:
    o = basic(mediabox=mb or b"[0 0 612 792]")
    if mb is None: o[3] = o[3].replace(b"/MediaBox [0 0 612 792] ", b"")
    add(nm, build(o), why)
add("box_inherited.pdf", build({**basic(), 2: b"<< /Type /Pages /Kids [3 0 R] /Count 1 /MediaBox [0 0 300 300] /Rotate 90 >>", 3: b"<< /Type /Page /Parent 2 0 R /Resources << /Font << /F1 5 0 R >> >> /Contents 4 0 R >>"}), "MediaBox and Rotate come from the parent.")
add("cropbox_outside.pdf", build(basic(page_extra=b"/CropBox [1000 1000 1200 1200]")), "CropBox outside the MediaBox.")
add("cropbox_larger.pdf", build(basic(page_extra=b"/CropBox [-100 -100 800 900]")), "CropBox larger than the MediaBox.")
add("cropbox_small.pdf", build(basic(page_extra=b"/CropBox [50 600 400 750] /BleedBox [0 0 1 1] /TrimBox [10 10 20 20] /ArtBox [5 5 5 5]")), "Small CropBox and odd Bleed, Trim and Art boxes.")
for r in [b"90", b"180", b"270", b"-90", b"45", b"450", b"90.0", b"(x)", b"3000000000"]:
    add("rotate_%s.pdf" % r.decode().replace("(", "").replace(")", "").replace(".", "_").replace("-", "neg"), build(basic(page_extra=b"/Rotate " + r)), "/Rotate %s." % r.decode())
add("userunit_10.pdf", build(basic(page_extra=b"/UserUnit 10")), "/UserUnit 10 (the page is 10 times larger).")

# ---------- 3. Deep nesting and loops ----------
add("nested_array_deep.pdf", build(basic(more={6: b"[" * 50000 + b"]" * 50000}, cat_extra=b"/X 6 0 R ")), "An array nested 50,000 deep.")
add("nested_dict_deep.pdf", build(basic(more={6: b"<< /A " * 50000 + b"1" + b" >>" * 50000}, cat_extra=b"/X 6 0 R ")), "A dictionary nested 50,000 deep.")
add("nested_array_in_page.pdf", build(basic(page_extra=b"/X " + b"[" * 50000 + b"]" * 50000)), "A deeply nested array inside the page.")
add("nested_dict_in_page.pdf", build(basic(page_extra=b"/X " + b"<< /A " * 200 + b"1" + b" >>" * 200)), "A dictionary nested 200 deep inside the page (lopdf cannot read the page).")
add("form_xfa_hybrid.pdf", build({**basic(cat_extra=b"/AcroForm << /Fields [10 0 R] /XFA 6 0 R >> /NeedsRendering false ", more={6: stream(b"", b"<xdp:xdp xmlns:xdp=\"http://ns.adobe.com/xdp/\"><template/></xdp:xdp>"), 10: b"<< /FT /Tx /T (name) /V (old) /Rect [72 600 300 620] /Subtype /Widget /P 3 0 R /DA (/Helv 12 Tf 0 g) >>"}), 3: b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 5 0 R >> >> /Contents 4 0 R /Annots [10 0 R] >>"}), "A form with both an XFA part and a normal field.")
add("content_nested_array.pdf", build(basic(content=b"BT /F1 12 Tf 72 700 Td " + b"[" * 100000 + b"(x)" + b"]" * 100000 + b" TJ ET")), "Content with an array nested 100,000 deep.")
add("content_q_unbalanced.pdf", build(basic(content=b"q " * 200000 + TEXT)), "200,000 q operators with no Q.")
add("content_q_too_many_Q.pdf", build(basic(content=b"Q " * 1000 + TEXT)), "1,000 Q operators with no q.")
xo = b"<< /Type /XObject /Subtype /Form /BBox [0 0 612 792] /Resources << /XObject << /X 6 0 R >> /Font << /F1 5 0 R >> >> /Length %d >>\nstream\n%s\nendstream"
body = b"/X Do " + TEXT
add("xobject_self.pdf", build({**basic(content=b"/X Do", more={6: xo % (len(body), body)}), 3: b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 5 0 R >> /XObject << /X 6 0 R >> >> /Contents 4 0 R >>"}), "A form XObject that draws itself (a loop).")
add("resources_self.pdf", build({**basic(), 3: b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources 3 0 R /Font << /F1 5 0 R >> /Contents 4 0 R >>"}), "The page is its own /Resources.")
add("contents_missing.pdf", build({**basic(), 3: b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 44 0 R >>"}), "/Contents points at a missing object.")
add("contents_not_stream.pdf", build({**basic(), 4: b"<< /Foo 1 >>"}), "/Contents is a dictionary, not a stream.")
add("contents_array.pdf", build({**basic(more={6: stream(b"", b"BT /F1 24 Tf 72 650 Td (Part two) Tj ET")}), 3: b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 5 0 R >> >> /Contents [4 0 R null 6 0 R 4 0 R] >>"}), "/Contents is an array with a null.")
add("content_garbage.pdf", build(basic(content=bytes(range(256)) * 20 + b" (unclosed string BT ET Tj q Q cm 1 2 3 Td")), "Content of random bytes and unknown operators.")
add("content_huge_numbers.pdf", build(basic(content=b"1e38 0 0 1e38 0 0 cm BT /F1 1e30 Tf 0 0 0 0 0 0 Tm 99999999999999999999 -1e400 Td 0 Tz (x) Tj [(a) -9e30 (b)] TJ ET 0 0 0 0 0 0 cm (y) Tj")), "Content with huge, zero and overflowing numbers.")
big = (TEXT + b"\n") * 400000
add("content_16mb.pdf", build(basic(content=big)), "A content stream of 16 MB.")

# ---------- 4. Filters ----------
def filt(name, data, extra=b""):
    o = basic(); o[4] = b"<< /Filter " + name + extra + b" /Length %d >>\nstream\n" % len(data) + data + b"\nendstream"
    return build(o)
add("filter_flate_bad.pdf", filt(b"/FlateDecode", b"\x78\x9c" + b"\x00\xff" * 50), "FlateDecode data that is damaged.")
add("filter_flate_truncated.pdf", filt(b"/FlateDecode", zlib.compress(TEXT * 50)[:40]), "FlateDecode data cut short.")
add("filter_unknown.pdf", filt(b"/NoSuchDecode", TEXT), "An unknown filter name.")
add("filter_chain.pdf", filt(b"[/ASCIIHexDecode /FlateDecode]", zlib.compress(TEXT).hex().encode() + b">"), "Two filters in a chain.")
add("filter_ascii85.pdf", filt(b"/ASCII85Decode", __import__("base64").a85encode(TEXT) + b"~>"), "ASCII85 content.")
add("filter_lzw.pdf", filt(b"/LZWDecode", b"\x80\x0b\x60\x50\x22\x0c\x0c\x85\x01"), "LZW content.")
add("filter_runlength.pdf", filt(b"/RunLengthDecode", bytes([len(TEXT) - 1]) + TEXT + b"\x80"), "RunLength content.")
add("filter_predictor_bad.pdf", filt(b"/FlateDecode", zlib.compress(TEXT), b" /DecodeParms << /Predictor 12 /Columns 0 /Colors 99999 /BitsPerComponent 99 >>"), "A predictor with impossible parameters.")
bomb = zlib.compress(b"\x20" * (512 * 1024 * 1024), 9)
add("filter_bomb_512mb.pdf", filt(b"/FlateDecode", bomb), "A content stream that inflates to 512 MB (a zip bomb).")
add("filter_too_many.pdf", filt(b"[" + b"/ASCIIHexDecode " * 5000 + b"]", TEXT.hex().encode()), "5,000 filters on one stream.")

# ---------- 5. Fonts and text ----------
t3 = {6: b"<< /Type /Font /Subtype /Type3 /FontBBox [0 0 10 10] /FontMatrix [0.1 0 0 0.1 0 0] /CharProcs << /a 7 0 R >> /Encoding << /Type /Encoding /Differences [97 /a] >> /FirstChar 97 /LastChar 97 /Widths [10] >>",
      7: stream(b"", b"10 0 0 0 10 10 d1 0 0 10 10 re f")}
add("font_type3.pdf", build({**basic(content=b"BT /F2 24 Tf 72 700 Td (aaa) Tj ET", more=t3), 3: b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 5 0 R /F2 6 0 R >> >> /Contents 4 0 R >>"}), "A Type 3 font.")
t3loop = {6: b"<< /Type /Font /Subtype /Type3 /FontBBox [0 0 10 10] /FontMatrix [0.1 0 0 0.1 0 0] /CharProcs << /a 7 0 R >> /Resources << /Font << /F2 6 0 R >> >> /Encoding << /Type /Encoding /Differences [97 /a] >> /FirstChar 97 /LastChar 97 /Widths [10] >>",
      7: stream(b"", b"10 0 0 0 10 10 d1 BT /F2 1 Tf (a) Tj ET")}
add("font_type3_loop.pdf", build({**basic(content=b"BT /F2 24 Tf 72 700 Td (a) Tj ET", more=t3loop), 3: b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 5 0 R /F2 6 0 R >> >> /Contents 4 0 R >>"}), "A Type 3 glyph that draws itself.")
add("font_missing.pdf", build(basic(font=b"<< /Type /Font /Subtype /TrueType /BaseFont /NoSuchFont-Bold /FirstChar 32 /LastChar 32 /Widths [250] /FontDescriptor 9 0 R >>")), "A font that is not embedded and does not exist; the descriptor is missing.")
add("font_ref_missing.pdf", build({**basic(), 3: b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 55 0 R >> >> /Contents 4 0 R >>"}), "The font points at a missing object.")
add("font_not_in_resources.pdf", build(basic(content=b"BT /F9 24 Tf 72 700 Td (No font) Tj ET")), "Text in a font that the page does not list.")
add("text_no_font.pdf", build(basic(content=b"BT 72 700 Td (No Tf at all) Tj ET")), "Text with no Tf.")
def tounicode(cmap):
    return stream(b"", cmap)
cid = lambda tu: {5: b"<< /Type /Font /Subtype /Type0 /BaseFont /NotoSansCJK /Encoding /Identity-H /DescendantFonts [6 0 R]" + (b" /ToUnicode 7 0 R" if tu else b"") + b" >>",
                   6: b"<< /Type /Font /Subtype /CIDFontType2 /BaseFont /NotoSansCJK /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> /DW 1000 >>",
                   7: tounicode(tu or b"")}
CJK_CMAP = b"/CIDInit /ProcSet findresource begin 12 dict begin begincmap /CMapName /X def 1 begincodespacerange <0000> <FFFF> endcodespacerange 3 beginbfchar <0001> <4E2D> <0002> <6587> <0003> <0041> endbfchar endcmap end end"
add("font_cid_cjk.pdf", build(basic(content=b"BT /F1 24 Tf 72 700 Td <000100020003> Tj ET", more=cid(CJK_CMAP))), "A CID font with Chinese text and a ToUnicode map.")
add("font_cid_no_tounicode.pdf", build(basic(content=b"BT /F1 24 Tf 72 700 Td <000100020003> Tj ET", more=cid(None))), "A CID font with no ToUnicode map.")
add("font_cid_descendant_missing.pdf", build(basic(content=b"BT /F1 24 Tf 72 700 Td <00010002> Tj ET", more={5: b"<< /Type /Font /Subtype /Type0 /BaseFont /X /Encoding /Identity-H /DescendantFonts [77 0 R] >>"})), "A CID font whose descendant font is missing.")
add("tounicode_huge_range.pdf", build(basic(content=b"BT /F1 24 Tf 72 700 Td <0001> Tj ET", more=cid(b"begincmap 1 begincodespacerange <00000000> <FFFFFFFF> endcodespacerange 2 beginbfrange <00000000> <FFFFFFFF> <0041> <0000> <FFFF> [" + b"<0041> " * 70000 + b"] endbfrange endcmap"))), "A ToUnicode map with a 4-billion-code range.")
add("tounicode_garbage.pdf", build(basic(content=b"BT /F1 24 Tf 72 700 Td <0001> Tj ET", more=cid(bytes(range(256)) * 10 + b"beginbfchar <01> endbfchar beginbfrange <FF> <00> endbfrange"))), "A ToUnicode map of random bytes.")
RTL = b"begincmap 1 begincodespacerange <0000> <FFFF> endcodespacerange 4 beginbfchar <0001> <0645> <0002> <0631> <0003> <062D> <0004> <0628> endbfchar endcmap"
add("text_rtl_arabic.pdf", build(basic(content=b"BT /F1 24 Tf 300 700 Td <0004000300020001> Tj ET", more=cid(RTL))), "Arabic text (right to left).")
LIG = b"begincmap 1 begincodespacerange <0000> <FFFF> endcodespacerange 1 beginbfchar <0001> <00660069> endbfchar endcmap"
add("text_ligature.pdf", build(basic(content=b"BT /F1 24 Tf 72 700 Td <0001> Tj ET", more=cid(LIG))), "A ligature glyph that maps to two letters (fi).")
add("text_utf16_surrogates.pdf", build(basic(content=b"BT /F1 24 Tf 72 700 Td <0001> Tj ET", more=cid(b"begincmap 1 beginbfchar <0001> <D83DDE00> <0002> <D800> endbfchar endcmap"))), "ToUnicode with an emoji (surrogate pair) and a lone surrogate.")
add("text_differences.pdf", build(basic(content=b"BT /F1 24 Tf 72 700 Td (\x01\x02\x03\x04) Tj ET", font=b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding << /Differences [1 /uni20AC /afii10017 /g123 /.notdef] >> >>")), "An encoding with glyph names uni20AC, afii10017, g123 and .notdef.")
add("text_huge_array.pdf", build(basic(content=b"BT /F1 1 Tf 0 0 Td [" + b"(x) -10 " * 500000 + b"] TJ ET")), "One TJ with 1 million items.")
add("text_one_char_per_op.pdf", build(basic(content=b"BT /F1 2 Tf " + b"".join(b"%d %d Td (%c) Tj " % (i % 300, -(i // 300) % 790, 65 + i % 26) for i in range(100000)) + b"ET")), "100,000 text operators of one letter.")
add("text_rotated.pdf", build(basic(content=b"BT /F1 24 Tf 0 1 -1 0 300 300 Tm (Rotated text) Tj 1 0 0 -1 300 500 Tm (Mirror) Tj ET")), "Text turned 90 degrees and mirrored.")
add("text_render_invisible.pdf", build(basic(content=b"BT /F1 24 Tf 3 Tr 72 700 Td (Invisible OCR layer) Tj ET")), "Invisible text (render mode 3), as in OCR layers.")
add("text_unicode_escapes.pdf", build(basic(content=b"BT /F1 24 Tf 72 700 Td (\\101\\102\\0\\777 \\\n line\\) \\( \\x) Tj ET")), "Text strings with octal escapes, a NUL and a line break.")

# ---------- 6. Images ----------
def img(dict_body, data):
    return basic(content=b"q 200 0 0 200 100 400 cm /Im1 Do Q", more={6: b"<< /Type /XObject /Subtype /Image " + dict_body + b" /Length %d >>\nstream\n" % len(data) + data + b"\nendstream"}) | {3: b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /XObject << /Im1 6 0 R >> >> /Contents 4 0 R >>"}
add("image_rgb_good.pdf", build(img(b"/Width 2 /Height 2 /ColorSpace /DeviceRGB /BitsPerComponent 8", b"\xff\x00\x00\x00\xff\x00\x00\x00\xff\xff\xff\xff")), "A 2x2 RGB picture.")
add("image_huge_dims.pdf", build(img(b"/Width 200000 /Height 200000 /ColorSpace /DeviceRGB /BitsPerComponent 8", b"\x00" * 30)), "A picture that says it is 200,000 x 200,000 pixels.")
add("image_zero_dims.pdf", build(img(b"/Width 0 /Height 0 /ColorSpace /DeviceRGB /BitsPerComponent 8", b"")), "A picture of 0 x 0 pixels.")
add("image_negative_dims.pdf", build(img(b"/Width -5 /Height 3 /ColorSpace /DeviceGray /BitsPerComponent 8", b"\x00" * 15)), "A picture with a negative width.")
add("image_short_data.pdf", build(img(b"/Width 100 /Height 100 /ColorSpace /DeviceRGB /BitsPerComponent 8", b"\x80" * 50)), "Picture data much shorter than its size.")
add("image_bpc_odd.pdf", build(img(b"/Width 4 /Height 4 /ColorSpace /DeviceRGB /BitsPerComponent 7", b"\x80" * 50)), "BitsPerComponent 7.")
add("image_16bit.pdf", build(img(b"/Width 2 /Height 2 /ColorSpace /DeviceRGB /BitsPerComponent 16", b"\xff\xff\x00\x00" * 6)), "A 16-bit picture.")
add("image_indexed_short.pdf", build(img(b"/Width 2 /Height 2 /ColorSpace [/Indexed /DeviceRGB 255 <FF0000>] /BitsPerComponent 8", b"\x00\x05\xff\x10")), "An indexed picture whose palette is too short.")
add("image_cmyk.pdf", build(img(b"/Width 2 /Height 1 /ColorSpace /DeviceCMYK /BitsPerComponent 8", b"\xff\x00\x00\x00\x00\xff\x00\x00")), "A CMYK picture.")
add("image_lab.pdf", build(img(b"/Width 1 /Height 1 /ColorSpace [/Lab << /WhitePoint [0.95 1 1.09] >>] /BitsPerComponent 8", b"\x80\x80\x80")), "A Lab picture.")
add("image_separation.pdf", build(img(b"/Width 1 /Height 1 /ColorSpace [/Separation /Gold /DeviceCMYK 7 0 R] /BitsPerComponent 8", b"\x80") | {7: b"<< /FunctionType 2 /Domain [0 1] /C0 [0 0 0 0] /C1 [0 0.2 1 0] /N 1 >>"}), "A spot-colour (Separation) picture.")
add("image_colorspace_loop.pdf", build(img(b"/Width 1 /Height 1 /ColorSpace 7 0 R /BitsPerComponent 8", b"\x80") | {7: b"[/Indexed 7 0 R 0 <00>]"}), "A colour space that refers to itself.")
add("image_jpx_fake.pdf", build(img(b"/Width 10 /Height 10 /Filter /JPXDecode", b"\x00\x00\x00\x0cjP  \r\n\x87\n" + b"\x00" * 40)), "A JPEG 2000 picture that is damaged.")
add("image_jbig2_fake.pdf", build(img(b"/Width 10 /Height 10 /ColorSpace /DeviceGray /BitsPerComponent 1 /Filter /JBIG2Decode /DecodeParms << /JBIG2Globals 77 0 R >>", b"\x00" * 40)), "A JBIG2 picture whose globals are missing.")
add("image_dct_bad.pdf", build(img(b"/Width 10 /Height 10 /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /DCTDecode", b"\xff\xd8\xff\xe0garbage")), "A damaged JPEG.")
add("image_ccitt.pdf", build(img(b"/Width 8 /Height 8 /ColorSpace /DeviceGray /BitsPerComponent 1 /Filter /CCITTFaxDecode /DecodeParms << /K -1 /Columns 8 >>", b"\x00\x10\x01")), "A fax (CCITT) picture.")
add("image_smask_loop.pdf", build(img(b"/Width 1 /Height 1 /ColorSpace /DeviceGray /BitsPerComponent 8 /SMask 6 0 R", b"\x80")), "A picture that is its own soft mask.")
add("image_inline.pdf", build(basic(content=b"q 100 0 0 100 100 100 cm BI /W 2 /H 2 /CS /G /BPC 8 ID \x00\xff\xff\x00 EI Q BI /W 99999 /H 99999 /CS /RGB /BPC 8 ID \x00 EI")), "Inline pictures, one with a huge size.")

# ---------- 7. Annotations, links, outlines, names ----------
annot_page = lambda annots, more={}: {**basic(more=more), 3: b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 5 0 R >> >> /Contents 4 0 R /Annots " + annots + b" >>"}
subtypes = [b"Text", b"Link", b"FreeText", b"Line", b"Square", b"Circle", b"Polygon", b"PolyLine", b"Highlight", b"Underline", b"Squiggly", b"StrikeOut", b"Stamp", b"Caret", b"Ink", b"Popup", b"FileAttachment", b"Sound", b"Movie", b"Widget", b"Screen", b"PrinterMark", b"TrapNet", b"Watermark", b"3D", b"Redact", b"RichMedia", b"NoSuchType"]
more = {}
for i, st in enumerate(subtypes):
    more[10 + i] = b"<< /Type /Annot /Subtype /%s /Rect [%d 100 %d 150] /Contents (Note %d) /C [1 0 0] /QuadPoints [0 0 1 0 0 1 1 1] /InkList [[10 10 20 20]] /L [0 0 50 50] /Vertices [0 0 10 10 20 0] >>" % (st, 20 * i, 20 * i + 18, i)
add("annots_every_type.pdf", build(annot_page(b"[" + b" ".join(b"%d 0 R" % (10 + i) for i in range(len(subtypes))) + b"]", more)), "One annotation of every kind (and one unknown kind).")
add("annots_bad_items.pdf", build(annot_page(b"[null 99 0 R 5 0 R (str) 42 [1 2] << /Subtype /Text >>]")), "Annots holds null, a missing object, a font, a string, a number, an array and an annotation with no Rect.")
add("annots_bad_rects.pdf", build(annot_page(b"[<< /Subtype /Square /Rect [1 2 3] >> << /Subtype /Square /Rect [500 500 100 100] >> << /Subtype /Square /Rect [0 0 1e39 1e39] >> << /Subtype /Square /Rect [/a /b /c /d] >> << /Subtype /Ink /Rect [0 0 10 10] /InkList [[1e39 -1e39 1 2 3]] >> << /Subtype /Line /Rect [0 0 1 1] /L [1 2] >>]")), "Annotations with short, inverted, overflowing and non-number rectangles and points.")
add("annots_popup_loop.pdf", build(annot_page(b"[10 0 R 11 0 R]", {10: b"<< /Subtype /Text /Rect [0 0 20 20] /Popup 11 0 R /IRT 11 0 R /Contents (A) >>", 11: b"<< /Subtype /Popup /Rect [0 0 20 20] /Parent 10 0 R /IRT 10 0 R >>"})), "A note and its popup point at each other; replies form a loop.")
add("annots_ap_loop.pdf", build(annot_page(b"[10 0 R]", {10: b"<< /Subtype /Square /Rect [100 100 200 200] /AP << /N 11 0 R >> >>", 11: b"<< /Type /XObject /Subtype /Form /BBox [0 0 100 100] /Resources << /XObject << /X 11 0 R >> >> /Length 6 >>\nstream\n/X Do\nendstream"})), "An annotation appearance that draws itself.")
add("annots_many.pdf", build(annot_page(b"[" + b" ".join(b"<< /Subtype /Text /Rect [%d %d %d %d] /Contents (n%d) >>" % (i % 600, i % 790, i % 600 + 5, i % 790 + 5, i) for i in range(30000)) + b"]")), "30,000 annotations on one page.")
add("annots_not_array.pdf", build(annot_page(b"<< /Subtype /Text >>")), "/Annots is a dictionary, not an array.")
links = b"[" + b" ".join([
    b"<< /Subtype /Link /Rect [72 700 200 720] /A << /S /URI /URI (https://example.com/ok) >> >>",
    b"<< /Subtype /Link /Rect [72 680 200 700] /A << /S /URI /URI (javascript:alert(1)) >> >>",
    b"<< /Subtype /Link /Rect [72 660 200 680] /A << /S /URI /URI (file:///etc/passwd) >> >>",
    b"<< /Subtype /Link /Rect [72 640 200 660] /A << /S /URI /URI (intent://scan/#Intent;scheme=zxing;end) >> >>",
    b"<< /Subtype /Link /Rect [72 620 200 640] /A << /S /Launch /F (cmd.exe) >> >>",
    b"<< /Subtype /Link /Rect [72 600 200 620] /A << /S /JavaScript /JS (app.alert(1)) >> >>",
    b"<< /Subtype /Link /Rect [72 580 200 600] /A << /S /GoToR /F (other.pdf) /D [0 /Fit] >> >>",
    b"<< /Subtype /Link /Rect [72 560 200 580] /Dest (nowhere) >>",
    b"<< /Subtype /Link /Rect [72 540 200 560] /Dest [99 0 R /Fit] >>",
    b"<< /Subtype /Link /Rect [72 520 200 540] /A << /S /GoTo /D /Named1 >> >>",
    b"<< /Subtype /Link /Rect [72 500 200 520] /A << /S /URI /URI (HTTPS://EXAMPLE.COM/\\000hidden) >> >>",
    b"<< /Subtype /Link /Rect [72 480 200 500] /A << /S /URI /URI <FEFF00680074007400700073003A002F002F0065002E0063006F006D> >> >>",
    b"<< /Subtype /Link /Rect [72 460 200 480] /A << /S /URI /URI (https://example.com/next) /Next << /S /JavaScript /JS (x) >> >> >>",
]) + b"]"
add("links_mixed.pdf", build(annot_page(links)), "Links: web, javascript:, file:, intent:, Launch, JavaScript, another file, missing and named targets, a NUL, UTF-16 and a JavaScript next action.")
add("named_dests_loop.pdf", build(basic(cat_extra=b"/Names << /Dests 6 0 R >> /Dests << /A 7 0 R >> ", more={6: b"<< /Kids [6 0 R] >>", 7: b"<< /D 7 0 R >>"}) | {3: b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 5 0 R >> >> /Contents 4 0 R /Annots [<< /Subtype /Link /Rect [0 0 100 100] /Dest (Z) >> << /Subtype /Link /Rect [0 0 100 100] /Dest /A >>] >>"}), "The name tree of targets lists itself; a target points at itself.")
add("names_tree_deep.pdf", build(basic(cat_extra=b"/Names << /Dests 6 0 R >> ", more={6: b"<< /Kids [" + b"<< /Kids [" * 20000 + b"]>>" * 20000 + b"] >>"})), "A name tree 20,000 levels deep (inline).")
outl = {6: b"<< /Type /Outlines /First 7 0 R /Last 8 0 R /Count 999999999 >>",
        7: b"<< /Title <FEFF004F006E0065> /Parent 6 0 R /Next 8 0 R /First 8 0 R /Dest [3 0 R /Fit] >>",
        8: b"<< /Title (Two \\351) /Parent 6 0 R /Next 7 0 R /Prev 7 0 R /First 7 0 R /A << /S /GoTo /D [3 0 R /XYZ null null null] >> >>"}
add("outline_loop.pdf", build(basic(cat_extra=b"/Outlines 6 0 R ", more=outl)), "Bookmarks whose Next and First links form loops; Count is huge.")
add("outline_many.pdf", build(basic(cat_extra=b"/Outlines 6 0 R ", more={6: b"<< /First 10 0 R >>", **{10 + i: b"<< /Title (Item %d) /Next %d 0 R /Dest [3 0 R /Fit] >>" % (i, 11 + i) for i in range(20000)}})), "20,000 bookmarks; the last points at a missing object.")
add("outline_titles.pdf", build(basic(cat_extra=b"/Outlines 6 0 R ", more={6: b"<< /First 7 0 R >>", 7: b"<< /Title <EFBBBF48C3A96C6C6F> /Next 8 0 R >>", 8: b"<< /Title <FEFFD800> /Next 9 0 R >>", 9: b"<< /Title 42 >>"})), "Bookmark titles in UTF-8 with a BOM, a lone UTF-16 surrogate, and a number.")
add("pagelabels.pdf", build(basic(cat_extra=b"/PageLabels << /Nums [0 << /S /r >> 1 << /S /D /St -5 /P (A-) >> 7 ] >> ")), "Page labels: roman, a negative start, and an odd Nums array.")
add("pagelabels_loop.pdf", build(basic(cat_extra=b"/PageLabels 6 0 R ", more={6: b"<< /Kids [6 0 R] >>"})), "A page-label tree that lists itself.")
add("openaction_js.pdf", build(basic(cat_extra=b"/OpenAction << /S /JavaScript /JS (app.alert('hi')) >> /AA << /WC << /S /Launch /F (x) >> >> ")), "JavaScript that runs when the file opens.")
add("layers_off.pdf", build(basic(content=b"/OC /L1 BDC BT /F1 24 Tf 72 650 Td (Hidden layer text) Tj ET EMC " + TEXT, cat_extra=b"/OCProperties << /OCGs [6 0 R] /D << /OFF [6 0 R] >> >> ", more={6: b"<< /Type /OCG /Name (Hidden) >>"}) | {3: b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 5 0 R >> /Properties << /L1 6 0 R >> >> /Contents 4 0 R >>"}), "A layer that is off: its text must not show.")
add("embedded_file.pdf", build(basic(cat_extra=b"/Names << /EmbeddedFiles << /Names [(evil.exe) 6 0 R] >> >> ", more={6: b"<< /Type /Filespec /F (evil.exe) /EF << /F 7 0 R >> >>", 7: stream(b"/Type /EmbeddedFile", b"MZ\x90\x00")})), "A file with an attached program.")

# ---------- 8. Forms ----------
form_more = {
    10: b"<< /FT /Tx /T (name) /V (Ann) /Rect [72 600 300 620] /Subtype /Widget /P 3 0 R /DA (/Helv 12 Tf 0 g) >>",
    11: b"<< /FT /Btn /T (agree) /V /Yes /AS /Yes /Rect [72 570 90 588] /Subtype /Widget /AP << /N << /Yes 20 0 R /Off 20 0 R >> >> >>",
    12: b"<< /FT /Btn /Ff 49152 /T (pick) /Kids [13 0 R 14 0 R] /V /B >>",
    13: b"<< /Parent 12 0 R /Subtype /Widget /Rect [72 540 90 558] /AP << /N << /A 20 0 R /Off 20 0 R >> >> >>",
    14: b"<< /Parent 12 0 R /Subtype /Widget /Rect [100 540 118 558] /AP << /N << /B 20 0 R /Off 20 0 R >> >> >>",
    15: b"<< /FT /Ch /Ff 131072 /T (combo) /Opt [(a) [(x) (Shown X)] 42 null] /V (a) /Rect [72 500 300 520] /Subtype /Widget >>",
    16: b"<< /FT /Sig /T (sig) /Rect [72 400 300 450] /Subtype /Widget >>",
    17: b"<< /FT /Tx /T (comb) /Ff 25165824 /MaxLen 0 /V (12345) /Rect [72 350 300 370] /Subtype /Widget >>",
    18: b"<< /T (loop) /Kids [18 0 R 19 0 R] >>",
    19: b"<< /Parent 18 0 R /FT /Tx /T (child.with.dots) /V <FEFF4E2D6587> /Rect [72 300 300 320] /Subtype /Widget >>",
    20: stream(b"/Type /XObject /Subtype /Form /BBox [0 0 18 18]", b"0 0 18 18 re f"),
}
form_page = {3: b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 5 0 R >> >> /Contents 4 0 R /Annots [10 0 R 11 0 R 13 0 R 14 0 R 15 0 R 16 0 R 17 0 R 19 0 R] >>"}
add("form_mixed.pdf", build(basic(cat_extra=b"/AcroForm << /Fields [10 0 R 11 0 R 12 0 R 15 0 R 16 0 R 17 0 R 18 0 R 99 0 R null] /NeedAppearances true >> ", more=form_more) | form_page), "A form with text, check box, radio, combo, signature and comb fields, a loop of kids, a missing field and a null.")
add("form_xfa_only.pdf", build(basic(cat_extra=b"/AcroForm << /Fields [] /XFA 6 0 R >> /NeedsRendering true ", more={6: stream(b"", b"<xdp:xdp xmlns:xdp=\"http://ns.adobe.com/xdp/\"><template/></xdp:xdp>")})), "A dynamic XFA form with no normal fields.")
add("form_fields_deep.pdf", build(basic(cat_extra=b"/AcroForm << /Fields [6 0 R] >> ", more={6: b"<< /T (a) /Kids [" + b"<< /T (a) /Kids [" * 5000 + b"<< /FT /Tx /T (leaf) /Rect [0 0 10 10] >>" + b"] >>" * 5000 + b"] >>"})), "Form fields nested 5,000 deep.")
add("form_acroform_not_dict.pdf", build(basic(cat_extra=b"/AcroForm 42 ")), "/AcroForm is a number.")

# ---------- 9. Signatures ----------
sig = b"<< /Type /Sig /Filter /Adobe.PPKLite /SubFilter /adbe.pkcs7.detached /ByteRange %s /Contents <%s> /M (D:20261201120000Z) >>"
def sigfile(br, contents):
    return build(basic(cat_extra=b"/AcroForm << /Fields [10 0 R] /SigFlags 3 >> ", more={10: b"<< /FT /Sig /T (Sig1) /V 11 0 R /Rect [0 0 0 0] /Subtype /Widget /P 3 0 R >>", 11: sig % (br, contents)}) | {3: b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 5 0 R >> >> /Contents 4 0 R /Annots [10 0 R] >>"})
add("sig_garbage_pkcs7.pdf", sigfile(b"[0 100 200 300]", b"3082FFFF" + b"00" * 200), "A signature whose data is garbage.")
add("sig_byterange_beyond.pdf", sigfile(b"[0 999999999 999999999 999999999]", b"00" * 100), "A signature whose byte range is past the end of the file.")
add("sig_byterange_negative.pdf", sigfile(b"[-100 50 -1 -9999999999]", b"00" * 100), "A signature with negative byte ranges.")
add("sig_byterange_odd.pdf", sigfile(b"[0 10 20]", b""), "A byte range with three numbers and empty contents.")
add("sig_contents_huge.pdf", sigfile(b"[0 1 2 3]", b"30" * 2_000_000), "A signature with 2 MB of contents.")
add("sig_not_hex.pdf", sigfile(b"[0 1 2 3]", b"ZZZZ not hex"), "A signature whose contents are not hex.")

# ---------- 10. Encryption (broken dictionaries; good ones are made with pypdf) ----------
enc = lambda d: build(basic(more={6: d}), extra_trailer=b"/Encrypt 6 0 R /ID [<0123456789ABCDEF0123456789ABCDEF> <0123456789ABCDEF0123456789ABCDEF>] ")
add("encrypt_r99.pdf", enc(b"<< /Filter /Standard /V 9 /R 99 /O <00> /U <00> /P -4 >>"), "Encryption revision 99 (unknown).")
add("encrypt_short_keys.pdf", enc(b"<< /Filter /Standard /V 2 /R 3 /Length 128 /O <00> /U <00> /P -4 >>"), "RC4 encryption whose /O and /U are too short.")
add("encrypt_pubsec.pdf", enc(b"<< /Filter /Adobe.PubSec /SubFilter /adbe.pkcs7.s5 /V 4 /Recipients [<3082>] >>"), "Certificate (public key) encryption.")
add("encrypt_unknown_handler.pdf", enc(b"<< /Filter /FOPN_foweb /V 1 /R 2 >>"), "An unknown security handler (a DRM plug-in).")
add("encrypt_not_dict.pdf", enc(b"42"), "/Encrypt points at a number.")
add("encrypt_missing.pdf", build(basic(), extra_trailer=b"/Encrypt 66 0 R "), "/Encrypt points at a missing object.")

# numbers that lopdf cannot read but PDFium and other readers accept
add("number_exponent_in_page.pdf", build(basic(page_extra=b"/UserUnit 1.0E0")), "A page dictionary with a number written with an exponent (1.0E0).")
add("number_exponent_in_annot.pdf", build({**basic(), 3: b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 5 0 R >> >> /Contents 4 0 R /Annots [<< /Subtype /Square /Rect [0 0 1.5e2 100] >>] >>"}), "An annotation Rect with 1.5e2.")
add("number_two_signs.pdf", build(basic(content=b"--5 0 Td BT /F1 24 Tf 72 700 Td (Two signs) Tj ET", mediabox=b"[0 0 612 --792]")), "Numbers with two minus signs in the MediaBox and the content.")

# ---------- 11. Producers and special kinds ----------
lin = good.replace(b"%PDF-1.7\n%\xe2\xe3\xcf\xd3\n", b"%PDF-1.7\n%\xe2\xe3\xcf\xd3\n")
add("linearized_fake.pdf", build({**basic(), 9: b"<< /Linearized 1 /L 99999 /H [0 0] /O 3 /E 0 /N 1 /T 0 >>"}), "A linearization dictionary with wrong numbers.")
add("xmp_metadata_bad.pdf", build(basic(cat_extra=b"/Metadata 6 0 R ", more={6: stream(b"/Type /Metadata /Subtype /XML", b"<?xpacket begin='\xef\xbb\xbf'?><x:xmpmeta><rdf:RDF><!ENTITY xxe SYSTEM 'file:///etc/passwd'>&xxe;" + b"<a>" * 10000)})), "XMP metadata with an XML entity and 10,000 open tags.")
add("info_odd.pdf", build(basic(), extra_trailer=b"/Info << /Title <FEFF> /Author (\\377\\376) /CreationDate (D:99999999999999Z) /ModDate 42 /Producer <FEFFD83D> /Keywords " + b"(k)" * 10 + b">> "), "Document info with an empty UTF-16 title, a bad date and odd types.")

print(len(FILES), "files")
with open(os.path.join(OUT, "INDEX.tsv"), "w") as f:
    for k in sorted(FILES):
        f.write(f"{k}\t{FILES[k]}\n")
