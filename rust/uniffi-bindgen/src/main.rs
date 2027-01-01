//! UniFFI's own binding generator, with one change to the Kotlin that it writes: see `split`.

use std::path::{Path, PathBuf};

fn main() {
    uniffi::uniffi_bindgen_main();
    let args: Vec<String> = std::env::args().collect();
    let after = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1));
    if let (Some("kotlin"), Some(dir)) = (after("--language").map(String::as_str), after("--out-dir")) {
        for f in kotlin_in(Path::new(dir)) {
            if let Err(e) = std::fs::read_to_string(&f).and_then(|t| split(&t).map_or(Ok(()), |t| std::fs::write(&f, t))) {
                eprintln!("{}: {e}", f.display());
                std::process::exit(1);
            }
        }
    }
}

fn kotlin_in(dir: &Path) -> Vec<PathBuf> {
    let Ok(all) = std::fs::read_dir(dir) else { return Vec::new() };
    all.flatten().map(|e| e.path()).flat_map(|p| if p.is_dir() { kotlin_in(&p) } else if p.extension().is_some_and(|e| e == "kt") { vec![p] } else { Vec::new() }).collect()
}

/// Java makes a class for the interface of the library, and a method of a class has at most 64 KB: with more than about 1,760
/// functions in one interface no test on a computer can load the library. Half of them only give check numbers and are called once.
/// They go into an interface of their own. None: nothing to do.
fn split(text: &str) -> Option<String> {
    const MAIN: &str = "internal interface UniffiLib : Library {";
    const CHECK: &str = "private fun uniffiCheckApiChecksums(lib: UniffiLib) {";
    let name = text.split_once("loadIndirect<UniffiLib>(componentName = ")?.1.split_once(')')?.0;
    let (mut rest, mut sums) = (String::with_capacity(text.len()), String::new());
    let mut lines = text.split_inclusive('\n');
    while let Some(l) = lines.next() {
        if l.starts_with("    fun uniffi_") && l.contains("_checksum_") {
            sums += l;
            // Its end is on the same line or on the next one.
            if !l.contains("): Short") {
                sums += lines.next()?;
            }
        } else {
            rest += l;
        }
    }
    if sums.is_empty() || !rest.contains(MAIN) || !rest.contains(CHECK) {
        return None;
    }
    let own = format!("internal interface UniffiChecksums : Library {{\n{sums}}}\n\n{MAIN}");
    let check = format!("private fun uniffiCheckApiChecksums(@Suppress(\"UNUSED_PARAMETER\") main: UniffiLib) {{\n    val lib = loadIndirect<UniffiChecksums>(componentName = {name})");
    Some(rest.replacen(MAIN, &own, 1).replacen(CHECK, &check, 1))
}

#[cfg(test)]
mod tests {
    use super::split;

    #[test]
    fn the_check_numbers_get_an_interface_of_their_own() {
        let t = "internal interface UniffiLib : Library {\n    companion object {\n            loadIndirect<UniffiLib>(componentName = \"documents_ffi\")\n    }\n\
                 \x20   fun uniffi_x_fn_func_a(`p`: Int,\n    ): Unit\n    fun uniffi_x_checksum_func_a(\n    ): Short\n    fun ffi_x_contract_version(\n    ): Int\n    fun uniffi_x_checksum_func_b(): Short\n}\n\
                 private fun uniffiCheckApiChecksums(lib: UniffiLib) {\n    if (lib.uniffi_x_checksum_func_a() != 1.toShort()) {\n    }\n}\n";
        let want = "internal interface UniffiChecksums : Library {\n    fun uniffi_x_checksum_func_a(\n    ): Short\n    fun uniffi_x_checksum_func_b(): Short\n}\n\n\
                 internal interface UniffiLib : Library {\n    companion object {\n            loadIndirect<UniffiLib>(componentName = \"documents_ffi\")\n    }\n\
                 \x20   fun uniffi_x_fn_func_a(`p`: Int,\n    ): Unit\n    fun ffi_x_contract_version(\n    ): Int\n}\n\
                 private fun uniffiCheckApiChecksums(@Suppress(\"UNUSED_PARAMETER\") main: UniffiLib) {\n    val lib = loadIndirect<UniffiChecksums>(componentName = \"documents_ffi\")\n    if (lib.uniffi_x_checksum_func_a() != 1.toShort()) {\n    }\n}\n";
        assert_eq!(split(t).as_deref(), Some(want));
        assert_eq!(split(want), None);
        assert_eq!(split("package a\n"), None);
    }
}
