"""Makes the text test files for tests/other_files.rs (run: python3 make.py). The files are small and kept in git."""
import os
here = os.path.dirname(os.path.abspath(__file__))
def w(name, data):
    with open(os.path.join(here, name), "wb") as f:
        f.write(data)
latin = "Hello, café naïve résumé\r\nSecond line\r\n"
w("utf16le-nobom.txt", latin.encode("utf-16-le"))
w("utf16be-nobom.txt", latin.encode("utf-16-be"))
w("utf16le-bom.txt", b"\xff\xfe" + latin.encode("utf-16-le"))
w("utf8-bom.txt", b"\xef\xbb\xbf" + latin.encode("utf-8"))
w("cp1252.txt", latin.encode("cp1252") + "\u201cquoted\u201d \u20ac5\r\n".encode("cp1252"))
w("utf8-one-bad-byte.txt", "café naïve résumé ".encode("utf-8") + b"\xff" + " end\n".encode("utf-8"))
w("utf8-cut-at-end.txt", "café ".encode("utf-8") + "é".encode("utf-8")[:1])
w("cr-only.txt", b"first\rsecond\rthird\r")
w("mixed-ends.txt", b"one\r\ntwo\nthree\rfour\xe2\x80\xa8five\xe2\x80\xa9six\n")
w("empty.txt", b"")
w("bom-only.txt", b"\xef\xbb\xbf")
w("only-line-ends.txt", b"\r\n\r\n\n\n")
w("controls.txt", b"tab\there\x1b[31mred\x1b[0m bell\x07 formfeed\x0cnext\n")
w("rtl-emoji.txt", "مرحبا بالعالم 123 hello\nשלום עולם\n\U0001F468\u200D\U0001F469\u200D\U0001F467 e\u0301 \U0001F600\n".encode("utf-8"))
w("no-final-newline.txt", b"  indented\ttab  \ntrailing spaces   ")
