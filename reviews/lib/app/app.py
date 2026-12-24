"""The app of the trial with its engine, whose end is said with `closing fn`. python3 review/app/app.py EXE (Linux)"""
import os, shutil, signal, subprocess, sys, tempfile, time
here = os.path.dirname(os.path.abspath(__file__)); exe = os.path.abspath(sys.argv[1]); made = tempfile.mkdtemp(prefix="review-app-"); so = made + "/libengine.so"
subprocess.run(["cc", "-std=c11", "-O2", "-shared", "-fPIC", "-w", "-o", so, here + "/shim.c", "-lpthread"], check=True)
ENGINE = open(here + "/app/engine.tanda", encoding="utf8").read(); MAIN = open(here + "/app/main.tanda", encoding="utf8").read()
CLOSE = "  fn engine_close(engine: ptr) -> i32;\n"; END = "\nengine_close(engine);\nmatch ended"
assert ENGINE.count(CLOSE) == 1 and MAIN.count(END) == 1
with_end = ENGINE.replace(CLOSE, CLOSE + "  closing fn engine_end() -> i32;\n  fn engine_block();\n  fn engine_crash();\n")
without = MAIN.replace(END, "\nmatch ended")                       # the app leaves the closing to Tanda
SMALL = 'use "engine.tanda";\nuse "messages.tanda";\nneeds lib("./libengine.so"), write("f")\nwrite("f", "1");\nlet engine = open_engine();\nsend(engine, start_stream(1, 6000, 60, "x"));\nfor i in 0..20 { news(engine); wait(0.02); }\n'
def folder(engine=with_end, main=without):
    d = tempfile.mkdtemp(prefix="p-", dir=made); [shutil.copy(f"{here}/app/{f}", d) for f in os.listdir(here + "/app") if f.endswith(".tanda")]; shutil.copy(so, d)
    open(d + "/engine.tanda", "w").write(engine); open(d + "/main.tanda", "w").write(main); return d
def rd(d, n):
    try: return open(f"{d}/{n}").read()
    except OSError: return None
def go(title, engine=with_end, main=without, typed="start\n", then=1.0, acts=(), eof=False, do="", seconds="0", limit=12, args=("main.tanda",)):
    d = folder(engine, main); env = {**os.environ, "REVIEW_LOG": d + "/log", "REVIEW_REC": d + "/rec", "REVIEW_DO": do, "ENGINE_CLOSED": d + "/closed"}
    p = subprocess.Popen([exe, "--seconds", seconds, "--allow-lib=./libengine.so,libc.so.6", *args], cwd=d, env=env, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
    p.stdin.write(typed); p.stdin.flush(); time.sleep(then); t = time.time()
    if eof: p.stdin.close(); p.stdin = None
    for pause, sig in acts: time.sleep(pause); p.poll() is None and p.send_signal(sig)
    if p.stdin and not acts: pass
    try: out, err = p.communicate(timeout=limit) if not p.stdin else (None, None) if p.wait(limit) is None else (p.stdout.read(), p.stderr.read()); end = f"exit {p.returncode} after {time.time() - t:.1f} s"
    except subprocess.TimeoutExpired: p.kill(); out, err = p.stdout.read(), p.stderr.read(); end = f"NO END in {limit} s"
    rec = (rd(d, "rec") or "").splitlines(); log = (rd(d, "log") or "").strip().splitlines()
    print(f"## {title}\n   {end} | closed {log.count('closed')} times | recording {len(rec)} lines, its end {'is there' if rec[-1:] == ['END'] else 'IS MISSING'}, {rec.count('END')} times | engine says closed: {rd(d, 'closed') is not None} | settings.json {rd(d, 'settings.json') is not None} | f {rd(d, 'f')}\n   log: {' / '.join(log)}\n   out: {out.strip()[-160:]!r} err: {err.strip()[:330]!r}", flush=True); shutil.rmtree(d, ignore_errors=True)
I, T, H = signal.SIGINT, signal.SIGTERM, signal.SIGHUP
go("engine_close itself as the closing fn", ENGINE.replace(CLOSE, "  closing" + CLOSE[1:]))
print("# CONTROL: the app of the trial as it is, without closing fn"); go("quit", ENGINE, MAIN, "start\nquit\n"); go("SIGINT", ENGINE, MAIN, acts=[(0, I)]); go("--seconds 1", ENGINE, MAIN, seconds="1", then=0)
for name, main in (("the app never closes the engine", without), ("the app closes it with engine_close at its end too", MAIN)):
    print("#", name)
    go("quit", main=main, typed="start\nquit\n"); go("quit, a setting changed", main=main, typed="start\ngain 2 0.5\nwait 0.3\nstop\nquit\n"); go("end of the input", main=main, eof=True)
    go("an error inside of the try of the app", main=main.replace("    turns += 1;", "    turns += 1; if turns == 40 { let z = [1][turns]; }"))
    go("--seconds 1", main=main, seconds="1", then=0)
    for s in (I, T, H): go(s.name, main=main, acts=[(0, s)])
    go("SIGINT, a setting changed just before", main=main, typed="start\ngain 2 0.5\n", acts=[(0, I)])
    go("SIGINT twice, 0.03 s between", main=main, acts=[(0, I), (0.03, I)]); go("SIGINT three times", main=main, acts=[(0, I), (0.01, I), (0.01, I)])
print("# errors that nobody catches, in a small program with the same engine")
for title, last in {"good end": "1", "an error": "[1][5]", "fail": 'fail("no")', "engine_close by the program, then an error": "engine_close(engine); [1][5]", "engine_end by the program": "engine_end()", "engine_end by the program, then an error": "engine_end(); [1][5]", "opened again after engine_end": "engine_end(); let e = open_engine(); news(e); 2", "opened twice, one is closed": "let e = open_engine(); engine_close(engine); 2", "steps used up": "loop { news(engine); }", "the engine crashes": "engine_crash(); 1"}.items():
    go(title, main=SMALL + last, seconds="60", args=("main.tanda", "--steps", "100000") if title == "steps used up" else ("main.tanda",), then=0.2)
go("a call of the engine never comes back, SIGINT", main=SMALL + "engine_block(); 1", acts=[(0, I)]); go("a call of the engine never comes back, --seconds 1", main=SMALL + "engine_block(); 1", seconds="1", limit=8)
print("# the closing takes long")
go("hangs after quit, limit 60 s of the program", do="hang", typed="start\nquit\n", seconds="60", limit=8); go("hangs after quit, then SIGINT", do="hang", typed="start\nquit\n", acts=[(0.5, I)]); go("hangs after SIGINT", do="hang", acts=[(0, I)]); go("hangs after SIGINT, a second one after 1 s", do="hang", acts=[(0, I), (1, I)]); go("hangs after --seconds 1", do="hang", seconds="1", then=0, limit=8)
for ms in (2000, 5000): go(f"needs {ms} ms, quit", do=f"slow {ms}", typed="start\nquit\n"); go(f"needs {ms} ms, SIGINT", do=f"slow {ms}", acts=[(0, I)]); go(f"needs {ms} ms, SIGTERM", do=f"slow {ms}", acts=[(0, T)])
go("SIGKILL", acts=[(0, signal.SIGKILL)])
print("# stops at 60 moments"); bad = []; n = 60
for i in range(n):
    d = folder(); p = subprocess.Popen([exe, "--seconds", "0", "--allow-lib=./libengine.so,libc.so.6", "main.tanda"], cwd=d, env={**os.environ, "REVIEW_LOG": d + "/log", "REVIEW_REC": d + "/rec"}, stdin=subprocess.PIPE, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE)
    p.stdin.write(b"start\ngain 2 0.4\n"); p.stdin.flush(); time.sleep(0.01 + i * 0.006); p.send_signal([I, T, H][i % 3])
    try: c = p.wait(10)
    except subprocess.TimeoutExpired: p.kill(); c = "no end"
    log = (rd(d, "log") or "").split("\n"); o, e = log.count("open"), log.count("closed"); rec = rd(d, "rec")
    if o != e or c not in (130, -2, -15, -1) and c != 130 or o and not (rec or "").endswith("END\n") or any("GONE" in l or "NO" in l.split() for l in log): bad.append((i, c, log))
    if not i: first = c
    bad_open = o; shutil.rmtree(d, ignore_errors=True)
print(f"RESULT {n} stops, odd {len(bad)} {str(bad[:4])[:700]}")
shutil.rmtree(made, ignore_errors=True); print("end of app")
