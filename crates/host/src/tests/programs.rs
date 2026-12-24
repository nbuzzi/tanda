//! Starting programs, and files around them. The programs are those of a Unix system.
#![cfg(unix)]
use super::*;

fn sh(p: &Project, script: &str) -> Result<Value, Error> {
    p.run("exec", "sh", &["-c", script])
}

fn out(value: &Value) -> (i64, String, String) {
    let Value::Int(code) = field(value, "code") else { panic!() };
    (*code, string(field(value, "out")), string(field(value, "err")))
}

#[test]
fn output_code_and_input() {
    let p = Project::new(&[]);
    assert_eq!(out(&sh(&p, "echo hi; echo no >&2").unwrap()), (0, "hi\n".into(), "no\n".into()));
    assert_eq!(out(&sh(&p, "pwd").unwrap()).1.trim(), p.root.to_str().unwrap());
    let e = sh(&p, "echo a; echo broken >&2; exit 3").unwrap_err();
    assert_eq!((e.code, &*e.msg), ("R012", "sh exited with 3: broken"));
    assert_eq!(out(&p.run("try_exec", "sh", &["-c", "exit 3"]).unwrap()).0, 3);
    assert_eq!(out(&p.run("try_exec", "sh", &["-c", "kill -9 $$"]).unwrap()).0, 137);
    let input = "ñ".repeat(300_000);
    let copied = p.host.call("exec_in", &[Value::str("cat"), Value::list(vec![]), Value::str(&input)], &[]).unwrap();
    assert_eq!(out(&copied).1, input);
    p.host.call("exec_in", &[Value::str("true"), Value::list(vec![]), Value::str(&input)], &[]).unwrap();
    assert_eq!(out(&p.run("exec", "cat", &[]).unwrap()).1, "", "without input it is closed");
    assert_eq!(out(&sh(&p, "printf 'a\\377b'").unwrap()).1, "a\u{fffd}b");
    assert_eq!(out(&p.run("exec", "echo", &["$HOME; `x`", "*", "a b"]).unwrap()).1, "$HOME; `x` * a b\n", "there is no shell");
    let both = sh(&p, "head -c 3000000 /dev/zero | tr '\\0' e >&2; head -c 3000000 /dev/zero | tr '\\0' o").unwrap();
    assert_eq!((out(&both).1.len(), out(&both).2.len()), (3_000_000, 3_000_000));
    assert_eq!(p.host.started(), ["sh", "cat", "true", "echo"], "each one once");
}

#[test]
fn nobody_is_asked_on_the_terminal() {
    let p = Project::new(&[]);
    assert!(sh(&p, "read x < /dev/tty").is_err());
}

#[test]
fn which_programs() {
    let p = Project::with(&[("tool.sh", "#!/bin/sh\necho tool\n"), ("plain", "x")], |o| {
        o.exec = Allow::These(vec!["sh".into(), "./tool.sh".into(), "gti".into(), "./plain".into()])
    });
    fs::set_permissions(p.root.join("tool.sh"), std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    assert_eq!(out(&p.run("exec", "./tool.sh", &[]).unwrap()).1, "tool\n");
    for name in ["tool.sh", "/bin/sh", "bin/../tool.sh", "ls", "SH", ""] {
        assert_eq!(p.run("exec", name, &[]).unwrap_err().code, "R011", "{name}");
    }
    assert!(p.run("exec", "gti", &[]).unwrap_err().msg.contains("no program \"gti\""));
    assert!(p.run("exec", "./plain", &[]).unwrap_err().msg.contains("not a program"));
    // PATH does not lead into the project by accident.
    let found = exec::locate(&p.root, "tool.sh", Some(std::ffi::OsStr::new(".::bin")));
    assert_eq!(found.unwrap_err().code, "R012");
    assert!(exec::locate(&p.root, "tool.sh", Some(p.root.as_os_str())).is_ok());
}

fn alive(pid: &str) -> bool {
    // A process that nobody has waited for yet is dead as well.
    let state = std::process::Command::new("ps").args(["-o", "stat=", "-p", pid]).output().unwrap().stdout;
    !state.is_empty() && !state.starts_with(b"Z")
}

#[test]
fn time_is_over_for_the_whole_family() {
    let p = Project::with(&[], |o| o.seconds = Some(1));
    let start = Instant::now();
    let e = sh(&p, "echo started; sh -c 'sleep 50 & echo $! > pid; wait' & wait").unwrap_err();
    assert!(e.code == "R009" && e.msg.contains("stopped after 1 s") && e.msg.contains("started"), "{e}");
    assert!(start.elapsed() < Duration::from_secs(20)); // far from the 50 of the program, for a busy computer
    let pid = p.disk("pid");
    for _ in 0..50 {
        if !alive(pid.trim()) {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(!alive(pid.trim()));
    assert_eq!(sh(&p, "true").unwrap_err().code, "R009", "the time is for the whole run");
}

#[test]
fn what_stays_in_the_background_is_not_waited_for() {
    let p = Project::new(&[]);
    let start = Instant::now();
    let done = sh(&p, "sleep 20 & echo $! ").unwrap();
    assert!(start.elapsed() < Duration::from_secs(5));
    let pid = out(&done).1;
    assert!(alive(pid.trim()));
    std::process::Command::new("kill").arg(pid.trim()).status().unwrap();
}

/// Runs `f` while the output of programs is read only after this time, as on a computer that is busy.
fn late<T>(seconds: u64, f: impl FnOnce() -> T) -> T {
    exec::LATE.set(Duration::from_secs(seconds));
    let done = f();
    exec::LATE.set(Duration::ZERO);
    done
}

fn kill(pid: &str) {
    assert!(std::process::Command::new("kill").arg(pid.trim()).status().unwrap().success());
}

#[test]
fn output_is_whole_however_late_it_is_read() {
    let p = Project::new(&[]);
    assert_eq!(late(2, || out(&sh(&p, "pwd").unwrap())).1.trim(), p.root.to_str().unwrap());
    let done = late(2, || out(&sh(&p, "echo a; echo b >&2; exit 0").unwrap()));
    assert_eq!(done, (0, "a\n".into(), "b\n".into()));
    let e = late(2, || sh(&p, "echo why >&2; exit 3").unwrap_err());
    assert_eq!((e.code, &*e.msg), ("R012", "sh exited with 3: why"));

    // More than a pipe holds, on both at the same time.
    let script = "head -c 4000000 /dev/zero | tr '\\0' e >&2 & head -c 4000000 /dev/zero | tr '\\0' o; wait; echo end; echo end >&2";
    let (_, o, e) = late(2, || out(&sh(&p, script).unwrap()));
    assert_eq!((o.len(), e.len()), (4_000_004, 4_000_004));
    assert!(o.ends_with("oend\n") && e.ends_with("eend\n"));
}

#[test]
fn output_is_whole_when_the_pipe_stays_open_and_the_time_is_over() {
    // The program ends in time, and nobody looks before the time is over. Something that says nothing keeps both pipes open.
    let p = Project::with(&[], |o| o.seconds = Some(4));
    let fill = "head -c 50000 /dev/zero | tr '\\0'";
    let script = format!("sleep 50 & echo $! > pid; {fill} o; {fill} e >&2; echo end; echo end >&2");
    let (_, o, e) = late(6, || out(&sh(&p, &script).unwrap()));
    kill(&p.disk("pid"));
    assert_eq!((o.len(), e.len()), (50_004, 50_004));
    assert!(o.ends_with("oend\n") && e.ends_with("eend\n"));
}

#[test]
fn a_program_that_is_stopped_still_says_its_last_words() {
    let p = Project::with(&[], |o| o.seconds = Some(1));
    let e = late(3, || sh(&p, "echo last words; sleep 50").unwrap_err());
    assert!(e.code == "R009" && e.msg.ends_with(": last words"), "{e}");

    let p = Project::with(&[], |o| o.seconds = Some(1));
    let start = Instant::now();
    let e = p.run("exec", "yes", &["without end"]).unwrap_err();
    assert!(e.code == "R009" && e.msg.contains("without end"), "{e}");
    assert!(start.elapsed() < Duration::from_secs(20), "{:?}", start.elapsed());
}

#[test]
fn what_stays_and_writes_without_end_is_not_waited_for() {
    let p = Project::new(&[]);
    for seconds in [0, 2] {
        // Without end is what must not happen; a busy computer may take some seconds.
        let start = Instant::now();
        let (_, o, _) = late(seconds, || out(&sh(&p, "echo mine; yes & echo $! > pid").unwrap()));
        let took = start.elapsed();
        assert!(alive(p.disk("pid").trim()));
        kill(&p.disk("pid"));
        assert!(o.starts_with("mine\n") || o.contains("\nmine\n"), "{:?}", &o[..o.len().min(100)]);
        assert!(took < Duration::from_secs(seconds + 20), "{took:?}");
    }
}

#[test]
fn what_stays_can_go_on_writing() {
    // It would be stopped by its first line if the pipe was closed.
    let p = Project::new(&[]);
    let done = sh(&p, "(while ! test -e go; do sleep 0.1; done; echo later; echo later >&2; echo x > lives) & echo hi").unwrap();
    assert_eq!(out(&done).1, "hi\n");
    put(&p.root.join("go"), b"");
    for _ in 0..500 {
        if p.there("lives") {
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    panic!("it was stopped");
}

#[test]
fn a_program_can_close_its_output_and_go_on() {
    let p = Project::new(&[]);
    let done = p.run("try_exec", "sh", &["-c", "echo a; exec >&- 2>&-; sleep 1; exit 3"]).unwrap();
    assert_eq!(out(&done), (3, "a\n".into(), String::new()));
}

/// On Linux a program can open its own output for reading and take away what it wrote. That must not hold us up.
#[test]
#[cfg(target_os = "linux")]
fn a_program_that_reads_its_own_output() {
    let p = Project::with(&[], |o| o.seconds = Some(3));
    let start = Instant::now();
    let _ = sh(&p, "cat < /proc/self/fd/1 > /dev/null & yes | head -c 9000000");
    assert!(start.elapsed() < Duration::from_secs(8), "{:?}", start.elapsed());
}

#[test]
fn programs_see_pending_changes_and_a_failed_run_takes_them_back() {
    let p = Project::new(&[("a", "0\n"), ("d/x", "x\n"), ("gone", "g\n")]);
    let first = p.tree();
    p.ok("write", &["a", "1\n"]);
    p.ok("write", &["n/new", "n\n"]);
    p.ok("remove", &["gone"]);
    p.ok("rename", &["d", "e"]);
    assert_eq!(out(&sh(&p, "cat a n/new e/x; ls").unwrap()).1, "1\nn\nx\na\ne\nn\n");
    p.ok("write", &["a", "2\n"]);
    sh(&p, "cat a > side").unwrap();
    p.ok("append", &["a", "3\n"]);
    p.host.rollback(0).unwrap();
    assert_eq!(p.disk("side"), "2\n", "what the program did stays");
    fs::remove_file(p.root.join("side")).unwrap();
    assert_eq!(p.tree(), first);
    assert!(undo(&p.root, &|| Ok(())).is_err());
}

#[test]
fn rollback_around_programs() {
    let p = Project::new(&[("a", "0")]);
    p.ok("write", &["a", "1"]);
    let one = p.host.savepoint();
    p.ok("write", &["a", "2"]);
    p.ok("write", &["b", "2"]);
    sh(&p, "test $(cat a) = 2").unwrap();
    let two = p.host.savepoint();
    p.ok("write", &["a", "3"]);
    sh(&p, "test $(cat a) = 3").unwrap();
    p.ok("write", &["a", "4"]);
    p.host.rollback(two).unwrap();
    assert_eq!((p.disk("a"), p.text("a")), ("2".into(), "2".into()));
    p.host.rollback(one).unwrap();
    assert_eq!((p.disk("a"), p.text("a"), p.there("b")), ("0".into(), "1".into(), false));
    sh(&p, "test $(cat a) = 1").unwrap();
    p.ok("append", &["a", "!"]);
    assert_eq!(p.commit(), ["edit a +1 -1"]);
    assert_eq!(p.disk("a"), "1!");
    p.undo();
    assert_eq!(p.disk("a"), "0");
}

#[test]
fn what_a_program_changed_after_us() {
    // After an error our change stays where the program changed it as well, and the message says so.
    let p = Project::new(&[("a", "0"), ("b", "0")]);
    p.ok("write", &["a", "1"]);
    p.ok("write", &["b", "1"]);
    sh(&p, "echo formatted > a").unwrap();
    let e = p.host.rollback(0).unwrap_err();
    assert!(e.code == "R010" && e.msg.contains("not taken back: a (changed since)"), "{e}");
    assert_eq!((p.disk("a"), p.disk("b")), ("formatted\n".into(), "0".into()));
    assert!(e.msg.contains("`tanda undo` can try again"), "{e}");
    p.host.change().cut();
    p.undo();
    assert_eq!((p.disk("a"), p.disk("b")), ("0".into(), "0".into()));

    // After a good run it belongs to the run, for undo too.
    let p = Project::new(&[("a", "0"), ("c", "c")]);
    p.ok("read", &["c"]);
    p.ok("write", &["a", "1"]);
    sh(&p, "echo formatted > a; echo d > c").unwrap();
    assert_eq!(p.text("a"), "formatted\n");
    p.ok("write", &["c", "after the program"]);
    p.commit();
    p.undo();
    assert_eq!((p.disk("a"), p.disk("c")), ("0".into(), "d\n".into()));

    // The same when the run writes the file once more.
    let p = Project::new(&[("a", "0")]);
    p.ok("write", &["a", "1"]);
    sh(&p, "echo formatted > a").unwrap();
    p.ok("append", &["a", "2"]);
    assert_eq!(p.commit(), ["edit a +2 -1"]);
    p.undo();
    assert_eq!(p.disk("a"), "0");
}

#[test]
fn in_place_changes_do_not_reach_the_copies() {
    let p = Project::new(&[("a", "0"), ("m", "m"), ("k", "k")]);
    p.ok("write", &["a", "1"]);
    p.ok("rename", &["m", "m2"]);
    p.ok("copy", &["k", "k2"]);
    sh(&p, "for f in a m2 k2; do echo more >> $f; done").unwrap();
    let e = p.host.rollback(0).unwrap_err();
    assert!(["a ", "m2 ", "k2 "].iter().all(|f| e.msg.contains(f)), "{e}");
    assert_eq!(p.disk("m"), "m", "the moved file comes back as it was");
    assert_eq!(p.disk("k"), "k");
}

#[test]
fn a_host_that_is_dropped_takes_back_what_it_wrote() {
    let mut p = Project::new(&[("a", "0")]);
    p.ok("write", &["a", "1"]);
    sh(&p, "true").unwrap();
    assert_eq!(p.disk("a"), "1");
    assert!(undo(&p.root, &|| Ok(())).unwrap_err().msg.contains("still running"));
    p.again(|_| {});
    assert_eq!(p.disk("a"), "0");
}

#[test]
fn a_program_is_not_started_when_the_files_cannot_be_written() {
    let p = Project::new(&[("a", "0")]);
    p.ok("write", &["a", "1"]);
    put(&p.root.join("a"), b"theirs");
    assert_eq!(sh(&p, "echo x > ran").unwrap_err().code, "R010");
    assert!(!p.there("ran"));
}

#[test]
fn a_plan_starts_nothing() {
    let p = Project::with(&[("a", "0\n")], |o| o.plan = true);
    p.ok("write", &["a", "1\n"]);
    let e = sh(&p, "echo x > ran").unwrap_err();
    assert!(e.code == "R011" && e.msg.contains("only a plan"), "{e}");
    let changes = p.host.commit().unwrap();
    assert_eq!(show(&changes), ["edit a +1 -1"]);
    assert_eq!(changes[0].diff, "--- a/a\n+++ b/a\n@@ -1 +1 @@\n-0\n+1\n");
    assert_eq!((p.disk("a"), p.there("ran"), p.there(".tanda")), ("0\n".into(), false, false));
}

#[test]
fn several_at_once() {
    let p = Project::new(&[]);
    let start = Instant::now();
    std::thread::scope(|s| {
        for i in 0..8 {
            let p = &p;
            s.spawn(move || {
                p.ok("write", &[&format!("f{i}"), "x"]);
                sh(p, &format!("test -f f{i} && sleep 1")).unwrap();
            });
        }
    });
    assert!(start.elapsed() < Duration::from_secs(5), "{:?}", start.elapsed());
    assert_eq!(p.commit().len(), 8);
}

/// Prints how long things take: cargo test --release -p tanda-host speed -- --ignored --nocapture
#[test]
#[ignore]
fn speed() {
    let line = "let value = compute(index, 42); // some words to look through\n".repeat(100);
    let names: Vec<String> = (0..20_000).map(|i| format!("m{}/s{}/f{i}.rs", i % 20, i % 200)).collect();
    let p = Project::new(&names.iter().map(|n| (&**n, &*line)).collect::<Vec<_>>());
    put(&p.root.join("m1/one.rs"), b"the needle\n");
    let time = |what: &str, times: u32, f: &mut dyn FnMut()| {
        let start = Instant::now();
        (0..times).for_each(|_| f());
        println!("{what}: {:?}", start.elapsed() / times);
    };
    time("files of 20000", 5, &mut || assert_eq!(p.paths("**/*.rs").len(), 20_001));
    time("search in 20000 files, 120 MB", 5, &mut || assert!(matches!(p.ok("search", &[".", "ne+dle"]), Value::List(h) if h.len() == 1)));
    time("read", 2000, &mut || drop(p.ok("read", &["m3/s3/f3.rs"])));
    time("exec true", 100, &mut || drop(p.run("exec", "true", &[]).unwrap()));
    let mut names = names.iter();
    time("edit", 2000, &mut || drop(p.ok("append", &[names.next().unwrap(), "x"])));
    time("commit of 2000 files", 1, &mut || assert_eq!(p.commit().len(), 2000));
    time("undo of 2000 files", 1, &mut || assert_eq!(p.undo().len(), 2000));
    p.ok("rename", &["m2", "z"]);
    time("commit of a folder of 1000 files", 1, &mut || assert_eq!(p.commit().len(), 1000));
}

/// Waits for a state, and fails only when it never comes.
fn until(what: &str, mut there: impl FnMut() -> bool) {
    let start = Instant::now();
    while !there() {
        assert!(start.elapsed() < Duration::from_secs(60), "never: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_stop_ends_programs_and_takes_back_files() {
    let p = Project::with(&[("a", "0"), ("b", "0")], |o| o.seconds = None);
    p.ok("write", &["a", "1"]);
    p.ok("save", &[]);
    p.ok("write", &["b", "1"]);
    std::thread::scope(|scope| {
        let run = scope.spawn(|| sh(&p, "sleep 600 & echo $! > pid; wait"));
        until("the program", || fs::read_to_string(p.root.join("pid")).is_ok_and(|pid| pid.ends_with('\n')));
        assert_eq!(p.disk("b"), "1");
        p.host.stop().unwrap();
        let e = run.join().unwrap().unwrap_err();
        assert_eq!((e.code, &*e.msg), ("R009", "stopped"));
    });
    let pid = p.disk("pid");
    until("the end of the program that it started", || !alive(pid.trim()));
    assert_eq!((p.disk("a"), p.disk("b")), ("1".into(), "0".into()));
    // Nothing comes after it.
    assert_eq!(sh(&p, "echo x > late").unwrap_err().msg, "stopped");
    assert_eq!(p.call("write", &["b", "2"]).and_then(|_| p.call("save", &[])).unwrap_err().msg, "stopped");
    assert_eq!(p.host.going().unwrap_err().msg, "stopped");
    assert!(p.host.commit().is_err());
    assert_eq!((p.disk("b"), p.there("late")), ("0".into(), false));
}

#[test]
fn a_stop_wakes_up_who_waits() {
    let p = Project::with(&[], |o| o.seconds = None);
    std::thread::scope(|scope| {
        let run = scope.spawn(|| p.host.call("wait", &[Value::Float(1e9)], &[]));
        std::thread::sleep(Duration::from_millis(20));
        p.host.stop().unwrap();
        assert_eq!(run.join().unwrap().unwrap_err().msg, "stopped");
    });
}

#[test]
fn waiting() {
    let p = Project::with(&[], |o| o.seconds = None);
    let wait = |seconds: f64| p.host.call("wait", &[Value::Float(seconds)], &[]);
    let start = Instant::now();
    assert_eq!(wait(0.03), Ok(Value::Unit));
    assert!(start.elapsed() >= Duration::from_millis(30));
    assert_eq!(wait(0.0), Ok(Value::Unit));
    for bad in [-0.5, f64::NAN, f64::INFINITY] {
        assert_eq!(wait(bad).unwrap_err().code, "R001", "{bad}");
    }
    let p = Project::with(&[], |o| o.seconds = Some(1));
    let e = p.host.call("wait", &[Value::Float(1e300)], &[]).unwrap_err();
    assert_eq!(e.code, "R001", "{e}");
    let e = p.host.call("wait", &[Value::Float(1e9)], &[]).unwrap_err();
    assert_eq!((e.code, &*e.msg), ("R009", "the program took more than 1 s"));
}

#[test]
fn no_limit_of_time_is_no_large_number() {
    for (seconds, limited) in [(None, false), (Some(u64::MAX), false), (Some(1000), true)] {
        let p = Project::with(&[], |o| o.seconds = seconds);
        assert_eq!(p.host.left().unwrap().is_some(), limited, "{seconds:?}");
        assert_eq!(out(&sh(&p, "echo x").unwrap()).1, "x\n");
    }
    let p = Project::with(&[], |o| o.seconds = Some(0));
    assert_eq!(p.host.left().unwrap_err().code, "R009");
}

#[test]
fn what_is_printed_does_not_grow_without_a_limit_of_time() {
    let line = "x".repeat(1 << 20);
    let print = |seconds| {
        let p = Project::with(&[], |o| o.seconds = seconds);
        (0..30).for_each(|i| p.host.print(&format!("{i} {line}")));
        p.host.printed()
    };
    assert_eq!(print(Some(60)).len(), 30);
    let kept = print(None);
    assert_eq!(kept[0], "... 21 earlier lines are gone");
    assert!(kept.len() == 10 && kept[9].starts_with("29 "), "{}", kept.len());
}

/// Changes `p` by hand: other contents, others of the same length, or none.
#[cfg(unix)]
fn by_hand(p: &Project, text: Option<&str>) {
    match text {
        Some(text) => fs::write(p.root.join("p"), text).unwrap(),
        None => fs::remove_file(p.root.join("p")).unwrap(),
    }
}

/// What somebody did by hand while no program was running is not the work of the next one, and not ours after a `try` that failed.
#[cfg(unix)]
#[test]
fn undo_never_overwrites_an_edit_by_hand_between_two_programs() {
    let edits = [Some("by hand"), Some("B"), None];
    for second in ["ends well", "fails in a try", "is not there", "ends well in a try that fails"] {
        for (new, edited) in edits.iter().flat_map(|edited| [(false, *edited), (true, *edited)]) {
            if new && edited.is_none() {
                continue; // it is as before, and there is nothing to take back
            }
            let p = Project::new(if new { &[] } else { &[("p", "0")] });
            p.ok("write", &["p", "A"]);
            sh(&p, "true").unwrap();
            // The clock of the disk goes on in steps, and a later change is seen by its time.
            std::thread::sleep(std::time::Duration::from_millis(20));
            by_hand(&p, edited);
            if second == "ends well" {
                sh(&p, "true").unwrap();
            } else {
                let start = p.host.savepoint();
                p.ok("write", &["x", "A"]);
                match second {
                    "fails in a try" => drop(p.run("exec", "false", &[]).unwrap_err()),
                    "is not there" => drop(p.run("exec", "no-such-program", &[]).unwrap_err()),
                    _ => drop(p.run("exec", "true", &[]).unwrap()),
                }
                p.host.rollback(start).unwrap();
                assert!(!p.there("x"));
            }
            p.commit();
            let e = undo(&p.root).err().unwrap_or_else(|| panic!("{second} {edited:?}: {:?}", p.tree()));
            assert!(e.msg.contains("this changed after the run: p"), "{e}");
            assert_eq!(p.there("p").then(|| p.disk("p")).as_deref(), edited, "{second}");
        }
    }
}

/// An edit is not forgotten when the run itself writes the file again and takes that back.
#[cfg(unix)]
#[test]
fn an_edit_by_hand_stays_one_after_a_change_that_is_taken_back() {
    for by_program in [true, false] {
        let p = Project::new(&[("p", "0")]);
        p.ok("write", &["p", "A"]);
        sh(&p, if by_program { "printf changed > p" } else { "true" }).unwrap();
        if !by_program {
            std::thread::sleep(std::time::Duration::from_millis(20));
            by_hand(&p, Some("changed"));
        }
        for program in ["true", "printf more >> p"] {
            let start = p.host.savepoint();
            p.ok("write", &["p", "2"]);
            sh(&p, "true").unwrap();
            p.host.rollback(start).unwrap();
            assert_eq!(p.disk("p"), "changed");
            if by_program {
                sh(&p, program).unwrap();
                sh(&p, "printf changed > p").unwrap();
            }
        }
        sh(&p, "true").unwrap();
        p.commit();
        match by_program {
            true => p.undo(),
            false => vec![undo(&p.root).err().unwrap().msg],
        };
        assert_eq!(p.disk("p"), if by_program { "0" } else { "changed" });
    }
}

/// What a program did to a file that was then taken back only in part is still of the run.
#[cfg(unix)]
#[test]
fn what_a_program_did_in_a_try_that_failed_can_be_undone() {
    let p = Project::new(&[("p", "0")]);
    p.ok("write", &["p", "A"]);
    sh(&p, "true").unwrap();
    let start = p.host.savepoint();
    p.ok("write", &["p", "2"]);
    sh(&p, "echo formatted > p").unwrap();
    assert!(p.host.rollback(start).unwrap_err().msg.contains("p (changed since)"));
    sh(&p, "true").unwrap();
    p.commit();
    p.undo();
    assert_eq!(p.disk("p"), "0");
}

/// While one program runs or has just ended, another one that starts does not take its work for that of somebody else.
#[cfg(unix)]
#[test]
fn programs_that_run_at_once_do_not_take_each_other_for_a_stranger() {
    for _ in 0..10 {
        let files: Vec<String> = (0..8).map(|i| format!("f{i}")).collect();
        let p = Project::new(&files.iter().map(|f| (f.as_str(), "0")).collect::<Vec<_>>());
        files.iter().for_each(|f| drop(p.ok("write", &[f, "A"])));
        sh(&p, "true").unwrap();
        std::thread::scope(|all| {
            for f in &files {
                let p = &p;
                all.spawn(move || {
                    (0..5).for_each(|i| {
                        sh(p, &format!("echo {i} >> {f}")).unwrap();
                        p.ok("append", &[f, "ours"]);
                    })
                });
            }
        });
        p.commit();
        p.undo();
        files.iter().for_each(|f| assert_eq!(p.disk(f), "0"));
    }
}

/// As a program that synchronizes folders does it: other contents with the same length and time. Undo reads them.
#[cfg(unix)]
#[test]
fn undo_never_overwrites_an_edit_that_kept_the_length_and_the_time() {
    for first in ["true", "printf C > p"] {
        for second in ["true", "false"] {
            let p = Project::new(&[("p", "0")]);
            p.ok("write", &["p", "A"]);
            sh(&p, first).unwrap();
            let time = fs::metadata(p.root.join("p")).unwrap().modified().unwrap();
            by_hand(&p, Some("B"));
            fs::File::options().write(true).open(p.root.join("p")).unwrap().set_modified(time).unwrap();
            let start = p.host.savepoint();
            p.ok("write", &["x", "A"]);
            let _ = p.run("exec", second, &[]);
            if second == "false" {
                p.host.rollback(start).unwrap();
            }
            sh(&p, "true").unwrap();
            p.commit();
            assert!(undo(&p.root).err().unwrap().msg.contains("this changed after the run: p"), "{first} {second}");
            assert_eq!(p.disk("p"), "B");
        }
    }
}
