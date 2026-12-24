//! Builds `shapes.rs`, a library with functions of shapes that no library of the system has. Tests of other crates use it as well.
use std::path::PathBuf;
use std::sync::OnceLock;

/// The file of the library, built once in each process.
pub fn library() -> &'static PathBuf {
    static LIBRARY: OnceLock<(tempfile::TempDir, PathBuf)> = OnceLock::new();
    let build = || {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join(format!("{}shapes{}", std::env::consts::DLL_PREFIX, std::env::consts::DLL_SUFFIX));
        let source = concat!(env!("CARGO_MANIFEST_DIR"), "/../ffi/tests/library/shapes.rs");
        let mut rustc = std::process::Command::new(std::env::var_os("RUSTC").unwrap_or("rustc".into()));
        rustc.args(["--edition=2021", "--crate-name=shapes", "--crate-type=cdylib", "-O", source, "-o"]).arg(&file);
        assert!(rustc.status().unwrap().success());
        (dir, file)
    };
    &LIBRARY.get_or_init(build).1
}
