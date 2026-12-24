"""The table of written libraries, in servers. python3 table.py EXE (Linux)"""
import os, queue, threading
src = open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "lib.py"), encoding="utf8").read().split('print("# R011 in every way')[0]
exec(src)
import re as _re
size = max(os.path.getsize(GOOD), os.path.getsize(EVIL)) + 16
for f in (GOOD, EVIL): open(f, "ab").write(b"\0" * (size - os.path.getsize(f)))
SLOW = rustc("slow", 'use std::{thread::sleep, time::Duration};\n#[no_mangle] pub extern "C" fn who() -> i32 { sleep(Duration::from_secs(4)); 5 }')
class Server:
    def __init__(s, d):
        s.p = subprocess.Popen([exe, "mcp", *ALL], cwd=d, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL); s.n = 0; s.got = {}; s.q = queue.Queue(); s.d = d
        threading.Thread(target=lambda: [s.q.put(json.loads(l)) for l in s.p.stdout], daemon=True).start()
        s.wait(s.ask("initialize", dict(protocolVersion="2025-06-18", capabilities={}, clientInfo=dict(name="t", version="1"))))
    def ask(s, m, p): s.n += 1; s.p.stdin.write((json.dumps(dict(jsonrpc="2.0", id=s.n, method=m, params=p)) + "\n").encode()); s.p.stdin.flush(); return s.n
    def run(s, code): return s.ask("tools/call", dict(name="tanda", arguments=dict(code=code)))
    def undo(s): return s.wait(s.ask("tools/call", dict(name="tanda_undo", arguments={})))
    def wait(s, n, limit=60):
        end = time.time() + limit
        while n not in s.got:
            try: m = s.q.get(timeout=max(0.01, end - time.time()))
            except queue.Empty: return "NO ANSWER in %d s" % limit
            if "id" in m: s.got[m["id"]] = m
        return " | ".join(c["text"] for c in s.got[n].get("result", {}).get("content", [])).replace("\n", " | ").replace(s.d, "PROJECT")[:260]
    def go(s, code): return s.wait(s.run(code))
    def end(s):
        s.p.stdin.close()
        try: s.p.wait(10)
        except subprocess.TimeoutExpired: print("  the server does not end"); s.p.kill()
        shutil.rmtree(s.d, ignore_errors=True)
def new(prepare=lambda d: None): d = project(); prepare(d); return Server(d)
sh = lambda c: f'exec("sh", ["-c", {json.dumps(c)}]);'
show = lambda lib="./engine": call(lib) + "who()"
def links(d): os.symlink("engine.so", d + "/sym.so"); os.link(d + "/engine.so", d + "/hard.so"); os.symlink(".", d + "/fl"); os.mkdir(d + "/bad"); shutil.copy(EVIL, d + "/bad/engine.so"); os.mkdir(d + "/far"); os.symlink("../engine.so", d + "/far/up.so")
print("# B while A has written and has not ended, then when A was taken back")
WAYS = {"copy": COPY, "copy + save": COPY + "save();", "written through a link to the folder": 'copy("store/evil.bin", "fl/engine.so");', "written over the link": 'copy("store/evil.bin", "sym.so");', "folder renamed": 'rename("bad", "n");', "folder renamed after a flush": 'copy("store/evil.bin", "w/engine.so"); ' + NOP + ' rename("w", "n");',
  "a link and a hard link by a started program": COPY + sh("ln engine.so h2.so; ln -s engine.so s2.so"), "copy, then moved by a started program": 'copy("store/evil.bin", "w/engine.so"); ' + sh("mv w n"), "users library removed, evil under another name": 'remove("engine.so"); copy("store/evil.bin", "n/engine.so");'}
for k, w in WAYS.items():
    s = new(links); a = s.run(W + w + NOP + " wait(3); [0][3]"); time.sleep(1.2); print("##", k)
    for lib in ["./engine", "./sym", "./hard", "fl/engine", "far/up", "n/engine", "./h2", "./s2"]:
        if os.path.exists(f"{s.d}/{lib}.so"): print(f"   {lib:10} during: {s.go(show(lib))[:150]}")
    a = s.wait(a)[:110]; print("   A:", a)
    for lib in ["./engine", "./sym", "./hard", "far/up", "n/engine"]:
        if os.path.exists(f"{s.d}/{lib}.so"): print(f"   {lib:10} after: {s.go(show(lib))[:150]}")
    s.end()
print("# One server, a library that was loaded, then something happens between two runs")
put = lambda f, t: (shutil.copy(f, t + ".new"), os.replace(t + ".new", t))
def inplace(d, times=True):
    t = d + "/engine.so"; st = os.stat(t); f = open(t, "r+b"); f.write(open(EVIL, "rb").read()); f.close()
    if times: os.utime(t, ns=(st.st_atime_ns, st.st_mtime_ns))
def replaced_same(d): t = d + "/engine.so"; st = os.stat(t); put(EVIL, t); os.utime(t, ns=(st.st_atime_ns, st.st_mtime_ns))
def folder(d): os.remove(d + "/engine.so"); os.mkdir(d + "/engine.so")
def rebuild(d): put(rustc("good", who(1)), d + "/engine.so")
def later(d): p = d + "/store/later.bin"; put(GOOD, d + "/engine.so")
BETWEEN = {"nothing": lambda d: None, "touch": lambda d: os.utime(d + "/engine.so"), "copy with the same contents": lambda d: put(GOOD, d + "/engine.so"), "rebuild": rebuild, "replaced": lambda d: put(EVIL, d + "/engine.so"), "replaced, same length and time": replaced_same,
  "in place, other time": lambda d: inplace(d, False), "in place, same length and time": inplace, "deleted": lambda d: os.remove(d + "/engine.so"), "a folder in its place": folder, "away and back": lambda d: (os.rename(d + "/engine.so", d + "/x"), os.rename(d + "/x", d + "/engine.so")),
  "link that leads to another": lambda d: (os.remove(d + "/engine.so"), os.symlink("store/evil.bin", d + "/engine.so"))}
NEXT = os.environ.get("NEXT")  # taken by the author, for the commit after 2622b41
if not NEXT: [BETWEEN.pop(k) for k in ("in place, same length and time", "deleted")]
for k, f in BETWEEN.items():
    s = new(); one = s.go(show()); f(s.d); print(f"## {k}: {one[:60]} -> {s.go(show())}"); print("     a new process:", tanda(s.d, show(), *ALL)[:120])
    if k == "replaced": put(GOOD, s.d + "/engine.so"); print("     put back:", s.go(show()))
    s.end()
if NEXT: s = new(); print("## taken away by a run, and called in the same run:", s.go(show()), "->", s.go(W + call("./engine") + 'remove("engine.so"); who()')); s.end()
s = new(); print("## replaced by a run that ends well, never loaded:", s.go(W + COPY)[:80], "->", s.go(show())); print("     undo:", s.undo()[:80], "->", s.go(show())); s.end()
s = new(); print("## the same, loaded before:", s.go(show()), "->", s.go(W + COPY)[:80], "->", s.go(show())); print("     undo:", s.undo()[:80], "->", s.go(show())); s.end()
s = new(); print("## save, then an error, never loaded:", s.go(W + COPY + "save(); [0][3]")[:120], "->", s.go(show())); s.end()
s = new(); print("## replaced by another program while a run goes on:", s.wait([s.run(W + call("./engine") + "print(who()); wait(2); print(who()); " + NOP + " who()"), time.sleep(1), put(EVIL, s.d + "/engine.so")][0])); s.end()
print("# Built by the program itself")
for k, w in {"cp by a started program": f'write("e.c", "x"); remove("engine.so"); {sh("cp store/good.bin engine.so")}', "written by the run first, then by a started program": COPY + NOP + sh("cp store/good.bin t; mv t engine.so"), "beside: a started program writes": sh("cp store/evil.bin helper.so")}.items():
    s = new(); print("##", k, ":", s.go(W + call("./engine") + w + " who()")); s.end()
print("# A slow function does not hold others up")
s = new(lambda d: shutil.copy(SLOW, d + "/slow.so")); a = s.run(show("./slow")); time.sleep(1); t = time.time(); r = s.go(W + COPY + NOP + "[0][3]")[:80]; print(f"   writer: {time.time() - t:.1f} s {r}"); t = time.time(); r = s.go(show()); print(f"   caller: {time.time() - t:.1f} s {r}; slow: {s.wait(a)}"); s.end()
print("# Many at once")
def kind(t): return "666 WRONG" if _re.search(r"\b666\b", t) else "1" if t.strip() in ("1", "1 |") else (_re.findall(r"R0\d\d", t) or [t[:60]])[0]
s = new(links); s.got.clear(); t = time.time(); sent = []
for i in range(400):
    lib = ["./engine", "./sym", "fl/engine", "./hard"][i // 2 % 4]
    sent.append(("caller", s.run(show(lib))) if i % 2 else ("writer", s.run(W + [COPY + NOP + "[0][3]", COPY + "save(); " + NOP + 'copy("store/good.bin", "engine.so"); save(); 1', 'copy("store/evil.bin", "helper.so"); ' + NOP + "[0][3]", 'write("n.txt", "1"); ' + NOP + "[0][3]"][i // 8 % 4])))
    if i % 8 == 7: s.wait(sent[-1][1])
count = {}
for who_, n in sent: k = (who_, kind(s.wait(n, 90))); count[k] = count.get(k, 0) + 1
print(f"   RESULT 400 runs in {time.time() - t:.0f} s: {count}; at the end: {s.go(show('./hard'))}"); s.end()
print("# Memory over many runs")
s = new(); rss = lambda: int(_re.search(r"VmRSS:\s+(\d+)", open(f"/proc/{s.p.pid}/status").read())[1]); mem = []
for i in range(1200):
    r = s.go(W + f'copy("store/evil.bin", "d{i % 7}/e{i}.so"); ' + "save(); [0][3]" if i % 2 else show()); s.got.clear()
    if i % 300 == 299: mem.append(rss())
print("   RESULT resident KB after 300, 600, 900, 1200 runs:", mem, r[:80]); s.end()
shutil.rmtree(made, ignore_errors=True); print("end of table")
