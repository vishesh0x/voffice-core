# Password-protected Office files

The `agile-*` and `standard-*` files open with the password `Voffice-pässword 1`.

- `agile-*.docx/.xlsx/.pptx`: Agile Encryption (Office 2010 and later), made with msoffcrypto-tool from corpus files.
- `standard-report.docx`: Standard Encryption (Office 2007, AES-128 in ECB mode). The key comes from msoffcrypto-tool's
  key function and the package is encrypted with Python `cryptography`; the compound file is written by
  `office_crypto::compound`. msoffcrypto-tool and LibreOffice open it with the password.
- `lo-report.odt`: OpenDocument per-file encryption (AES-256-CBC, PBKDF2), made by LibreOffice 24.2 from
  `corpus/report.odt`; its password is `test1234`.
- `rc4-tika.doc` (password `tika`, RC4 with MD5), `rc4-hello.ppt` (password `hello`, RC4 with SHA-1) and `xor-abc.xls`
  (password `abc`, XOR): files of Office 97 to 2003 from the test data of Apache POI (Apache License 2.0,
  https://poi.apache.org).
- `v252-*`: files that Voffice 2.5.2 (core d3ead7e) protected with the password `Voffice-pässword 1`, from corpus files. The Office
  files have Agile Encryption, `v252-*.odt/.ods/.odp` have each file in the package encrypted, `v252-whole-*` have the form of
  LibreOffice 24.8 (Argon2id and AES-256-GCM), and `v252-letter.pdf` has an open password. They must open in each later version.
