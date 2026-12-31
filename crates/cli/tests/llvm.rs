//! `--llvm` runs a `clang`: which one, what it leaves behind, and what `--llvm-auto` keeps of it for the next run.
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

/// Runs `program` in `folder` with a folder for caches of its own, and gives what it printed.
fn auto(folder: &Path, caches: &Path, path: &str, program: &str, more: &[&str]) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_tanda"))
        .args(more)
        .args(["--llvm-auto", "-e", program])
        .current_dir(folder)
        .env("PATH", path)
        .env("XDG_CACHE_HOME", caches)
        .env_remove("TANDA_CLANG")
        .env("TANDA_CLANG", std::env::var_os("TANDA_CLANG").filter(|_| path != "/nowhere").unwrap_or_default())
        .output()
        .unwrap();
    said(&out)
}

fn kept(caches: &Path) -> Vec<std::path::PathBuf> {
    std::fs::read_dir(caches.join("tanda/code")).map_or_else(|_| vec![], |all| all.map(|f| f.unwrap().path()).collect())
}

#[test]
fn auto_without_clang_runs_the_same_and_says_nothing() {
    let (folder, caches) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    assert_eq!(auto(folder.path(), caches.path(), "/nowhere", "1 + 2", &[]), "3\n");
    assert!(kept(caches.path()).is_empty());
}

/// A program that takes long enough for `clang` to end. Without `TANDA_CLANG` nothing is run.
const LONG: &str = "let mut x = 42; for _ in 0..200_000_000 { x = x * 16807 % 2147483647; } x";

#[test]
fn auto_keeps_the_code_of_a_long_run_and_loads_only_what_nobody_could_write() {
    if std::env::var_os("TANDA_CLANG").is_none() {
        println!("TANDA_CLANG is not set: nothing was run");
        return;
    }
    let (folder, caches) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let run = || auto(folder.path(), caches.path(), "/usr/bin:/bin", LONG, &["--seconds", "0"]);
    // A short one ends before `clang` does.
    assert_eq!(auto(folder.path(), caches.path(), "/usr/bin:/bin", "1 + 2", &[]), "3\n");
    assert!(kept(caches.path()).is_empty(), "{:?}", kept(caches.path()));
    let first = run();
    let files = kept(caches.path());
    assert_eq!(files.len(), 1, "{files:?}: {first}");
    let code = &files[0];
    let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o7777;
    assert_eq!((mode(code), mode(code.parent().unwrap())), (0o400, 0o700));
    assert_eq!(run(), first);
    // What somebody could write is not loaded: here it is no library at all, and it is made again over it.
    std::fs::set_permissions(code, std::fs::Permissions::from_mode(0o600)).unwrap();
    std::fs::write(code, "not a library").unwrap();
    assert_eq!(run(), first);
    assert_eq!((mode(code), std::fs::read(code).unwrap().starts_with(b"tandacode1\n")), (0o400, true));
}

/// Also a program that may write anywhere cannot touch the folder, as what lies there is run.
#[test]
fn no_program_may_read_or_write_the_kept_code() {
    let (folder, caches) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let inside = caches.path().join("tanda/code/x.so");
    std::fs::create_dir_all(inside.parent().unwrap()).unwrap();
    std::fs::write(&inside, "kept").unwrap();
    let all = caches.path().to_str().unwrap();
    let allow = ["--allow-read", all, "--allow-write", all];
    let at = inside.to_str().unwrap();
    let write = format!("needs write({at:?})\nwrite({at:?}, \"planted\")");
    for program in [write, format!("needs read({at:?})\nread({at:?})")] {
        let said = auto(folder.path(), caches.path(), "/nowhere", &program, &allow);
        assert!(said.contains("no program may use it"), "{program}: {said}");
    }
    assert_eq!(std::fs::read(&inside).unwrap(), b"kept");
}

/// A file in the kept code keeps its mode when a program replaces it. So the folders that the code lies in may not be moved, which would
/// take it to where a program may write, nor may others be moved into their place.
#[test]
fn no_program_may_move_the_folders_of_the_kept_code() {
    let home = tempfile::tempdir().unwrap();
    let project = home.path().canonicalize().unwrap();
    let code = project.join(".cache/tanda/code");
    std::fs::create_dir_all(&code).unwrap();
    std::fs::write(code.join("x.code"), "kept").unwrap();
    std::fs::create_dir(project.join("other")).unwrap();
    let run = |program: &str| {
        let out = Command::new(env!("CARGO_BIN_EXE_tanda"))
            .args(["-e", &format!("needs write(\".\")\n{program}")])
            .current_dir(&project)
            .env("XDG_CACHE_HOME", project.join(".cache"))
            .output()
            .unwrap();
        said(&out)
    };
    for program in [
        r#"rename(".cache/tanda/code", "moved")"#,
        r#"rename(".cache/tanda", "moved")"#,
        r#"rename(".cache", "moved")"#,
        r#"remove_all(".cache")"#,
        r#"rename("other", ".cache/tanda")"#,
    ] {
        let said = run(program);
        assert!(said.contains("holds code that tanda made"), "{program}: {said}");
    }
    assert_eq!(std::fs::read(code.join("x.code")).unwrap(), b"kept");
    // What lies beside it is as any other folder.
    assert!(!run(r#"rename("other", ".cache/beside")"#).contains("R0"));
}

/// What `clang` reads and writes is in a folder that no program can touch, also one that runs meanwhile, as with `--llvm-auto`.
#[test]
fn clang_works_where_no_program_may_write() {
    let (folder, caches, tools) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let clang = tools.path().join("clang");
    std::fs::write(&clang, "#!/bin/sh\npwd > \"$(dirname \"$0\")/where\"\nexit 1\n").unwrap();
    std::fs::set_permissions(&clang, std::fs::Permissions::from_mode(0o755)).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_tanda"))
        .args(["--llvm", "-e", "1 + 2"])
        .current_dir(folder.path())
        .env("XDG_CACHE_HOME", caches.path())
        .env("TANDA_CLANG", &clang)
        .output()
        .unwrap();
    assert!(said(&out).contains("could not make the code"), "{}", said(&out));
    let used = std::fs::read_to_string(tools.path().join("where")).unwrap();
    let code = caches.path().canonicalize().unwrap().join("tanda/code");
    assert!(Path::new(used.trim()).starts_with(&code), "{used}");
    assert_eq!(std::fs::read_dir(&code).unwrap().count(), 0, "it is removed afterwards");
}

/// A run that was killed while `clang` worked leaves its folder, which no system clears from a folder for caches.
#[test]
fn an_old_folder_that_clang_left_is_removed() {
    if std::env::var_os("TANDA_CLANG").is_none() {
        println!("TANDA_CLANG is not set: nothing was run");
        return;
    }
    let (folder, caches) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let code = caches.path().join("tanda/code");
    let (old, new) = (code.join("tanda-llvm-1-1-0"), code.join("tanda-llvm-2-2-0"));
    for work in [&old, &new] {
        std::fs::create_dir_all(work).unwrap();
        std::fs::write(work.join("module.ll"), "left").unwrap();
    }
    let long_ago = std::time::SystemTime::now() - std::time::Duration::from_secs(2 * 24 * 60 * 60);
    std::fs::File::open(&old).unwrap().set_modified(long_ago).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_tanda"))
        .args(["--llvm", "-e", "1 + 2"])
        .current_dir(folder.path())
        .env("XDG_CACHE_HOME", caches.path())
        .output()
        .unwrap();
    assert_eq!(said(&out), "3\n");
    // Another run may be using the new one.
    assert!(!old.exists() && new.exists());
}

/// What `clang` may compute another way: sides of floats side by side, sums in a loop, small loops written out, and whole numbers that
/// wrap or run over. The interpreter says what comes out, also with `--release`, which leaves the floats to `clang`.
#[test]
fn llvm_gives_what_the_interpreter_gives() {
    if std::env::var_os("TANDA_CLANG").is_none() {
        println!("TANDA_CLANG is not set: nothing was run");
        return;
    }
    let programs = [
        (
            0,
            "struct P { x: Float, y: Float, vx: Float, vy: Float, m: Float }
         let mut ps = [P { x: 0.1, y: 0.2, vx: 0.0, vy: 0.0, m: 3.0 }, P { x: 1.3, y: -0.7, vx: 0.01, vy: 0.02, m: 0.5 },
                       P { x: -2.1, y: 0.9, vx: -0.03, vy: 0.0, m: 0.25 }];
         for _ in 0..3000 {
           for i in 0..ps.len() { for j in i + 1..ps.len() {
             let a = ps[i]; let b = ps[j];
             let dx = a.x - b.x; let dy = a.y - b.y; let d2 = dx * dx + dy * dy + 0.5; let k = 0.001 / (d2 * d2.sqrt());
             ps[i].vx -= dx * b.m * k; ps[i].vy -= dy * b.m * k; ps[j].vx += dx * a.m * k; ps[j].vy += dy * a.m * k;
           } }
           for i in 0..ps.len() { ps[i].x += 0.001 * ps[i].vx; ps[i].y += 0.001 * ps[i].vy; }
         }
         ps",
        ),
        (
            0,
            "let xs = (0..1000).map(|i| i.float() * 0.1 + 1.0 / (i.float() + 1.0));
         let mut a = 0.0; let mut b = 1.0; for x in xs { a += x; b = b * 1.0001 - x / 7.0 + x.sqrt(); }
         [a, b, a - b, a / b, (a * b).abs().sqrt(), -a * 0.0]",
        ),
        (
            1,
            "let mut x = 1; let mut y = 0; for i in 0..200 { x = x * 31 % 1000003; y += x * i; } let mut z = y;
         for _ in 0..100 { z = z * 1000; } z",
        ),
        (1, "let xs = [1.5, 2.5, 3.5]; let mut s = 0.0; for i in 0..10 { s += xs[i]; } s"),
    ];
    let (folder, caches) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    for (code, program) in programs {
        let run = |how: &[&str]| {
            let out = Command::new(env!("CARGO_BIN_EXE_tanda"))
                .args(how)
                .args(["-e", program])
                .current_dir(folder.path())
                .env("XDG_CACHE_HOME", caches.path())
                .output()
                .unwrap();
            (out.status.code(), said(&out))
        };
        let want = run(&[]);
        // Without this, a program that does not parse would be the same in every mode and test nothing.
        assert_eq!(want.0, Some(code), "{program}: {}", want.1);
        for how in [&["--llvm"][..], &["--llvm", "--release"][..]] {
            assert_eq!(run(how), want, "{how:?} {program}");
        }
        // Without a mistake in the program there is nothing to wrap.
        if code == 0 {
            assert_eq!(run(&WRAPPING), want, "{program}");
        }
    }
}

const WRAPPING: [&str; 3] = ["--llvm", "--release", "--wrap-overflow"];

/// `--wrap-overflow` takes the check of `+`, `-` and `*` away, and nothing else: what is outside of a list, a recursion without an
/// end and a division by zero stop the run as before, also when a number that wrapped is what led there.
#[test]
fn wrap_overflow_takes_one_check_away() {
    if std::env::var_os("TANDA_CLANG").is_none() {
        println!("TANDA_CLANG is not set: nothing was run");
        return;
    }
    let (folder, caches) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let run = |how: &[&str], program: &str| {
        let out = Command::new(env!("CARGO_BIN_EXE_tanda"))
            .args(how)
            .args(["-e", program])
            .current_dir(folder.path())
            .env("XDG_CACHE_HOME", caches.path())
            .output()
            .unwrap();
        (out.status.code(), said(&out))
    };
    // What comes out with the option. Without it each of these is an error, and twice the same program finds the code of its own mode.
    let wraps = [
        ("let mut x = 9223372036854775807; x += 1; x", "-9223372036854775808\n"),
        ("fn f(n: Int) -> Int { n + 1 } f(9223372036854775807)", "-9223372036854775808\n"),
        (
            "let x = [9223372036854775807][0]; [x * 2, x - -1, -(-x - 1), 2 + x]",
            "-2\n-9223372036854775808\n-9223372036854775808\n-9223372036854775807\n",
        ),
    ];
    for (program, value) in wraps {
        for _ in 0..2 {
            let got = run(&WRAPPING, program);
            assert_eq!(got.0, Some(0), "{program}: {}", got.1);
            assert_eq!(got.1, value, "{program}");
            for how in [&[][..], &["--llvm"][..], &["--llvm", "--release"][..]] {
                let got = run(how, program);
                assert!(got.0 == Some(1) && got.1.contains("does not fit"), "{how:?} {program}: {}", got.1);
            }
        }
    }
    let still = [
        // An index that a proof could take for one inside: it wrapped, and is asked.
        "let xs = [1, 2, 3]; let mut i = 9223372036854775807; i += 1; xs[i]",
        "let xs = [1, 2, 3]; let mut s = 0; for i in 0..xs.len() { s += xs[i + 9223372036854775807]; } s",
        "let mut xs = [1, 2, 3]; for i in 1..4 { xs[i * 6148914691236517206] = 0; } xs",
        "fn down(n: Int) -> Int { down(n + 1) + 1 } down(0)",
        "let z = [0][0]; 1 / z",
        "let z = [0][0]; 1 % z",
        "let low = [-9223372036854775807][0] - 1; low / -1",
        "let n = [9223372036854775807][0]; [1, n].sum()",
    ];
    for program in still {
        let want = run(&[], program);
        assert_eq!(want.0, Some(1), "{program}: {}", want.1);
        let got = run(&WRAPPING, program);
        assert_eq!(got.0, Some(1), "{program}: {}", got.1);
    }
}

/// The program that `tanda build` makes keeps the choice, and one that was built without it checks.
#[test]
fn a_built_program_wraps_only_when_it_was_built_so() {
    if std::env::var_os("TANDA_CLANG").is_none() {
        println!("TANDA_CLANG is not set: nothing was run");
        return;
    }
    let (folder, caches) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    std::fs::write(folder.path().join("a.tanda"), "let x = [9223372036854775807][0]\nx + 1").unwrap();
    let build = |how: &[&str], name: &str| {
        let out = Command::new(env!("CARGO_BIN_EXE_tanda"))
            .arg("build")
            .args(how)
            .args(["a.tanda", "-o", name])
            .current_dir(folder.path())
            .env("XDG_CACHE_HOME", caches.path())
            .output()
            .unwrap();
        assert!(out.status.success(), "{}", said(&out));
        let out = Command::new(folder.path().join(name)).current_dir(folder.path()).env_remove("TANDA_CLANG").output().unwrap();
        (out.status.code(), said(&out))
    };
    assert_eq!(build(&WRAPPING, "wraps"), (Some(0), "-9223372036854775808\n".to_string()));
    for (how, name) in [(&["--llvm"][..], "checks"), (&["--llvm", "--release"][..], "released")] {
        let got = build(how, name);
        assert!(got.0 == Some(1) && got.1.contains("does not fit"), "{name}: {}", got.1);
    }
}

/// A run that is over soon starts no `clang`: it would be stopped before it is done, at every run, for nothing.
#[test]
fn auto_starts_no_clang_for_a_short_run() {
    let (folder, caches, tools) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let clang = tools.path().join("clang");
    std::fs::write(&clang, "#!/bin/sh\necho ran >> \"$(dirname \"$0\")/ran\"\nexit 1\n").unwrap();
    std::fs::set_permissions(&clang, std::fs::Permissions::from_mode(0o755)).unwrap();
    let run = |program: &str| {
        let out = Command::new(env!("CARGO_BIN_EXE_tanda"))
            .args(["--llvm-auto", "-e", program])
            .current_dir(folder.path())
            .env("XDG_CACHE_HOME", caches.path())
            .env("TANDA_CLANG", &clang)
            .output()
            .unwrap();
        assert!(out.status.success(), "{}", said(&out));
    };
    let ran = tools.path().join("ran");
    // A busy machine can hold a run of 30 ms for over 100, so one of a few runs has to be left alone, not each.
    let left_alone = (0..5).any(|_| {
        let _ = std::fs::remove_file(&ran);
        run("wait(0.03)");
        !ran.exists()
    });
    assert!(left_alone, "clang was started for every run of 30 ms");
    let _ = std::fs::remove_file(&ran);
    // One that takes longer does. It needs a second processor.
    if std::thread::available_parallelism().is_ok_and(|n| n.get() > 1) {
        run("wait(1.0)");
        assert!(ran.exists());
    }
}

/// Code is made again when what it is made from changes, also in a file that is used, and found again when only places changed. Never
/// does a run take the code of another program: each gives what the interpreter gives.
#[test]
fn kept_code_is_of_exactly_this_program() {
    if std::env::var_os("TANDA_CLANG").is_none() {
        println!("TANDA_CLANG is not set: nothing was run");
        return;
    }
    let (folder, caches) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let write = |name: &str, text: &str| std::fs::write(folder.path().join(name), text).unwrap();
    let run = |how: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_tanda"))
            .args(how)
            .arg("main.tanda")
            .current_dir(folder.path())
            .env("XDG_CACHE_HOME", caches.path())
            .output()
            .unwrap();
        said(&out)
    };
    let gives = |how: &[&str], value: &str, files: usize| {
        for _ in 0..2 {
            assert_eq!(run(how), value, "{how:?}");
            assert_eq!(kept(caches.path()).len(), files, "{how:?} {value}");
        }
        assert_eq!(run(&[]), value);
    };
    write("main.tanda", "use \"part.tanda\";\nlet xs = [3, 1, 2]\nxs[two()] * 10");
    write("part.tanda", "fn two() -> Int { 2 }");
    gives(&["--llvm"], "20\n", 1);
    write("part.tanda", "fn two() -> Int { 1 }");
    gives(&["--llvm"], "10\n", 2);
    write("main.tanda", "use \"part.tanda\";\nlet xs = [3, 1, 2]\nxs[two()] * 100");
    gives(&["--llvm"], "100\n", 3);
    gives(&["--llvm", "--release"], "100\n", 4);
    // The places of the program moved: the code is the same, and an error still names where it is now.
    write("main.tanda", "use \"part.tanda\";\n\n// moved\nlet xs = [3, 1, 2]\nxs[two()] * 100");
    gives(&["--llvm"], "100\n", 4);
    // What a program may do is asked while it runs, and is not in its code.
    gives(&["--llvm", "--allow-read", "."], "100\n", 4);
}
