//! Opening and saving password-protected OpenDocument files (.odt, .ods, .odp and their template kinds).
//!
//! In the per-file form (ODF 1.2, written by LibreOffice up to 24.2 and still read by every LibreOffice), each file in
//! the package except `mimetype`, `META-INF/manifest.xml` and the thumbnail is deflated, then encrypted
//! with AES-256 in CBC mode. The key comes from the password: SHA-256 of the password (the "start key"), then PBKDF2
//! with HMAC-SHA1, a salt and 100,000 rounds. `META-INF/manifest.xml` holds, for each encrypted file, the salt, the
//! initialisation vector, the original size and a checksum (SHA-256 of the first 1024 bytes of the deflated stream), so a
//! wrong password is known at once.
//!
//! [`decrypt`] gives back the plain package, which the normal readers then open. [`encrypt`] does the reverse for a
//! save, in the per-file form, which every LibreOffice reads. The wholesome form of LibreOffice 24.8 and later (one
//! `encrypted-package` entry holding the whole inner package, AES-256-GCM, Argon2id) is opened too, and
//! [`encrypt_wholesome`] writes it for a file that came in that form. The older Blowfish form (ODF 1.1) is only
//! opened.

use crate::office_crypto::{PASSWORD_NEEDED, UNSUPPORTED, WRONG_PASSWORD};
use aes::cipher::{BlockModeDecrypt, BlockModeEncrypt, KeyIvInit};
use sha1::Sha1;
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::io::{Cursor, Read, Write};

/// The most PBKDF2 rounds a file may ask for: a hostile file with a huge count would hang the app.
const MAX_ITERATIONS: u32 = 10_000_000;
/// The most rounds for all files of one package together. Voffice 0.5.0 gave each file a salt of its own with 100,000
/// rounds, so this opens such a package with 500 files.
const MAX_ITERATIONS_TOTAL: u64 = 50_000_000;
/// The rounds a save writes, as LibreOffice does.
const ITERATIONS: u32 = 100_000;
/// The largest package to decrypt (the same as the other package limits).
const MAX_PACKAGE: u64 = 512 * 1024 * 1024;
const ALG_AES256_CBC: &str = "http://www.w3.org/2001/04/xmlenc#aes256-cbc";
const START_SHA256: &str = "http://www.w3.org/2000/09/xmldsig#sha256";
const CHECKSUM_SHA256_1K: &str = "urn:oasis:names:tc:opendocument:xmlns:manifest:1.0#sha256-1k";

/// The message for a file that only the owners of some OpenPGP keys can open.
const FOR_KEYS: &str = "This file is locked with OpenPGP keys, not with a password. Voffice cannot open it";

/// Every file of a package, in order, as (name, bytes). Directory entries are dropped.
fn entries(bytes: &[u8]) -> Result<Vec<(String, Vec<u8>)>, String> {
    let mut z = zip::ZipArchive::new(Cursor::new(bytes)).map_err(|_| "Not an OpenDocument file".to_string())?;
    if z.len() > 4096 {
        return Err("Too many files inside the package".into());
    }
    let mut out = Vec::new();
    let mut total: u64 = 0;
    for i in 0..z.len() {
        let mut f = z.by_index(i).map_err(|_| "This protected file is damaged".to_string())?;
        if f.is_dir() {
            continue;
        }
        // Declared sizes come from the file: add with a check, and cap the actual read too,
        // so a lying size cannot wrap the total or expand past the package cap in memory.
        let declared = f.size();
        total = total.checked_add(declared).filter(|t| *t <= MAX_PACKAGE).ok_or_else(|| "The package is too large to open".to_string())?;
        let remaining = MAX_PACKAGE - (total - declared);
        let mut data = Vec::with_capacity(declared.min(64 * 1024 * 1024) as usize);
        f.by_ref().take(remaining + 1).read_to_end(&mut data).map_err(|_| "This protected file is damaged".to_string())?;
        if data.len() as u64 > remaining {
            return Err("The package is too large to open".into());
        }
        let name = f.name().map(|n| n.to_string()).map_err(|_| "This protected file is damaged".to_string())?;
        out.push((name, data));
    }
    Ok(out)
}

/// A package from its files; `mimetype` first and stored, the rest deflated (encrypted files are stored as they are
/// when `stored` names them, because their bytes are already deflated inside the encryption).
fn package(entries: &[(String, Vec<u8>)], stored: &dyn Fn(&str) -> bool) -> Vec<u8> {
    let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let store = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    let deflate = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    let put = |z: &mut zip::ZipWriter<Cursor<Vec<u8>>>, name: &str, data: &[u8]| {
        let opts = if name == "mimetype" || stored(name) { store } else { deflate };
        if z.start_file(name, opts).is_ok() {
            let _ = z.write_all(data);
        }
    };
    if let Some((_, m)) = entries.iter().find(|(n, _)| n == "mimetype") {
        let m = m.clone();
        put(&mut z, "mimetype", &m);
    }
    for (name, data) in entries {
        if name != "mimetype" {
            put(&mut z, name, data);
        }
    }
    z.finish().map(Cursor::into_inner).unwrap_or_default()
}

fn manifest_of(entries: &[(String, Vec<u8>)]) -> Option<crate::xml::Node> {
    let m = entries.iter().find(|(n, _)| n == "META-INF/manifest.xml")?;
    // A real manifest is small. Do not parse a hostile multi-megabyte one.
    if m.1.len() > 8 * 1024 * 1024 {
        return None;
    }
    crate::xml::parse(&m.1).ok()
}

/// True when `bytes` is an OpenDocument package with encrypted files. A library of macros with a password of its own does not
/// count: the document opens without it.
pub fn is_encrypted(bytes: &[u8]) -> bool {
    if !bytes.starts_with(b"PK") {
        return false;
    }
    // Only the manifest is read: this runs on every file that is opened.
    let Ok(mut z) = zip::ZipArchive::new(Cursor::new(bytes)) else { return false };
    if z.by_name("mimetype").is_err() {
        return false;
    }
    let Ok(mut f) = z.by_name("META-INF/manifest.xml") else { return false };
    if f.size() > 8 * 1024 * 1024 {
        return false;
    }
    let mut data = Vec::new();
    if f.by_ref().take(8 * 1024 * 1024 + 1).read_to_end(&mut data).is_err() || data.len() > 8 * 1024 * 1024 {
        return false;
    }
    let of_macros = |p: &str| ["Basic/", "Dialogs/", "Scripts/"].iter().any(|d| p.starts_with(d));
    crate::xml::parse(&data).is_ok_and(|m| m.all_local("file-entry").iter().any(|e| !e.all_local("encryption-data").is_empty() && !of_macros(e.attr_local("full-path").unwrap_or(""))))
}

/// PBKDF2 with HMAC-SHA1 (RFC 2898, RFC 2104), as ODF key derivation asks. The two pads of the key are hashed one time,
/// and each round goes on from there.
fn pbkdf2(password: &[u8], salt: &[u8], iterations: u32, len: usize) -> Vec<u8> {
    let mut k = if password.len() > 64 { Sha1::digest(password).to_vec() } else { password.to_vec() };
    k.resize(64, 0);
    let pad = |x: u8| Sha1::new_with_prefix(k.iter().map(|b| b ^ x).collect::<Vec<u8>>());
    let (inner, outer) = (pad(0x36), pad(0x5c));
    let hmac = |parts: &[&[u8]]| {
        let mut d = inner.clone();
        parts.iter().for_each(|p| d.update(p));
        let h = d.finalize();
        let mut d = outer.clone();
        d.update(h);
        d.finalize()
    };
    let mut out = Vec::with_capacity(len + 20);
    let mut block = 1u32;
    while out.len() < len {
        let mut u = hmac(&[salt, &block.to_be_bytes()]);
        let mut t = u;
        for _ in 1..iterations {
            u = hmac(&[&u]);
            for (a, b) in t.iter_mut().zip(&u) {
                *a ^= b;
            }
        }
        out.extend_from_slice(&t);
        block += 1;
    }
    out.truncate(len);
    out
}

fn aes_cbc_decrypt(key: &[u8], iv: &[u8], data: &[u8]) -> Option<Vec<u8>> {
    if data.is_empty() || !data.len().is_multiple_of(16) || iv.len() != 16 {
        return None;
    }
    let mut buf = data.to_vec();
    macro_rules! run {
        ($t:ty) => {{
            let d = cbc::Decryptor::<$t>::new_from_slices(key, &iv[..16]).ok()?;
            d.decrypt_padded::<aes::cipher::block_padding::NoPadding>(&mut buf).ok()?;
        }};
    }
    match key.len() {
        16 => run!(aes::Aes128),
        24 => run!(aes::Aes192),
        32 => run!(aes::Aes256),
        _ => return None,
    }
    Some(buf)
}

fn aes_cbc_encrypt(key: &[u8], iv: &[u8], data: &[u8]) -> Option<Vec<u8>> {
    if iv.len() != 16 {
        return None;
    }
    // PKCS#7 padding to whole blocks.
    let pad = 16 - data.len() % 16;
    let mut buf = data.to_vec();
    buf.resize(data.len() + pad, pad as u8);
    let n = buf.len();
    macro_rules! run {
        ($t:ty) => {{
            let e = cbc::Encryptor::<$t>::new_from_slices(key, &iv[..16]).ok()?;
            e.encrypt_padded::<aes::cipher::block_padding::NoPadding>(&mut buf, n).ok()?;
        }};
    }
    match key.len() {
        16 => run!(aes::Aes128),
        24 => run!(aes::Aes192),
        32 => run!(aes::Aes256),
        _ => return None,
    }
    Some(buf)
}

/// Raw deflate of `data` (no zlib or gzip wrapper), as ODF encrypts.
fn deflate(data: &[u8]) -> Vec<u8> {
    miniz_oxide::deflate::compress_to_vec(data, 6)
}

/// The plain bytes of a raw-deflated stream; trailing padding bytes after the stream are ignored.
fn inflate(data: &[u8], size: usize) -> Option<Vec<u8>> {
    let out = miniz_oxide::inflate::decompress_to_vec_with_limit(data, size.max(1)).ok()?;
    (out.len() == size).then_some(out)
}

/// How one file of the package is encrypted, from the manifest.
struct Enc {
    path: String,
    size: usize,
    checksum: Vec<u8>,
    sha256_checksum: bool,
    iv: Vec<u8>,
    salt: Vec<u8>,
    iterations: u32,
    key_len: usize,
    start_sha256: bool,
    /// AES-GCM with Argon2id (wholesome, or per-entry in newer files) instead of AES-CBC with PBKDF2.
    gcm: bool,
    /// Blowfish instead of AES, from OpenOffice 3 and older.
    blowfish: bool,
    /// Argon2id (time, memory KiB, lanes); zero for PBKDF2.
    argon: (u32, u32, u32),
}

fn encryption_of(manifest: &crate::xml::Node) -> Result<Vec<Enc>, String> {
    let b64 = |v: Option<&str>| v.and_then(crate::docs::html::base64_decode).unwrap_or_default();
    let mut out = Vec::new();
    let mut plain_total: u64 = 0;
    for entry in manifest.all_local("file-entry") {
        let Some(data) = entry.all_local("encryption-data").into_iter().next() else { continue };
        let path = entry.attr_local("full-path").unwrap_or_default().to_string();
        let alg = data.all_local("algorithm").into_iter().next();
        let alg_name = alg.and_then(|a| a.attr_local("algorithm-name")).unwrap_or_default().to_ascii_lowercase();
        let gcm = alg_name.ends_with("aes256-gcm");
        let blowfish = alg_name.contains("blowfish");
        let key_len = if alg_name.ends_with("aes256-cbc") || gcm {
            32
        } else if alg_name.ends_with("aes192-cbc") {
            24
        } else if alg_name.ends_with("aes128-cbc") {
            16
        } else if alg_name == "blowfish cfb" || alg_name.ends_with("#blowfish") {
            16
        } else {
            return Err(UNSUPPORTED.into());
        };
        let kd = data.all_local("key-derivation").into_iter().next();
        let kd_name = kd.and_then(|k| k.attr_local("key-derivation-name")).unwrap_or_default().to_ascii_lowercase();
        let num = |k: &str| kd.and_then(|n| n.attr_local(k)).and_then(|v| v.trim().parse::<u32>().ok()).unwrap_or(0);
        // LibreOffice writes loext:argon2-*; ODF 1.5 standardises manifest:argon2-*. attr_local matches either.
        let argon = (num("argon2-iterations"), num("argon2-memory"), num("argon2-lanes"));
        let iterations: u32 = num("iteration-count");
        if gcm {
            // Caps before any derivation: a hostile file must not ask for gigabytes or minutes.
            if !kd_name.contains("argon2id") || argon.0 == 0 || argon.0 > 10 || argon.1 < 8 || argon.1 > 262_144 || argon.2 == 0 || argon.2 > 16 {
                return Err(UNSUPPORTED.into());
            }
        } else if kd_name != "pbkdf2" || iterations == 0 || iterations > MAX_ITERATIONS {
            return Err(UNSUPPORTED.into());
        }
        // Caps before any key derivation or inflate: entry count, plain size of one entry
        // and of all entries together, salt length and iv length are all file-controlled.
        if out.len() >= 4096 {
            return Err(UNSUPPORTED.into());
        }
        let size: u64 = entry.attr_local("size").and_then(|v| v.trim().parse().ok()).unwrap_or(0);
        plain_total = plain_total.checked_add(size).filter(|t| *t <= MAX_PACKAGE).ok_or_else(|| UNSUPPORTED.to_string())?;
        let salt = b64(kd.and_then(|k| k.attr_local("salt")));
        let salt_ok = if gcm { (4..=64).contains(&salt.len()) } else { (1..=128).contains(&salt.len()) };
        let iv = b64(alg.and_then(|a| a.attr_local("initialisation-vector")));
        let iv_ok = iv.len() == if gcm { 12 } else if blowfish { 8 } else { 16 };
        if !salt_ok || !iv_ok {
            return Err(UNSUPPORTED.into());
        }
        let start = data.all_local("start-key-generation").into_iter().next();
        let start_name = start.and_then(|s| s.attr_local("start-key-generation-name")).unwrap_or_default().to_ascii_lowercase();
        let checksum_type = data.attr_local("checksum-type").unwrap_or_default().to_ascii_lowercase();
        out.push(Enc {
            path,
            size: size as usize,
            checksum: b64(data.attr_local("checksum")),
            sha256_checksum: checksum_type.contains("sha256"),
            iv,
            salt,
            iterations,
            key_len,
            start_sha256: start_name.contains("sha256"),
            gcm,
            blowfish,
            argon,
        });
    }
    Ok(out)
}

fn argon2id_key(start: &[u8], salt: &[u8], (t, m, lanes): (u32, u32, u32), len: usize) -> Option<Vec<u8>> {
    if salt.len() < 4 || salt.len() > 64 {
        return None;
    }
    let params = argon2::Params::new(m, t, lanes, Some(len)).ok()?;
    let mut out = vec![0u8; len];
    argon2::Argon2::new(argon2::Algorithm::Argon2id, argon2::Version::V0x13, params).hash_password_into(start, salt, &mut out).ok()?;
    Some(out)
}

fn aes_gcm_decrypt(key: &[u8], nonce: &[u8], data: &[u8]) -> Option<Vec<u8>> {
    use aes_gcm::aead::{Aead, KeyInit};
    if data.len() < 16 {
        return None;
    }
    let nonce = aes_gcm::Nonce::try_from(nonce).ok()?;
    aes_gcm::Aes256Gcm::new_from_slice(key).ok()?.decrypt(&nonce, data).ok()
}

fn aes_gcm_encrypt(key: &[u8], nonce: &[u8], data: &[u8]) -> Option<Vec<u8>> {
    use aes_gcm::aead::{Aead, KeyInit};
    let nonce = aes_gcm::Nonce::try_from(nonce).ok()?;
    aes_gcm::Aes256Gcm::new_from_slice(key).ok()?.encrypt(&nonce, data).ok()
}

fn checksum_ok(enc: &Enc, deflated: &[u8]) -> bool {
    // The checksum is over the first 1024 bytes of the deflated stream, before encryption (checked against
    // LibreOffice 24.2), not over the plain file.
    let head = &deflated[..deflated.len().min(1024)];
    let got: Vec<u8> = if enc.sha256_checksum { Sha256::digest(head).to_vec() } else { Sha1::digest(head).to_vec() };
    enc.checksum.len() == got.len() && got == enc.checksum
}

/// The plain package of a password-protected OpenDocument file. Errors: [`PASSWORD_NEEDED`] when `password` is empty,
/// [`WRONG_PASSWORD`], [`UNSUPPORTED`], or a message for a damaged file.
pub fn decrypt(bytes: &[u8], password: &str) -> Result<Vec<u8>, String> {
    if password.is_empty() {
        return Err(PASSWORD_NEEDED.into());
    }
    let es = entries(bytes)?;
    let manifest = manifest_of(&es).ok_or_else(|| "Not an OpenDocument file".to_string())?;
    if !manifest.all_local("PGPData").is_empty() {
        return Err(FOR_KEYS.into());
    }
    let encs = encryption_of(&manifest)?;
    match open(es.clone(), &manifest, &encs, password) {
        // Some programs use SHA-256 for the start key and do not say so. Without a word on it, the format means SHA-1.
        Err(e) if e == WRONG_PASSWORD && manifest.all_local("start-key-generation").is_empty() && encs.iter().all(|e| !e.gcm && !e.blowfish) => {
            let other: Vec<Enc> = encs.into_iter().map(|e| Enc { start_sha256: true, ..e }).collect();
            open(es, &manifest, &other, password)
        }
        r => r,
    }
}

fn open(mut es: Vec<(String, Vec<u8>)>, manifest: &crate::xml::Node, encs: &[Enc], password: &str) -> Result<Vec<u8>, String> {
    if encs.is_empty() {
        return Err("Not a protected OpenDocument file".into());
    }
    // One derived key per (salt, rounds, length, start hash): LibreOffice uses one salt for the whole package. A key is
    // made when the first file needs it, so a wrong password costs one key.
    type KeyId = (Vec<u8>, u32, usize, bool, bool, (u32, u32, u32));
    let id_of = |enc: &Enc| -> KeyId { (enc.salt.clone(), enc.iterations, enc.key_len, enc.start_sha256, enc.gcm, enc.argon) };
    // The work for all keys is counted first. Argon2 cost grows with time and memory, and a
    // real file needs one derivation (wholesome) or a few: cap distinct Argon2 keys at four.
    let ids: HashSet<KeyId> = encs.iter().map(id_of).collect();
    if ids.iter().filter(|k| k.4).count() > 4 {
        return Err(UNSUPPORTED.into());
    }
    let work: u64 = ids.iter().map(|k| if k.4 { u64::from(k.5.0) * u64::from(k.5.1) * 10 } else { u64::from(k.1) }).sum();
    if work > MAX_ITERATIONS_TOTAL {
        return Err(UNSUPPORTED.into());
    }
    let mut keys: HashMap<KeyId, Vec<u8>> = HashMap::new();
    let mut key_of = |enc: &Enc| -> Result<Vec<u8>, String> {
        let id = id_of(enc);
        if let Some(k) = keys.get(&id) {
            return Ok(k.clone());
        }
        let start: Vec<u8> = if enc.start_sha256 { Sha256::digest(password.as_bytes()).to_vec() } else { Sha1::digest(password.as_bytes()).to_vec() };
        let key = if enc.gcm {
            argon2id_key(&start, &enc.salt, enc.argon, enc.key_len).ok_or_else(|| UNSUPPORTED.to_string())?
        } else {
            pbkdf2(&start, &enc.salt, enc.iterations, enc.key_len)
        };
        keys.insert(id, key.clone());
        Ok(key)
    };
    let damaged = || "This protected file is damaged".to_string();
    for enc in encs {
        let Some(slot) = es.iter_mut().find(|(n, _)| *n == enc.path) else { return Err(damaged()) };
        let cipher = std::mem::take(&mut slot.1);
        if enc.gcm {
            // Authenticated: a wrong password fails the tag. Plaintext is the deflated entry, as with CBC.
            let deflated = aes_gcm_decrypt(&key_of(enc)?, &enc.iv, &cipher).ok_or_else(|| WRONG_PASSWORD.to_string())?;
            let plain = inflate(&deflated, enc.size).ok_or_else(damaged)?;
            if enc.path == "encrypted-package" {
                // Wholesome: the entry is the whole inner package.
                return Ok(plain);
            }
            slot.1 = plain;
            continue;
        }
        if enc.blowfish {
            let deflated = crate::blowfish::cfb_decrypt(&key_of(enc)?, &enc.iv, &cipher).ok_or_else(damaged)?;
            if !checksum_ok(enc, &deflated) {
                return Err(WRONG_PASSWORD.into());
            }
            slot.1 = inflate(&deflated, enc.size).ok_or_else(|| WRONG_PASSWORD.to_string())?;
            continue;
        }
        let mut deflated = aes_cbc_decrypt(&key_of(enc)?, &enc.iv, &cipher).ok_or_else(damaged)?;
        // Padding is random bytes with the count in the last byte (W3C XML Encryption), as LibreOffice writes.
        let pad = deflated.last().copied().unwrap_or(0) as usize;
        if pad == 0 || pad > 16 || pad > deflated.len() {
            return Err(WRONG_PASSWORD.into());
        }
        deflated.truncate(deflated.len() - pad);
        if !checksum_ok(enc, &deflated) {
            return Err(WRONG_PASSWORD.into());
        }
        let plain = inflate(&deflated, enc.size).ok_or_else(|| WRONG_PASSWORD.to_string())?;
        slot.1 = plain;
    }
    // The manifest of the plain package: the same entries without their encryption data.
    if let Some(slot) = es.iter_mut().find(|(n, _)| n == "META-INF/manifest.xml") {
        slot.1 = plain_manifest(manifest);
    }
    Ok(package(&es, &|_| false))
}

/// The manifest with every `encryption-data` child and `size` attribute taken out.
fn plain_manifest(manifest: &crate::xml::Node) -> Vec<u8> {
    let mut m = manifest.clone();
    for entry in m.children.iter_mut().filter(|c| c.name.rsplit(':').next() == Some("file-entry")) {
        entry.children.retain(|c| c.name.rsplit(':').next() != Some("encryption-data"));
        entry.order.retain(|i| matches!(i, crate::xml::Item::Text(_)));
        entry.attrs.retain(|(k, _)| k.rsplit(':').next() != Some("size"));
    }
    let mut out = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    m.to_xml(&mut out);
    out.into_bytes()
}

fn random(n: usize) -> Result<Vec<u8>, String> {
    use getrandom::rand_core::TryRng;
    let mut b = vec![0u8; n];
    getrandom::SysRng.try_fill_bytes(&mut b).map_err(|e| format!("No random numbers: {e}"))?;
    Ok(b)
}

/// Files that stay plain in a protected package, as LibreOffice leaves them.
fn stays_plain(name: &str) -> bool {
    name == "mimetype" || name.starts_with("META-INF/") || name.starts_with("Thumbnails/")
}

/// The `office:version` of the first element of a part. Only the start of the part is read.
fn root_version(xml: &[u8]) -> Option<String> {
    let head = String::from_utf8_lossy(xml.get(..xml.len().min(16 * 1024))?).into_owned();
    let tag = &head[head.find("<office:document")?..];
    let tag = &tag[..tag.find('>')?];
    let v = &tag[tag.find("office:version=")? + 15..];
    let quote = v.chars().next()?;
    if quote != '"' && quote != '\'' {
        return None;
    }
    v[quote.len_utf8()..].split(quote).next().map(str::to_string)
}

/// True for a protected package in the form of LibreOffice 24.8 and later: one encrypted file with all others inside it.
pub fn is_wholesome(bytes: &[u8]) -> bool {
    zip::ZipArchive::new(Cursor::new(bytes)).is_ok_and(|mut z| z.by_name("encrypted-package").is_ok())
}

/// `package_bytes` (a plain .odt, .ods or .odp) protected with `password`, in the per-file AES-256 form that
/// LibreOffice reads. Errors: [`PASSWORD_NEEDED`] for an empty password.
pub fn encrypt(package_bytes: &[u8], password: &str) -> Result<Vec<u8>, String> {
    if password.is_empty() {
        return Err(PASSWORD_NEEDED.into());
    }
    let es = entries(package_bytes)?;
    let manifest = manifest_of(&es).ok_or_else(|| "Not an OpenDocument file".to_string())?;
    if !encryption_of(&manifest)?.is_empty() {
        return Err("This file is already protected with a password".into());
    }
    let start = Sha256::digest(password.as_bytes());
    let b64 = crate::docs::html::base64_encode;
    let fail = || "The file could not be protected".to_string();

    // Media types from the plain manifest, so the protected manifest lists the same files.
    let media: Vec<(String, String)> = manifest
        .all_local("file-entry")
        .iter()
        .map(|e| (e.attr_local("full-path").unwrap_or_default().to_string(), e.attr_local("media-type").unwrap_or_default().to_string()))
        .collect();
    let mut out: Vec<(String, Vec<u8>)> = Vec::new();
    let mut rows = String::new();
    let mut encrypted: Vec<String> = Vec::new();
    // One salt for one save, so one slow key; each file has a vector of its own.
    let salt = random(16)?;
    let key = pbkdf2(&start, &salt, ITERATIONS, 32);
    for (name, data) in &es {
        if name == "META-INF/manifest.xml" {
            continue;
        }
        if stays_plain(name) {
            out.push((name.clone(), data.clone()));
            continue;
        }
        let iv = random(16)?;
        let deflated = deflate(data);
        let checksum = Sha256::digest(&deflated[..deflated.len().min(1024)]);
        let cipher = aes_cbc_encrypt(&key, &iv, &deflated).ok_or_else(fail)?;
        let mt = media.iter().find(|(p, _)| p == name).map(|(_, m)| m.clone()).unwrap_or_default();
        rows.push_str(&format!(
            "<manifest:file-entry manifest:full-path=\"{}\" manifest:size=\"{}\" manifest:media-type=\"{}\">\
             <manifest:encryption-data manifest:checksum-type=\"{CHECKSUM_SHA256_1K}\" manifest:checksum=\"{}\">\
             <manifest:algorithm manifest:algorithm-name=\"{ALG_AES256_CBC}\" manifest:initialisation-vector=\"{}\"/>\
             <manifest:start-key-generation manifest:start-key-generation-name=\"{START_SHA256}\" manifest:key-size=\"32\"/>\
             <manifest:key-derivation manifest:key-derivation-name=\"PBKDF2\" manifest:iteration-count=\"{ITERATIONS}\" manifest:key-size=\"32\" manifest:salt=\"{}\"/>\
             </manifest:encryption-data></manifest:file-entry>",
            crate::xml::esc(name),
            data.len(),
            crate::xml::esc(&mt),
            b64(&checksum),
            b64(&iv),
            b64(&salt),
        ));
        encrypted.push(name.clone());
        out.push((name.clone(), cipher));
    }
    // Plain files keep their manifest rows (the root row carries the document media type).
    let mut plain_rows = String::new();
    for (path, mt) in &media {
        if path == "/" || (stays_plain(path) && path != "mimetype") {
            plain_rows.push_str(&format!(
                "<manifest:file-entry manifest:full-path=\"{}\" manifest:media-type=\"{}\"/>",
                crate::xml::esc(path),
                crate::xml::esc(mt)
            ));
        }
    }
    // LibreOffice does not open a protected file when its manifest names another version of the format than its content.
    let version = es
        .iter()
        .find(|(n, _)| n == "content.xml")
        .and_then(|(_, b)| root_version(b))
        .or_else(|| manifest.attr_local("version").map(str::to_string))
        .unwrap_or_else(|| "1.2".into());
    let version = crate::xml::esc(&version);
    let manifest_xml = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<manifest:manifest xmlns:manifest=\"urn:oasis:names:tc:opendocument:xmlns:manifest:1.0\" manifest:version=\"{version}\">{plain_rows}{rows}</manifest:manifest>"
    );
    out.push(("META-INF/manifest.xml".into(), manifest_xml.into_bytes()));
    Ok(package(&out, &|n| encrypted.iter().any(|e| e == n)))
}


/// `package_bytes` protected in the wholesome form LibreOffice 24.8+ writes: one `encrypted-package` entry,
/// AES-256-GCM, Argon2id (t=3, m=64 MiB, lanes=4). A file that came in this form is saved in it again: it hides the names
/// and sizes of the files inside, and shows when someone changed them.
pub fn encrypt_wholesome(package_bytes: &[u8], password: &str) -> Result<Vec<u8>, String> {
    encrypt_wholesome_params(package_bytes, password, (3, 65_536, 4))
}

fn encrypt_wholesome_params(package_bytes: &[u8], password: &str, argon: (u32, u32, u32)) -> Result<Vec<u8>, String> {
    if password.is_empty() {
        return Err(PASSWORD_NEEDED.into());
    }
    let es = entries(package_bytes)?;
    let manifest = manifest_of(&es).ok_or_else(|| "Not an OpenDocument file".to_string())?;
    if !encryption_of(&manifest)?.is_empty() {
        return Err("This file is already protected with a password".into());
    }
    let media = manifest.all_local("file-entry").iter().find(|e| e.attr_local("full-path") == Some("/")).and_then(|e| e.attr_local("media-type")).unwrap_or_default().to_string();
    let mimetype = es.iter().find(|(n, _)| n == "mimetype").map(|(_, d)| d.clone()).unwrap_or_default();
    let (salt, nonce) = (random(16)?, random(12)?);
    let start = Sha256::digest(password.as_bytes());
    let key = argon2id_key(&start, &salt, argon, 32).ok_or_else(|| "The file could not be protected".to_string())?;
    let cipher = aes_gcm_encrypt(&key, &nonce, &deflate(package_bytes)).ok_or_else(|| "The file could not be protected".to_string())?;
    let b64 = crate::docs::html::base64_encode;
    let manifest_xml = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<manifest:manifest xmlns:manifest=\"urn:oasis:names:tc:opendocument:xmlns:manifest:1.0\" xmlns:loext=\"urn:org:documentfoundation:names:experimental:office:xmlns:loext:1.0\" manifest:version=\"1.4\">\
         <manifest:file-entry manifest:full-path=\"/\" manifest:media-type=\"{}\"/>\
         <manifest:file-entry manifest:full-path=\"encrypted-package\" manifest:size=\"{}\" manifest:media-type=\"\">\
         <manifest:encryption-data><manifest:algorithm manifest:algorithm-name=\"http://www.w3.org/2009/xmlenc11#aes256-gcm\" manifest:initialisation-vector=\"{}\"/>\
         <manifest:start-key-generation manifest:start-key-generation-name=\"{START_SHA256}\" manifest:key-size=\"32\"/>\
         <manifest:key-derivation manifest:key-derivation-name=\"urn:oasis:names:tc:opendocument:xmlns:manifest:1.5#argon2id\" manifest:key-size=\"32\" manifest:salt=\"{}\" loext:argon2-iterations=\"{}\" loext:argon2-memory=\"{}\" loext:argon2-lanes=\"{}\"/>\
         </manifest:encryption-data></manifest:file-entry></manifest:manifest>",
        crate::xml::esc(&media), package_bytes.len(), b64(&nonce), b64(&salt), argon.0, argon.1, argon.2
    );
    let out = vec![
        ("mimetype".to_string(), mimetype),
        ("encrypted-package".to_string(), cipher),
        ("META-INF/manifest.xml".to_string(), manifest_xml.into_bytes()),
    ];
    Ok(package(&out, &|n| n == "encrypted-package"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> Vec<u8> {
        std::fs::read(format!("{}/tests/fixtures/corpus/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap_or_default()
    }
    const PW: &str = "Voffice-pässword 1";

    #[test]
    fn pbkdf2_matches_rfc_6070() {
        assert_eq!(pbkdf2(b"password", b"salt", 1, 20).iter().map(|b| format!("{b:02x}")).collect::<String>(), "0c60c80f961f0e71f3a9b524af6012062fe037a6");
        assert_eq!(pbkdf2(b"password", b"salt", 4096, 20).iter().map(|b| format!("{b:02x}")).collect::<String>(), "4b007901b765489abead49d926f721d065a429c1");
    }

    #[test]
    fn odt_ods_odp_round_trip_through_a_password() {
        for name in ["report.odt", "sales.ods", "launch.odp"] {
            let plain = fixture(name);
            assert!(!plain.is_empty(), "{name}");
            assert!(!is_encrypted(&plain), "{name}");
            let locked = encrypt(&plain, PW).expect("encrypt");
            assert!(is_encrypted(&locked), "{name}");
            // The content is not readable in the locked package.
            let opened = decrypt(&locked, PW).expect("decrypt");
            // Every file of the plain package is back, byte for byte.
            let (a, b) = (entries(&plain).expect("plain"), entries(&opened).expect("opened"));
            for (n, data) in &a {
                if n == "META-INF/manifest.xml" {
                    continue;
                }
                assert_eq!(b.iter().find(|(m, _)| m == n).map(|(_, d)| d), Some(data), "{name} {n}");
            }
            assert!(!is_encrypted(&opened));
        }
    }

    #[test]
    fn many_files_need_one_key() {
        let mut es = entries(&fixture("report.odt")).expect("entries");
        for i in 0..200 {
            es.push((format!("Pictures/{i}.png"), vec![i as u8; 50]));
        }
        let locked = encrypt(&package(&es, &|_| false), PW).expect("encrypt");
        let m = manifest_of(&entries(&locked).expect("entries")).expect("manifest");
        let encs = encryption_of(&m).expect("list");
        assert!(encs.len() > 200);
        assert_eq!(encs.iter().map(|e| e.salt.clone()).collect::<std::collections::HashSet<_>>().len(), 1);
        assert_eq!(encs.iter().map(|e| e.iv.clone()).collect::<std::collections::HashSet<_>>().len(), encs.len());
        assert!(decrypt(&locked, PW).is_ok());
    }

    #[test]
    fn a_small_file_cannot_ask_for_hours_of_work() {
        // Each file with a salt of its own and the most rounds that one file may have.
        let locked = encrypt(&fixture("report.odt"), PW).expect("encrypt");
        let mut es = entries(&locked).expect("entries");
        for (n, d) in &mut es {
            if n == "META-INF/manifest.xml" {
                let mut k = 0;
                *d = String::from_utf8_lossy(d).split("manifest:iteration-count=\"100000\"").map(str::to_string).reduce(|a, b| {
                    k += 1;
                    format!("{a}manifest:iteration-count=\"{}\"{b}", 9_999_900 + k)
                }).unwrap_or_default().into_bytes();
            }
        }
        assert_eq!(decrypt(&package(&es, &|_| true), PW).unwrap_err(), UNSUPPORTED);
    }

    #[test]
    fn the_manifest_names_the_version_of_the_content() {
        for name in ["report.odt", "sales.ods", "launch.odp"] {
            let plain = fixture(name);
            let es = entries(&plain).expect("entries");
            let want = root_version(&es.iter().find(|(n, _)| n == "content.xml").expect("content").1).expect("version");
            let m = manifest_of(&entries(&encrypt(&plain, PW).expect("encrypt")).expect("entries")).expect("manifest");
            assert_eq!(m.attr_local("version"), Some(want.as_str()), "{name}");
        }
    }

    #[test]
    fn wrong_or_missing_password_is_said_plainly() {
        let locked = encrypt(&fixture("report.odt"), PW).expect("encrypt");
        assert_eq!(decrypt(&locked, "wrong").unwrap_err(), WRONG_PASSWORD);
        assert_eq!(decrypt(&locked, "").unwrap_err(), PASSWORD_NEEDED);
        assert_eq!(encrypt(&fixture("report.odt"), "").unwrap_err(), PASSWORD_NEEDED);
        assert_eq!(crate::error::kind_of(WRONG_PASSWORD), crate::error::ErrorKind::WrongPassword);
        // Two saves with one password use new salts and vectors.
        assert_ne!(encrypt(&fixture("report.odt"), PW).expect("again"), locked);
    }

    #[test]
    fn a_libreoffice_file_opens_with_its_password() {
        // Made by LibreOffice 24.2 (per-file AES-256-CBC, PBKDF2, password "test1234").
        let locked = std::fs::read(format!("{}/tests/fixtures/encrypted/lo-report.odt", env!("CARGO_MANIFEST_DIR"))).unwrap_or_default();
        assert!(is_encrypted(&locked));
        assert_eq!(decrypt(&locked, "wrong").unwrap_err(), WRONG_PASSWORD);
        let opened = decrypt(&locked, "test1234").expect("decrypt");
        let doc = crate::doc::odt::read(&opened, false).expect("the decrypted package reads");
        assert!(!doc.paras.is_empty());
    }

    #[test]
    fn wholesome_aes_gcm_argon2id_opens() {
        // Small Argon2 cost for the test; the shape is LibreOffice 24.8's.
        let plain = fixture("report.odt");
        let locked = encrypt_wholesome_params(&plain, PW, (1, 1024, 1)).expect("encrypt wholesome");
        assert!(is_encrypted(&locked));
        assert_eq!(decrypt(&locked, "wrong").unwrap_err(), WRONG_PASSWORD);
        assert_eq!(decrypt(&locked, "").unwrap_err(), PASSWORD_NEEDED);
        let opened = decrypt(&locked, PW).expect("decrypt wholesome");
        assert_eq!(opened, plain, "inner package returns byte for byte");
        // The file layer opens it too.
        let (content, origin) = crate::file::open_bytes("report.odt", locked, Some(PW)).expect("open wholesome");
        assert_eq!(content.family(), crate::file::Family::Word);
        assert_eq!(origin.password.as_deref(), Some(PW));
        // A save keeps the stronger form.
        let mut content = content;
        let saved = crate::file::prepare(&mut content, &origin, "report.odt").expect("save");
        assert!(is_wholesome(&saved.bytes));
        assert!(decrypt(&saved.bytes, PW).is_ok());
    }

    #[test]
    fn hostile_argon2_parameters_are_refused() {
        let locked = encrypt_wholesome_params(&fixture("report.odt"), PW, (1, 1024, 1)).expect("encrypt");
        // Rewrite the manifest memory cost to 4 GiB: must refuse, not allocate.
        let mut es = entries(&locked).expect("entries");
        for (n, d) in &mut es {
            if n == "META-INF/manifest.xml" {
                *d = String::from_utf8_lossy(d).replace("argon2-memory=\"1024\"", "argon2-memory=\"4194304\"").into_bytes();
            }
        }
        assert_eq!(decrypt(&package(&es, &|_| true), PW).unwrap_err(), UNSUPPORTED);
    }

    #[test]
    fn aes_gcm_bad_lengths_never_panic() {
        let key = [7u8; 32];
        let nonce = [3u8; 12];
        let cipher = aes_gcm_encrypt(&key, &nonce, b"hello").expect("encrypt");
        assert_eq!(aes_gcm_decrypt(&key, &nonce, &cipher).as_deref(), Some(&b"hello"[..]));
        // A hostile manifest can give any iv length: refuse, never panic on the nonce.
        for bad in [&[][..], &[0u8; 11][..], &[0u8; 13][..], &[0u8; 64][..]] {
            assert_eq!(aes_gcm_encrypt(&key, bad, b"hello"), None, "nonce {}", bad.len());
            assert_eq!(aes_gcm_decrypt(&key, bad, &cipher), None, "nonce {}", bad.len());
        }
        for bad_key in [&[][..], &[0u8; 16][..], &[0u8; 31][..], &[0u8; 33][..]] {
            assert_eq!(aes_gcm_encrypt(bad_key, &nonce, b"hello"), None, "key {}", bad_key.len());
            assert_eq!(aes_gcm_decrypt(bad_key, &nonce, &cipher), None, "key {}", bad_key.len());
        }
        // Short and tampered data fail the tag check.
        assert_eq!(aes_gcm_decrypt(&key, &nonce, &[]), None);
        assert_eq!(aes_gcm_decrypt(&key, &nonce, &[0u8; 15]), None);
        let mut tampered = cipher.clone();
        tampered[0] ^= 1;
        assert_eq!(aes_gcm_decrypt(&key, &nonce, &tampered), None);
        assert_eq!(aes_gcm_decrypt(&[8u8; 32], &nonce, &cipher), None);
    }


    fn enc_row(path: &str, size: u64, salt_b64: &str) -> String {
        format!(
            "<manifest:file-entry manifest:full-path=\"{path}\" manifest:size=\"{size}\">\
             <manifest:encryption-data manifest:checksum-type=\"{CHECKSUM_SHA256_1K}\" manifest:checksum=\"\">\
             <manifest:algorithm manifest:algorithm-name=\"{ALG_AES256_CBC}\" manifest:initialisation-vector=\"\"/>\
             <manifest:key-derivation manifest:key-derivation-name=\"PBKDF2\" manifest:iteration-count=\"1000\" manifest:salt=\"{salt_b64}\"/>\
             </manifest:encryption-data></manifest:file-entry>"
        )
    }

    fn manifest_with(rows: &str) -> crate::xml::Node {
        let xml = format!("<manifest:manifest xmlns:manifest=\"urn:oasis:names:tc:opendocument:xmlns:manifest:1.0\">{rows}</manifest:manifest>");
        crate::xml::parse(xml.as_bytes()).expect("manifest parses")
    }

    #[test]
    fn plain_size_over_the_package_cap_is_refused() {
        // One entry over the cap, and two entries that pass alone and fail together.
        let salt = crate::docs::html::base64_encode(&[1u8; 16]);
        let one = manifest_with(&enc_row("content.xml", MAX_PACKAGE + 1, &salt));
        assert_eq!(encryption_of(&one).err().as_deref(), Some(UNSUPPORTED));
        let half = MAX_PACKAGE / 2 + 1;
        let two = manifest_with(&format!("{}{}", enc_row("a.xml", half, &salt), enc_row("b.xml", half, &salt)));
        assert_eq!(encryption_of(&two).err().as_deref(), Some(UNSUPPORTED));
        // A wholesome file whose manifest size is rewritten over the cap is refused, not inflated.
        let plain = fixture("report.odt");
        let locked = encrypt_wholesome_params(&plain, PW, (1, 1024, 1)).expect("encrypt");
        let mut es = entries(&locked).expect("entries");
        for (n, d) in &mut es {
            if n == "META-INF/manifest.xml" {
                *d = String::from_utf8_lossy(d)
                    .replace(&format!("manifest:size=\"{}\"", plain.len()), &format!("manifest:size=\"{}\"", MAX_PACKAGE + 1))
                    .into_bytes();
            }
        }
        assert_eq!(decrypt(&package(&es, &|_| true), PW).unwrap_err(), UNSUPPORTED);
    }

    #[test]
    fn too_many_manifest_entries_and_bad_salts_are_refused() {
        let salt = crate::docs::html::base64_encode(&[1u8; 16]);
        let rows: String = (0..4097).map(|i| enc_row(&format!("f{i}.xml"), 1, &salt)).collect();
        assert_eq!(encryption_of(&manifest_with(&rows)).err().as_deref(), Some(UNSUPPORTED));
        // PBKDF2 with no salt, and with a huge salt.
        for bad in ["", &crate::docs::html::base64_encode(&vec![1u8; 129])] {
            let m = manifest_with(&enc_row("content.xml", 1, bad));
            assert_eq!(encryption_of(&m).err().as_deref(), Some(UNSUPPORTED), "salt {}", bad.len());
        }
    }

    #[test]
    fn root_version_with_a_multibyte_quote_does_not_panic() {
        assert_eq!(root_version("<office:document office:version=\u{e9}1.2>".as_bytes()), None);
        assert_eq!(root_version(b"<office:document office:version=\"1.2\">").as_deref(), Some("1.2"));
        assert_eq!(root_version(b"<office:document office:version='1.3'>").as_deref(), Some("1.3"));
    }

    #[test]
    fn checksum_must_have_the_full_digest_length() {
        let deflated = b"hello deflated world";
        let mk = |checksum: Vec<u8>, sha256: bool| Enc {
            path: "content.xml".into(), size: 0, checksum, sha256_checksum: sha256,
            iv: Vec::new(), salt: Vec::new(), iterations: 1, key_len: 32,
            start_sha256: true, gcm: false, blowfish: false, argon: (0, 0, 0),
        };
        let sha256 = Sha256::digest(&deflated[..]).to_vec();
        let sha1 = Sha1::digest(&deflated[..]).to_vec();
        assert!(checksum_ok(&mk(sha256.clone(), true), deflated));
        assert!(checksum_ok(&mk(sha1.clone(), false), deflated));
        for bad in [Vec::new(), sha256[..1].to_vec(), sha256[..31].to_vec(), [sha256.clone(), vec![0]].concat()] {
            assert!(!checksum_ok(&mk(bad, true), deflated));
        }
        for bad in [Vec::new(), sha1[..19].to_vec(), [sha1.clone(), vec![0]].concat()] {
            assert!(!checksum_ok(&mk(bad, false), deflated));
        }
    }

    #[test]
    fn cbc_and_blowfish_ivs_must_have_exact_lengths() {
        let key = [7u8; 32];
        let cipher = aes_cbc_encrypt(&key, &[3u8; 16], b"hello world hello!").expect("encrypt");
        assert!(aes_cbc_decrypt(&key, &[3u8; 16], &cipher).is_some());
        for bad in [&[][..], &[0u8; 15][..], &[0u8; 17][..], &[0u8; 32][..]] {
            assert_eq!(aes_cbc_encrypt(&key, bad, b"hello"), None, "iv {}", bad.len());
            assert_eq!(aes_cbc_decrypt(&key, bad, &cipher), None, "iv {}", bad.len());
        }
        for bad_key in [&[][..], &[0u8; 15][..], &[0u8; 17][..], &[0u8; 33][..]] {
            assert_eq!(aes_cbc_encrypt(bad_key, &[3u8; 16], b"hello"), None, "key {}", bad_key.len());
        }
        assert_eq!(aes_cbc_decrypt(&key, &[3u8; 16], &[]), None);
        assert_eq!(aes_cbc_decrypt(&key, &[3u8; 16], &[0u8; 15]), None);
        assert!(crate::blowfish::cfb_decrypt(b"key", &[0u8; 8], b"data").is_some());
        for bad in [&[][..], &[0u8; 7][..], &[0u8; 9][..], &[0u8; 16][..]] {
            assert_eq!(crate::blowfish::cfb_decrypt(b"key", bad, b"data"), None, "iv {}", bad.len());
        }
    }

    #[test]
    fn argon2id_rejects_bad_salts() {
        for bad in [&[][..], &[0u8; 3][..], &[0u8; 65][..]] {
            assert_eq!(argon2id_key(b"start", bad, (1, 1024, 1), 32), None, "salt {}", bad.len());
        }
        assert!(argon2id_key(b"start", &[1u8; 16], (1, 1024, 1), 32).is_some());
    }

    #[test]
    fn many_distinct_argon2_keys_are_refused() {
        // Five distinct salts would mean five Argon2 derivations for one file open.
        let encs: Vec<Enc> = (0..5)
            .map(|i| Enc {
                path: format!("f{i}.xml"), size: 0, checksum: Vec::new(), sha256_checksum: true,
                iv: vec![0u8; 12], salt: vec![i as u8; 16], iterations: 0, key_len: 32,
                start_sha256: true, gcm: true, blowfish: false, argon: (3, 65_536, 4),
            })
            .collect();
        let manifest = manifest_with("");
        assert_eq!(open(Vec::new(), &manifest, &encs, PW).unwrap_err(), UNSUPPORTED);
    }

    #[test]
    fn a_huge_manifest_is_not_parsed() {
        let es = vec![("META-INF/manifest.xml".to_string(), vec![b'x'; 8 * 1024 * 1024 + 1])];
        assert!(manifest_of(&es).is_none());
    }

    #[test]
    fn damaged_and_other_files_never_panic() {
        assert!(!is_encrypted(b"PK\x03\x04"));
        assert!(!is_encrypted(b"hello"));
        let mut locked = encrypt(&fixture("report.odt"), PW).expect("encrypt");
        locked.truncate(locked.len() / 2);
        assert!(decrypt(&locked, PW).is_err());
    }

    #[test]
    fn the_file_layer_opens_and_resaves_a_protected_odt() {
        let locked = encrypt(&fixture("report.odt"), PW).expect("encrypt");
        assert_eq!(crate::file::open_bytes("report.odt", locked.clone(), None).err().map(|e| e.to_string()), Some("This file is protected with a password.".into()));
        assert!(matches!(crate::file::open_bytes("report.odt", locked.clone(), Some("wrong")), Err(crate::file::Problem::WrongPassword)));
        let (mut content, origin) = crate::file::open_bytes("report.odt", locked, Some(PW)).expect("open");
        assert_eq!(origin.password.as_deref(), Some(PW));
        assert!(!crate::file::drops_password(&origin, "report.odt"));
        assert!(crate::file::drops_password(&origin, "report.docx") == false);
        assert!(crate::file::drops_password(&origin, "report.txt"));
        let saved = crate::file::prepare(&mut content, &origin, "report.odt").expect("save");
        assert!(is_encrypted(&saved.bytes), "a save protects the file again");
        assert!(saved.plain.is_some());
        let (again, _) = crate::file::open_bytes("report.odt", saved.bytes, Some(PW)).expect("reopen");
        assert_eq!(again.family(), crate::file::Family::Word);
    }
}
