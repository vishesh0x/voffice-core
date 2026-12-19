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
# Legacy code pages (T6): one real sentence in each, written as the old Windows / Unix programs do.
legacy = {
    "cp1251-russian.txt": ("cp1251", "Привет, мир! Это проверка русского текста в старой кодировке Windows.\r\nВторая строка.\r\n"),
    "koi8r-russian.txt": ("koi8_r", "Привет, мир! Это проверка русского текста в кодировке КОИ-8.\nВторая строка.\n"),
    "shiftjis-japanese.txt": ("shift_jis", "こんにちは、世界。これは日本語のテキストのテストです。\r\n二行目です。\r\n"),
    "eucjp-japanese.txt": ("euc_jp", "こんにちは、世界。これは日本語のテキストのテストです。\n二行目です。\n"),
    "gbk-chinese.txt": ("gbk", "你好，世界。这是一个简体中文文本的测试。\r\n第二行。\r\n"),
    "big5-chinese.txt": ("big5", "你好，世界。這是一個繁體中文文本的測試。\r\n第二行。\r\n"),
    "euckr-korean.txt": ("euc_kr", "안녕하세요, 세계. 이것은 한국어 텍스트 테스트입니다.\r\n두 번째 줄.\r\n"),
    "cp1250-czech.txt": ("cp1250", "Příliš žluťoučký kůň úpěl ďábelské ódy. Zażółć gęślą jaźń.\r\n"),
    "cp1253-greek.txt": ("cp1253", "Καλημέρα κόσμε. Αυτό είναι ένα ελληνικό κείμενο.\r\n"),
}
for name, (enc, text) in legacy.items():
    w(name, text.encode(enc))
w("html-cp1251.html", '<html><head><meta charset="windows-1251"><title>t</title></head><body><p>Привет, мир</p></body></html>'.encode("cp1251"))
w("html-sjis-content.html", '<html><head><meta http-equiv="Content-Type" content="text/html; charset=Shift_JIS"></head><body><p>こんにちは</p></body></html>'.encode("shift_jis"))
