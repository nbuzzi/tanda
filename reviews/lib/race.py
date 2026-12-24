"""Runs of one server that load and write in every order, and the end with _exit. python3 race.py EXE (Linux)"""
import os, random, signal, threading
src = open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "table.py"), encoding="utf8").read().split('def new(prepare')[0]
exec(src)
def ctor(name, ms): return rustc(name, who(1) + '\n#[used] #[link_section = ".init_array"] static B: extern "C" fn() = b; extern "C" fn b() { std::thread::sleep(std::time::Duration::from_millis(%d)) }' % ms)
show = lambda lib="./engine": call(lib) + "who()"
SLOW5, Q = ctor("slow5", 5000), [ctor(f"q{m}", m) for m in (0, 5, 30)]
raw = open(EVIL, "rb").read()
def start(prepare, *more):
    d = project(); prepare(d); s = Server.__new__(Server); global ALL; keep = ALL; ALL = [*ALL, *more]
    try: s.__init__(d)
    finally: ALL = keep
    return s
def slow(d): os.mkdir(d + "/l"); shutil.copy(SLOW5, d + "/l/slow.so"); os.mkdir(d + "/m"); shutil.copy(GOOD, d + "/m/engine.so")
def evil(to): return f'copy("store/evil.bin", "{to}"); '
END_ = "save(); [0][3]"
def times(s, runs, act=()):
    """runs: name, second when it does its work, code. All are asked at once, because no thread begins while a library is loaded."""
    t = time.time(); ids = {s.run(("needs write, exec\n" if "copy(" in c or "write(" in c or "exec(" in c else "") + e + f"wait({at}); " + c): n for n, at, e, c in runs}; out = {}
    acts = sorted(act, key=lambda a: a[0]); end = t + 25
    while len(out) < len(ids) and time.time() < end:
        while acts and time.time() - t >= acts[0][0]: acts.pop(0)[1](s, {n: i for i, n in ids.items()})
        try: m = s.q.get(timeout=0.05)
        except queue.Empty: continue
        if m.get("id") in ids: s.got[m["id"]] = m; out[ids[m["id"]]] = (time.time() - t, s.wait(m["id"])[:110])
    for n in ids.values(): print(f"   {n:42}", "%.1f s  %s" % out[n] if n in out else "NO ANSWER in 25 s")
L = ("loads ./l/slow (1 s to 6 s)", 1, call("./l/slow"), "who()")
cancel = lambda name: lambda s, ids: (s.p.stdin.write((json.dumps(dict(jsonrpc="2.0", method="notifications/cancelled", params=dict(requestId=ids[name]))) + "\n").encode()), s.p.stdin.flush())
print("# A library loads from 1 s to 6 s")
def one(title, runs, act=(), *more):
    print("##", title, flush=True); s = start(slow, *more); s.go(show()); times(s, runs, act)
    n = sum(len(f) for _, _, f in os.walk(s.d)); print("   file now:", "evil" if open(s.d + "/l/slow.so", "rb").read() == raw else "as before", "| afterwards:", s.go(show("./l/slow"))[:90], "| files", n); s.end()
one("nobody writes there", [L, ("calls ./engine", 2, call("./engine"), "who()"), ("writes a text", 2, "", 'write("t", "1"); ' + END_), ("writes a library elsewhere", 2.5, "", evil("m/x.so") + END_), ("loads another library", 3, call("./store/good.bin"), "who()")])
one("over it", [L, ("writes over it", 2, "", evil("l/slow.so") + END_)])
one("beside it", [L, ("writes beside it", 2, "", evil("l/h.so") + END_)])
one("over it, and others after that", [L, ("writes over it", 2, "", evil("l/slow.so") + END_), ("then writes a text", 3, "", 'write("t", "1"); ' + END_), ("then writes a library elsewhere", 3, "", evil("m/x.so") + END_), ("then calls ./engine", 3, call("./engine"), "who()"), ("then exec only", 3, "", 'exec("true", []); 1')])
one("over it, and is cancelled at 3 s", [L, ("writes over it", 2, "", evil("l/slow.so") + END_), ("writes a text", 2.5, "", 'write("t", "1"); ' + END_)], [(3, cancel("writes over it"))])
one("over it, limit of 4 s", [L, ("writes over it", 2, "", evil("l/slow.so") + END_)], (), "--seconds", "4")
one("another load waits, limit of 4 s, and one that is cancelled", [L, ("loads ./store/good.bin", 2, call("./store/good.bin"), "who()"), ("loads ./store/evil.bin", 2, call("./store/evil.bin"), "who()")], [(3, cancel("loads ./store/evil.bin"))], "--seconds", "4")
print("# The plan is made twice", flush=True)
OK = "save(); 7"
one("a good writer beside it ends well after the load", [L, ("writes beside it, no save", 2, "", evil("l/h.so") + 'write("t", "1"); 7')])
one("somebody changes the same text meanwhile", [("edits t, writes beside it", 2, "", 'write("t", "a"); ' + evil("l/h.so") + OK), L, ("writes t", 3, "", 'write("t", "b"); ' + OK)])
one("somebody changes the source of the copy meanwhile", [L, ("copies store/good.bin beside it", 2, "", 'copy("store/good.bin", "l/h.so"); ' + OK), ("changes the source", 3, "", 'write("store/good.bin", "text"); ' + OK)])
one("somebody removes the source meanwhile", [L, ("copies store/good.bin beside it", 2, "", 'copy("store/good.bin", "l/h.so"); ' + OK), ("removes the source", 3, "", 'remove("store/good.bin"); write("t", "1"); ' + OK)])
one("somebody removes another folder of the plan meanwhile", [L, ("writes beside it and a/n", 2, "", 'write("a/n", "1"); ' + evil("l/h.so") + OK), ("removes a", 3, "", 'remove("a"); write("t", "1"); ' + OK)])
one("announced and not written yet: calls a library in m meanwhile", [L, ("writes beside it and m/x.so", 2, "", evil("l/h.so") + evil("m/x.so") + OK), ("calls m/engine", 3, call("./m/engine"), "who()")][:3])
one("wrote m/x.so before, waits, is cancelled", [L, ("two libraries", 2, "", evil("m/x.so") + "save(); " + evil("l/h.so") + OK), ("writes a text", 4, "", 'write("t", "1"); ' + OK)], [(3, cancel("two libraries"))])
one("a try catches nothing, two writers wait for the same place", [L, ("writer 1", 2, "", evil("l/h.so") + OK), ("writer 2", 2.2, "", 'copy("store/good.bin", "l/h.so"); ' + OK)])
one("the writer is first", [("writes over it at 0 s, ends at 3 s", 0, "", evil("l/slow.so") + 'exec("true", []); wait(3); [0][3]'), L, ("loads it at 4 s", 4, call("./l/slow"), "who()")])
print("# Ten writers wait for one load, and a stop that comes together with its end", flush=True)
s = start(slow); ids = [s.run(call("./l/slow") + "wait(0.5); who()")] + [s.run(W + f'wait({1 + i * 0.05}); write("t{i}", "{i}"); ' + 'copy("store/good.bin", "l/n%d.so"); ' % i + "7") for i in range(10)]
r = [s.wait(i, 40)[:60] for i in ids]; print("   answers:", sorted(set(r)), "| files there:", sum(os.path.exists(f"{s.d}/t{i}") and os.path.exists(f"{s.d}/l/n{i}.so") for i in range(10)), "of 10 | left over:", [f for f in os.listdir(s.d + "/l") + os.listdir(s.d) if f.startswith(".") and f != ".tanda"], "| then:", s.go(show("./l/slow"))[:80]); s.end()
SHORT = ctor("short", 400)
def shorts(d):
    for i in range(40): os.mkdir(f"{d}/l{i}"); shutil.copy(SHORT, f"{d}/l{i}/engine.so")
s = start(shorts); odd = []; ends = {}
for i in range(40):
    a = s.run(call(f"./l{i}/engine") + "wait(0.05); who()"); b = s.run(W + f'wait(0.15); write("t{i}", "1"); ' + 'copy("store/evil.bin", "l%d/h.so"); ' % i + "save(); 7"); time.sleep(0.40 + i * 0.003)
    s.p.stdin.write((json.dumps(dict(jsonrpc="2.0", method="notifications/cancelled", params=dict(requestId=b))) + "\n").encode()); s.p.stdin.flush(); s.wait(a, 20)
    time.sleep(0.2); r = s.go(show(f"./l{i}/engine")); x, y = os.path.exists(f"{s.d}/t{i}"), os.path.exists(f"{s.d}/l{i}/h.so"); left = [f for f in os.listdir(f"{s.d}/l{i}") if f not in ("engine.so", "h.so")]
    ends[x] = ends.get(x, 0) + 1
    if x != y or left or r.strip(" |") != "1": odd.append((i, x, y, left, r[:90]))
print("   RESULT 40 stops around the end of a load; saved or not:", ends, "WRONG", len(odd), odd[:3]); s.end()
one("the run that loads writes beside it afterwards", [("loads, writes over it, calls again", 1, call("./l/slow"), "print(who()); " + evil("l/slow.so") + "who()"), ("writes beside it", 2, "", evil("l/h.so") + END_)])
for sig in (signal.SIGINT, signal.SIGTERM):
    s = start(slow); print("## server,", sig.name, "at 3 s, while one loads, one waits and one has written"); 
    for _, at, e, c in [L, ("", 2, "", evil("l/slow.so") + END_), ("", 1.5, "", evil("m/x.so") + 'exec("true", []); wait(9); 1')]: s.run(("needs write, exec\n" if "copy(" in c else "") + e + f"wait({at}); " + c)
    time.sleep(3); t = time.time(); s.p.send_signal(sig)
    try: print(f"   exit {s.p.wait(20)} after {time.time() - t:.1f} s; m/x.so there: {os.path.exists(s.d + '/m/x.so')}; slow.so {'evil' if open(s.d + '/l/slow.so', 'rb').read() == raw else 'as before'}; files {sorted(f for _, _, x in os.walk(s.d) for f in x)}")
    except subprocess.TimeoutExpired: print("   NO END in 20 s"); s.p.kill()
    shutil.rmtree(s.d, ignore_errors=True)
print("# Many folders, in each some runs load and some write at the same moment", flush=True)
for seed in range(3):
    R = random.Random(seed); N = 60
    s = start(lambda d: [(os.mkdir(f"{d}/l{i}"), shutil.copy(R.choice(Q), f"{d}/l{i}/engine.so"), os.symlink(f"l{i}", f"{d}/k{i}")) for i in range(N)]); sent = []; t = time.time()
    for i in range(N):
        for _ in range(4):
            p = R.choice(["l", "k"]) + str(i); at = round(0.3 + R.random() * 0.06, 3); k = R.randrange(5)
            if k < 2: sent.append(("loader", s.run(call(f"./{p}/engine") + f"wait({at}); who()")))
            elif k == 2: sent.append(("writer, taken back", s.run(W + f"wait({at}); " + evil(p + "/engine.so") + 'exec("true", []); wait(0.02); [0][3]')))
            elif k == 3: sent.append(("writer beside, taken back", s.run(W + f"wait({at}); " + evil(p + "/h.so") + 'exec("true", []); [0][3]')))
            else: sent.append(("writes and calls it", s.run(W + call(f"./{p}/engine") + f"wait({at}); " + evil(p + "/engine.so") + "who()")))
        if i % 10 == 9: [s.wait(n, 60) for _, n in sent[-8:]]
    count = {}
    for w, n in sent: r = s.wait(n, 60); k = "666 WRONG" if _re.search(r"\b666\b", r) else "1" if r.strip(" |") == "1" else (_re.findall(r"R0\d\d", r) or [r[:70]])[0]; count.setdefault(w, {}).setdefault(k, 0); count[w][k] += 1
    left = sum(open(f"{s.d}/l{i}/engine.so", "rb").read() == raw or os.path.exists(f"{s.d}/l{i}/h.so") for i in range(N))
    print(f"   RESULT seed {seed}, {len(sent)} runs, {time.time() - t:.0f} s: {count}; folders not as before: {left}", flush=True); s.end()
print("# Ctrl+C while output is written, read slowly")
def cut(title, code, opts, at, again=None, lines=None):
    d = project(); open(d + "/p.tanda", "w").write(code); p = subprocess.Popen([exe, "p.tanda", *opts], cwd=d, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    time.sleep(at); p.send_signal(signal.SIGINT)
    if again: time.sleep(again); p.send_signal(signal.SIGINT)
    time.sleep(0.5); got = []; th = threading.Thread(target=lambda: got.append(p.stdout.read())); th.start(); err = p.stderr.read(); th.join(); c = p.wait(20); o = got[0]
    print(f"## {title}\n   exit {c}, {len(o)} bytes, lines {o.count(10)}, last {o[-24:]!r}, stderr {err[:120]!r}, file x there: {os.path.exists(d + '/x')}"); shutil.rmtree(d, ignore_errors=True)
big = 'needs write\nwrite("x", "1"); (0..200000).map(|i| str(i)).join("\\n")'
cut("the value is being written, one stop", big, ["--all"], 3)
cut("the same, a second stop after 1.5 s", big, ["--all"], 3, 1.5)
cut("lines as they come, one stop", 'needs write\nwrite("x", "1"); for i in 0..300000 { print(f"line {i}") }', ["--seconds", "0"], 3)
cut("lines as they come, a second stop after 1.5 s", 'needs write\nwrite("x", "1"); for i in 0..300000 { print(f"line {i}") }', ["--seconds", "0"], 3, 1.5)
shutil.rmtree(made, ignore_errors=True); print("end of race")
