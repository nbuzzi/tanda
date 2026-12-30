//! `--llvm` runs a `clang`: which one, and what it leaves behind.
#![cfg(all(target_os = "linux", target_arch = "x86_64"))]
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, Output};

fn tanda(folder: &Path, path: &str, clang: Option<&str>, temp: &Path) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_tanda"));
    command.args(["--llvm", "-e", "1 + 2"]).current_dir(folder).env("PATH", path).env("TMPDIR", temp).env_remove("TANDA_CLANG");
    if let Some(clang) = clang {
        command.env("TANDA_CLANG", clang);
    }
    command.output().unwrap()
}

fn said(out: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr))
}

/// A `clang` that only says that it ran
fn planted(folder: &Path) {
    let clang = folder.join("clang");
    std::fs::write(&clang, "#!/bin/sh\necho ran > \"$(dirname \"$0\")/ran\"\nexit 1\n").unwrap();
    std::fs::set_permissions(&clang, std::fs::Permissions::from_mode(0o755)).unwrap();
}

#[test]
fn without_clang_it_is_an_error_that_says_so() {
    let (folder, empty, temp) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let out = tanda(folder.path(), empty.path().to_str().unwrap(), None, temp.path());
    assert!(!out.status.success(), "{}", said(&out));
    assert!(said(&out).contains("R009") && said(&out).contains("needs clang"), "{}", said(&out));
    let out = tanda(folder.path(), "", Some("clang"), temp.path());
    assert!(said(&out).contains("full path"), "{}", said(&out));
}

/// What the program may write into is not looked through, and neither are names that depend on where one stands.
#[test]
fn a_clang_of_the_project_is_not_run() {
    let (folder, temp) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let project = folder.path().canonicalize().unwrap();
    std::fs::create_dir(project.join("bin")).unwrap();
    planted(&project);
    planted(&project.join("bin"));
    let path = format!("{}:{}:.:bin:", project.display(), project.join("bin").display());
    let out = tanda(&project, &path, None, temp.path());
    assert!(said(&out).contains("needs clang"), "{}", said(&out));
    assert!(!project.join("ran").exists() && !project.join("bin/ran").exists());
}

#[test]
fn nothing_is_left_in_the_folder_for_temporary_files() {
    let (folder, temp) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    // One that fails, and the real one when it is named
    let tools = tempfile::tempdir().unwrap();
    planted(tools.path());
    let out = tanda(folder.path(), tools.path().to_str().unwrap(), None, temp.path());
    assert!(said(&out).contains("could not make the code"), "{}", said(&out));
    assert_eq!(std::fs::read_dir(temp.path()).unwrap().count(), 0);
    if let Ok(clang) = std::env::var("TANDA_CLANG") {
        let out = tanda(folder.path(), "/usr/bin:/bin", Some(&clang), temp.path());
        assert_eq!(said(&out), "3\n");
        assert_eq!(std::fs::read_dir(temp.path()).unwrap().count(), 0);
        assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 0);
    }
}
