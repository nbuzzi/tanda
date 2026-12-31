//! What names this build of Tanda, for the code that is kept (`src/llvm.rs`): the SHA-256 of the sources of all crates, of what Cargo
//! was told to take for them, and of how they are compiled. Kept code is found again only by a build that has the same, so a changed pass
//! never runs what the one before it made. A file that is added where it does not have to be only makes code new.
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

fn files(path: &Path, all: &mut Vec<PathBuf>) {
    if path.is_dir() {
        for entry in std::fs::read_dir(path).expect("a folder of sources") {
            files(&entry.expect("a file of sources").path(), all);
        }
    } else {
        all.push(path.to_path_buf());
    }
}

fn main() {
    let own = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").expect("Cargo says it"));
    let crates = own.parent().expect("this crate is in `crates`");
    let root = crates.parent().expect("`crates` is in the workspace");
    let mut parts = vec![root.join("Cargo.toml"), root.join("Cargo.lock")];
    for entry in std::fs::read_dir(crates).expect("the crates") {
        let folder = entry.expect("a crate").path();
        parts.extend(["Cargo.toml", "build.rs", "src"].map(|name| folder.join(name)));
    }
    parts.retain(|part| part.exists());
    let mut all = vec![];
    for part in &parts {
        println!("cargo:rerun-if-changed={}", part.display());
        files(part, &mut all);
    }
    all.sort();

    let mut hash = Sha256::new();
    let mut add = |bytes: &[u8]| {
        hash.update((bytes.len() as u64).to_le_bytes());
        hash.update(bytes);
    };
    for file in &all {
        add(file.strip_prefix(root).expect("it is in the workspace").to_string_lossy().replace('\\', "/").as_bytes());
        add(&std::fs::read(file).expect("a file of sources"));
    }
    for name in ["TARGET", "PROFILE", "OPT_LEVEL", "DEBUG", "CARGO_CFG_TARGET_FEATURE"] {
        add(std::env::var(name).unwrap_or_default().as_bytes());
    }
    let rustc = std::env::var_os("RUSTC").expect("Cargo says it");
    add(&std::process::Command::new(rustc).arg("-vV").output().expect("the compiler of Rust").stdout);
    let name: String = hash.finalize().iter().map(|byte| format!("{byte:02x}")).collect();
    println!("cargo:rustc-env=TANDA_BUILD={name}");
}
