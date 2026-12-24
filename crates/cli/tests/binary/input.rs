//! `input()` with the real command and what its input can be: a pipe, a file, nothing, a folder and a console.
use super::*;

/// Takes all lines as a program that also has other things to do. Whatever comes, this loop has to end by itself.
const ALL: &str = "let i = input();
let mut out: [Str] = [];
let mut on = true;
while on {
  while on && i.wait_line(5) {
    match try { i.read_line() } {
      Ok(Some(l)) => out.push(if l.len() > 9 { str(l.len()) } else { l }),
      Ok(None) => { on = false; }
      Err(e) => out.push(e),
    }
  }
}
out.join(\"|\")";

fn with(root: &Path, code: &str, input: impl Into<Stdio>) -> Out {
    let out = command(root, &["--steps", "100000", "-e", code]).stdin(input).output().unwrap();
    let text = |bytes| String::from_utf8(bytes).unwrap();
    Out { code: out.status.code().unwrap(), out: text(out.stdout), err: text(out.stderr) }
}

#[test]
fn lines_of_a_pipe_and_of_a_file() {
    let dir = project();
    let root = dir.path();
    let all = |input: &[u8]| {
        std::fs::write(root.join("in"), input).unwrap();
        let file = with(root, ALL, std::fs::File::open(root.join("in")).unwrap());
        assert_eq!((file.code, file.err.as_str()), (0, ""), "{}", file.out);
        let mut child = command(root, &["--steps", "100000", "-e", ALL]).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        child.stdin.take().unwrap().write_all(input).unwrap();
        assert_eq!(file.out, String::from_utf8(child.wait_with_output().unwrap().stdout).unwrap());
        file.out.trim_end_matches('\n').to_string()
    };
    assert_eq!(all(b""), "\"\"");
    assert_eq!(all("a\r\nñ\n\nlast".as_bytes()), "a|ñ||last");
    assert_eq!(all(b"a\n\xff\nb\n"), "a|line 2 of the input is not text in UTF-8, from its byte 1|b");
    let long = ["good\n", &"x".repeat(5 << 20), "\nagain\n"].concat();
    assert_eq!(all(long.as_bytes()), "good|line 2 of the input has more than 1 MB|again");
    assert_eq!(all(&long.as_bytes()[..5 << 20]), "good|line 2 of the input has more than 1 MB");
    assert_eq!(with(root, ALL, Stdio::null()).out, "\"\"\n");
}

#[test]
fn the_program_goes_on_while_nothing_comes() {
    let dir = project();
    let code = "let i = input(); let mut turns = 0; let mut out: [Str] = [];
while out.len() < 2 { turns += 1; if i.wait_line(0) { out.push(i.read_line().or(\"\")); } else { wait(0.01); if turns == 5 { print(\"now\"); } } }
(out, turns > 5)";
    let mut child = command(dir.path(), &["--seconds", "0", "-e", code]).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    let mut out = BufReader::new(child.stdout.take().unwrap());
    let mut line = String::new();
    out.read_line(&mut line).unwrap();
    assert_eq!(line, "now\n");
    // Cut inside of a letter
    let input = child.stdin.as_mut().unwrap();
    for piece in [&b"\xc3"[..], b"\xb1\nb", b"\n"] {
        input.write_all(piece).unwrap();
        input.flush().unwrap();
        std::thread::sleep(Duration::from_millis(30));
    }
    line.clear();
    out.read_line(&mut line).unwrap();
    assert_eq!(line, "[[\"ñ\",\"b\"],true]\n");
    // It ends although its input does not, and the thread still reads.
    assert_eq!(child.wait().unwrap().code(), Some(0));
}

#[test]
fn who_has_the_input() {
    let dir = project();
    let root = dir.path();
    let fails = |args: &[&str], input: &str, wants: &str| {
        let out = tanda_in(root, args, input);
        assert!(out.code == 1 && out.err.starts_with(wants), "{args:?}: {}", out.err);
    };
    fails(&["-e", "input(); stdin()"], "a", "R010 1:10 input() reads the standard input line by line, so stdin() cannot give all of it");
    fails(&["-e", "stdin(); input()"], "a", "R010 1:10 stdin() has read all of the standard input, so input() has no lines to give");
    fails(&["-"], "input().read_line()", "R010 1:1 this program has no standard input");
    fails(&["-e", "let i = input(); i.close(); i.wait_line(0)"], "a\n", "R010 1:29 this Input is closed");
    fails(&["-e", "input().close(); input().read_line()"], "a\n", "R010 1:18 this Input is closed");
    // The one that could not begin has taken nothing, and the second value is the first one.
    assert_eq!(
        tanda_in(root, &["-e", "let i = input(); (i == input(), i.read_line(), input().read_line(), i)"], "a\nb").out,
        "[true,\"a\",\"b\",\"<Input>\"]\n"
    );
    assert_eq!(tanda_in(root, &["--plan", "-e", "input().read_line()"], "a\n").code, 0);
    put(root, "t.tanda", "test \"a\" { assert input().wait_line(0) }");
    let test = tanda_in(root, &["test", "t.tanda"], "a\n");
    assert!(test.code != 0 && (test.out + &test.err).contains("R010"));
    let mut threads = tanda_in(root, &["-e", "let i = input(); [1, 2].par_map(|n| i.read_line().or(\"\")).sort()"], "b\na\n").out;
    threads.retain(|c| c != '\n');
    assert_eq!(threads, "ab");
    // A name of the program goes first.
    assert_eq!(good(root, "let input = 4; input + 1"), "5\n");
    // What was taken stays taken when a try gives its files back.
    let code = "needs write\nlet i = input();\nlet a = try { write(\"new\", \"1\"); i.read_line(); fail(\"no\") };\n(exists(\"new\"), i.read_line())";
    assert_eq!(tanda_in(root, &["-e", code], "one\ntwo\n").out, "[false,\"two\"]\n");
}

/// Programs that are started have an input of their own, so they take no lines away.
#[test]
fn a_started_program_does_not_get_the_lines() {
    let dir = project();
    let code = "needs exec\nlet i = input();\nlet first = i.read_line();\nlet none = exec(\"sort\", []).out;\nlet own = exec_in(\"sort\", [], \"own\\n\").out;\n(first, none, own.trim(), i.read_line(), i.read_line())";
    let out = tanda_in(dir.path(), &["--allow-exec", "-e", code], "one\ntwo\n");
    assert_eq!(out.out, "[\"one\",\"\",\"own\",\"two\",null]\n", "{}", out.err);
}

#[test]
fn the_time_of_the_run_ends_a_read() {
    let dir = project();
    let mut child = command(dir.path(), &["--seconds", "1", "-e", "input().read_line()"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let open = child.stdin.take();
    let out = child.wait_with_output().unwrap();
    let text = String::from_utf8(out.stderr).unwrap();
    assert!(out.status.code() == Some(1) && text.contains("R009") && text.contains("more than 1 s"), "{text}");
    drop(open);
}

/// An input that stays open holds up nobody else.
#[test]
fn another_item_fails_while_one_reads() {
    let dir = project();
    let shows = |code: &str, wants: &str| {
        let mut child = command(dir.path(), &["--seconds", "0", "-e", code])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let open = child.stdin.take();
        let out = child.wait_with_output().unwrap();
        let text = String::from_utf8(out.stderr).unwrap();
        assert!(out.status.code() == Some(1) && text.contains(wants), "{code}: {text}");
        drop(open);
    };
    for reads in ["stdin()", "input().read_line().or(\"\")"] {
        shows(&format!("[1, 2].par_map(|n| if n == 1 {{ {reads} }} else {{ wait(0.2); fail(\"the real one\") }})"), "the real one");
    }
    shows("[1, 2].par_map(|n| if n == 1 { stdin() } else { wait(0.2); input().read_line().or(\"\") })", "stdin() has read all of");
}

/// The example of the documentation, with a writer that never stops and is faster than the program.
#[test]
fn a_fast_writer_does_not_stop_the_turns() {
    let example = |text: &str| {
        let text = text.replace("\r\n", "\n");
        let start = text.find("let i = input();\nlet mut on").unwrap();
        text[start..].split("```").next().unwrap().to_string()
    };
    let code = example(include_str!("../../../../SPEC.md"));
    for other in [
        include_str!("../../../../docs/decisions/022-lines-of-the-input.md"),
        include_str!("../../../../site/src/content/docs/command.mdx"),
        include_str!("../../../../site/src/content/docs/es/command.mdx"),
    ] {
        assert_eq!(example(other), code);
    }
    let dir = project();
    let bad = tanda_in(dir.path(), &["-e", &code], &format!("a\n{}\nb", "x".repeat(3 << 20)));
    assert_eq!((bad.code, bad.out.as_str()), (0, "a\na bad line: line 2 of the input has more than 1 MB\nb\n"), "{}", bad.err);
    let turns = code
        .replace("  wait(0.016);\n", "  wait(0.016);\n  turns += 1;\n  if turns == 20 { break; }\n")
        .replace("print(line)", "{ lines += 1; }");
    let turns = format!("let mut turns = 0; let mut lines = 0;\n{turns}(turns, lines > 20)");
    let mut child = command(dir.path(), &["-e", &turns]).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    let mut input = child.stdin.take().unwrap();
    let writer = std::thread::spawn(move || {
        let lines = "x\n".repeat(10_000);
        while input.write_all(lines.as_bytes()).is_ok() {}
    });
    let out = child.wait_with_output().unwrap();
    assert_eq!(String::from_utf8(out.stdout).unwrap(), "[20,true]\n");
    writer.join().unwrap();
}

#[cfg(unix)]
mod unix {
    use super::*;

    #[test]
    fn a_folder_and_a_closed_input() {
        let dir = project();
        let folder = with(dir.path(), ALL, std::fs::File::open(dir.path()).unwrap());
        assert_eq!((folder.code, folder.out.as_str()), (0, "cannot read the standard input: it is a folder\n"), "{}", folder.err);
        let mut shell = Command::new("sh");
        shell.args(["-c", "exec \"$0\" -e \"$1\" <&-", env!("CARGO_BIN_EXE_tanda"), ALL]).current_dir(dir.path());
        let out = shell.output().unwrap();
        assert_eq!((out.status.code(), out.stdout.as_slice()), (Some(0), &b"\"\"\n"[..]), "{}", String::from_utf8_lossy(&out.stderr));
    }

    #[test]
    fn a_stop_ends_a_read() {
        for name in ["-INT", "-TERM"] {
            let dir = project();
            let code =
                "needs write\nwrite(\"up\", \"\"); save(); write(\"x\", \"1\"); let i = input(); try { i.read_line() }; i.read_line()";
            let mut child =
                command(dir.path(), &["--seconds", "0", "-e", code]).stdin(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
            let open = child.stdin.take();
            let start = Instant::now();
            while !dir.path().join("up").exists() {
                assert!(start.elapsed() < Duration::from_secs(20));
                std::thread::sleep(Duration::from_millis(10));
            }
            std::thread::sleep(Duration::from_millis(100)); // so that it reads mostly; earlier it has to end too
            assert!(Command::new("kill").args([name, &child.id().to_string()]).status().unwrap().success());
            let out = child.wait_with_output().unwrap();
            assert_eq!(out.status.code(), Some(130), "{}", String::from_utf8_lossy(&out.stderr));
            assert!(!dir.path().join("x").exists());
            drop(open);
        }
    }

    /// A console gives a line after Enter, and Ctrl+D is the end, also when the console stays.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_console() {
        use std::os::fd::{FromRawFd, OwnedFd};
        let dir = project();
        let (mut ours, mut theirs) = (0, 0);
        // SAFETY: the two numbers are written, and the other three may be null.
        assert_eq!(unsafe { libc::openpty(&mut ours, &mut theirs, std::ptr::null_mut(), std::ptr::null(), std::ptr::null()) }, 0);
        // SAFETY: both were just opened, and nobody else has them.
        let (ours, theirs) = unsafe { (OwnedFd::from_raw_fd(ours), OwnedFd::from_raw_fd(theirs)) };
        let mut ours = std::fs::File::from(ours);
        let whole = with(dir.path(), "stdin()", theirs.try_clone().unwrap());
        assert!(whole.code == 1 && whole.err.contains("input() reads lines from a console"), "{}", whole.err);
        ours.write_all("hola ñ\nb\n\x04".as_bytes()).unwrap();
        let out = with(dir.path(), ALL, theirs);
        assert_eq!((out.code, out.out.as_str()), (0, "hola ñ|b\n"), "{}", out.err);
    }
}
