//! Builds `shapes.rs`, a library with functions of shapes that no library of the system has, `slow.rs` and `engine.rs`. Tests of other
//! crates use them as well.
#![allow(dead_code)]
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// The file of the library, built once in each process.
pub fn library() -> &'static PathBuf {
    static LIBRARY: Once = OnceLock::new();
    once(&LIBRARY, "shapes")
}

/// One with a function that closes it
pub fn engine() -> &'static PathBuf {
    static LIBRARY: Once = OnceLock::new();
    once(&LIBRARY, "engine")
}

type Once = OnceLock<(tempfile::TempDir, PathBuf)>;
fn once(library: &'static Once, name: &str) -> &'static PathBuf {
    let make = || {
        let dir = tempfile::tempdir().unwrap();
        let file = build(name, dir.path(), dir.path());
        (dir, file)
    };
    &library.get_or_init(make).1
}

/// Loading it waits until there is a file `out` in the folder `gate`. It says with a file `in` that it has begun.
pub fn slow(gate: &Path) -> PathBuf {
    build("slow", gate, gate)
}

fn build(name: &str, to: &Path, gate: &Path) -> PathBuf {
    let file = to.join(format!("{}{name}{}", std::env::consts::DLL_PREFIX, std::env::consts::DLL_SUFFIX));
    let source = format!("{}/../ffi/tests/library/{name}.rs", env!("CARGO_MANIFEST_DIR"));
    let mut rustc = std::process::Command::new(std::env::var_os("RUSTC").unwrap_or("rustc".into()));
    rustc.args(["--edition=2021", "--crate-name", name, "--crate-type=cdylib", "-O", &source, "-o"]).arg(&file).env("GATE", gate);
    assert!(rustc.status().unwrap().success());
    file
}
