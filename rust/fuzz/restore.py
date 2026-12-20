"""Writes a copy of each zip-based seed with every part STORED (not compressed).

libFuzzer changes bytes; in a deflated part almost every change only breaks the compression, so the XML readers
behind it are rarely reached. In a stored part the same changes land in the XML itself.
Usage: python3 -I restore.py DIR...
"""
import os
import sys
import zipfile

for d in sys.argv[1:]:
    for name in sorted(os.listdir(d)):
        path = os.path.join(d, name)
        if name.startswith("stored-") or not zipfile.is_zipfile(path):
            continue
        try:
            with zipfile.ZipFile(path) as src, zipfile.ZipFile(os.path.join(d, "stored-" + name), "w", zipfile.ZIP_STORED) as out:
                for info in src.infolist():
                    out.writestr(info.filename, src.read(info.filename), compress_type=zipfile.ZIP_STORED)
        except Exception as e:  # a damaged seed stays as it is
            print(f"skip {name}: {e}", file=sys.stderr)
