//! PDF page operations and scanned-page PDFs, on top of `lopdf`. Replaces the PDFBox calls for merge, subset, organise, rotate
//! and the "photo pages with an invisible text layer" output of the scanner.
//!
//! Dropped on purpose when pages are copied (as PDFBox's `importPage` does): outlines, named destinations, page labels and the
//! structure tree, which point at pages that may no longer exist.

use lopdf::{dictionary, Dictionary, Document, Object, ObjectId, Stream};
use std::collections::BTreeMap;

fn err<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

/// Loads a PDF. Encrypted files are opened with `password` (an empty one covers files that only restrict permissions).
/// A damaged file is read again from a mended copy (see [`crate::pdf_repair`]): numbers that lopdf cannot read are
/// rewritten (otherwise lopdf drops the whole page or annotation that holds them), and a broken /Encrypt entry, which
/// protects nothing, is ignored.
fn load_with(bytes: &[u8], password: &str) -> Result<Document, String> {
    let doc = Document::load_mem(bytes).map_err(|e| format!("Not a readable PDF: {e}"))?;
    if doc.trailer.has(b"Encrypt") && crate::pdf_repair::broken_encrypt(&doc) {
        let plain = crate::pdf_repair::drop_encrypt(bytes);
        if plain != bytes {
            return load_with(&plain, password);
        }
    }
    if crate::pdf_repair::lost_objects(bytes, &doc) {
        if let Some(fixed) = crate::pdf_repair::fix_numbers(bytes) {
            if let Ok(mut d) = load_plain(&fixed, password) {
                if crate::pdf_repair::page_tree_broken(&d) {
                    crate::pdf_repair::rebuild_page_tree(&mut d);
                }
                return Ok(d);
            }
        }
    }
    let mut doc = if doc.is_encrypted() {
        load_plain(bytes, password)?
    } else {
        doc
    };
    // A loop or junk in the page tree would make the tools count pages that are not there (and the page numbers would
    // not agree with the screen): use a clean page tree instead.
    if crate::pdf_repair::page_tree_broken(&doc) {
        crate::pdf_repair::rebuild_page_tree(&mut doc);
    }
    Ok(doc)
}

/// Loads with `password` (decrypting while loading, which also unpacks encrypted object streams).
fn load_plain(bytes: &[u8], password: &str) -> Result<Document, String> {
    let doc = Document::load_mem(bytes).map_err(|e| format!("Not a readable PDF: {e}"))?;
    if !doc.is_encrypted() {
        return Ok(doc);
    }
    if let Some(why) = unsupported_protection(&doc) {
        return Err(why);
    }
    let rev = doc
        .get_encrypted()
        .ok()
        .and_then(|e| e.get(b"R").ok())
        .and_then(|r| r.as_i64().ok())
        .unwrap_or(0);
    let open =
        |pw: &str| Document::load_mem_with_options(bytes, lopdf::LoadOptions::with_password(pw));
    open(password)
        .or_else(|e| {
            // Revisions 2 to 4 take the password in PDFDocEncoding, but many programs wrote its UTF-8 bytes instead (as
            // PDFium accepts). Try those bytes too.
            match (rev <= 4 && !password.is_ascii())
                .then(|| crate::pdf_repair::pdfdoc_twin(password.as_bytes()))
                .flatten()
            {
                Some(twin) => open(&twin),
                None => Err(e),
            }
        })
        .map_err(|_| {
            if password.is_empty() {
                "This PDF is password protected".to_string()
            } else {
                "Incorrect password".to_string()
            }
        })
}

/// The message for protection that no password can open here: certificate encryption, another program's security
/// handler (a DRM plug-in), or an unknown revision. The app shows it instead of asking for a password.
pub const UNSUPPORTED_PROTECTION: &str =
    "This PDF uses a kind of protection that Voffice cannot open";

fn unsupported_protection(doc: &Document) -> Option<String> {
    let enc = doc.get_encrypted().ok()?;
    let filter = enc
        .get(b"Filter")
        .ok()
        .and_then(|f| f.as_name().ok())
        .unwrap_or(b"");
    let num = |k: &[u8]| enc.get(k).ok().and_then(|o| o.as_i64().ok()).unwrap_or(0);
    let known =
        filter == b"Standard" && (1..=6).contains(&num(b"R")) && (0..=5).contains(&num(b"V"));
    (!known).then(|| UNSUPPORTED_PROTECTION.to_string())
}

pub(crate) fn load(bytes: &[u8]) -> Result<Document, String> {
    load_with(bytes, "")
}

/// The most bytes one picture may inflate to (a larger one is a decompression bomb, and would stop the app).
const MAX_PICTURE: usize = 128 << 20;

/// The message when a tool would write a file that lost pages: the file is damaged in a way that the tool cannot mend.
pub const UNSAFE_SAVE: &str = "Voffice cannot change this file because it is damaged: the result would lose pages. You can still read it";

/// Writes the document, and checks the result: it must open again with the same pages. A damaged page that lopdf
/// could not read would otherwise vanish from the saved file without a word.
pub(crate) fn save(mut doc: Document) -> Result<Vec<u8>, String> {
    let pages: Vec<ObjectId> = doc.get_pages().values().copied().collect();
    if pages.is_empty()
        || pages
            .iter()
            .any(|id| !matches!(doc.objects.get(id), Some(Object::Dictionary(_))))
    {
        return Err(UNSAFE_SAVE.into());
    }
    doc.prune_objects();
    doc.renumber_objects();
    let mut out = Vec::new();
    doc.save_to(&mut out).map_err(err)?;
    match Document::load_mem(&out) {
        Ok(back) if back.get_pages().len() == pages.len() => Ok(out),
        _ => Err(UNSAFE_SAVE.into()),
    }
}

/// Removes the encryption (the output opens without a password).
pub fn unlock(bytes: &[u8], password: &str) -> Result<Vec<u8>, String> {
    save(load_with(bytes, password)?)
}

/// A file ID for documents that have none (needed to derive the encryption key); unique enough, not secret.
fn make_id(bytes: &[u8]) -> Vec<u8> {
    let mut h: u64 = 0xcbf29ce484222325
        ^ std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0);
    let mut out = Vec::with_capacity(16);
    for round in 0..2u64 {
        for &b in bytes.iter().step_by((bytes.len() / 4096).max(1)) {
            h = (h ^ b as u64).wrapping_mul(0x100000001b3);
        }
        h = (h ^ round ^ bytes.len() as u64).wrapping_mul(0x100000001b3);
        out.extend(h.to_le_bytes());
    }
    out
}

/// Encrypts with AES-128: one password opens the file (user and owner password are the same), all permissions stay allowed.
pub fn protect(bytes: &[u8], password: &str) -> Result<Vec<u8>, String> {
    use lopdf::encryption::crypt_filters::{Aes128CryptFilter, CryptFilter};
    use lopdf::{EncryptionState, EncryptionVersion, Permissions};
    use std::sync::Arc;
    if password.is_empty() {
        return Err("A password is needed".into());
    }
    let mut doc = load(bytes)?;
    doc.trailer.remove(b"Encrypt");
    if doc.trailer.get(b"ID").is_err() {
        let id = make_id(bytes);
        let (a, b) = id.split_at(8);
        doc.trailer.set(
            "ID",
            Object::Array(vec![
                Object::string_literal(a.to_vec()),
                Object::string_literal(b.to_vec()),
            ]),
        );
    }
    // Object numbers feed the encryption keys, so tidy up first and encrypt last.
    doc.prune_objects();
    doc.renumber_objects();
    let filter: Arc<dyn CryptFilter> = Arc::new(Aes128CryptFilter);
    let version = EncryptionVersion::V4 {
        document: &doc,
        encrypt_metadata: true,
        crypt_filters: BTreeMap::from([(b"StdCF".to_vec(), filter)]),
        stream_filter: b"StdCF".to_vec(),
        string_filter: b"StdCF".to_vec(),
        owner_password: password,
        user_password: password,
        permissions: Permissions::all(),
    };
    let state = EncryptionState::try_from(version).map_err(err)?;
    doc.encrypt(&state).map_err(err)?;
    let mut out = Vec::new();
    doc.save_to(&mut out).map_err(err)?;
    Ok(out)
}

/// What a reader may do with a file that opens with the user password (the owner password allows everything).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Allowed {
    pub print: bool,
    pub print_high: bool,
    pub copy: bool,
    pub edit: bool,
    pub annotate: bool,
    pub fill_forms: bool,
    pub assemble: bool,
}

impl Allowed {
    pub const ALL: Allowed = Allowed {
        print: true,
        print_high: true,
        copy: true,
        edit: true,
        annotate: true,
        fill_forms: true,
        assemble: true,
    };

    fn bits(self) -> lopdf::Permissions {
        use lopdf::Permissions as P;
        let mut p = P::COPYABLE_FOR_ACCESSIBILITY;
        for (on, f) in [
            (self.print, P::PRINTABLE),
            (self.print && self.print_high, P::PRINTABLE_IN_HIGH_QUALITY),
            (self.copy, P::COPYABLE),
            (self.edit, P::MODIFIABLE),
            (self.annotate, P::ANNOTABLE),
            (self.fill_forms || self.annotate, P::FILLABLE),
            (self.assemble, P::ASSEMBLABLE),
        ] {
            if on {
                p |= f;
            }
        }
        p
    }
}

/// Encrypts with an open (user) password and an owner password that holds the permissions. An empty user password makes a
/// file that opens without a password but keeps the limits; an empty owner password is a random one, so nobody can lift the
/// limits. `aes256` uses AES-256 (PDF 2.0, revision 6); otherwise AES-128 (PDF 1.6, revision 4) for older readers.
pub fn protect_with(
    bytes: &[u8],
    user: &str,
    owner: &str,
    allowed: Allowed,
    aes256: bool,
) -> Result<Vec<u8>, String> {
    use lopdf::encryption::crypt_filters::{Aes128CryptFilter, Aes256CryptFilter, CryptFilter};
    use lopdf::{EncryptionState, EncryptionVersion};
    use std::sync::Arc;
    if user.is_empty() && owner.is_empty() && allowed == Allowed::ALL {
        return Err("A password is needed".into());
    }
    let random = |n: usize| -> Result<Vec<u8>, String> {
        let mut b = vec![0u8; n];
        getrandom::fill(&mut b).map_err(err)?;
        Ok(b)
    };
    let owner = if owner.is_empty() {
        random(24)?
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>()
    } else {
        owner.to_string()
    };
    let mut doc = load(bytes)?;
    doc.trailer.remove(b"Encrypt");
    if doc.trailer.get(b"ID").is_err() {
        let id = make_id(bytes);
        let (a, b) = id.split_at(8);
        doc.trailer.set(
            "ID",
            Object::Array(vec![
                Object::string_literal(a.to_vec()),
                Object::string_literal(b.to_vec()),
            ]),
        );
    }
    doc.prune_objects();
    doc.renumber_objects();
    let key = random(32)?;
    let state = if aes256 {
        let filter: Arc<dyn CryptFilter> = Arc::new(Aes256CryptFilter);
        EncryptionState::try_from(EncryptionVersion::V5 {
            encrypt_metadata: true,
            crypt_filters: BTreeMap::from([(b"StdCF".to_vec(), filter)]),
            file_encryption_key: &key,
            stream_filter: b"StdCF".to_vec(),
            string_filter: b"StdCF".to_vec(),
            owner_password: &owner,
            user_password: user,
            permissions: allowed.bits(),
        })
    } else {
        let filter: Arc<dyn CryptFilter> = Arc::new(Aes128CryptFilter);
        EncryptionState::try_from(EncryptionVersion::V4 {
            document: &doc,
            encrypt_metadata: true,
            crypt_filters: BTreeMap::from([(b"StdCF".to_vec(), filter)]),
            stream_filter: b"StdCF".to_vec(),
            string_filter: b"StdCF".to_vec(),
            owner_password: &owner,
            user_password: user,
            permissions: allowed.bits(),
        })
    }
    .map_err(err)?;
    doc.encrypt(&state).map_err(err)?;
    let mut out = Vec::new();
    doc.save_to(&mut out).map_err(err)?;
    Ok(out)
}

/// How a file is protected: (encrypted, method such as "AES-256", the permissions a user-password reader gets).
pub fn security(bytes: &[u8]) -> Result<(bool, String, Allowed), String> {
    if !bytes.starts_with(b"%PDF")
        && !bytes[..bytes.len().min(1024)]
            .windows(5)
            .any(|w| w == b"%PDF-")
    {
        return Err("not a PDF".into());
    }
    if !bytes.windows(8).any(|w| w == b"/Encrypt") {
        return Ok((false, String::new(), Allowed::ALL));
    }
    let (v, r, p) = encrypt_numbers(bytes);
    let method = match (v, r) {
        (5, _) | (_, 6) | (_, 5) => "AES-256",
        (4, _) => "AES-128",
        (2, _) | (1, _) => "RC4",
        _ => "",
    };
    let has = |bit: u32| p & (1 << (bit - 1)) != 0;
    let allowed = Allowed {
        print: has(3),
        print_high: has(3) && has(12),
        copy: has(5),
        edit: has(4),
        annotate: has(6),
        fill_forms: has(9) || has(6),
        assemble: has(11) || has(4),
    };
    Ok((true, method.into(), allowed))
}

/// /V, /R and /P of the last /Encrypt dictionary, read from the raw bytes (works without the password). The dictionary is
/// read token by token: its /O, /U, /OE, /UE and /Perms strings hold random bytes, and a "/P" inside one of them is not
/// the /P key (about 1 file in 1,500 had one, and its limits then read as "everything allowed").
fn encrypt_numbers(bytes: &[u8]) -> (i64, i64, u32) {
    // The /Encrypt dictionary has /Filter /Standard: its object starts after the last "obj" before that name.
    let Some(f) = bytes.windows(9).rposition(|w| w == b"/Standard") else {
        return (0, 0, u32::MAX);
    };
    let obj = bytes[..f]
        .windows(3)
        .rposition(|w| w == b"obj")
        .map_or(0, |o| o + 3);
    let Some(rel) = bytes[obj..f].windows(2).position(|w| w == b"<<") else {
        return (0, 0, u32::MAX);
    };
    let (v, r, p) = dict_numbers(bytes, obj + rel);
    (
        v.unwrap_or(0),
        r.unwrap_or(0),
        p.map(|p| p as i32 as u32).unwrap_or(u32::MAX),
    )
}

/// The integer values of the keys /V, /R and /P of the dictionary that starts at `start` ("<<"), at its own level only.
/// Strings (literal and hex) and nested dictionaries are skipped, so their bytes are never read as keys.
fn dict_numbers(bytes: &[u8], start: usize) -> (Option<i64>, Option<i64>, Option<i64>) {
    let (mut v, mut r, mut p) = (None, None, None);
    let end = bytes.len().min(start + 100_000);
    let delimiter = |b: u8| b.is_ascii_whitespace() || b"()<>[]{}/%".contains(&b);
    let mut depth = 0usize;
    let mut i = start;
    while i < end {
        match bytes[i] {
            b'<' if bytes.get(i + 1) == Some(&b'<') => {
                depth += 1;
                i += 2;
            }
            b'>' if bytes.get(i + 1) == Some(&b'>') => {
                depth = depth.saturating_sub(1);
                i += 2;
                if depth == 0 {
                    break;
                }
            }
            b'<' => {
                // A hex string: up to its '>'.
                i += 1;
                while i < end && bytes[i] != b'>' {
                    i += 1;
                }
                i += 1;
            }
            b'(' => {
                // A literal string: balanced parentheses, with backslash escapes.
                let mut level = 1usize;
                i += 1;
                while i < end && level > 0 {
                    match bytes[i] {
                        b'\\' => i += 1,
                        b'(' => level += 1,
                        b')' => level -= 1,
                        _ => {}
                    }
                    i += 1;
                }
            }
            b'/' => {
                let name_start = i + 1;
                i += 1;
                while i < end && !delimiter(bytes[i]) {
                    i += 1;
                }
                if depth != 1 {
                    continue;
                }
                let slot = match &bytes[name_start..i] {
                    b"V" => &mut v,
                    b"R" => &mut r,
                    b"P" => &mut p,
                    _ => continue,
                };
                let mut j = i;
                while j < end && bytes[j].is_ascii_whitespace() {
                    j += 1;
                }
                let digits_start = j;
                if j < end && (bytes[j] == b'-' || bytes[j] == b'+') {
                    j += 1;
                }
                while j < end && bytes[j].is_ascii_digit() {
                    j += 1;
                }
                if let Ok(n) = std::str::from_utf8(&bytes[digits_start..j])
                    .unwrap_or("")
                    .parse::<i64>()
                {
                    *slot = Some(n);
                }
            }
            _ => i += 1,
        }
    }
    (v, r, p)
}

/// Number of pages.
pub fn page_count(bytes: &[u8]) -> Result<usize, String> {
    Ok(load(bytes)?.get_pages().len())
}

pub(crate) fn deref<'a>(doc: &'a Document, o: &'a Object) -> &'a Object {
    match o {
        Object::Reference(id) => doc.get_object(*id).unwrap_or(o),
        _ => o,
    }
}

/// A page's dictionary with the inheritable entries (Resources, MediaBox, CropBox, Rotate) copied in from its ancestors.
pub(crate) fn flat_page(doc: &Document, id: ObjectId) -> Result<Dictionary, String> {
    let mut page = doc.get_dictionary(id).map_err(err)?.clone();
    for key in [&b"Resources"[..], b"MediaBox", b"CropBox", b"Rotate"] {
        if page.has(key) {
            continue;
        }
        let mut parent = page.get(b"Parent").ok().and_then(|p| p.as_reference().ok());
        for _ in 0..32 {
            let Some(pid) = parent else { break };
            let Ok(pd) = doc.get_dictionary(pid) else {
                break;
            };
            if let Ok(v) = pd.get(key) {
                page.set(key.to_vec(), v.clone());
                break;
            }
            parent = pd.get(b"Parent").ok().and_then(|p| p.as_reference().ok());
        }
    }
    page.remove(b"Parent");
    Ok(page)
}

pub(crate) fn as_i64(o: &Object) -> Option<i64> {
    match o {
        Object::Integer(v) => Some(*v),
        Object::Real(v) => Some(*v as i64),
        _ => None,
    }
}

pub(crate) fn rotation_of(doc: &Document, page: &Dictionary) -> i64 {
    page.get(b"Rotate")
        .ok()
        .map(|o| deref(doc, o))
        .and_then(as_i64)
        .unwrap_or(0)
}

/// Replaces the document's page tree with `kids` (already added as objects) and drops the entries that point at old pages.
fn set_pages(doc: &mut Document, kids: Vec<ObjectId>, pages_id: ObjectId) -> Result<(), String> {
    for id in &kids {
        if let Ok(Object::Dictionary(d)) = doc.get_object_mut(*id) {
            d.set("Parent", Object::Reference(pages_id));
        }
    }
    let count = kids.len() as i64;
    doc.objects.insert(
        pages_id,
        Object::Dictionary(dictionary! { "Type" => "Pages", "Kids" => kids.into_iter().map(Object::Reference).collect::<Vec<_>>(), "Count" => count }),
    );
    let root = doc
        .trailer
        .get(b"Root")
        .map_err(err)?
        .as_reference()
        .map_err(err)?;
    let cat = doc
        .get_object_mut(root)
        .map_err(err)?
        .as_dict_mut()
        .map_err(err)?;
    cat.set("Pages", Object::Reference(pages_id));
    for k in [
        "Outlines",
        "Names",
        "Dests",
        "OpenAction",
        "PageLabels",
        "StructTreeRoot",
        "Threads",
        "AA",
    ] {
        cat.remove(k.as_bytes());
    }
    Ok(())
}

/// Annotations keep a `/P` back reference to their page; after copying it would keep the old page alive, so it is dropped.
fn strip_back_refs(doc: &mut Document, page_ids: &[ObjectId]) {
    let mut annots: Vec<ObjectId> = Vec::new();
    for id in page_ids {
        let Ok(page) = doc.get_dictionary(*id) else {
            continue;
        };
        let Ok(a) = page.get(b"Annots") else { continue };
        let list = match deref(doc, a) {
            Object::Array(v) => v.clone(),
            _ => continue,
        };
        annots.extend(list.iter().filter_map(|o| o.as_reference().ok()));
    }
    for id in annots {
        if let Ok(Object::Dictionary(d)) = doc.get_object_mut(id) {
            d.remove(b"P");
        }
    }
}

/// One output page of [`organize`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PageEdit {
    /// Zero-based source page, or `None` for a blank page the size of the previous page (A4 at the start).
    pub src: Option<usize>,
    /// Extra clockwise rotation in degrees.
    pub rotation: i32,
}

/// Reorder, rotate, delete, duplicate and insert blank pages. A page listed twice becomes two independent pages.
pub fn organize(bytes: &[u8], edits: &[PageEdit]) -> Result<Vec<u8>, String> {
    organize_doc(load(bytes)?, edits)
}

fn organize_doc(mut doc: Document, edits: &[PageEdit]) -> Result<Vec<u8>, String> {
    let order: Vec<ObjectId> = doc.get_pages().values().copied().collect();
    let pages_id = doc.new_object_id();
    let mut kids = Vec::with_capacity(edits.len());
    let mut last_box = Object::Array(vec![0.into(), 0.into(), 595.into(), 842.into()]);
    for e in edits {
        let page = match e.src {
            Some(i) => {
                let id = *order
                    .get(i)
                    .ok_or_else(|| format!("page {} does not exist", i + 1))?;
                let mut d = flat_page(&doc, id)?;
                let rot = (rotation_of(&doc, &d) + e.rotation as i64).rem_euclid(360);
                d.set("Rotate", rot);
                if let Ok(b) = d.get(b"MediaBox") {
                    last_box = deref(&doc, b).clone();
                }
                d
            }
            None => {
                dictionary! { "Type" => "Page", "MediaBox" => last_box.clone(), "Resources" => Dictionary::new() }
            }
        };
        kids.push(doc.add_object(page));
    }
    strip_back_refs(&mut doc, &kids);
    set_pages(&mut doc, kids, pages_id)?;
    save(doc)
}

/// Turns every page by `degrees` (a multiple of 90, clockwise).
pub fn rotate_all(bytes: &[u8], degrees: i32) -> Result<Vec<u8>, String> {
    let n = page_count(bytes)?;
    organize(
        bytes,
        &(0..n)
            .map(|i| PageEdit {
                src: Some(i),
                rotation: degrees,
            })
            .collect::<Vec<_>>(),
    )
}

/// Keeps the listed pages, in that order.
pub fn subset(bytes: &[u8], pages: &[usize]) -> Result<Vec<u8>, String> {
    organize(
        bytes,
        &pages
            .iter()
            .map(|&i| PageEdit {
                src: Some(i),
                rotation: 0,
            })
            .collect::<Vec<_>>(),
    )
}

/// Appends the documents one after another.
pub fn merge(parts: &[Vec<u8>]) -> Result<Vec<u8>, String> {
    let mut target = Document::with_version("1.7");
    let mut next_id = 1u32;
    let mut page_ids: Vec<ObjectId> = Vec::new();
    for bytes in parts {
        let mut d = load(bytes)?;
        d.renumber_objects_with(next_id);
        next_id = d.max_id + 1;
        let pages: Vec<ObjectId> = d.get_pages().values().copied().collect();
        let mut flat: BTreeMap<ObjectId, Dictionary> = BTreeMap::new();
        for id in &pages {
            flat.insert(*id, flat_page(&d, *id)?);
        }
        for (id, obj) in std::mem::take(&mut d.objects) {
            let kind = obj.type_name().unwrap_or(b"");
            if kind == b"Catalog" || kind == b"Pages" {
                continue;
            }
            target.objects.insert(id, obj);
        }
        for (id, dict) in flat {
            target.objects.insert(id, Object::Dictionary(dict));
        }
        page_ids.extend(pages);
    }
    target.max_id = next_id;
    let pages_id = target.new_object_id();
    let catalog = target.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id });
    target.trailer.set("Root", Object::Reference(catalog));
    strip_back_refs(&mut target, &page_ids);
    set_pages(&mut target, page_ids, pages_id)?;
    save(target)
}

// ------------------------------------------------------------------ text overlays

/// Keeps what Helvetica (WinAnsi) can show; anything else becomes `?`.
fn latin1_lossy(s: &str) -> String {
    s.chars()
        .map(|c| {
            if (32..127).contains(&(c as u32)) || (160..=255).contains(&(c as u32)) {
                c
            } else {
                '?'
            }
        })
        .collect()
}

pub(crate) fn number(o: &Object) -> Option<f32> {
    match o {
        Object::Integer(v) => Some(*v as f32),
        Object::Real(v) => Some(*v as f32),
        _ => None,
    }
}

/// (left, bottom, width, height) of the page's media box, default A4.
pub(crate) fn page_rect(doc: &Document, page: &Dictionary) -> (f32, f32, f32, f32) {
    let vals: Vec<f32> = match page.get(b"MediaBox").ok().map(|o| deref(doc, o)) {
        Some(Object::Array(a)) => a.iter().filter_map(|o| number(deref(doc, o))).collect(),
        _ => Vec::new(),
    };
    if vals.len() == 4 {
        let (x0, x1) = (vals[0].min(vals[2]), vals[0].max(vals[2]));
        let (y0, y1) = (vals[1].min(vals[3]), vals[1].max(vals[3]));
        (x0, y0, x1 - x0, y1 - y0)
    } else {
        (0.0, 0.0, 595.0, 842.0)
    }
}

/// What to draw on one page, and the resources it needs (name, object).
#[derive(Default)]
pub(crate) struct Overlay {
    pub(crate) content: Vec<u8>,
    pub(crate) gstates: Vec<(String, ObjectId)>,
    pub(crate) xobjects: Vec<(String, ObjectId)>,
}

/// Resource dictionary `key` of `res` as an owned dictionary (resolving a reference), empty if absent.
pub(crate) fn sub_dict(doc: &Document, res: &Dictionary, key: &[u8]) -> Dictionary {
    match res.get(key).ok().map(|o| deref(doc, o)) {
        Some(Object::Dictionary(d)) => d.clone(),
        _ => Dictionary::new(),
    }
}

/// Draws on top of the pages for which `draw(doc, page_rect, page_index, page_count)` returns something. The existing content is wrapped
/// in `q` ... `Q` so it cannot leak state into the overlay. `font` is made available as `/DocF` on every page.
pub(crate) fn overlay_doc(
    doc: &mut Document,
    font: Option<&str>,
    mut draw: impl FnMut(&mut Document, (f32, f32, f32, f32), usize, usize) -> Option<Overlay>,
) -> Result<(), String> {
    let ids: Vec<ObjectId> = doc.get_pages().values().copied().collect();
    let font_id = font.map(|name| doc.add_object(dictionary! { "Type" => "Font", "Subtype" => "Type1", "BaseFont" => name, "Encoding" => "WinAnsiEncoding" }));
    let total = ids.len();
    for (i, id) in ids.iter().enumerate() {
        let page = flat_page(doc, *id)?;
        let rect = page_rect(doc, &page);
        let Some(ov) = draw(doc, rect, i, total) else {
            continue;
        };
        let mut res = sub_dict(doc, &page, b"Resources");
        for (key, entries) in [
            (
                &b"Font"[..],
                font_id
                    .map(|f| vec![("DocF".to_string(), f)])
                    .unwrap_or_default(),
            ),
            (b"ExtGState", ov.gstates),
            (b"XObject", ov.xobjects),
        ] {
            if entries.is_empty() {
                continue;
            }
            let mut d = sub_dict(doc, &res, key);
            for (name, oid) in entries {
                d.set(name, Object::Reference(oid));
            }
            res.set(key.to_vec(), Object::Dictionary(d));
        }
        let existing: Vec<Object> = match page.get(b"Contents").ok() {
            Some(Object::Array(a)) => a.clone(),
            Some(o @ Object::Reference(_)) => match deref(doc, o) {
                Object::Array(a) => a.clone(),
                _ => vec![o.clone()],
            },
            _ => Vec::new(),
        };
        let open = doc.add_object(Stream::new(Dictionary::new(), b"q\n".to_vec()));
        let mut tail = b"Q\n".to_vec();
        tail.extend(ov.content);
        let close = doc.add_object(Stream::new(Dictionary::new(), tail));
        let mut contents = vec![Object::Reference(open)];
        contents.extend(existing);
        contents.push(Object::Reference(close));
        if let Ok(Object::Dictionary(d)) = doc.get_object_mut(*id) {
            d.set("Resources", Object::Dictionary(res));
            d.set("Contents", Object::Array(contents));
        }
    }
    Ok(())
}

/// A pale diagonal text across every page (45 degrees, 16 % opaque), centred on the page as it is shown: inside its crop box, and
/// rising from left to right after the viewer turns the page with its /Rotate.
pub fn watermark(bytes: &[u8], text: &str) -> Result<Vec<u8>, String> {
    let text = latin1_lossy(text);
    let chars = text.chars().count() as f32;
    let n = chars.max(4.0);
    let mut doc = load(bytes)?;
    let views = page_views(&doc);
    let mut gs: Option<ObjectId> = None;
    overlay_doc(&mut doc, Some("Helvetica-Bold"), |doc, _, i, _| {
        let v = views.get(i)?;
        let g = *gs.get_or_insert_with(|| {
            doc.add_object(dictionary! { "Type" => "ExtGState", "ca" => Object::from(0.16) })
        });
        let (dw, dh) = v.shown_size();
        let size = (dw.min(dh * 1.3) / (n * 0.62)).clamp(24.0, 110.0);
        let c = std::f32::consts::FRAC_1_SQRT_2;
        let ((rx, ry), (ux, uy)) = v.axes();
        // Along the text and up from it, 45 degrees between the reading direction and up.
        let (ax, ay) = (c * (rx + ux), c * (ry + uy));
        let (bx, by) = (c * (ux - rx), c * (uy - ry));
        let half = chars * 0.62 * size / 2.0;
        let (cx, cy) = v.at(0.5, 0.5);
        let (ox, oy) = (
            cx - ax * half - bx * size * 0.35,
            cy - ay * half - by * size * 0.35,
        );
        let m = [ax, ay, bx, by, ox, oy].map(f2).join(" ");
        let mut o = format!(
            "q /DocGS gs 0.35 0.35 0.35 rg BT /DocF {} Tf {m} Tm (",
            f2(size)
        )
        .into_bytes();
        o.extend(literal(&text));
        o.extend(b") Tj ET Q\n");
        Some(Overlay {
            content: o,
            gstates: vec![("DocGS".into(), g)],
            ..Default::default()
        })
    })?;
    save(doc)
}

/// A page as a viewer shows it: the part inside its crop box, turned clockwise by its /Rotate.
#[derive(Debug, Clone, Copy)]
pub(crate) struct PageView {
    pub x0: f32,
    pub y0: f32,
    pub w: f32,
    pub h: f32,
    pub rot: i64,
}

impl PageView {
    pub(crate) fn of(doc: &Document, page: &Dictionary) -> Self {
        let (x0, y0, w, h) = shown_rect(doc, page);
        Self {
            x0,
            y0,
            w,
            h,
            rot: rotation_of(doc, page).rem_euclid(360),
        }
    }

    /// Width and height as shown (swapped on a page turned a quarter).
    pub(crate) fn shown_size(&self) -> (f32, f32) {
        if self.rot == 90 || self.rot == 270 {
            (self.h, self.w)
        } else {
            (self.w, self.h)
        }
    }

    /// A point on the page as shown (0..1, origin top left) in page space.
    pub(crate) fn at(&self, u: f32, v: f32) -> (f32, f32) {
        let (x1, y1) = (self.x0 + self.w, self.y0 + self.h);
        match self.rot {
            90 => (self.x0 + v * self.w, self.y0 + u * self.h),
            180 => (x1 - u * self.w, self.y0 + v * self.h),
            270 => (x1 - v * self.w, y1 - u * self.h),
            _ => (self.x0 + u * self.w, y1 - v * self.h),
        }
    }

    /// The reading direction (left to right as shown) and up (as shown), as unit vectors in page space.
    pub(crate) fn axes(&self) -> ((f32, f32), (f32, f32)) {
        match self.rot {
            90 => ((0.0, 1.0), (-1.0, 0.0)),
            180 => ((-1.0, 0.0), (0.0, -1.0)),
            270 => ((0.0, -1.0), (1.0, 0.0)),
            _ => ((1.0, 0.0), (0.0, 1.0)),
        }
    }
}

/// [`PageView`] of every page, in page order.
pub(crate) fn page_views(doc: &Document) -> Vec<PageView> {
    doc.get_pages()
        .values()
        .map(|id| {
            flat_page(doc, *id)
                .map(|p| PageView::of(doc, &p))
                .unwrap_or(PageView {
                    x0: 0.0,
                    y0: 0.0,
                    w: 595.0,
                    h: 842.0,
                    rot: 0,
                })
        })
        .collect()
}

/// "n / total" centred near the bottom of every page, as the page is shown: inside its crop box, and turned with its /Rotate so the
/// numbers sit at the bottom and read left to right. The size follows the page (10 pt on A4 or Letter).
pub fn page_numbers(bytes: &[u8]) -> Result<Vec<u8>, String> {
    let mut doc = load(bytes)?;
    let views = page_views(&doc);
    overlay_doc(&mut doc, Some("Helvetica"), |_, _, i, total| {
        let v = views.get(i)?;
        let label = format!("{} / {total}", i + 1);
        let (sw, sh) = v.shown_size();
        let size = (sw.min(sh) / 60.0).clamp(8.0, 24.0);
        let tw = helvetica_width(&label) * size;
        let ((rx, ry), (ux, uy)) = v.axes();
        // Centred near the bottom edge as shown, lifted by a little more than twice the text size.
        let (bx, by) = v.at(0.5, 1.0);
        let (ox, oy) = (
            bx - rx * tw / 2.0 + ux * size * 2.2,
            by - ry * tw / 2.0 + uy * size * 2.2,
        );
        let m = [rx, ry, ux, uy, ox, oy].map(f2).join(" ");
        let content = format!(
            "q 0.31 0.31 0.31 rg BT /DocF {} Tf {m} Tm ({label}) Tj ET Q\n",
            f2(size)
        )
        .into_bytes();
        Some(Overlay {
            content,
            ..Default::default()
        })
    })?;
    save(doc)
}

/// The part of a page a viewer shows: its crop box inside its media box (the media box when there is no crop box).
pub(crate) fn shown_rect(doc: &Document, page: &Dictionary) -> (f32, f32, f32, f32) {
    let media = page_rect(doc, page);
    let crop: Vec<f32> = match page.get(b"CropBox").ok().map(|o| deref(doc, o)) {
        Some(Object::Array(a)) => a.iter().filter_map(|o| number(deref(doc, o))).collect(),
        _ => return media,
    };
    if crop.len() != 4 {
        return media;
    }
    let (mx0, my0, mx1, my1) = (media.0, media.1, media.0 + media.2, media.1 + media.3);
    let x0 = crop[0].min(crop[2]).max(mx0);
    let y0 = crop[1].min(crop[3]).max(my0);
    let x1 = crop[0].max(crop[2]).min(mx1);
    let y1 = crop[1].max(crop[3]).min(my1);
    if x1 - x0 < 1.0 || y1 - y0 < 1.0 {
        media
    } else {
        (x0, y0, x1 - x0, y1 - y0)
    }
}

/// Width of `s` in Helvetica at 1 pt, for the characters page numbers use (other characters count as a digit).
fn helvetica_width(s: &str) -> f32 {
    s.chars()
        .map(|c| match c {
            ' ' | '/' => 0.278,
            _ => 0.556,
        })
        .sum()
}

/// A freehand stroke in page space (0..1, origin top left).
#[derive(Debug, Clone)]
pub struct Stroke {
    pub pts: Vec<(f32, f32)>,
    pub argb: u32,
    pub width_pt: f32,
    pub alpha: f32,
}

/// A picture (for example a signature) placed on a page: centre and width are fractions of the page (0..1, origin top left).
#[derive(Debug, Clone)]
pub struct Stamp {
    /// Straight (not premultiplied) RGBA, `width * height * 4` bytes.
    pub rgba: Vec<u8>,
    pub width: u32,
    pub height: u32,
    pub cx: f32,
    pub cy: f32,
    pub w: f32,
}

/// The annotations of one page.
#[derive(Debug, Clone, Default)]
pub struct PageMarks {
    pub strokes: Vec<Stroke>,
    pub stamps: Vec<Stamp>,
}

/// Image XObject for straight RGBA pixels: Flate-compressed RGB plus a gray soft mask when any pixel is not opaque.
fn rgba_image(doc: &mut Document, s: &Stamp) -> Result<ObjectId, String> {
    rgba_xobject(doc, &s.rgba, s.width, s.height)
}

/// Image XObject for straight RGBA pixels (`width * height * 4` bytes).
pub(crate) fn rgba_xobject(
    doc: &mut Document,
    rgba: &[u8],
    width: u32,
    height: u32,
) -> Result<ObjectId, String> {
    struct S<'a> {
        rgba: &'a [u8],
        width: u32,
        height: u32,
    }
    let s = S {
        rgba,
        width,
        height,
    };
    let n = s.width as usize * s.height as usize;
    if s.width == 0 || s.height == 0 || s.rgba.len() < n * 4 {
        return Err("stamp pixels do not match the image size".into());
    }
    let rgb: Vec<u8> = s
        .rgba
        .chunks_exact(4)
        .take(n)
        .flat_map(|p| [p[0], p[1], p[2]])
        .collect();
    let alpha: Vec<u8> = s.rgba.chunks_exact(4).take(n).map(|p| p[3]).collect();
    let dict = |cs: &str| dictionary! { "Type" => "XObject", "Subtype" => "Image", "Width" => s.width as i64, "Height" => s.height as i64, "ColorSpace" => cs, "BitsPerComponent" => 8 };
    let mut img = Stream::new(dict("DeviceRGB"), rgb);
    if alpha.iter().any(|&a| a != 255) {
        let mut mask = Stream::new(dict("DeviceGray"), alpha);
        mask.compress().map_err(err)?;
        let mask_id = doc.add_object(mask);
        img.dict.set("SMask", Object::Reference(mask_id));
    }
    img.compress().map_err(err)?;
    Ok(doc.add_object(img))
}

/// Burns strokes and stamps into the pages. `marks` maps a zero-based page index to what to draw there.
pub fn annotate(bytes: &[u8], marks: &BTreeMap<usize, PageMarks>) -> Result<Vec<u8>, String> {
    // The same picture on many pages (a watermark, a signature on every page) is stored once and shared.
    let mut embedded: Vec<(u64, u32, u32, ObjectId)> = Vec::new();
    let mut doc = load(bytes)?;
    let views = page_views(&doc);
    overlay_doc(&mut doc, None, |doc, _, i, _| {
        let m = marks.get(&i)?;
        let v = views.get(i)?;
        let mut ov = Overlay::default();
        let mut alphas: Vec<(u32, String)> = Vec::new();
        for s in m.strokes.iter().filter(|s| s.pts.len() >= 2) {
            let bits = s.alpha.to_bits();
            let name = match alphas.iter().find(|a| a.0 == bits) {
                Some(a) => a.1.clone(),
                None => {
                    let name = format!("DocGS{}", alphas.len());
                    let id = doc.add_object(
                        dictionary! { "Type" => "ExtGState", "CA" => Object::from(s.alpha) },
                    );
                    ov.gstates.push((name.clone(), id));
                    alphas.push((bits, name.clone()));
                    name
                }
            };
            let c = |shift: u32| ((s.argb >> shift) & 255) as f32 / 255.0;
            let pt = |p: &(f32, f32)| {
                let (x, y) = v.at(p.0, p.1);
                format!("{} {}", f2(x), f2(y))
            };
            ov.content.extend(
                format!(
                    "q /{name} gs {:.4} {:.4} {:.4} RG {} w 1 J 1 j {} m ",
                    c(16),
                    c(8),
                    c(0),
                    f2(s.width_pt),
                    pt(&s.pts[0])
                )
                .bytes(),
            );
            for p in &s.pts[1..] {
                ov.content.extend(format!("{} l ", pt(p)).bytes());
            }
            ov.content.extend(b"S Q\n");
        }
        for (k, st) in m.stamps.iter().enumerate() {
            let key = {
                use std::hash::{Hash, Hasher};
                let mut hs = std::collections::hash_map::DefaultHasher::new();
                st.rgba.hash(&mut hs);
                hs.finish()
            };
            let id = match embedded
                .iter()
                .find(|e| e.0 == key && e.1 == st.width && e.2 == st.height)
            {
                Some(e) => e.3,
                None => {
                    let Ok(id) = rgba_image(doc, st) else {
                        continue;
                    };
                    embedded.push((key, st.width, st.height, id));
                    id
                }
            };
            let name = format!("DocIm{k}");
            // Sized and placed on the page as shown, and kept upright there.
            let (dw, dh) = v.shown_size();
            let sw = st.w * dw;
            let sh = sw * st.height as f32 / st.width as f32;
            let (ox, oy) = v.at(st.cx - sw / dw / 2.0, st.cy + sh / dh / 2.0);
            let ((rx, ry), (ux, uy)) = v.axes();
            let cm = [rx * sw, ry * sw, ux * sh, uy * sh, ox, oy]
                .map(f2)
                .join(" ");
            ov.content
                .extend(format!("q {cm} cm /{name} Do Q\n").bytes());
            ov.xobjects.push((name, id));
        }
        Some(ov)
    })?;
    save(doc)
}

/// Replaces whole pages by pictures of them (a redaction burns the black boxes into the raster, so nothing underneath survives). Each entry
/// is a zero-based page and a JPEG of the page as displayed. The page keeps its object number, so links and bookmarks still work, but
/// its old content, annotations and form widgets are gone. The AcroForm is removed because its fields may have belonged to replaced pages.
pub fn replace_pages_with_jpegs(
    bytes: &[u8],
    pages: &[(usize, Vec<u8>)],
) -> Result<Vec<u8>, String> {
    let mut doc = load(bytes)?;
    let ids: Vec<ObjectId> = doc.get_pages().values().copied().collect();
    for (index, jpeg) in pages {
        let id = *ids
            .get(*index)
            .ok_or_else(|| format!("page {} does not exist", index + 1))?;
        let (w, h, comps) = jpeg_info(jpeg)?;
        let cs = match comps {
            1 => "DeviceGray",
            3 => "DeviceRGB",
            _ => return Err("only gray and RGB JPEGs are supported".into()),
        };
        let old = flat_page(&doc, id)?;
        let (_, _, bw, bh) = page_rect(&doc, &old);
        let turned = rotation_of(&doc, &old).rem_euclid(180) != 0;
        let (pw, ph) = if turned { (bh, bw) } else { (bw, bh) };
        let mut image = Stream::new(
            dictionary! { "Type" => "XObject", "Subtype" => "Image", "Width" => w as i64, "Height" => h as i64, "ColorSpace" => cs, "BitsPerComponent" => 8, "Filter" => "DCTDecode" },
            jpeg.clone(),
        );
        image.allows_compression = false;
        let image_id = doc.add_object(image);
        let contents = doc.add_object(Stream::new(
            Dictionary::new(),
            format!("q {} 0 0 {} 0 0 cm /Im0 Do Q\n", f2(pw), f2(ph)).into_bytes(),
        ));
        let parent = old_parent(&doc, id);
        let mut page = dictionary! {
            "Type" => "Page",
            "MediaBox" => vec![0.into(), 0.into(), Object::from(pw), Object::from(ph)],
            "Resources" => dictionary! { "XObject" => dictionary! { "Im0" => image_id } },
            "Contents" => contents,
        };
        if let Some(p) = parent {
            page.set("Parent", Object::Reference(p));
        }
        doc.objects.insert(id, Object::Dictionary(page));
    }
    if !pages.is_empty() {
        if let Ok(root) = doc.trailer.get(b"Root").and_then(|r| r.as_reference()) {
            if let Ok(Object::Dictionary(cat)) = doc.get_object_mut(root) {
                cat.remove(b"AcroForm");
            }
        }
        scrub_hidden_text(&mut doc);
    }
    save(doc)
}

/// Removes the places outside the page content where a redacted word can stay: the document information (title,
/// author, subject, keywords ...), XMP metadata of the document and of every object, private application data
/// (PieceInfo), and the structure tree, whose alternate and actual texts repeat the words of the old pages. Also
/// removed: bookmark titles (Outlines), embedded files and name trees (Names, EF), document and page actions
/// (OpenAction, AA, which can carry JavaScript naming the old text), and the trailer file identifier, which can
/// link the redacted file back to the original. The objects that only these held are dropped when the file is
/// saved (save prunes them).
fn scrub_hidden_text(doc: &mut Document) {
    doc.trailer.remove(b"Info");
    doc.trailer.remove(b"ID");
    if let Ok(root) = doc.trailer.get(b"Root").and_then(|r| r.as_reference()) {
        if let Ok(Object::Dictionary(cat)) = doc.get_object_mut(root) {
            for key in [
                &b"StructTreeRoot"[..],
                b"MarkInfo",
                b"Metadata",
                b"PieceInfo",
                b"Outlines",
                b"Names",
                b"OpenAction",
                b"AA",
                b"Perms",
                b"Legal",
                b"Requirements",
                b"Collection",
            ] {
                cat.remove(key);
            }
        }
    }
    for obj in doc.objects.values_mut() {
        let dict = match obj {
            Object::Dictionary(d) => d,
            Object::Stream(s) => &mut s.dict,
            _ => continue,
        };
        dict.remove(b"Metadata");
        dict.remove(b"PieceInfo");
        // Embedded-file streams and file-specification dictionaries, wherever they are referenced from.
        dict.remove(b"EF");
        dict.remove(b"AF");
        // Additional actions can hold JavaScript that names the redacted text.
        dict.remove(b"AA");
        // A page's place in the removed structure tree.
        dict.remove(b"StructParents");
        dict.remove(b"StructParent");
    }
}

fn old_parent(doc: &Document, id: ObjectId) -> Option<ObjectId> {
    doc.get_dictionary(id)
        .ok()?
        .get(b"Parent")
        .ok()?
        .as_reference()
        .ok()
}

// ------------------------------------------------------------------ scanned pages

/// A recognised line of text in image pixels, written invisibly over the picture.
#[derive(Debug, Clone)]
pub struct OcrLine {
    pub text: String,
    pub l: i32,
    pub t: i32,
    pub r: i32,
    pub b: i32,
}

/// Width, height and colour components of a baseline or progressive JPEG.
fn jpeg_info(d: &[u8]) -> Result<(u32, u32, u8), String> {
    if d.len() < 4 || d[0] != 0xFF || d[1] != 0xD8 {
        return Err("not a JPEG".into());
    }
    let mut i = 2;
    while i + 4 <= d.len() {
        if d[i] != 0xFF {
            i += 1;
            continue;
        }
        let m = d[i + 1];
        if m == 0xFF {
            i += 1;
            continue;
        }
        if m == 0xD8 || m == 0x01 || (0xD0..=0xD7).contains(&m) {
            i += 2;
            continue;
        }
        let len = u16::from_be_bytes([d[i + 2], d[i + 3]]) as usize;
        if matches!(m, 0xC0..=0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF) {
            if i + 10 > d.len() {
                break;
            }
            let h = u16::from_be_bytes([d[i + 5], d[i + 6]]) as u32;
            let w = u16::from_be_bytes([d[i + 7], d[i + 8]]) as u32;
            return Ok((w, h, d[i + 9]));
        }
        i += 2 + len;
    }
    Err("JPEG header not found".into())
}

pub(crate) fn f2(v: f32) -> String {
    format!("{v:.2}")
}

fn is_latin(s: &str) -> bool {
    s.chars()
        .all(|c| (c as u32) < 127 && (c as u32) >= 32 || (160..=255).contains(&(c as u32)))
}

/// Latin-1 text as a PDF string literal body (escaped).
pub(crate) fn literal(s: &str) -> Vec<u8> {
    let mut o = Vec::new();
    for c in s.chars() {
        let b = c as u32 as u8;
        match b {
            b'(' | b')' | b'\\' => o.extend([b'\\', b]),
            32..=126 => o.push(b),
            _ => o.extend(format!("\\{b:03o}").bytes()),
        }
    }
    o
}

/// Paper size of a scanned page. `Fit` makes the page the size of the picture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ScanPageSize {
    Fit,
    A4,
    Letter,
    Legal,
    A5,
}

impl ScanPageSize {
    /// Portrait size in points (1/72 inch); None for `Fit`.
    pub fn points(self) -> Option<(f32, f32)> {
        match self {
            ScanPageSize::Fit => None,
            ScanPageSize::A4 => Some((595.0, 842.0)),
            ScanPageSize::Letter => Some((612.0, 792.0)),
            ScanPageSize::Legal => Some((612.0, 1008.0)),
            ScanPageSize::A5 => Some((420.0, 595.0)),
        }
    }
}

/// Pixel size (width, height) a page picture needs to fill `size` at `dpi` (kept in 72..=600). `aspect` is the picture's
/// width / height; a wide picture goes on a landscape sheet, as in [`ScanPdf::add_jpeg_page_sized`]. For `Fit` the width is
/// 8.27 in (the width of A4). Each side is at least 1 and at most 65535 pixels (the JPEG limit).
pub fn scan_target_pixels(size: ScanPageSize, dpi: u32, aspect: f32) -> (u32, u32) {
    let dpi = dpi.clamp(72, 600) as f32;
    let a = if aspect.is_finite() && aspect > 0.0 {
        aspect
    } else {
        595.0 / 842.0
    };
    let (w, h) = match size.points() {
        None => {
            let w = 8.27 * 72.0;
            (w, w / a)
        }
        Some((w, h)) => {
            let (w, h) = if a > 1.0 { (h, w) } else { (w, h) };
            if a > w / h {
                (w, w / a)
            } else {
                (h * a, h)
            }
        }
    };
    let px = |pt: f32| (pt / 72.0 * dpi).round().clamp(1.0, 65535.0) as u32;
    (px(w), px(h))
}

/// Builds a PDF of scanned pages: a JPEG per page, optionally with an invisible text layer so the PDF can be searched.
pub struct ScanPdf {
    doc: Document,
    pages_id: ObjectId,
    kids: Vec<ObjectId>,
    helvetica: Option<ObjectId>,
    unicode_font: Option<(ObjectId, ObjectId)>, // (Type0 font, its ToUnicode stream slot)
    codes: BTreeMap<u32, u32>,
}

impl Default for ScanPdf {
    fn default() -> Self {
        Self::new()
    }
}

impl ScanPdf {
    pub fn new() -> Self {
        let mut doc = Document::with_version("1.5");
        let pages_id = doc.new_object_id();
        ScanPdf {
            doc,
            pages_id,
            kids: Vec::new(),
            helvetica: None,
            unicode_font: None,
            codes: BTreeMap::new(),
        }
    }

    pub fn page_count(&self) -> usize {
        self.kids.len()
    }

    fn helvetica(&mut self) -> ObjectId {
        *self.helvetica.get_or_insert_with(|| {
            self.doc.add_object(dictionary! { "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica", "Encoding" => "WinAnsiEncoding" })
        })
    }

    /// Font for any script: Identity-H, not embedded, with a ToUnicode map filled in by [`finish`](Self::finish).
    fn unicode_font(&mut self) -> ObjectId {
        if let Some((f, _)) = self.unicode_font {
            return f;
        }
        let desc = self.doc.add_object(dictionary! {
            "Type" => "FontDescriptor", "FontName" => "DocumentsOCR", "Flags" => 4,
            "FontBBox" => vec![0.into(), 0.into(), 1000.into(), 1000.into()],
            "ItalicAngle" => 0, "Ascent" => 800, "Descent" => -200, "CapHeight" => 700, "StemV" => 80,
        });
        let cid = self.doc.add_object(dictionary! {
            "Type" => "Font", "Subtype" => "CIDFontType2", "BaseFont" => "DocumentsOCR",
            "CIDSystemInfo" => dictionary! { "Registry" => Object::string_literal("Adobe"), "Ordering" => Object::string_literal("Identity"), "Supplement" => 0 },
            "FontDescriptor" => desc, "DW" => 1000, "CIDToGIDMap" => "Identity",
        });
        let font = self.doc.add_object(dictionary! {
            "Type" => "Font", "Subtype" => "Type0", "BaseFont" => "DocumentsOCR", "Encoding" => "Identity-H", "DescendantFonts" => vec![Object::Reference(cid)],
        });
        let tou = self.doc.new_object_id();
        self.unicode_font = Some((font, tou));
        font
    }

    /// Adds one page. `a4` centres the picture on a portrait A4 sheet (also a wide picture), otherwise the page takes the picture's
    /// aspect ratio (595 pt wide). Same output as before [`add_jpeg_page_sized`](Self::add_jpeg_page_sized) was added.
    pub fn add_jpeg_page(
        &mut self,
        jpeg: &[u8],
        a4: bool,
        lines: &[OcrLine],
    ) -> Result<(), String> {
        if a4 {
            self.add_page(jpeg, lines, |wf, hf| {
                let (pw, ph) = (595.0f32, 842.0f32);
                (pw, ph, (pw / wf).min(ph / hf))
            })
        } else {
            self.add_jpeg_page_sized(jpeg, ScanPageSize::Fit, 0, lines)
        }
    }

    /// Adds one page of the given paper size. A sheet size turns to landscape when the picture is wider than tall; the picture is
    /// scaled to fit the whole sheet (no margin) and centred. [`ScanPageSize::Fit`] makes the page the picture's real size at `dpi`
    /// (pixels / dpi × 72 pt; dpi is kept in 72..=600), or with `dpi` 0 a page 595 pt wide with the picture's aspect ratio.
    pub fn add_jpeg_page_sized(
        &mut self,
        jpeg: &[u8],
        size: ScanPageSize,
        dpi: u32,
        lines: &[OcrLine],
    ) -> Result<(), String> {
        self.add_page(jpeg, lines, |wf, hf| match size.points() {
            Some((w, h)) => {
                let (pw, ph) = if wf > hf { (h, w) } else { (w, h) };
                (pw, ph, (pw / wf).min(ph / hf))
            }
            None if dpi == 0 => {
                let pw = 595.0f32;
                (pw, pw * hf / wf, pw / wf)
            }
            None => {
                let sc = 72.0 / dpi.clamp(72, 600) as f32;
                (wf * sc, hf * sc, sc)
            }
        })
    }

    /// One page: `layout` maps the picture's pixel size to (page width, page height, scale) in points; the picture is centred.
    fn add_page(
        &mut self,
        jpeg: &[u8],
        lines: &[OcrLine],
        layout: impl FnOnce(f32, f32) -> (f32, f32, f32),
    ) -> Result<(), String> {
        let (w, h, comps) = jpeg_info(jpeg)?;
        let cs = match comps {
            1 => "DeviceGray",
            3 => "DeviceRGB",
            _ => return Err("only gray and RGB JPEGs are supported".into()),
        };
        let (wf, hf) = (w as f32, h as f32);
        let (pw, ph, sc) = layout(wf, hf);
        let (iw, ih) = (wf * sc, hf * sc);
        let (ox, oy) = ((pw - iw) / 2.0, (ph - ih) / 2.0);

        let mut image = Stream::new(
            dictionary! { "Type" => "XObject", "Subtype" => "Image", "Width" => w as i64, "Height" => h as i64, "ColorSpace" => cs, "BitsPerComponent" => 8, "Filter" => "DCTDecode" },
            jpeg.to_vec(),
        );
        image.allows_compression = false;
        let image_id = self.doc.add_object(image);

        let mut content = format!(
            "q {} 0 0 {} {} {} cm /Im0 Do Q\n",
            f2(iw),
            f2(ih),
            f2(ox),
            f2(ph - oy - ih)
        )
        .into_bytes();
        let mut fonts = Dictionary::new();
        for l in lines {
            let text = l.text.trim();
            if text.is_empty() {
                continue;
            }
            let size = (((l.b - l.t) as f32) * sc * 0.82).clamp(4.0, 60.0);
            let x = ox + l.l as f32 * sc;
            let y = ph - (oy + l.b as f32 * sc) + size * 0.2;
            if is_latin(text) {
                let f = self.helvetica();
                fonts.set("F1", Object::Reference(f));
                content.extend(
                    format!("BT 3 Tr /F1 {} Tf {} {} Td (", f2(size), f2(x), f2(y)).bytes(),
                );
                content.extend(literal(text));
                content.extend(b") Tj ET\n");
            } else {
                let mut hex = String::new();
                let mut n = 0usize;
                for ch in text.chars() {
                    let next = self.codes.len() as u32 + 1;
                    let code = *self.codes.entry(ch as u32).or_insert(next);
                    if code <= 0xFFFF {
                        hex += &format!("{code:04X}");
                        n += 1;
                    }
                }
                if n == 0 {
                    continue;
                }
                let f = self.unicode_font();
                fonts.set("OcrF", Object::Reference(f));
                let width = (l.r - l.l) as f32 * sc;
                let hs = (width / (n as f32 * size) * 100.0).clamp(5.0, 400.0);
                content.extend(
                    format!(
                        "q BT 3 Tr /OcrF {} Tf {} Tz {} {} Td <{hex}> Tj ET Q\n",
                        f2(size),
                        f2(hs),
                        f2(x),
                        f2(y)
                    )
                    .bytes(),
                );
            }
        }
        let contents = self.doc.add_object(Stream::new(Dictionary::new(), content));
        let mut res = dictionary! { "XObject" => dictionary! { "Im0" => image_id } };
        if !fonts.is_empty() {
            res.set("Font", Object::Dictionary(fonts));
        }
        let page = self.doc.add_object(dictionary! {
            "Type" => "Page", "Parent" => self.pages_id,
            "MediaBox" => vec![0.into(), 0.into(), Object::from(pw), Object::from(ph)],
            "Resources" => res, "Contents" => contents,
        });
        self.kids.push(page);
        Ok(())
    }

    /// ToUnicode CMap for every character used so far (shared by all pages).
    fn cmap(&self) -> String {
        let mut sb = String::from("/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n/CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n/CMapName /Adobe-Identity-UCS def\n/CMapType 2 def\n1 begincodespacerange\n<0000> <FFFF>\nendcodespacerange\n");
        let mut entries: Vec<(u32, u32)> =
            self.codes.iter().map(|(&cp, &code)| (code, cp)).collect();
        entries.sort();
        for chunk in entries.chunks(100) {
            sb += &format!("{} beginbfchar\n", chunk.len());
            for &(code, cp) in chunk {
                let ch = char::from_u32(cp).unwrap_or('\u{FFFD}');
                let utf16: String = ch
                    .encode_utf16(&mut [0; 2])
                    .iter()
                    .map(|u| format!("{u:04X}"))
                    .collect();
                sb += &format!("<{code:04X}> <{utf16}>\n");
            }
            sb += "endbfchar\n";
        }
        sb + "endcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n"
    }

    /// Finishes the document and returns the PDF bytes.
    pub fn finish(mut self) -> Result<Vec<u8>, String> {
        if let Some((font, tou)) = self.unicode_font {
            let stream = Stream::new(Dictionary::new(), self.cmap().into_bytes());
            self.doc.objects.insert(tou, Object::Stream(stream));
            if let Ok(Object::Dictionary(f)) = self.doc.get_object_mut(font) {
                f.set("ToUnicode", Object::Reference(tou));
            }
        }
        let kids: Vec<Object> = self.kids.iter().map(|&k| Object::Reference(k)).collect();
        let n = kids.len() as i64;
        self.doc.objects.insert(
            self.pages_id,
            Object::Dictionary(dictionary! { "Type" => "Pages", "Kids" => kids, "Count" => n }),
        );
        let catalog = self
            .doc
            .add_object(dictionary! { "Type" => "Catalog", "Pages" => self.pages_id });
        self.doc.trailer.set("Root", Object::Reference(catalog));
        let mut out = Vec::new();
        self.doc.save_to(&mut out).map_err(err)?;
        Ok(out)
    }
}

// ------------------------------------------------------------------ embedded images (recompression)

/// An image XObject found in a PDF.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImageInfo {
    /// Object number; pass it to [`PdfImages::pixels`] and [`PdfImages::replace`].
    pub id: u32,
    pub width: u32,
    pub height: u32,
    /// True when the stream is a JPEG file, false for raw 8-bit pixels.
    pub jpeg: bool,
    /// 1 (gray) or 3 (RGB).
    pub comps: u32,
    /// False for masks, stencils, images with a soft mask, `/Decode` arrays, indexed or CMYK colour and anything else that could not be
    /// swapped for a plain JPEG without changing how the page looks.
    pub recompressible: bool,
}

/// Pixels of an image: the JPEG file itself, or raw interleaved 8-bit samples (`width * height * comps` bytes).
#[derive(Debug, Clone)]
pub struct ImagePixels {
    pub width: u32,
    pub height: u32,
    pub comps: u32,
    pub jpeg: bool,
    pub data: Vec<u8>,
}

/// Lists the images of a PDF and swaps them for recompressed JPEGs, leaving text, vectors and links untouched.
pub struct PdfImages {
    doc: Document,
    ids: BTreeMap<u32, ObjectId>,
    infos: Vec<ImageInfo>,
}

fn color_comps(doc: &Document, dict: &Dictionary) -> Option<u32> {
    match dict.get(b"ColorSpace").ok().map(|o| deref(doc, o))? {
        Object::Name(n) => match n.as_slice() {
            b"DeviceGray" | b"CalGray" => Some(1),
            b"DeviceRGB" | b"CalRGB" => Some(3),
            _ => None,
        },
        Object::Array(a) => match a.first().map(|o| deref(doc, o)) {
            Some(Object::Name(n)) if n == b"ICCBased" => {
                let Some(Object::Stream(s)) = a.get(1).map(|o| deref(doc, o)) else {
                    return None;
                };
                match s.dict.get(b"N").ok().and_then(as_i64) {
                    Some(1) => Some(1),
                    Some(3) => Some(3),
                    _ => None,
                }
            }
            Some(Object::Name(n)) if n == b"CalGray" => Some(1),
            Some(Object::Name(n)) if n == b"CalRGB" => Some(3),
            _ => None,
        },
        _ => None,
    }
}

/// The JPEG file of a stream filtered by DCTDecode, possibly wrapped in ASCII85, Flate or LZW (as some producers write it).
fn jpeg_of(s: &Stream) -> Option<Vec<u8>> {
    let filters: Vec<Vec<u8>> = s.filters().ok()?.iter().map(|n| n.to_vec()).collect();
    if filters.last().map(|f| f.as_slice()) != Some(b"DCTDecode") {
        return None;
    }
    let wrappers = &filters[..filters.len() - 1];
    if wrappers.is_empty() {
        return Some(s.content.clone());
    }
    if !wrappers.iter().all(|f| {
        matches!(
            f.as_slice(),
            b"FlateDecode" | b"LZWDecode" | b"ASCII85Decode"
        )
    }) {
        return None;
    }
    let mut copy = s.clone();
    copy.dict.set(
        "Filter",
        Object::Array(wrappers.iter().map(|f| Object::Name(f.clone())).collect()),
    );
    copy.dict.remove(b"DecodeParms");
    copy.decompressed_content_with_limit(MAX_PICTURE).ok()
}

fn describe_image(doc: &Document, id: ObjectId) -> Option<ImageInfo> {
    let Ok(Object::Stream(s)) = doc.get_object(id) else {
        return None;
    };
    let dict = &s.dict;
    let int = |k: &[u8]| {
        dict.get(k)
            .ok()
            .map(|o| deref(doc, o))
            .and_then(as_i64)
            .unwrap_or(0)
            .max(0) as u32
    };
    let (width, height) = (int(b"Width"), int(b"Height"));
    let flag = |k: &[u8]| {
        matches!(
            dict.get(k).ok().map(|o| deref(doc, o)),
            Some(Object::Boolean(true))
        )
    };
    let masked =
        flag(b"ImageMask") || dict.has(b"SMask") || dict.has(b"Mask") || dict.has(b"Decode");
    let filters: Vec<Vec<u8>> = s
        .filters()
        .map(|f| f.iter().map(|n| n.to_vec()).collect())
        .unwrap_or_default();
    let jpeg_bytes = jpeg_of(s);
    let jpeg = jpeg_bytes.is_some();
    let raw_filters = filters.iter().all(|f| {
        matches!(
            f.as_slice(),
            b"FlateDecode" | b"LZWDecode" | b"ASCII85Decode"
        )
    });
    let tiff_predictor = dict
        .get(b"DecodeParms")
        .ok()
        .map(|o| deref(doc, o))
        .and_then(|o| o.as_dict().ok())
        .and_then(|d| d.get(b"Predictor").ok())
        .and_then(as_i64)
        == Some(2);
    let (comps, ok) = if jpeg {
        match jpeg_bytes.as_deref().map(jpeg_info) {
            Some(Ok((_, _, c @ (1 | 3)))) => (c as u32, true),
            _ => (0, false),
        }
    } else if raw_filters && !tiff_predictor && int(b"BitsPerComponent") == 8 {
        match color_comps(doc, dict) {
            Some(c) => (c, true),
            None => (0, false),
        }
    } else {
        (0, false)
    };
    Some(ImageInfo {
        id: id.0,
        width,
        height,
        jpeg,
        comps,
        recompressible: ok && !masked && width > 0 && height > 0,
    })
}

fn find_images(
    doc: &Document,
    res: &Dictionary,
    depth: usize,
    seen: &mut std::collections::BTreeSet<ObjectId>,
    out: &mut Vec<ObjectId>,
) {
    for (_, v) in sub_dict(doc, res, b"XObject").iter() {
        let Object::Reference(id) = v else { continue };
        if !seen.insert(*id) {
            continue;
        }
        let Ok(Object::Stream(s)) = doc.get_object(*id) else {
            continue;
        };
        match s.dict.get(b"Subtype").ok().and_then(|o| o.as_name().ok()) {
            Some(b"Image") => out.push(*id),
            Some(b"Form") if depth < 3 => find_images(
                doc,
                &sub_dict(doc, &s.dict, b"Resources"),
                depth + 1,
                seen,
                out,
            ),
            _ => {}
        }
    }
}

impl PdfImages {
    pub fn open(bytes: &[u8]) -> Result<Self, String> {
        let doc = load(bytes)?;
        let mut seen = std::collections::BTreeSet::new();
        let mut found = Vec::new();
        for id in doc.get_pages().values() {
            let page = flat_page(&doc, *id)?;
            find_images(
                &doc,
                &sub_dict(&doc, &page, b"Resources"),
                0,
                &mut seen,
                &mut found,
            );
        }
        let ids = found.iter().map(|id| (id.0, *id)).collect();
        let infos = found
            .iter()
            .filter_map(|id| describe_image(&doc, *id))
            .collect();
        Ok(PdfImages { doc, ids, infos })
    }

    pub fn images(&self) -> &[ImageInfo] {
        &self.infos
    }

    fn info(&self, id: u32) -> Result<&ImageInfo, String> {
        self.infos
            .iter()
            .find(|i| i.id == id)
            .ok_or_else(|| format!("image {id} not found"))
    }

    pub fn pixels(&self, id: u32) -> Result<ImagePixels, String> {
        let info = self.info(id)?.clone();
        let Ok(Object::Stream(s)) = self.doc.get_object(self.ids[&id]) else {
            return Err("not an image".into());
        };
        let data = if info.jpeg {
            jpeg_of(s).ok_or("unreadable JPEG stream")?
        } else {
            let mut d = s
                .decompressed_content_with_limit(MAX_PICTURE)
                .map_err(err)?;
            let need = info.width as usize * info.height as usize * info.comps as usize;
            if d.len() < need {
                return Err("image data is shorter than its size".into());
            }
            d.truncate(need);
            d
        };
        Ok(ImagePixels {
            width: info.width,
            height: info.height,
            comps: info.comps,
            jpeg: info.jpeg,
            data,
        })
    }

    /// Replaces the image by `jpeg` (gray or RGB, any size); the page keeps showing it in the same place.
    pub fn replace(&mut self, id: u32, jpeg: &[u8]) -> Result<(), String> {
        if !self.info(id)?.recompressible {
            return Err("this image cannot be replaced safely".into());
        }
        let (w, h, comps) = jpeg_info(jpeg)?;
        let cs = match comps {
            1 => "DeviceGray",
            3 => "DeviceRGB",
            _ => return Err("only gray and RGB JPEGs are supported".into()),
        };
        let Ok(Object::Stream(s)) = self.doc.get_object_mut(self.ids[&id]) else {
            return Err("not an image".into());
        };
        s.dict.remove(b"DecodeParms");
        s.dict.remove(b"Decode");
        s.dict.set("Width", w as i64);
        s.dict.set("Height", h as i64);
        s.dict.set("ColorSpace", cs);
        s.dict.set("BitsPerComponent", 8);
        s.dict.set("Filter", "DCTDecode");
        s.set_content(jpeg.to_vec());
        s.allows_compression = false;
        if let Some(i) = self.infos.iter_mut().find(|i| i.id == id) {
            (i.width, i.height, i.jpeg, i.comps) = (w, h, true, comps as u32);
        }
        Ok(())
    }

    pub fn save(self) -> Result<Vec<u8>, String> {
        save(self.doc)
    }
}

// ------------------------------------------------------------------ outline (bookmarks)

/// One bookmark.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutlineEntry {
    pub title: String,
    /// Zero-based page, or -1 when the target is missing or not in this document.
    pub page: i32,
    /// Nesting depth, 0 for top level.
    pub level: u32,
}

const PDFDOC_80: [char; 33] = [
    '\u{2022}', '\u{2020}', '\u{2021}', '\u{2026}', '\u{2014}', '\u{2013}', '\u{0192}', '\u{2044}',
    '\u{2039}', '\u{203A}', '\u{2212}', '\u{2030}', '\u{201E}', '\u{201C}', '\u{201D}', '\u{2018}',
    '\u{2019}', '\u{201A}', '\u{2122}', '\u{FB01}', '\u{FB02}', '\u{0141}', '\u{0152}', '\u{0160}',
    '\u{0178}', '\u{017D}', '\u{0131}', '\u{0142}', '\u{0153}', '\u{0161}', '\u{017E}', '\u{FFFD}',
    '\u{20AC}',
];

/// A PDF text string: UTF-16BE or UTF-8 with a byte order mark, otherwise PDFDocEncoding.
pub(crate) fn text_string(b: &[u8]) -> String {
    if b.starts_with(&[0xFE, 0xFF]) {
        let units: Vec<u16> = b[2..]
            .chunks_exact(2)
            .map(|c| u16::from_be_bytes([c[0], c[1]]))
            .collect();
        return String::from_utf16_lossy(&units);
    }
    if b.starts_with(&[0xEF, 0xBB, 0xBF]) {
        return String::from_utf8_lossy(&b[3..]).into_owned();
    }
    b.iter()
        .map(|&c| {
            if (0x80..=0xA0).contains(&c) {
                PDFDOC_80[(c - 0x80) as usize]
            } else {
                c as char
            }
        })
        .collect()
}

fn name_tree_lookup(doc: &Document, node: &Dictionary, key: &[u8], depth: usize) -> Option<Object> {
    if depth > 16 {
        return None;
    }
    if let Ok(Object::Array(names)) = node.get(b"Names").map(|o| deref(doc, o)) {
        for pair in names.chunks(2) {
            if let [Object::String(k, _), v] = pair {
                if k == key {
                    return Some(deref(doc, v).clone());
                }
            }
        }
    }
    if let Ok(Object::Array(kids)) = node.get(b"Kids").map(|o| deref(doc, o)) {
        for k in kids {
            if let Object::Dictionary(d) = deref(doc, k) {
                if let Some(v) = name_tree_lookup(doc, d, key, depth + 1) {
                    return Some(v);
                }
            }
        }
    }
    None
}

/// The destination array behind a named destination (old-style `/Dests` dictionary or the `/Names` tree).
fn named_destination(doc: &Document, catalog: &Dictionary, name: &[u8]) -> Option<Object> {
    if let Ok(Object::Dictionary(d)) = catalog.get(b"Dests").map(|o| deref(doc, o)) {
        if let Ok(v) = d.get(name) {
            return Some(deref(doc, v).clone());
        }
    }
    let names = match catalog.get(b"Names").map(|o| deref(doc, o)) {
        Ok(Object::Dictionary(d)) => d,
        _ => return None,
    };
    match names.get(b"Dests").map(|o| deref(doc, o)) {
        Ok(Object::Dictionary(tree)) => name_tree_lookup(doc, tree, name, 0),
        _ => None,
    }
}

fn dest_page(
    doc: &Document,
    catalog: &Dictionary,
    dest: &Object,
    pages: &BTreeMap<ObjectId, usize>,
    depth: usize,
) -> i32 {
    if depth > 4 {
        return -1;
    }
    match deref(doc, dest) {
        Object::Array(a) => match a.first() {
            Some(Object::Reference(id)) => pages.get(id).map(|&i| i as i32).unwrap_or(-1),
            _ => -1,
        },
        Object::Dictionary(d) => d
            .get(b"D")
            .map(|o| dest_page(doc, catalog, o, pages, depth + 1))
            .unwrap_or(-1),
        Object::String(s, _) | Object::Name(s) => named_destination(doc, catalog, s)
            .map(|o| dest_page(doc, catalog, &o, pages, depth + 1))
            .unwrap_or(-1),
        _ => -1,
    }
}

/// Bookmarks in reading order, flattened with their depth.
pub fn outline(bytes: &[u8]) -> Result<Vec<OutlineEntry>, String> {
    let doc = load(bytes)?;
    let root = doc
        .trailer
        .get(b"Root")
        .map_err(err)?
        .as_reference()
        .map_err(err)?;
    let catalog = doc.get_dictionary(root).map_err(err)?.clone();
    let pages: BTreeMap<ObjectId, usize> = doc
        .get_pages()
        .values()
        .enumerate()
        .map(|(i, id)| (*id, i))
        .collect();
    let mut out = Vec::new();
    let Some(first) = catalog
        .get(b"Outlines")
        .ok()
        .and_then(|o| match deref(&doc, o) {
            Object::Dictionary(d) => d.get(b"First").ok().and_then(|f| f.as_reference().ok()),
            _ => None,
        })
    else {
        return Ok(out);
    };
    // Depth-first with an explicit stack of (item, level); `Next` siblings are pushed before children so order is preserved.
    let mut seen = std::collections::BTreeSet::new();
    let mut stack: Vec<(ObjectId, u32)> = vec![(first, 0)];
    while let Some((id, level)) = stack.pop() {
        if !seen.insert(id) || out.len() >= 10_000 || level > 32 {
            continue;
        }
        let Ok(item) = doc.get_dictionary(id) else {
            continue;
        };
        let title = match item.get(b"Title").map(|o| deref(&doc, o)) {
            Ok(Object::String(s, _)) => text_string(s),
            _ => String::new(),
        };
        let target = item.get(b"Dest").ok().cloned().or_else(|| {
            match item.get(b"A").map(|o| deref(&doc, o)) {
                Ok(Object::Dictionary(a))
                    if a.get(b"S").ok().and_then(|s| s.as_name().ok()) == Some(b"GoTo") =>
                {
                    a.get(b"D").ok().cloned()
                }
                _ => None,
            }
        });
        let page = target
            .map(|t| dest_page(&doc, &catalog, &t, &pages, 0))
            .unwrap_or(-1);
        out.push(OutlineEntry {
            title: if title.is_empty() {
                "(untitled)".into()
            } else {
                title
            },
            page,
            level,
        });
        if let Ok(Object::Reference(next)) = item.get(b"Next") {
            stack.push((*next, level));
        }
        if let Ok(Object::Reference(child)) = item.get(b"First") {
            stack.push((*child, level + 1));
        }
    }
    Ok(out)
}

/// A link on a page: its box on the page as shown (0..1, origin top left) and where it goes, either a web or mail address
/// (`uri`) or a page of this file (`page`, zero-based; -1 when the link is not inside the file).
#[derive(Debug, Clone, PartialEq)]
pub struct PageLink {
    pub page: usize,
    pub rect: (f32, f32, f32, f32),
    pub uri: String,
    pub target: i32,
}

impl PageView {
    /// A point in page space as shown (0..1, origin top left): the inverse of [`PageView::at`].
    pub(crate) fn shown(&self, px: f32, py: f32) -> (f32, f32) {
        let (x1, y1) = (self.x0 + self.w, self.y0 + self.h);
        let (w, h) = (self.w.max(1e-3), self.h.max(1e-3));
        match self.rot {
            90 => ((py - self.y0) / h, (px - self.x0) / w),
            180 => ((x1 - px) / w, (py - self.y0) / h),
            270 => ((y1 - py) / h, (x1 - px) / w),
            _ => ((px - self.x0) / w, (y1 - py) / h),
        }
    }
}

/// Every link annotation of the file, page by page. Only http, https and mailto addresses are given as `uri`, so a viewer
/// never opens a file, a script or an app link from a PDF.
pub fn page_links(bytes: &[u8]) -> Result<Vec<PageLink>, String> {
    let doc = load(bytes)?;
    let root = doc
        .trailer
        .get(b"Root")
        .map_err(err)?
        .as_reference()
        .map_err(err)?;
    let catalog = doc.get_dictionary(root).map_err(err)?.clone();
    let ids: Vec<ObjectId> = doc.get_pages().values().copied().collect();
    let pages: BTreeMap<ObjectId, usize> = ids.iter().enumerate().map(|(i, id)| (*id, i)).collect();
    let mut out = Vec::new();
    for (pi, id) in ids.iter().enumerate() {
        let Ok(page) = flat_page(&doc, *id) else {
            continue;
        };
        let view = PageView::of(&doc, &page);
        let Ok(Object::Array(annots)) = page.get(b"Annots").map(|o| deref(&doc, o)) else {
            continue;
        };
        for a in annots.iter().take(5000) {
            let Object::Dictionary(a) = deref(&doc, a) else {
                continue;
            };
            if a.get(b"Subtype").ok().and_then(|s| s.as_name().ok()) != Some(b"Link") {
                continue;
            }
            let r: Vec<f32> = match a.get(b"Rect").map(|o| deref(&doc, o)) {
                Ok(Object::Array(v)) => v.iter().filter_map(|o| number(deref(&doc, o))).collect(),
                _ => continue,
            };
            if r.len() != 4 || r.iter().any(|v| !v.is_finite()) {
                continue;
            }
            let (ua, va) = view.shown(r[0], r[1]);
            let (ub, vb) = view.shown(r[2], r[3]);
            let rect = (
                ua.min(ub).clamp(0.0, 1.0),
                va.min(vb).clamp(0.0, 1.0),
                ua.max(ub).clamp(0.0, 1.0),
                va.max(vb).clamp(0.0, 1.0),
            );
            if rect.2 - rect.0 < 1e-4 || rect.3 - rect.1 < 1e-4 {
                continue;
            }
            let action = match a.get(b"A").map(|o| deref(&doc, o)) {
                Ok(Object::Dictionary(d)) => Some(d.clone()),
                _ => None,
            };
            let (mut uri, mut target) = (String::new(), -1);
            match action
                .as_ref()
                .and_then(|d| d.get(b"S").ok().and_then(|s| s.as_name().ok()))
            {
                Some(b"URI") => {
                    if let Some(Object::String(s, _)) = action
                        .as_ref()
                        .and_then(|d| d.get(b"URI").ok())
                        .map(|o| deref(&doc, o))
                    {
                        let s = text_string(s).trim().to_string();
                        let lower = s.to_ascii_lowercase();
                        if ["http://", "https://", "mailto:"]
                            .iter()
                            .any(|p| lower.starts_with(p))
                            && !s.chars().any(|c| c.is_control())
                        {
                            uri = s;
                        }
                    }
                }
                Some(b"GoTo") => {
                    if let Some(d) = action.as_ref().and_then(|d| d.get(b"D").ok()) {
                        target = dest_page(&doc, &catalog, d, &pages, 0);
                    }
                }
                Some(_) => {}
                None => {
                    if let Ok(d) = a.get(b"Dest") {
                        target = dest_page(&doc, &catalog, d, &pages, 0);
                    }
                }
            }
            if !uri.is_empty() || target >= 0 {
                out.push(PageLink {
                    page: pi,
                    rect,
                    uri,
                    target,
                });
            }
        }
    }
    Ok(out)
}

/// Header and footer text for [`header_footer`]. Each of the six places takes a template where `{page}`, `{pages}`, `{date}`
/// and `{bates}` are filled in for every page; an empty template draws nothing there.
#[derive(Debug, Clone, Default)]
pub struct HeaderFooter {
    /// Top left, top centre, top right, bottom left, bottom centre, bottom right.
    pub places: [String; 6],
    /// Text size in points (0 = follows the page, 9 pt on A4).
    pub size: f32,
    /// Distance from the edge as shown, in points (0 = 28 pt).
    pub margin: f32,
    pub rgb: u32,
    /// Zero-based pages that get the text; empty = every page.
    pub pages: Vec<usize>,
    /// The number shown as `{page}` on the first page of the file.
    pub first_number: i64,
    /// Bates numbering: `{bates}` is prefix + the number padded to `bates_digits` + suffix, counting from `bates_start`.
    pub bates_prefix: String,
    pub bates_suffix: String,
    pub bates_start: i64,
    pub bates_digits: u32,
    /// What `{date}` shows (the app passes the local date in the user's format).
    pub date: String,
}

/// Draws headers, footers, page numbers and Bates numbers on the pages as shown: inside the crop box and upright on pages
/// turned by /Rotate. Bates numbers count only the pages that get the text.
pub fn header_footer(bytes: &[u8], hf: &HeaderFooter) -> Result<Vec<u8>, String> {
    if hf.places.iter().all(|p| p.trim().is_empty()) {
        return Err("Nothing to add".into());
    }
    let mut doc = load(bytes)?;
    let views = page_views(&doc);
    let wanted: std::collections::BTreeSet<usize> = hf.pages.iter().copied().collect();
    let rgb = [(hf.rgb >> 16) & 255, (hf.rgb >> 8) & 255, hf.rgb & 255]
        .map(|c| f2(c as f32 / 255.0))
        .join(" ");
    let mut bates = hf.bates_start;
    overlay_doc(&mut doc, Some("Helvetica"), |_, _, i, total| {
        if !wanted.is_empty() && !wanted.contains(&i) {
            return None;
        }
        let v = views.get(i)?;
        let (sw, sh) = v.shown_size();
        let size = if hf.size > 0.0 {
            hf.size.min(72.0)
        } else {
            (sw.min(sh) / 66.0).clamp(6.0, 20.0)
        };
        let margin = if hf.margin > 0.0 {
            hf.margin.min(sh / 3.0)
        } else {
            28.0f32.min(sh / 10.0)
        };
        let number = format!("{}", hf.first_number + i as i64);
        let bates_text = format!(
            "{}{:0width$}{}",
            hf.bates_prefix,
            bates,
            hf.bates_suffix,
            width = hf.bates_digits.min(20) as usize
        );
        bates += 1;
        let ((rx, ry), (ux, uy)) = v.axes();
        let mut content = format!("q {rgb} rg BT /DocF {} Tf\n", f2(size)).into_bytes();
        for (slot, template) in hf.places.iter().enumerate() {
            let text: String = template
                .replace("{page}", &number)
                .replace("{pages}", &(hf.first_number + total as i64 - 1).to_string())
                .replace("{date}", &hf.date)
                .replace("{bates}", &bates_text)
                .chars()
                .filter(|c| !c.is_control())
                .map(|c| if c as u32 > 255 { '?' } else { c })
                .take(300)
                .collect();
            if text.trim().is_empty() {
                continue;
            }
            let tw = crate::pdf_annot::text_w(&text, false) * size;
            // Position on the page as shown, in points from the top left, of the start of the baseline.
            let x = match slot % 3 {
                0 => margin,
                1 => (sw - tw) / 2.0,
                _ => sw - margin - tw,
            };
            let y = if slot < 3 {
                margin + size * 0.8
            } else {
                sh - margin
            };
            let (ox, oy) = v.at(x / sw, y / sh);
            let m = [rx, ry, ux, uy, ox, oy].map(f2).join(" ");
            content.extend(format!("{m} Tm ").into_bytes());
            content.push(b'(');
            content.extend(literal(&text));
            content.extend(b") Tj\n");
        }
        content.extend(b"ET Q\n");
        Some(Overlay {
            content,
            ..Default::default()
        })
    })?;
    save(doc)
}

// ------------------------------------------------------------------ page insertion, splitting, optimising

/// Inserts pages of `other` (zero-based `pages`, empty = all of them) into this document before page `at`
/// (`at` = page count appends). The inserted pages keep their size and rotation.
pub fn insert_pages(
    bytes: &[u8],
    other: &[u8],
    at: usize,
    pages: &[usize],
) -> Result<Vec<u8>, String> {
    let mine = page_count(bytes)?;
    let theirs = page_count(other)?;
    if at > mine {
        return Err(format!("page {} does not exist", at + 1));
    }
    let take: Vec<usize> = if pages.is_empty() {
        (0..theirs).collect()
    } else {
        pages.to_vec()
    };
    for &p in &take {
        if p >= theirs {
            return Err(format!("page {} does not exist in the other PDF", p + 1));
        }
    }
    if take.is_empty() {
        return Err("No pages to insert".into());
    }
    // Merge first (page numbers of the other document follow this one's), then pick the final order.
    let merged = merge(&[bytes.to_vec(), other.to_vec()])?;
    let mut edits: Vec<PageEdit> = (0..at)
        .map(|i| PageEdit {
            src: Some(i),
            rotation: 0,
        })
        .collect();
    edits.extend(take.iter().map(|&p| PageEdit {
        src: Some(mine + p),
        rotation: 0,
    }));
    edits.extend((at..mine).map(|i| PageEdit {
        src: Some(i),
        rotation: 0,
    }));
    organize(&merged, &edits)
}

/// Inserts `count` blank pages before page `at` (page count = append). A blank page takes the size of the page
/// before it, or A4 at the start.
pub fn insert_blank_pages(bytes: &[u8], at: usize, count: usize) -> Result<Vec<u8>, String> {
    let n = page_count(bytes)?;
    if at > n {
        return Err(format!("page {} does not exist", at + 1));
    }
    if count == 0 {
        return Err("No pages to insert".into());
    }
    let mut edits: Vec<PageEdit> = (0..at)
        .map(|i| PageEdit {
            src: Some(i),
            rotation: 0,
        })
        .collect();
    edits.extend((0..count).map(|_| PageEdit {
        src: None,
        rotation: 0,
    }));
    edits.extend((at..n).map(|i| PageEdit {
        src: Some(i),
        rotation: 0,
    }));
    organize(bytes, &edits)
}

/// Splits into consecutive parts of at most `every` pages each (the last part may be shorter).
pub fn split_every(bytes: &[u8], every: usize) -> Result<Vec<Vec<u8>>, String> {
    if every == 0 {
        return Err("Split size must be at least one page".into());
    }
    let n = page_count(bytes)?;
    if n == 0 {
        return Err("This PDF has no pages".into());
    }
    // Read the file once. Each part takes only the objects its pages use, so a part costs as much as its own pages
    // (copying or reading the whole file for each part took minutes for a long file). A file with a form keeps the
    // slower whole copy, so the fields stay linked to their widgets.
    let doc = load(bytes)?;
    let order: Vec<ObjectId> = doc.get_pages().values().copied().collect();
    let has_form = doc.catalog().map(|c| c.has(b"AcroForm")).unwrap_or(false);
    (0..n)
        .step_by(every)
        .map(|start| {
            let range = start..(start + every).min(n);
            if has_form {
                organize_doc(
                    doc.clone(),
                    &range
                        .map(|i| PageEdit {
                            src: Some(i),
                            rotation: 0,
                        })
                        .collect::<Vec<_>>(),
                )
            } else {
                extract_pages(&doc, &order[range], &order)
            }
        })
        .collect()
}

/// A new file with only `ids` (in that order) and the objects they use. Links to pages that are not copied become
/// null, and the /Parent and annotation /P back references are dropped, so no other page comes along.
fn extract_pages(
    doc: &Document,
    ids: &[ObjectId],
    all_pages: &[ObjectId],
) -> Result<Vec<u8>, String> {
    let keep: std::collections::BTreeSet<ObjectId> = ids.iter().copied().collect();
    let other_pages: std::collections::BTreeSet<ObjectId> = all_pages
        .iter()
        .copied()
        .filter(|id| !keep.contains(id))
        .collect();
    let mut out = Document::with_version(doc.version.clone());
    out.objects.clear();
    let mut map: BTreeMap<ObjectId, ObjectId> = BTreeMap::new();
    let mut next = 1u32;
    let mut queue: Vec<ObjectId> = Vec::new();
    let mut id_for = |id: ObjectId,
                      map: &mut BTreeMap<ObjectId, ObjectId>,
                      queue: &mut Vec<ObjectId>|
     -> ObjectId {
        *map.entry(id).or_insert_with(|| {
            queue.push(id);
            next += 1;
            (next - 1, 0)
        })
    };
    fn walk(o: &mut Object, f: &mut dyn FnMut(ObjectId) -> Option<ObjectId>) {
        match o {
            Object::Reference(r) => match f(*r) {
                Some(n) => *r = n,
                None => *o = Object::Null,
            },
            Object::Array(a) => a.iter_mut().for_each(|x| walk(x, f)),
            Object::Dictionary(d) => d.iter_mut().for_each(|(_, v)| walk(v, f)),
            Object::Stream(s) => s.dict.iter_mut().for_each(|(_, v)| walk(v, f)),
            _ => {}
        }
    }
    let mut kids = Vec::new();
    for id in ids {
        let mut page = flat_page(doc, *id)?;
        page.remove(b"Parent");
        let new_id = id_for(*id, &mut map, &mut queue);
        queue.retain(|q| q != id);
        let mut obj = Object::Dictionary(page);
        walk(&mut obj, &mut |r| {
            if other_pages.contains(&r) {
                None
            } else {
                Some(id_for(r, &mut map, &mut queue))
            }
        });
        out.objects.insert(new_id, obj);
        kids.push(new_id);
    }
    while let Some(old) = queue.pop() {
        let new_id = map[&old];
        let mut obj = doc.get_object(old).cloned().unwrap_or(Object::Null);
        if let Object::Dictionary(d) = &mut obj {
            if d.get(b"Type").ok().and_then(|t| t.as_name().ok()) == Some(b"Annot")
                || d.has(b"Subtype") && d.has(b"Rect")
            {
                d.remove(b"P");
            }
        }
        walk(&mut obj, &mut |r| {
            if other_pages.contains(&r) {
                None
            } else {
                Some(id_for(r, &mut map, &mut queue))
            }
        });
        out.objects.insert(new_id, obj);
    }
    let pages_new = (next, 0);
    let cat = (next + 1, 0);
    for k in &kids {
        if let Some(Object::Dictionary(d)) = out.objects.get_mut(k) {
            d.set("Parent", Object::Reference(pages_new));
        }
    }
    out.objects.insert(pages_new, Object::Dictionary(dictionary! { "Type" => "Pages", "Kids" => kids.iter().map(|k| Object::Reference(*k)).collect::<Vec<_>>(), "Count" => kids.len() as i64 }));
    out.objects.insert(
        cat,
        Object::Dictionary(dictionary! { "Type" => "Catalog", "Pages" => pages_new }),
    );
    out.trailer.set("Root", Object::Reference(cat));
    out.max_id = next + 1;
    save(out)
}

/// Bates numbering: `prefix` + zero-padded number + `suffix` at the bottom right of every page, counting from `start`.
/// A thin wrapper over [`header_footer`] so the placement, rotation and crop-box handling stay in one place.
pub fn bates_numbering(
    bytes: &[u8],
    prefix: &str,
    start: i64,
    digits: u32,
    suffix: &str,
) -> Result<Vec<u8>, String> {
    let hf = HeaderFooter {
        places: [
            String::new(),
            String::new(),
            String::new(),
            String::new(),
            String::new(),
            "{bates}".into(),
        ],
        bates_prefix: prefix.into(),
        bates_suffix: suffix.into(),
        bates_start: start,
        bates_digits: digits.clamp(1, 20),
        ..Default::default()
    };
    header_footer(bytes, &hf)
}

/// Structural optimisation: compresses every stream that is not already compressed, drops unreferenced objects and
/// renumbers. Text, vectors, annotations and form fields are untouched (image recompression is the app's compress tool).
pub fn optimize(bytes: &[u8]) -> Result<Vec<u8>, String> {
    let mut doc = load(bytes)?;
    doc.compress();
    save(doc)
}
