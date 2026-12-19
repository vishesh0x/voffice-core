"""Makes the EPUB test books for tests/other_files.rs (run: python3 make.py). Small books, kept in git."""
import os, zipfile, base64
here = os.path.dirname(os.path.abspath(__file__))
PNG = base64.b64decode("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8DwHwAFBQIAX8jx0gAAAABJRU5ErkJggg==")
CONTAINER = '<?xml version="1.0"?><container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="%s" media-type="application/oebps-package+xml"/></rootfiles></container>'
def chap(title, body):
    return f'<?xml version="1.0" encoding="utf-8"?><html xmlns="http://www.w3.org/1999/xhtml"><head><title>{title}</title><script>alert(1)</script></head><body><h1>{title}</h1>{body}</body></html>'
def book(name, opf_path, opf, files, mimetype_first=True, extra=None):
    with zipfile.ZipFile(os.path.join(here, name), "w") as z:
        if mimetype_first:
            z.writestr(zipfile.ZipInfo("mimetype"), "application/epub+zip")
        z.writestr("META-INF/container.xml", CONTAINER % opf_path)
        z.writestr(opf_path, opf)
        for p, data in files.items():
            z.writestr(p, data)
        for p, data in (extra or {}).items():
            z.writestr(p, data)
        if not mimetype_first:
            z.writestr("mimetype", "application/epub+zip")
OPF3 = '''<?xml version="1.0"?><package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="id"><metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:identifier id="id">x</dc:identifier><dc:title>The Test Book</dc:title><dc:creator>Asha Rao</dc:creator><dc:language>en</dc:language></metadata>
<manifest><item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/><item id="c2" href="text/chapter%202.xhtml" media-type="application/xhtml+xml"/><item id="c1" href="text/ch1.xhtml" media-type="application/xhtml+xml"/><item id="img" href="images/dot.png" media-type="image/png"/><item id="css" href="style.css" media-type="text/css"/></manifest>
<spine><itemref idref="c1"/><itemref idref="c2"/></spine></package>'''
ch1 = chap("Chapter One", '<p>It was a <b>bright</b> morning.</p><p><img src="../images/dot.png" alt="a dot"/></p><ul><li>first</li><li>second</li></ul>')
ch2 = chap("Chapter Two", '<p>The end of the <i>story</i>.</p><table><tr><td>a</td><td>b</td></tr></table>')
files = {"OEBPS/nav.xhtml": chap("Contents", '<nav><ol><li><a href="text/ch1.xhtml">One</a></li></ol></nav>'),
         "OEBPS/text/ch1.xhtml": ch1, "OEBPS/text/chapter 2.xhtml": ch2, "OEBPS/images/dot.png": PNG, "OEBPS/style.css": "p{}"}
book("book3.epub", "OEBPS/content.opf", OPF3, files)
# EPUB 2, mimetype not first, package at the top level, an NCX.
OPF2 = OPF3.replace('version="3.0"', 'version="2.0"').replace('<item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/>', '<item id="ncx" href="toc.ncx" media-type="application/x-dtbncx+xml"/>').replace('<spine>', '<spine toc="ncx">')
book("book2-mimetype-late.epub", "content.opf", OPF2, {"text/ch1.xhtml": ch1, "text/chapter 2.xhtml": ch2, "images/dot.png": PNG, "toc.ncx": "<ncx/>"}, mimetype_first=False)
# DRM: the chapters are listed as encrypted (AES).
ENC = '<encryption xmlns="urn:oasis:names:tc:opendocument:xmlns:container" xmlns:enc="http://www.w3.org/2001/04/xmlenc#"><enc:EncryptedData><enc:EncryptionMethod Algorithm="http://www.w3.org/2001/04/xmlenc#aes128-cbc"/><enc:CipherData><enc:CipherReference URI="OEBPS/text/ch1.xhtml"/></enc:CipherData></enc:EncryptedData></encryption>'
book("drm.epub", "OEBPS/content.opf", OPF3, files, extra={"META-INF/encryption.xml": ENC})
# Font obfuscation only: not DRM, the book opens.
FONT = ENC.replace("http://www.w3.org/2001/04/xmlenc#aes128-cbc", "http://www.idpf.org/2008/embedding").replace("OEBPS/text/ch1.xhtml", "OEBPS/fonts/a.otf")
book("font-obfuscation.epub", "OEBPS/content.opf", OPF3, files, extra={"META-INF/encryption.xml": FONT, "OEBPS/fonts/a.otf": b"\0" * 64})
# No package file at all: the HTML parts are read in name order.
with zipfile.ZipFile(os.path.join(here, "no-package.epub"), "w") as z:
    z.writestr("mimetype", "application/epub+zip")
    z.writestr("a.xhtml", ch1); z.writestr("b.xhtml", ch2)
# A cut download: the end of the zip (its central directory) is missing.
data = open(os.path.join(here, "book3.epub"), "rb").read()
open(os.path.join(here, "cut.epub"), "wb").write(data[: len(data) - 200])
