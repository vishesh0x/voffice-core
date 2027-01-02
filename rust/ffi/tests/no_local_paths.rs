//! The libraries that ship hold no folder of the computer that built them (`paths.sh`, used by `build-android.sh`).
#![cfg(unix)]
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn script() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../paths.sh")
}

fn folder(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("voffice paths {} {name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// Runs the script for a person whose home is `home`.
fn run(home: &Path, args: &[&str]) -> Output {
    Command::new("bash").arg(script()).args(args).env("HOME", home).env_remove("CARGO_HOME").env_remove("RUSTUP_HOME").env_remove("RUSTFLAGS").env_remove("CARGO_ENCODED_RUSTFLAGS").output().unwrap()
}

#[test]
fn a_library_with_a_local_path_is_refused() {
    let home = folder("check");
    let lib = home.join("lib.so");
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().unwrap();
    let bad = [
        format!("{}/.cargo/registry/src/index/rsa-0.10.0/src/private_key.rs", home.display()),
        "/home/other/.cargo/registry/src/index/rsa-0.10.0/src/lib.rs".into(),
        format!("{}/work/x.rs", home.display()),
        format!("{}/rust/ffi/src/lib.rs", root.display()),
    ];
    for b in bad {
        std::fs::write(&lib, format!("\x7fELF\0\0text\0{b}\0more")).unwrap();
        let o = run(&home, &["check", lib.to_str().unwrap()]);
        assert!(!o.status.success(), "{b}");
        assert!(String::from_utf8_lossy(&o.stderr).contains("lib.so"), "the message names the file");
    }
    std::fs::write(&lib, "\x7fELF\0/cargo/index/rsa-0.10.0/src/lib.rs\0/rustc/abc/library/core/src/str.rs\0core/src/sheet.rs\0").unwrap();
    assert!(run(&home, &["check", lib.to_str().unwrap()]).status.success());
    assert!(!run(&home, &["check", "/no/such/lib.so"]).status.success(), "a file that is not there is a fault too");
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn a_fault_names_the_crate_and_the_file_and_no_folder_of_the_person() {
    let home = folder("flags");
    let o = run(&home, &["flags"]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let flags = String::from_utf8(o.stdout).unwrap();
    let flags: Vec<&str> = flags.trim_end_matches('\n').split('\x1f').collect();
    for (at, want) in [(".cargo/registry/src/index-1/some-1.0.0/src", "/cargo/registry/src/index-1/some-1.0.0/src/main.rs"), ("my work/src", "/build/my work/src/main.rs")] {
        let src = home.join(at);
        std::fs::create_dir_all(&src).unwrap();
        std::fs::write(src.join("main.rs"), "fn main() { println!(\"{}\", file!()); }").unwrap();
        let out = home.join("prog");
        assert!(Command::new("rustc").args(&flags).args(["-O", "-C", "strip=symbols", "-o"]).arg(&out).arg(src.join("main.rs")).status().unwrap().success());
        assert_eq!(String::from_utf8(Command::new(&out).output().unwrap().stdout).unwrap().trim(), want);
        assert!(run(&home, &["check", out.to_str().unwrap()]).status.success());
    }
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn flags_of_the_person_stay() {
    let home = folder("own");
    let o = Command::new("bash").arg(script()).arg("flags").env("HOME", &home).env_remove("CARGO_ENCODED_RUSTFLAGS").env("RUSTFLAGS", "-C debuginfo=0").output().unwrap();
    assert!(String::from_utf8(o.stdout).unwrap().starts_with("-C\x1fdebuginfo=0\x1f--remap-path-prefix="));
    std::fs::remove_dir_all(home).unwrap();
}
