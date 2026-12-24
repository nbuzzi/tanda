"""Libraries with a closing fn: servers, ends that go wrong, two names, stops. python3 closing.py EXE (Linux)"""
import os, signal, threading
import re as _re
src = open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "table.py"), encoding="utf8").read().split('def new(prepare')[0]
exec(src)
ENG = rustc("eng", r'''
use std::{fs, io::Write, sync::Mutex, thread, time::Duration};
static OPEN: Mutex<Option<(i64, thread::ThreadId)>> = Mutex::new(None);
fn note(t: &str) { let _ = fs::File::options().create(true).append(true).open("log").and_then(|mut f| f.write_all(format!("{t}\n").as_bytes())); }
fn hold(why: &str) { let _ = fs::write(format!("in.{why}"), ""); while !std::path::Path::new(&format!("go.{why}")).exists() { thread::sleep(Duration::from_millis(5)) } }
#[no_mangle] pub extern "C" fn e_open(n: i64) -> i64 { let mut o = OPEN.lock().unwrap(); let was = o.map_or(-1, |o| o.0); *o = Some((n, thread::current().id())); note(&format!("open {n} was {was}")); was }
#[no_mangle] pub extern "C" fn e_who() -> i64 { OPEN.lock().unwrap().map_or(-1, |o| o.0) }
#[no_mangle] pub extern "C" fn e_block() { hold("block") }
#[no_mangle] pub extern "C" fn e_nap(ms: i64) { thread::sleep(Duration::from_millis(ms as u64)) }
#[no_mangle] pub extern "C" fn e_close() -> i64 {
    let o = OPEN.lock().unwrap().take();
    note(&match o { None => "close, not open".into(), Some((n, t)) => format!("close {n}{}, f is {}", if t == thread::current().id() { "" } else { " ON ANOTHER THREAD" }, fs::read_to_string("f").unwrap_or("-".into())) });
    for c in fs::read_to_string("do").unwrap_or_default().lines() { match c {
        "hang" => hold("close"), "exit" => std::process::exit(7), "abort" => std::process::abort(), "fail" => return -5,
        "write" => fs::write("f", "by the library").unwrap(), "new" => fs::write("g", "by the library").unwrap(), "remove" => { let _ = fs::remove_file("f"); }
        "slow" => thread::sleep(Duration::from_millis(1500)), _ => {} } }
    0
}''')
def head(lib="./eng", closing=True): return f'extern {json.dumps(lib)} {{ fn e_open(n: i64) -> i64; fn e_who() -> i64; fn e_block(); fn e_nap(ms: i64); {"closing " if closing else ""}fn e_close() -> i64; }}\n'
H = "needs write, exec\n" + head()
def proj():
    d = os.path.realpath(tempfile.mkdtemp(prefix="review-cl-")); shutil.copy(ENG, d + "/eng.so"); open(d + "/old", "w").write("old"); return d
def put_(d, n, t=""): open(f"{d}/{n}", "w").write(t)
def get(d, n):
    try: return open(f"{d}/{n}").read().strip().replace("\n", " / ")
    except OSError: return "-"
def state(d): return "log: " + get(d, "log") + " | " + ", ".join(f"{n}={get(d, n)}" for n in ("f", "g", "old"))
def until(f, s=20):
    end = time.time() + s
    while not f():
        if time.time() > end: return False
        time.sleep(0.005)
    return True
def undo(d): r = subprocess.run([exe, "undo"], cwd=d, capture_output=True, text=True, timeout=60); return (r.stdout + r.stderr).strip().replace("\n", " | ")[:160]
def once(title, code, *o, do="", stop=None, d=None, cap=25, more=lambda d: None, sig=signal.SIGINT):
    d = d or proj(); put_(d, "do", do); more(d); put_(d, "p.tanda", code); t = time.time()
    p = subprocess.Popen([exe, "p.tanda", "--allow-lib", "--allow-exec", *o], cwd=d, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.PIPE); note = ""
    if stop:
        if not until(lambda: os.path.exists(f"{d}/{stop}")): note = " NEVER BEGAN"
        t = time.time(); p.send_signal(sig)
    try: out, err = p.communicate(timeout=cap); end = f"[{p.returncode}] {time.time() - t:.1f} s"
    except subprocess.TimeoutExpired: p.kill(); out, err = p.communicate(); end = f"NO END in {cap} s"
    print(f"## {title}{note}\n   {end} out: {out.decode().strip()[:200]!r} err: {err.decode().strip().replace(d, 'PROJECT')[:420]!r}\n   {state(d)}\n   undo: {undo(d)} -> {state(d).split(' | ', 1)[1]}", flush=True)
    shutil.rmtree(d, ignore_errors=True)
OK, BAD, LOOP = 'e_open(1); write("f", "1"); write("old", "new"); 5', 'e_open(1); write("f", "1"); write("old", "new"); e_who(); fail("x")', 'e_open(1); write("f", "1"); write("old", "new"); e_who(); write("begun", ""); e_who(); loop { wait(100) }'
print("# What the closing function does, after a good end, an error, a stop")
for do in ("", "fail", "write", "new", "remove", "write\nnew", "exit", "abort", "slow"):
    n = do.replace("\n", "+") or "nothing"
    once(f"{n}, good end", H + OK, do=do); once(f"{n}, error", H + BAD, do=do); once(f"{n}, Ctrl+C", H + LOOP, "--seconds", "0", do=do, stop="begun")
once("hangs, good end, --seconds 1", H + OK, "--seconds", "1", do="hang", cap=12)
once("hangs, error, then Ctrl+C", H + BAD, do="hang", stop="in.close"); once("hangs, good end, then Ctrl+C", H + OK, do="hang", stop="in.close"); once("hangs, good end, then SIGTERM", H + OK, do="hang", stop="in.close", sig=signal.SIGTERM)
once("hangs, good end after save, then Ctrl+C", H + 'e_open(1); write("f", "1"); save(); write("old", "new"); 5', do="hang", stop="in.close")
once("blocks in a call, Ctrl+C", H + 'e_open(1); write("f", "1"); e_block(); 5', stop="in.block", do="")
print("# An error in writing at the good end")
ro = lambda d: (os.mkdir(d + "/ro"),)
once("a folder of the file became a file by a started program", H + 'e_open(1); write("f", "1"); exec("sh", ["-c", "touch x"]); write("x/y", "1"); 5')
once("somebody changed the file, no closing for comparison", "needs write, exec\n" + 'let a = read("old"); write("old", a + "2"); write("f", "1"); 5')
for w, h in (("with closing", H), ("the same without closing", "needs write, exec\n" + head(closing=False))):
    # the library changes `old` after the run has read and written it in memory
    once(f"changed by others between the change and the end, {w}", h + 'e_open(1); let a = read("old"); write("f", "1"); write("old", a + "2"); e_nap(1000); write("old", "3"); write("begun", ""); write("n/m", "1"); 5', more=lambda d: threading.Thread(target=lambda: (until(lambda: get(d, "old") == "old2"), put_(d, "old", "somebody")), daemon=True).start())
    once(f"no rights in the folder at the end, {w}", h + 'e_open(1); write("f", "1"); e_who(); exec("chmod", ["500", "ro"]); write("ro/x", "1"); 5', more=ro)
    once(f"no rights, and it hangs, Ctrl+C, {w}", h + 'e_open(1); write("f", "1"); e_who(); exec("chmod", ["500", "ro"]); write("ro/x", "1"); 5', more=ro, **(dict(do="hang", stop="in.close") if "with " in w else {}))
print("# One library under two names in one run")
def names(title, b, more):
    x = f'needs write, exec\nextern "./eng" {{ fn e_open(n: i64) -> i64; closing fn e_close() -> i64; }}\nextern "{b}" {{ fn e_who() -> i64; fn e_nap(ms: i64); }}\n'
    once(title + ", second name without closing", x + "e_open(1); print(e_who()); 5", more=more)
    y = x.replace("fn e_nap(ms: i64);", "closing fn e_nap(ms: i64);").replace("closing fn e_nap(ms: i64);", "closing fn e_block();")
    once(title + ", second name with another closing function", y + 'e_open(1); print(e_who()); 5', more=lambda d: (more(d), put_(d, "go.block")))
    once(title + ", closed by the first name, then a call by the second", y + 'e_open(1); e_who(); e_close(); print(e_who()); 5', more=lambda d: (more(d), put_(d, "go.block")))
names("symbolic link", "./sym", lambda d: os.symlink("eng.so", d + "/sym.so")); names("hard link", "./hard", lambda d: os.link(d + "/eng.so", d + "/hard.so")); names("copy", "./copy", lambda d: shutil.copy(ENG, d + "/copy.so")); names("./eng.so", "./eng.so", lambda d: None)
print("# par_map")
once("in par_map", H + '[1, 2].par_map(|n| e_open(n)); 5'); once("in par_map through a function", H + 'fn g(n: Int) -> Int { e_open(n) }\nlet a = [1, 2].par_map(g); 5'); once("in par_map after a call", H + 'fn g(n: Int) -> Int { e_open(n) }\ne_open(1); let f = g; [1, 2].par_map(|n| f(n)); 5')
once("a stop while par_map works, library called before", H + 'e_open(1); write("begun", ""); e_who(); let a = [1, 2, 3, 4].par_map(|n| { let mut i = 0; loop { i += n; if i < 0 { break; } } i }); 5', "--seconds", "0", stop="begun")
print("# A server: A is in the library, B wants it", flush=True)
def server(*more):
    d = proj(); s = Server.__new__(Server); global ALL; keep = ALL; ALL = [*ALL, *more]
    try: s.__init__(d)
    finally: ALL = keep
    return s
def cancel(s, n): s.p.stdin.write((json.dumps(dict(jsonrpc="2.0", method="notifications/cancelled", params=dict(requestId=n))) + "\n").encode()); s.p.stdin.flush()
ask = lambda s, t="B": print(f"   {t}: {s.go(H + 'e_who()')[:150]} | f={get(s.d, 'f')}, old={get(s.d, 'old')}", flush=True)
def freed(s, cap=20): t = time.time(); ok = until(lambda: "another program" not in s.go(H + "e_who()"), cap); print(f"   B gets it: {ok} after {time.time() - t:.1f} s: {s.go(H + 'e_who()')[:80]} | {state(s.d)}", flush=True)
for title, code, wait_, act in [
    ("A blocks, is cancelled, comes back", 'write("f", "1"); write("old", "new"); e_open(1); e_block();', "in.block", "go.block"),
    ("A works, is cancelled", 'write("f", "1"); write("old", "new"); e_open(1); write("begun", ""); e_who(); loop { wait(50) }', "begun", None),
    ("A computes, is cancelled", 'write("f", "1"); write("old", "new"); e_open(1); write("begun", ""); e_who(); loop { }', "begun", None),
    ("A has hung in its closing, is cancelled, comes back", 'write("f", "1"); write("old", "new"); e_open(1); 5', "in.close", "go.close")]:
    print("##", title); s = server("--seconds", "0"); put_(s.d, "do", "hang" if wait_ == "in.close" else ""); a = s.run(H + code); print("   began:", until(lambda: os.path.exists(f"{s.d}/{wait_}"))); ask(s); t = time.time(); cancel(s, a)
    print("   A:", s.wait(a, 2)[:150]); ask(s)
    if act: time.sleep(5); ask(s, "B 7 s later"); put_(s.d, act)
    freed(s); s.end()
print("## A hangs for ever, is cancelled; then the client goes"); s = server("--seconds", "0"); a = s.run(H + 'write("f", "1"); e_open(1); e_block();'); until(lambda: os.path.exists(s.d + "/in.block")); cancel(s, a); time.sleep(15); ask(s, "B 15 s later")
t = time.time(); s.p.stdin.close()
try: print(f"   the server ends: {s.p.wait(20)} after {time.time() - t:.1f} s | {state(s.d)}")
except subprocess.TimeoutExpired: print("   THE SERVER DOES NOT END in 20 s"); s.p.kill()
print("## A hangs in its closing with --seconds 1, nobody cancels"); s = server("--seconds", "1"); put_(s.d, "do", "hang"); a = s.run(H + 'write("f", "1"); e_open(1); 5'); print("   A:", s.wait(a, 6)[:150]); ask(s); put_(s.d, "go.close"); print("   A:", s.wait(a, 6)[:150]); s.end()
print("## B without closing is in the library, A opens and closes it"); s = server("--seconds", "0"); b = s.run("needs write, exec\n" + head(closing=False) + 'print(e_open(2)); e_block(); e_who()'); until(lambda: os.path.exists(s.d + "/in.block")); print("   A:", s.go(H + "e_open(1)")[:150]); put_(s.d, "go.block"); print("   B:", s.wait(b)[:150], "|", state(s.d)); s.end()
print("## The library is replaced on the disk while A has it"); s = server("--seconds", "0"); a = s.run(H + 'e_open(1); e_block(); 5'); until(lambda: os.path.exists(s.d + "/in.block")); shutil.copy(GOOD, s.d + "/n"); os.replace(s.d + "/n", s.d + "/eng.so"); ask(s); put_(s.d, "go.block"); print("   A:", s.wait(a)[:150], "|", state(s.d)); ask(s, "B after it"); s.end()
print("## 300 runs, a third is cancelled at some moment", flush=True); s = server("--seconds", "20"); count = {}; random_ = __import__("random").Random(5); wrong = []
for i in range(100):
    ids = [s.run(H + f'let was = e_open({i * 3 + k}); write("t{i}_{k}", "1"); e_nap({random_.randint(0, 6)}); let me = e_who(); if was != -1 || me != {i * 3 + k} {{ fail(f"MIXED {{was}} {{me}}") }} me') for k in range(3)]
    time.sleep(random_.random() * 0.012); cancel(s, ids[random_.randrange(3)])
    for n in ids:
        r = s.wait(n, 5); k = "R012" if "another program" in r else "MIXED" if _re.search(r"MIXED -?\d", r) else "cancelled" if "NO ANSWER" in r or r == "" else "well" if r.split(" ")[0].isdigit() else r[:70]; count[k] = count.get(k, 0) + 1
lines = open(s.d + "/log").read().splitlines(); opens, closes_ = [l.split()[1] for l in lines if l.startswith("open")], [l.split()[1].strip(",") for l in lines if l.startswith("close")]
print("   RESULT", count, "| opened", len(opens), "closed", len(closes_), "in the same order:", opens == closes_, "| odd lines:", [l for l in lines if "ANOTHER" in l or "not open" in l or "was -1" not in l and l.startswith("open")][:5]); ask(s); s.end()
print("## 60 stops of the server with three runs in three libraries", flush=True); bad = []
for i in range(60):
    d = proj(); [shutil.copy(ENG, f"{d}/e{k}.so") for k in range(3)]; s = Server(d); ids = [s.run(H.replace("./eng", f"./e{k}") + f'write("t{k}", "1"); e_open({k}); e_nap({k * 7}); loop {{ wait(3); e_who(); }}') for k in range(3)]
    time.sleep(0.02 + i * 0.002); s.p.send_signal(signal.SIGTERM); t = time.time()
    try: c = s.p.wait(20)
    except subprocess.TimeoutExpired: c = "no end"; s.p.kill()
    log = get(d, "log"); left = [f for f in os.listdir(d) if f[0] == "t"]
    if c != 130 or log.count("open") != log.count("close") or left or time.time() - t > 2: bad.append((i, c, round(time.time() - t, 1), left, log[:150]))
    shutil.rmtree(d, ignore_errors=True)
print("   RESULT 60 stops, odd:", len(bad), bad[:4])
shutil.rmtree(made, ignore_errors=True); print("end of closing")
