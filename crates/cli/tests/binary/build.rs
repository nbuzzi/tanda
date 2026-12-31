//! `tanda build`, and the programs that it makes.
use super::*;
use std::path::PathBuf;

/// Builds, and gives the file.
fn built(root: &Path, args: &[&str]) -> PathBuf {
    let out = tanda(root, &[&["build"], args].concat());
    assert_eq!(out.code, 0, "{args:?}\n{}", out.err);
    let name = args.iter().position(|a| *a == "-o").map_or("app", |i| args[i + 1]);
    root.join(name).with_extension(std::env::consts::EXE_EXTENSION)
}
fn start(app: &Path, folder: &Path, args: &[&str], input: &str) -> Out {
    let mut command = Command::new(app);
    command.current_dir(folder).args(args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    // Another test that starts a command while this program is being written holds it open for a moment,
    // and Linux then refuses to run it ("Text file busy").
    let mut tries = 0;
    let mut child = loop {
        match command.spawn() {
            Err(e) if e.kind() == std::io::ErrorKind::ExecutableFileBusy && tries < 100 => {
                tries += 1;
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            child => break child.unwrap(),
        }
    };
    let _ = child.stdin.take().unwrap().write_all(input.as_bytes());
    let out = child.wait_with_output().unwrap();
    let text = |bytes| String::from_utf8(bytes).unwrap();
    Out { code: out.status.code().unwrap(), out: text(out.stdout), err: text(out.stderr) }
}
fn names(root: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(root).unwrap().map(|f| f.unwrap().file_name().into_string().unwrap()).collect();
    names.sort();
    names
}

#[test]
fn a_tool_does_what_the_program_does() {
    let dir = project();
    let root = dir.path();
    let code = "let words = args(); print(words); if words.len() == 9 { fail(\"nine\"); }\nstdin().lines().map(|l| l.int()).sum()";
    put(root, "sum.tanda", code);
    let app = built(root, &["sum.tanda", "-o", "sum"]);
    let other = tempfile::tempdir().unwrap();
    for args in [&[][..], &["--help"], &["--json", "--", "-e", "", "ñ", "--version"], &["a", "--tanda-needs"], &["1"; 9]] {
        for input in ["1\n2\n", "x\n"] {
            let same = tanda_in(root, &[&["sum.tanda", "--"], args].concat(), input);
            let out = start(&app, other.path(), args, input);
            assert_eq!((out.code, out.out, out.err), (same.code, same.out, same.err), "{args:?}");
        }
    }
    assert!(names(other.path()).is_empty());
}

#[test]
fn the_same_input_gives_the_same_file() {
    let make = |name: &str| {
        let dir = project();
        put(dir.path(), "lib/a.tanda", "fn one() -> Int { 1 }");
        put(dir.path(), "app.tanda", "use \"lib/a.tanda\"; one()");
        let file = std::fs::read(built(dir.path(), &["app.tanda", "--allow-net", "--allow-read", "../x", "-o", name])).unwrap();
        // The folder itself, because `/tmp/` alone is in every program for Linux.
        (file, dir.path().file_name().unwrap().to_str().unwrap().to_string())
    };
    let (first, folder) = make("app");
    assert!(first == make("app").0);
    // The program can be read in it, and no path of this computer came in.
    let has = |text: &str| first.windows(text.len()).any(|w| w == text.as_bytes());
    assert!(has("fn one() -> Int { 1 }") && !has(&folder), "{folder}");
}

#[test]
fn a_program_of_several_files_needs_none_of_them() {
    let dir = project();
    let root = dir.path();
    put(root, "src/lib/b.tanda", "fn part(xs: [Int], i: Int) -> Int { xs[i] }");
    put(root, "src/a.tanda", "use \"lib/b.tanda\"; fn first(xs: [Int]) -> Int { part(xs, 0) }");
    put(root, "src/app.tanda", "use \"a.tanda\"; use \"lib/b.tanda\"; (first([4]), part([1], args().len()))");
    let app = built(root, &["src/app.tanda"]);
    let same = tanda(root, &["src/app.tanda", "--", "x"]);
    let other = tempfile::tempdir().unwrap();
    assert_eq!(start(&app, other.path(), &[], "").out, "[4,1]\n");
    let failed = start(&app, other.path(), &["x"], "");
    assert!(failed.err.starts_with("src/lib/b.tanda: R002 1:"), "{}", failed.err);
    assert_eq!((failed.code, failed.err), (same.code, same.err));
}

#[test]
fn a_wrong_program_is_not_built() {
    let dir = project();
    let root = dir.path();
    let before = names(root);
    put(root, "x.tanda", "let a: Int = \"x\";\nnothing");
    let check = tanda(root, &["check", "x.tanda"]);
    let out = tanda(root, &["build", "x.tanda", "-o", "app"]);
    assert_eq!((out.code, out.out, out.err), (2, check.out, check.err));
    let out = tanda(root, &["build", "x.tanda", "--json"]);
    assert!(out.code == 2 && out.out.starts_with("{\"ok\":false,\"errors\":[{\"code\":\"C0"), "{}", out.out);
    // More than was allowed
    put(root, "x.tanda", "needs exec(\"git\")\nexec(\"git\", [])");
    let out = tanda(root, &["build", "x.tanda", "--allow-exec=node"]);
    assert_eq!(out.code, 1);
    assert!(out.err.contains("R011") && out.err.contains("--allow-exec=git allows it"), "{}", out.err);
    std::fs::remove_file(root.join("x.tanda")).unwrap();
    assert_eq!(names(root), before);
}

#[test]
fn wrong_orders_are_explained() {
    let dir = project();
    let root = dir.path();
    put(root, "app.tanda", "1");
    put(root, "tanda.exe", "1");
    let app = built(root, &["app.tanda"]);
    let app = app.file_name().unwrap().to_str().unwrap();
    let elsewhere = if cfg!(windows) { "linux-x64" } else { "windows-x64" };
    for (args, part) in [
        (&["-e", "1"][..], "-o NAME"),
        (&["app.tanda", "-o", "src"], "src is a folder"),
        (&["none.tanda"], "none.tanda: "),
        (&["app.tanda", "--target", elsewhere], "Nothing is downloaded"),
        (&["app.tanda", "--runtime", "sizes.csv"], "sizes.csv cannot be the runtime: it is not a program for"),
        (&["app.tanda", "-o", "again", "--runtime", app], "it is already a built program"),
        (&["app.tanda", "-o", app, "--runtime", app], "it is already a built program"),
        (&["app.tanda", "--app-version", "1.2-beta"], "up to four numbers"),
        (&["app.tanda", "--name", "a\nb"], "one line"),
        (&["app.tanda", "--icon", "none.ico"], "none.ico: "),
        (&["app.tanda", "--icon", "sizes.csv"], "not an icon"),
        (&["app.tanda", "--root", "nowhere"], "not a folder"),
    ] {
        // `src` gets the ending on Windows, and then it is no folder.
        if cfg!(windows) && args.contains(&"src") {
            continue;
        }
        let out = tanda(root, &[&["build"], args].concat());
        assert!(out.code != 0 && out.err.contains(part), "{args:?}: {} {}", out.code, out.err);
    }
    // A file that went into it is not lost. On Windows the name gets another ending.
    if !cfg!(windows) {
        let out = tanda(root, &["build", "app.tanda", "-o", "./app.tanda"]);
        assert!(out.code == 1 && out.err.contains("would be lost"), "{}", out.err);
        for option in [&["--icon", "sizes.csv"][..], &["--no-console"]] {
            let out = tanda(root, &[&["build", "app.tanda"], option].concat());
            assert!(out.code == 1, "{}", out.err);
        }
    }
    assert_eq!(get(root, "app.tanda"), "1");
}

/// What was allowed when it was built is all there is, and it says so without running.
#[test]
fn what_it_may_do_is_fixed() {
    let dir = project();
    let root = dir.path();
    let code = "needs exec, write, env(\"TANDA_TEST_VALUE\"), read(\"../data\")
write(\"ran\", \"yes\"); let one = try { exec(\"other\", []) }; print(one); exec(args()[0], [])";
    put(root, "app.tanda", code);
    let options = ["app.tanda", "--allow-exec=git", "--allow-env", "--allow-read=../data", "--app-version", "1.2", "--steps", "900"];
    let app = built(root, &options);
    let other = tempfile::tempdir().unwrap();
    let needs = start(&app, other.path(), &["--tanda-needs", "more"], "");
    let version = env!("CARGO_PKG_VERSION");
    let text = format!(
        "app 1.2, made with tanda {version}\nproject folder: the one in which it is started\nread: the project folder, ../data\n\
        write: the project folder\nexec: git\nnet: nothing\nenv: TANDA_TEST_VALUE\nlib: nothing\nseconds: 60\nsteps: 900\nmemory in MB: 4096\n"
    );
    assert_eq!((needs.code, needs.out, needs.err), (0, text, String::new()));
    assert!(names(other.path()).is_empty());
    let refused = start(&app, other.path(), &["sh", "--allow-exec"], "");
    assert_eq!(refused.code, 1);
    for text in [&refused.out, &refused.err] {
        assert!(text.contains("cannot run") && text.contains("this program was built without that permission"), "{text}");
        assert!(!text.contains("--allow"), "{text}");
    }
    assert!(!other.path().join("ran").exists());
    // Nothing of it is allowed at all: that is said when it is built.
    put(root, "app.tanda", "needs net\nget(args()[0])");
    let out = tanda(root, &["build", "app.tanda"]);
    assert!(out.code == 0 && out.err.contains("note: the program declares net, and --allow-net was not given"), "{}", out.err);
    // Read only stays so.
    put(root, "app.tanda", "needs write\nwrite(\"x\", \"\")");
    let app = built(root, &["app.tanda", "--read-only"]);
    assert_eq!(start(&app, other.path(), &[], "").code, 1);
    assert!(start(&app, other.path(), &["--tanda-needs"], "").out.contains("write: nothing\n"));
}

#[test]
fn the_project_folder() {
    let dir = project();
    let root = dir.path();
    put(root, "app.tanda", "needs write\nwrite(\"seen\", read(\"name.txt\")); read(\"name.txt\")");
    put(root, "name.txt", "beside");
    let other = tempfile::tempdir().unwrap();
    put(other.path(), "name.txt", "current");
    let app = built(root, &["app.tanda"]);
    assert_eq!(start(&app, other.path(), &[], "").out, "current\n+ seen +1\n");
    let app = built(root, &["app.tanda", "-o", "own", "--own-folder"]);
    assert_eq!(start(&app, other.path(), &[], "").out, "beside\n+ seen +1\n");
    assert_eq!((get(root, "seen"), get(other.path(), "seen")), ("beside".into(), "current".into()));
    assert!(start(&app, other.path(), &["--tanda-needs"], "").out.contains("project folder: the one of this file\n"));
}

#[test]
fn nothing_is_cut() {
    let dir = project();
    let app = built(dir.path(), &["-e", "(0..1000).map(|i| i)", "-o", "app"]);
    assert_eq!(start(&app, dir.path(), &[], "").out.lines().count(), 1000);
}

/// It never becomes `tanda`, whatever happens to its part.
#[test]
fn a_damaged_program_says_so() {
    let dir = project();
    let app = built(dir.path(), &["-e", "1", "-o", "app"]);
    let mut bytes = std::fs::read(&app).unwrap();
    // The last one is the pack: the text of the section stands in the runtime as well.
    let key = b"\"own_folder\"";
    let at = bytes.windows(key.len()).rposition(|w| w == key).unwrap();
    bytes[at + 1] = b'x';
    let broken = app.with_file_name(if cfg!(windows) { "broken.exe" } else { "broken" });
    std::fs::copy(&app, &broken).unwrap();
    std::fs::write(&broken, bytes).unwrap();
    let out = start(&broken, dir.path(), &["-e", "1 + 1"], "");
    assert_eq!((out.code, out.out.as_str()), (2, ""));
    assert!(out.err.contains("damaged"), "{}", out.err);
}

/// A program that stays, and is stopped without being asked
#[test]
fn a_loop_that_stays() {
    let dir = project();
    let code = "needs write\nlet mut n = 0; loop { n += 1; write(\"n\", f\"{n}\"); save(); print(n); wait(0.01) }";
    let app = built(dir.path(), &["-e", code, "-o", "app", "--seconds", "0"]);
    let mut child = Command::new(&app).current_dir(dir.path()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    let lines: Vec<String> = BufReader::new(child.stdout.take().unwrap()).lines().take(3).map(|l| l.unwrap()).collect();
    child.kill().unwrap();
    child.wait().unwrap();
    assert_eq!(lines, ["1", "2", "3"]);
    assert!(get(dir.path(), "n").parse::<u32>().unwrap() >= 3);
}

#[cfg(unix)]
#[test]
fn a_clean_stop_has_its_own_name() {
    let dir = project();
    let code = "needs write\nwrite(\"a\", \"1\\n\"); save(); write(\"b\", \"\"); print(\"up\"); loop { wait(100) }";
    let app = built(dir.path(), &["-e", code, "-o", "app", "--name", "My app", "--seconds", "0"]);
    let mut child = Command::new(&app).current_dir(dir.path()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    let mut out = BufReader::new(child.stdout.take().unwrap());
    let mut line = String::new();
    out.read_line(&mut line).unwrap();
    assert!(Command::new("kill").args(["-TERM", &child.id().to_string()]).status().unwrap().success());
    let end = child.wait_with_output().unwrap();
    let text = "My app: stopped\nalready saved, and not taken back:\n+ a +1\n";
    assert_eq!((end.status.code(), String::from_utf8(end.stderr).unwrap()), (Some(130), text.into()));
    assert!(dir.path().join("a").exists() && !dir.path().join("b").exists());
}

/// Its user has no `--all`, so the list is whole.
#[cfg(unix)]
#[test]
fn a_stop_names_all_that_was_saved() {
    let dir = project();
    let code = "needs write\nfor i in 0..260 { write(f\"n{i}\", \"1\\n\") } save(); print(\"up\"); loop { wait(100) }";
    let app = built(dir.path(), &["-e", code, "-o", "app", "--seconds", "0"]);
    let mut child = Command::new(&app).current_dir(dir.path()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    let mut line = String::new();
    BufReader::new(child.stdout.take().unwrap()).read_line(&mut line).unwrap();
    assert!(Command::new("kill").args(["-TERM", &child.id().to_string()]).status().unwrap().success());
    let text = String::from_utf8(child.wait_with_output().unwrap().stderr).unwrap();
    assert!(!text.contains("--all") && text.lines().filter(|l| l.starts_with("+ n")).count() == 260, "{text}");
}

/// A link to the file counts as the file, on both systems.
#[test]
fn its_own_folder_through_a_link() {
    let dir = project();
    put(dir.path(), "name.txt", "beside");
    let app = built(dir.path(), &["-e", "read(\"name.txt\")", "-o", "app", "--own-folder"]);
    let other = tempfile::tempdir().unwrap();
    let link = other.path().join("link").with_extension(std::env::consts::EXE_EXTENSION);
    #[cfg(unix)]
    std::os::unix::fs::symlink(&app, &link).unwrap();
    // Windows allows links only to some users.
    #[cfg(windows)]
    if std::os::windows::fs::symlink_file(&app, &link).is_err() {
        return;
    }
    let out = start(&link, other.path(), &[], "");
    assert_eq!((out.code, out.out.as_str()), (0, "beside\n"), "{}", out.err);
}

/// Windows keeps the file of a running program, and who builds learns that.
#[cfg(windows)]
#[test]
fn building_over_a_running_program_says_why_not() {
    let dir = project();
    let args = ["-e", "print(\"up\"); loop { wait(100) }", "-o", "app", "--seconds", "0"];
    let app = built(dir.path(), &args);
    let before = names(dir.path());
    let mut child = Command::new(&app).current_dir(dir.path()).stdout(Stdio::piped()).spawn().unwrap();
    let mut line = String::new();
    BufReader::new(child.stdout.take().unwrap()).read_line(&mut line).unwrap();
    let out = tanda(dir.path(), &[&["build"], &args[..]].concat());
    child.kill().unwrap();
    child.wait().unwrap();
    assert!(out.code == 1 && out.err.contains("cannot be replaced: it is running"), "{}", out.err);
    assert_eq!(names(dir.path()), before);
}

/// With a place for its errors it writes there, and no window waits for a click.
#[cfg(windows)]
#[test]
fn without_a_console_errors_still_go_where_they_can() {
    let dir = project();
    let app = built(dir.path(), &["-e", "print(\"out\"); [1][args().len()]", "-o", "app", "--no-console", "--name", "Añ"]);
    let bytes = std::fs::read(&app).unwrap();
    let pe = u32::from_le_bytes(bytes[60..64].try_into().unwrap()) as usize;
    assert_eq!(bytes[pe + 24 + 68], 2);
    assert_eq!(start(&app, dir.path(), &[], "").out, "out\n1\n");
    let failed = start(&app, dir.path(), &["x"], "");
    assert!(failed.code == 1 && failed.err.starts_with("R002 1:"), "{}", failed.err);
    assert!(start(&app, dir.path(), &["--tanda-needs"], "").out.starts_with("Añ, made with tanda "));
}
