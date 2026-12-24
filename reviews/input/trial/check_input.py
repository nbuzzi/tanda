"""Tries the app and input() as somebody who uses them, on Linux and Windows. Uses only this folder, a folder of its own for the time
of the run, and no network. With a compiler for C (cc on Linux, cl on Windows: "x64 Native Tools Command Prompt") also the engine.
usage: python check_input.py PATH_TO_TANDA"""
import json, os, shutil, signal, subprocess, sys, tempfile, threading, time
from pathlib import Path

WIN = os.name == "nt"
HERE = Path(__file__).resolve().parent
TANDA = str(Path(sys.argv[1]).resolve())
PIPE = subprocess.PIPE
faults = 0
BEGIN = time.time()


def say(good, name, text=""):
    global faults
    faults += good is False
    word = "look " if good is None else "ok   " if good else "FAULT"
    print(f"{word} {name}: {str(text).replace(str(root), 'FOLDER')[:600]}".replace("\n", " / "), flush=True)


def begin(args, **more):
    flags = {"creationflags": subprocess.CREATE_NEW_PROCESS_GROUP} if WIN else {}
    return subprocess.Popen([TANDA, *args], cwd=root, **{"stdin": PIPE, "stdout": PIPE, "stderr": PIPE, **flags, **more})


def finish(app, seconds=40):
    try:
        out, err = app.communicate(timeout=seconds)
    except subprocess.TimeoutExpired:
        app.kill()
        out, err = app.communicate()
        err += b" KILLED: it did not end"
    return app.returncode, out.decode("utf-8", "replace").replace("\r\n", "\n"), err.decode("utf-8", "replace").replace("\r\n", "\n")


def code(text, given=b"", *args, **more):
    """Runs a program with this input: bytes, or a file."""
    (root / "p.tanda").write_text(text, encoding="utf-8")
    app = begin(["--steps", "3000000", "--seconds", "20", *args, "p.tanda"], **({} if isinstance(given, bytes) else {"stdin": given}), **more)
    if isinstance(given, bytes):
        def feed():
            try:
                app.stdin.write(given)
                app.stdin.close()
            except OSError:
                pass
            app.stdin = None
        thread = threading.Thread(target=feed, daemon=True)
        thread.start()
        thread.join(15)
    return finish(app)


def memory(pid):
    if not WIN:
        return int(open(f"/proc/{pid}/statm").read().split()[1]) * 4 // 1024
    import ctypes, ctypes.wintypes as w
    k = ctypes.WinDLL("kernel32")
    k.OpenProcess.restype, k.OpenProcess.argtypes, k.CloseHandle.argtypes = w.HANDLE, [w.DWORD, w.BOOL, w.DWORD], [w.HANDLE]
    h, m = k.OpenProcess(0x1000, False, pid), (ctypes.c_size_t * 10)()
    k.K32GetProcessMemoryInfo(w.HANDLE(h), ctypes.byref(m), 80)
    k.CloseHandle(h)
    return m[2] >> 20


# ---- the app ----

def app_checks():
    closed = root / "closed.txt"
    allow = "--allow-lib=./libengine.so"
    built = False
    if shutil.which("cl" if WIN else "cc"):
        build = ["cmd", "/c", str(HERE / "engine" / "build.bat"), str(root)] if WIN else ["sh", str(HERE / "engine" / "build.sh"), str(root)]
        made = subprocess.run(build, capture_output=True)
        built = (root / "libengine.so").exists()
        say(built, "build the engine", "" if built else (made.stdout + made.stderr).decode("utf-8", "replace"))
    else:
        say(None, "no compiler for C", "the app runs with an engine that says nothing")
    for file in (HERE / "app").glob("*.tanda"):
        shutil.copy(file, root)
    if not built:
        shutil.copy(HERE / "app" / "engine_none.tanda.txt", root / "engine.tanda")

    def start(pieces, stop=False):
        closed.unlink(missing_ok=True)
        app = begin(["--seconds", "0", allow, "main.tanda"], env={**os.environ, "ENGINE_CLOSED": str(closed)})
        try:
            for text, pause in pieces:
                if callable(text):
                    text()
                    continue
                app.stdin.write(text.encode() if isinstance(text, str) else text)
                app.stdin.flush()
                time.sleep(pause)
        except OSError:
            pass  # it ended early, and what it said is looked at below
        since = time.time()
        if stop:
            app.send_signal(signal.CTRL_BREAK_EVENT if WIN else signal.SIGINT)
        out = finish(app, 30)
        return (*out, time.time() - since)

    gone = lambda: closed.exists() or not built
    for file in sorted(root.glob("*.tanda")):
        if file.name != "main.tanda":
            done = subprocess.run([TANDA, "test", allow, file.name], cwd=root, capture_output=True)
            text = (done.stdout + done.stderr).decode("utf-8", "replace")
            say(done.returncode == 0 or "no test" in text, f"tests of {file.name}", text.strip()[-200:])
    exit_, out, err, _ = start([("scene game\nstart\nwait 0.6\ngain 2 0.5\ngain 9 1\ngain 2 inf\nstart\nstatus\nstop\ndance\nquit\n", 0)])
    wants = ["not done: there is no source 9", "not done: the gain of Microphone is inf, and has to be 0 to 10", "not done: unknown command dance"]
    wants += ["not done: the engine cannot do that now", "live", "off"] if built else []
    missing = [x for x in wants if x not in out.splitlines()]
    say(exit_ == 0 and gone() and not missing, "all commands at once", (missing, exit_, out, err))
    kept = json.loads((root / "settings.json").read_text(encoding="utf-8"))
    say(kept["scene"] == "game" and kept["sources"][1]["gain"] == 0.5, "the settings were kept")
    exit_, out, err, _ = start([("address lost\nsta", 0.7), ("rt\n", 1.7), ("status\n", 0.3)])
    say(exit_ == 0 and gone() and "unknown" not in out and "scene game" in out and (not built or "the server closed the connection (-20)" in out), "a line in two pieces, a trouble of the engine, the end", (exit_, out, err))
    exit_, out, err, took = start([("wait 1.5\nstatus\ngain 9 1", 0.1)])
    say(exit_ == 0 and "scene game" in out and "no source 9" in out and 1 < took < 6, "the end of the input while a wait goes on", (round(took, 1), exit_, out, err))
    exit_, out, err, _ = start([(b"status\n\xff\xfe\n" + b"x" * 2_000_000 + b"\ngain 2 0.3\nquit\n", 0.2)])
    say(exit_ == 0 and "line 2 of the input" in out and "line 3 of the input" in out and "0.3" in (root / "settings.json").read_text(encoding="utf-8"), "bad lines do not end the app", (exit_, out[-300:], err))

    # A writer that never stops: the engine is still heard, and a stop still works
    app = begin(["--seconds", "0", allow, "main.tanda"], env={**os.environ, "ENGINE_CLOSED": str(closed)})
    app.stdin.write(b"address lost\nstart\n")
    count = writer(app, b"gain 2 0.5\nmute 1\nunmute 1\n" * 300, 0, 20)
    heard = []
    threading.Thread(target=lambda: heard.extend((x, time.time()) for x in app.stdout), daemon=True).start()
    since = time.time()
    time.sleep(3)
    app.send_signal(signal.CTRL_BREAK_EVENT if WIN else signal.SIGINT)
    stop = time.time()
    try:
        exit_ = app.wait(20)
    except subprocess.TimeoutExpired:
        app.kill()
        exit_ = "KILLED"
    took, said = time.time() - stop, [(x.decode().strip(), round(t - since, 2)) for x, t in heard]
    say(exit_ == 130 and took < 3 and (not built or any("(-20)" in x and t < 2.8 for x, t in said)), "the app with a writer that never stops", (exit_, f"stop {took:.2f} s", said[:5], f"{count[0] // 9} lines taken in 3 s"))
    exit_, out, err, took = start([(b"gain 2 0.25\ngain 2 0.75\n" * 5000 + b"status\nquit\n", 0)])
    say(exit_ == 0 and "scene" in out and "0.75" in (root / "settings.json").read_text(encoding="utf-8"), "the app with 10,000 lines", (f"{took:.2f} s", exit_, out[-200:], err))

    def in_the_way():
        (root / "settings.json").unlink()
        (root / "settings.json").mkdir()
    exit_, out, err, _ = start([("start\n", 0.7), (in_the_way, 0), ("gain 2 0.4\n", 0.6), ("status\nquit\n", 0)])
    say(exit_ == 0 and gone() and out.count("the settings are not saved") == 1, "settings that cannot be written", (exit_, out, err))
    if (root / "settings.json").is_dir():
        (root / "settings.json").rmdir()
    (root / "settings.json").write_text(json.dumps({**kept, "kbit": 5}), encoding="utf-8")
    exit_, out, err, _ = start([])
    say(exit_ == 1 and "kbit is 5" in err and not closed.exists(), "settings that cannot be used", (exit_, out, err))
    (root / "settings.json").unlink()
    exit_, out, err, took = start([("start\n", 1.2)], stop=True)
    say(exit_ == 130 and "tanda: stopped" in err and took < 3 and (not built or "live" in out), "a stop", (round(took, 2), exit_, out, err, f"engine closed: {closed.exists()}"))


# ---- input() alone ----

ALL = """let i = input(); let mut out: [Str] = []; let mut on = true; let mut turns = 0;
while on { turns += 1; while on && i.wait_line(SECONDS) { match try { i.read_line() } {
  Ok(Some(l)) => out.push(if l.len() > 30 { f"{l.len()} long" } else { l }), Ok(None) => { on = false; } Err(e) => out.push(f"! {e}") } } wait(0.002); }
out.push(str(i.read_line())); out.push(str(i.wait_line(0))); out.join("|")"""


def lines():
    big = b"x" * (5 << 20)
    for seconds in ("5", "0"):
        ask = ALL.replace("SECONDS", seconds)
        for name, given, wants in (
            ("5 MB between two good lines", b"good\n" + big + b"\nagain\n", "good|! line 2 of the input has more than 1 MB|again|"),
            ("5 MB and no end", b"good\n" + big, "good|! line 2 of the input has more than 1 MB|"),
            ("broken UTF-8", b"a\n\xc3\nb\xff\n\xc3\xb1\n", "a|! line 2 of the input is not text in UTF-8, from its byte 1|! line 3 of the input is not text in UTF-8, from its byte 2|\u00f1|"),
            ("CR, BOM, NUL, last without an end", b"\xef\xbb\xbfa\r\nb\rc\n\n\0\nlast", "a|b\rc||\0|last|"),
            ("nothing", b"", ""),
        ):
            exit_, out, err = code(ask, given)
            say(exit_ == 0 and out.startswith(wants) and out.strip().lower().endswith(("none|true", "null|true")), f"{name}, wait_line({seconds})", (exit_, out, err))
        exit_, out, err = code(ask, subprocess.DEVNULL)
        say(exit_ == 0, f"no input, wait_line({seconds})", (exit_, out, err))
        if not WIN:
            folder = os.open(root, os.O_RDONLY)
            exit_, out, err = code(ask, folder)
            os.close(folder)
            say(exit_ == 0 and out.startswith("! cannot read the standard input: it is a folder|"), f"a folder, wait_line({seconds})", (exit_, out, err))
            exit_, out, err = code(ask, None, preexec_fn=lambda: os.close(0))
            say(exit_ == 0, f"closed, wait_line({seconds})", (exit_, out, err))


def who():
    for name, text, wants in (("stdin() after input()", "let i = input(); let r = try { stdin() }; (str(r), i.read_line())", "stdin() cannot give all of it"),
                              ("input() after stdin()", "let s = stdin(); let r = try { input().read_line() }; (str(r), s)", "input() has no lines to give"),
                              ("stdin() after close", "input().close(); let r = try { stdin() }; str(r)", "stdin() cannot give all of it")):
        exit_, out, err = code(text, b"one\ntwo\n")
        say(exit_ == 0 and wants in out and ("one" in out or "close" in name), name, (exit_, out, err))
    app = begin(["--seconds", "10", "-"])
    app.stdin.write(b"let r = try { input().read_line() }; str(r)\nlet more = 1;\n1\n")
    exit_, out, err = finish(app)
    say(None, "tanda - with input() in a try", (exit_, out, err))
    app = begin(["--seconds", "10", "-"])
    app.stdin.write(b"input().read_line()\n")
    exit_, out, err = finish(app)
    say(exit_ == 1 and "R010" in err and "no standard input" in err, "tanda -", (exit_, out, err))
    # An item of par_map fails while another waits for the input, which stays open
    for name, call in (("input().read_line()", "i.read_line()"), ("stdin()", "Some(stdin())")):
        (root / "p.tanda").write_text(("let i = input();\n" if "i." in call else "") + "[0, 1].par_map(|n| { if n == 0 { " + call + " } else { wait(0.3); fail(\"the real error\") } })", encoding="utf-8")
        app, since = begin(["--seconds", "6", "p.tanda"]), time.time()
        app.wait(20)
        took = time.time() - since
        exit_, out, err = finish(app)
        say(took < 3 and "the real error" in err, f"par_map, one fails while another is in {name}", (round(took, 1), exit_, out, err))


def broken():
    """An input that breaks in the middle of a line, and stdin() in its other cases. Only where the system has such consoles."""
    if not WIN:
        import pty, tty
        for seconds in ("5", "0"):
            ours, theirs = pty.openpty()
            tty.setraw(theirs)
            os.write(theirs, b"first\nbackup")
            (root / "p.tanda").write_text(ALL.replace("SECONDS", seconds), encoding="utf-8")
            app = begin(["--seconds", "20", "p.tanda"], stdin=ours)
            time.sleep(0.8)
            os.close(theirs)
            exit_, out, err = finish(app)
            os.close(ours)
            say(exit_ == 0 and out.startswith("first|! cannot read the standard input") and "backup" not in out, f"broken in the middle of a line, wait_line({seconds})", (exit_, out, err))
        folder = os.open(root, os.O_RDONLY)
        exit_, out, err = code("stdin()", folder)
        os.close(folder)
        say(exit_ == 1 and "it is a folder" in err and "os error" not in err, "stdin() of a folder", (exit_, out, err))
    exit_, out, err = code("let all = [1, 2, 3].par_map(|n| stdin()); (all[0] == all[2], all[1], stdin())", b"\xc3\xb1\n")
    say(exit_ == 0 and out.count("\u00f1") == 2, "stdin() from three threads", (exit_, out, err))
    exit_, out, err = code("stdin().len()", b"z" * (30 << 20))
    say(exit_ == 0 and "31457280" in out, "stdin() of 30 MB", (exit_, out, err))


def writer(app, block, pause, seconds):
    """Writes the block again and again, and counts what was taken."""
    count = [0]

    def go():
        begun, turn = time.time(), 0
        try:
            while time.time() - begun < seconds:
                app.stdin.write(block)
                app.stdin.flush()
                count[0] += len(block)
                turn += 1
                if pause:
                    time.sleep(max(0, begun + turn * pause - time.time()))
        except (OSError, ValueError):
            pass
        try:
            app.stdin.close()
        except OSError:
            pass
    threading.Thread(target=go, daemon=True).start()
    return count


def rates():
    (root / "slow.tanda").write_text('let i = input(); let mut n = 0; for _ in 0..200 { n += i.read_line().or("").len() + 1; wait(0.015); } n', encoding="utf-8")
    app = begin(["--seconds", "60", "slow.tanda"])
    count = writer(app, b"y" * 999 + b"\n", 0, 30)
    most, begun = 0, time.time()
    while app.poll() is None and time.time() - begun < 50:
        try:
            most = max(most, memory(app.pid))
        except (OSError, ValueError):
            break
        time.sleep(0.05)
    out = app.stdout.read().decode()
    say(app.poll() == 0 and most < 60 and count[0] < 1_500_000, "a writer that is faster", f"the program took {out.strip()} bytes, {count[0]} were written, at most {most} MB of memory")
    turn = "next = next + 1.0 / 60.0; if next < clock() { late += 1; next = clock(); } wait(next - clock());"
    head = "let i = input(); let begun = clock(); let mut next = clock(); let mut late = 0; let mut turns = 0; let mut n = 0; let mut on = true; let mut longest = 0.0;\nwhile on && clock() - begun < 5.0 { turns += 1; let t = clock();"
    tail = f"longest = max(longest, clock() - t); {turn} }}\nf\"{{turns}} turns and {{n}} lines in {{(clock() - begun):.1f}} s, {{late}} late, the longest {{(longest * 1000.0):.1f}} ms\""
    forms = {
        "all that is there": "while on && i.wait_line(0) { match i.read_line() { Some(l) => { n += 1; } None => { on = false; } } }",
        "one in each turn": "if i.wait_line(0) { match i.read_line() { Some(l) => { n += 1; } None => { on = false; } } }",
        "5 ms, as in SPEC": "while on && clock() - t < 0.005 && i.wait_line(0) { match i.read_line() { Some(l) => { n += 1; } None => { on = false; } } }",
    }
    for name, form in forms.items():
        for speed, block, pause in (("10,000 lines a second", b"line of the input 1234\n" * 100, 0.01), ("as fast as it can", b"line of the input 1234\n" * 2000, 0)):
            (root / "turns.tanda").write_text(f"{head} {form} {tail}", encoding="utf-8")
            app = begin(["--seconds", "30", "turns.tanda"])
            count = writer(app, block, pause, 8)
            begun = time.time()
            while app.poll() is None and time.time() - begun < 25:
                time.sleep(0.05)
            exit_ = app.poll()
            if exit_ is None:
                app.kill()
            out, err = app.stdout.read().decode(), app.stderr.read().decode()
            turns = int(out.strip().strip('"').split()[0]) if out.strip() else 0
            say(turns > 270 if "SPEC" in name else None, f"{name}, {speed}", (exit_, out.strip(), err.strip(), f"{count[0] // 23} lines written"))


with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as folder:
    root = Path(folder).resolve()
    only = sys.argv[2:]
    for part in (app_checks, lines, who, broken, rates):
        if only and part.__name__ not in only:
            continue
        try:
            part()
        except Exception as e:
            say(False, part.__name__, f"the check itself failed: {e!r}")
    print(f"faults: {faults}, {time.time() - BEGIN:.0f} s")
sys.exit(faults > 0)
