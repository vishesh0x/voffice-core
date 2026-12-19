# Makes cp932.bin, cp936.bin, cp949.bin and cp950.bin from Python's codecs: the characters of the two-byte code pages that
# RTF files use for Japanese (932), simplified Chinese (936), Korean (949) and traditional Chinese (950).
# Format: lead_lo, lead_hi, trail_lo, trail_hi, then for each lead row and trail column a UTF-16LE unit (0: no character).
# cp932 keeps only its real lead bytes, 0x81-0x9F and 0xE0-0xFC (0xA1-0xDF are one-byte katakana).
# Run: python3 make_tables.py (in this folder).
import struct
def grid(cp, leads, tl, th, head):
    out = bytearray(head)
    for lead in leads:
        for trail in range(tl, th + 1):
            try: ch = bytes([lead, trail]).decode(f'cp{cp}')
            except UnicodeDecodeError: ch = ''
            out += struct.pack('<H', ord(ch) if len(ch) == 1 and ord(ch) <= 0xFFFF else 0)
    open(f'cp{cp}.bin', 'wb').write(out)
grid(932, list(range(0x81, 0xA0)) + list(range(0xE0, 0xFD)), 0x40, 0xFC, [0x81, 0xFC, 0x40, 0xFC])
for cp, ll, lh, tl, th in [(936, 0x81, 0xFE, 0x40, 0xFE), (949, 0x81, 0xFD, 0x41, 0xFE), (950, 0xA1, 0xF9, 0x40, 0xFE)]:
    grid(cp, range(ll, lh + 1), tl, th, [ll, lh, tl, th])
