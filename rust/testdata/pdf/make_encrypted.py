#!/usr/bin/env python3
"""Encrypted copies of good_minimal.pdf, one per method, made with pypdf. Run: python3 make_encrypted.py DIR"""
import sys, os
from pypdf import PdfReader, PdfWriter
d = sys.argv[1]
src = os.path.join(d, "good_minimal.pdf")
rows = []
for alg in ["RC4-40", "RC4-128", "AES-128", "AES-256-R5", "AES-256"]:
    for user, tag in [("user", "userpw"), ("", "owneronly"), ("pässwörd€", "unicode")]:
        if tag == "unicode" and alg.startswith("RC4"):
            user = "pässwörd"  # Latin-1 only
        w = PdfWriter(clone_from=PdfReader(src))
        w.encrypt(user_password=user, owner_password="owner", algorithm=alg, permissions_flag=-3904 if tag == "owneronly" else -4)
        name = f"encrypt_{alg.lower().replace('-', '_')}_{tag}.pdf"
        with open(os.path.join(d, name), "wb") as f:
            w.write(f)
        rows.append(f"{name}\t{alg} encryption, user password '{user}', owner password 'owner'.")
with open(os.path.join(d, "INDEX.tsv"), "a") as f:
    f.write("\n".join(rows) + "\n")
print(len(rows))
