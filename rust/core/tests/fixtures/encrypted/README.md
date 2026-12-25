# Password-protected Office files

All four files open with the password `Voffice-pässword 1`.

- `agile-*.docx/.xlsx/.pptx`: Agile Encryption (Office 2010 and later), made with msoffcrypto-tool from corpus files.
- `standard-report.docx`: Standard Encryption (Office 2007, AES-128 in ECB mode). The key comes from msoffcrypto-tool's
  key function and the package is encrypted with Python `cryptography`; the compound file is written by
  `office_crypto::compound`. msoffcrypto-tool and LibreOffice open it with the password.
- `lo-report.odt`: OpenDocument per-file encryption (AES-256-CBC, PBKDF2), made by LibreOffice 24.2 from
  `corpus/report.odt`; its password is `test1234`.
