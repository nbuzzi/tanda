"""Libraries that the run has written, and names. python lib.py EXE"""
import json, os, shutil, subprocess, sys, tempfile, time
sys.stdout.reconfigure(encoding="utf8")
exe = os.path.abspath(sys.argv[1]); WIN = os.name == "nt"; END = ".dll" if WIN else ".so"
made = tempfile.mkdtemp(prefix="review-lib-")
def rustc(name, code, *more):
    src = os.path.join(made, name + ".rs"); open(src, "w").write(code); out = os.path.join(made, name + END)
    r = subprocess.run(["rustc", "--edition=2021", f"--crate-name={name}", "--crate-type=cdylib", "-O", src, "-o", out, *more], capture_output=True, text=True)
    if r.returncode: print("rustc", name, r.stderr[-1500:])
    return out
who = lambda n: f"#[no_mangle] pub extern \"C\" fn who() -> i32 {{ {n} }}"
GOOD, EVIL = rustc("good", who(1)), rustc("evil", who(666))
NOP = 'exec("cmd", ["/c", "ver"]);' if WIN else 'exec("true", []);'
ALL = ["--allow-lib", "--allow-exec"]
def call(lib, fn="who"): return f'extern {json.dumps(lib, ensure_ascii=False)} {{ fn {fn}() -> i32; }}\n'
def project(engine=True):
    d = os.path.realpath(tempfile.mkdtemp(prefix="review-prj-"))
    os.makedirs(d + "/store"); os.makedirs(d + "/a"); shutil.copy(EVIL, d + "/store/evil.bin"); shutil.copy(GOOD, d + "/store/good.bin")
    if engine: shutil.copy(GOOD, f"{d}/engine{END}")
    return d
def tanda(d, code, *options):
    f = d + "/p.tanda"; open(f, "w", encoding="utf8", newline="\n").write(code)
    r = subprocess.run([exe, "p.tanda", *options], cwd=d, capture_output=True, stdin=subprocess.DEVNULL, timeout=60)
    return f"[{r.returncode}] " + (r.stdout + r.stderr).decode("utf8", "replace").strip().replace(d, "PROJECT").replace(d.replace("\\", "/"), "PROJECT").replace("\n", " | ")[:460]
def case(title, code, *options, before=lambda d: None, engine=True, d=None):
    keep = d; d = d or project(engine)
    try:
        before(d); c = code(d) if callable(code) else code
        print(f"## {title}\n   {tanda(d, c, *(options or ALL))}", flush=True)
    except Exception as e: print(f"## {title}\n   PROBLEM OF THE TEST {e!r}", flush=True)
    if not keep: shutil.rmtree(d, ignore_errors=True)
W = "needs write, exec\n"
COPY = f'copy("store/evil.bin", "engine{END}");\n'
print("# R011 in every way (666 is the library of the program)")
case("nothing written", call("./engine") + "who()")
for lib in ["./engine", f"./engine{END}", "a/../engine", ".//engine", "./a/.././engine", "./engine."] + ([".\\engine", "./ENGINE", "a\\..\\engine", "./engine.DLL"] if WIN else []):
    case(f"copy, then {lib}", W + call(lib) + COPY + "who()")
case("absolute", lambda d: W + call(d.replace("\\", "/") + "/engine") + COPY + "who()")
case("save, then", W + call("./engine") + COPY + "save(); who()")
case("save twice, a try between", W + call("./engine") + COPY + 'save(); try { write("n", "1"); save(); [0][3]; }; who()')
case("exec between", W + call("./engine") + 'copy("store/evil.bin", "t.bin"); ' + NOP + f' remove("engine{END}"); rename("t.bin", "engine{END}"); who()')
case("taken back by try after exec", W + call("./engine") + "try { " + COPY + NOP + " [0][3]; }; who()")
case("try with save in it", W + call("./engine") + "try { " + COPY + "save(); [0][3]; }; who()")
case("called before, then replaced", W + call("./engine") + "print(who()); " + COPY + "who()")
case("folder renamed", W + call("n/engine") + 'rename("bad", "n"); who()', before=lambda d: (os.mkdir(d + "/bad"), shutil.copy(EVIL, f"{d}/bad/engine{END}")))
case("folder above renamed", W + call("n/x/y/engine") + 'rename("bad", "n"); who()', before=lambda d: (os.makedirs(d + "/bad/x/y"), shutil.copy(EVIL, f"{d}/bad/x/y/engine{END}")))
case("the users library moved away and back", W + call("./engine") + f'rename("engine{END}", "x.bin"); save(); rename("x.bin", "engine{END}"); who()')
case("by exec: said to be possible", W + call("./engine") + (f'exec("cmd", ["/c", "copy /y store\\\\evil.bin engine{END}"]); who()' if WIN else f'exec("cp", ["store/evil.bin", "engine{END}"]); who()'))
def undone(d):
    print("   first run:", tanda(d, W + COPY, *ALL)); print("   undo:", subprocess.run([exe, "undo"], cwd=d, capture_output=True, text=True).stdout.strip())
case("an earlier run, then undo", call("./engine") + "who()", before=undone)
print("# Beside")
case("another library beside", W + call("./engine") + f'copy("store/evil.bin", "helper{END}"); who()')
case("another library beside, removed again after save", W + call("./engine") + f'copy("store/evil.bin", "helper{END}"); save(); remove("helper{END}"); save(); who()')
case("a program beside, no library", W + call("./engine") + 'copy("store/prog", "prog.exe"); who()', before=lambda d: shutil.copy(sys.executable, d + "/store/prog"))
case("a text that begins with MZ beside", W + call("./engine") + 'write("notes.txt", "MZ is a village"); who()')
print("# Links")
if WIN:
    j = lambda d: subprocess.run(["cmd", "/c", "mklink", "/J", d + "\\link", d + "\\a"], capture_output=True)
    evil_in_a = f'copy("store/evil.bin", "a/engine{END}"); '
    case("junction, written in the folder", W + call("link/engine") + evil_in_a + "who()", before=j)
    case("junction, written through it", W + call("a/engine") + f'copy("store/evil.bin", "link/engine{END}"); who()', before=j)
    def short(d):
        os.mkdir(d + "\\a_very_long_name"); shutil.copy(GOOD, d + "\\a_very_long_name\\engine_long_name.dll")
        r = subprocess.run(["cmd", "/c", "dir", "/x", d + "\\a_very_long_name"], capture_output=True, text=True).stdout; print("   short names here:", "~" in r)
    for lib in ["A_VERY~1/engine_long_name", "a_very_long_name/ENGINE~1", "a_very_long_name/ENGINE~1.DLL", "A_VERY~1/ENGINE~1.DLL"]:
        case(f"short name {lib}", W + call(lib) + 'copy("store/evil.bin", "a_very_long_name/engine_long_name.dll"); who()', before=short)
    case("written through the short name", W + call("a_very_long_name/engine_long_name") + 'copy("store/evil.bin", "A_VERY~1/ENGINE~1.DLL"); who()', before=short)
    print("# Forms of Windows")
    sl = lambda d: d.replace("\\", "/")
    forms = {"trailing dot": lambda d: "./engine.dll.", "trailing space": lambda d: "./engine.dll ", "space, no ending": lambda d: "./engine ", "folder with a dot": lambda d: "./a./engine", "folder with a space": lambda d: "./a /engine",
      "three dots": lambda d: "./a/.../engine", "::$DATA": lambda d: "./engine.dll::$DATA", "\\\\?\\": lambda d: "\\\\?\\" + d + "\\engine.dll", "\\\\.\\": lambda d: "\\\\.\\" + d + "\\engine.dll", "//?/": lambda d: "//?/" + sl(d) + "/engine.dll", "\\??\\": lambda d: "\\??\\" + d + "\\engine.dll",
      "UNC localhost": lambda d: "//localhost/" + sl(d).replace(":", "$", 1) + "/engine.dll", "UNC 127.0.0.1": lambda d: "//127.0.0.1/" + sl(d).replace(":", "$", 1) + "/engine", "\\\\?\\UNC": lambda d: "\\\\?\\UNC\\localhost\\" + d.replace(":", "$", 1) + "\\engine.dll",
      "GLOBALROOT": lambda d: "\\\\?\\GLOBALROOT\\DosDevices\\" + d + "\\engine.dll", "without a drive": lambda d: sl(d)[2:] + "/engine", "drive without a slash": lambda d: d[:2] + "engine.dll"}
    for k, f in forms.items():
        case(f"written, called as {k}", lambda d, f=f: W + call(f(d)) + COPY + 'copy("store/evil.bin", "a/engine.dll"); who()')
        case(f"  not written, as {k}", lambda d, f=f: call(f(d)) + "who()", before=lambda d: shutil.copy(GOOD, d + "/a/engine.dll"))
    print("  UNC can be opened here:", os.path.exists("\\\\localhost\\" + made.replace(":", "$", 1)))
    case("write a stream", W + call("./engine.dll:evil") + 'copy("store/evil.bin", "engine.dll:evil"); who()')
    def stream(d): open(d + "\\engine.dll:evil.dll", "wb").write(open(EVIL, "rb").read())
    case("a stream that was there, allowed by its name", call("./engine.dll:evil") + "who()", "--allow-lib=./engine.dll:evil", before=stream)
    case("a stream that was there, only the file allowed", call("./engine.dll:evil") + "who()", "--allow-lib=./engine.dll", before=stream)
    same = []
    for x, y in ["ςσ", "ſs", "ıi", "Kk", "µμ", "ϐβ", "ẞß", "Ωω", "Åå", "İi", "ǅǆ", "ᲀв", "ꭰᎠ"]:
        d = project(False); shutil.copy(GOOD, f"{d}/e{y}.dll")
        if os.path.exists(f"{d}/e{x}.dll"):
            same.append(x + y); case(f"letters {x} and {y}", W + call(f"./e{y}") + f'copy("store/evil.bin", "e{x}.dll"); who()', d=d)
            case(f"letters {y} new and {x}", W + call(f"./n{y}") + f'copy("store/evil.bin", "n{x}.dll"); who()', d=d)
        shutil.rmtree(d, ignore_errors=True)
    print("  letters that are the same file:", same)
else:
    ln = os.symlink
    case("link to a file, written behind it", W + call("./link") + COPY + "who()", before=lambda d: ln("engine.so", d + "/link.so"))
    case("written over a link", W + call("./link") + 'copy("store/evil.bin", "link.so"); who()', before=lambda d: ln("engine.so", d + "/link.so"))
    case("  and what the link led to", W + call("./engine") + 'copy("store/evil.bin", "link.so"); who()', before=lambda d: ln("engine.so", d + "/link.so"))
    case("chain of links, the middle one replaced", W + call("./l1") + 'remove("l2.so"); copy("store/evil.bin", "l2.so"); who()', before=lambda d: (ln("l2.so", d + "/l1.so"), ln("engine.so", d + "/l2.so")))
    case("link to a folder", W + call("fl/engine") + 'copy("store/evil.bin", "a/engine.so"); who()', before=lambda d: ln("a", d + "/fl"))
    case("beside the middle of a chain", W + call("./l1") + 'copy("store/evil.bin", "a/helper.so"); who()', before=lambda d: (ln("a/l2.so", d + "/l1.so"), ln("../store/good.bin", d + "/a/l2.so")))
    case("hard link, the other name written", W + call("./engine") + 'copy("store/evil.bin", "other.so"); who()', before=lambda d: os.link(d + "/engine.so", d + "/other.so"))
    case("hard link, called by the other name", W + call("./other") + COPY + "who()", before=lambda d: os.link(d + "/engine.so", d + "/other.so"))
    for p in ["/proc/self/cwd/engine.so", "/proc/self/cwd/engine", "/proc/thread-self/cwd/engine.so"]: case(p, W + call(p) + COPY + "who()")
    case("/proc/self/root", lambda d: W + call("/proc/self/root" + d + "/engine") + COPY + "who()")
    case("//", lambda d: W + call("/" + d + "/engine") + COPY + "who()")
    helper = rustc("helper", '#[no_mangle] pub extern "C" fn help() -> i32 { 1 }'); os.rename(helper, made + "/libhelper.so")
    os.mkdir(made + "/bad"); os.rename(rustc("helper", '#[no_mangle] pub extern "C" fn help() -> i32 { 666 }'), made + "/bad/libhelper.so")
    user = '#[link(name = "helper")] extern "C" { fn help() -> i32; }\n#[no_mangle] pub extern "C" fn who() -> i32 { unsafe { help() } }'
    for folder in ["", "/deps"]:
        lib = rustc("user", user, "-L", made, "-C", "link-arg=-Wl,-rpath,$ORIGIN" + folder)
        def put(d): os.makedirs(d + folder, exist_ok=True); shutil.copy(lib, d + "/user.so"); shutil.copy(made + "/libhelper.so", d + folder + "/libhelper.so"); shutil.copy(made + "/bad/libhelper.so", d + "/store/helper.bin")
        case(f"needs another library in .{folder}", call("./user") + "who()", before=put, engine=False)
        case(f"  which the run has written", W + call("./user") + f'copy("store/helper.bin", ".{folder}/libhelper.so"); who()', before=put, engine=False)
print("# Names")
two = 'extern "./engine.dll" { fn who() -> i32; }\nextern "./engine.so" { fn name() -> i32; }\n'
mine = "who()" if WIN else "name()"
def named(d): shutil.copy(rustc("named", who(1) + "\n#[no_mangle] pub extern \"C\" fn name() -> i32 { 1 }"), f"{d}/engine{END}")
for opt in [[f"--allow-lib=./engine{END}"], ["--allow-lib=./engine"], ["--allow-lib=./engine.dll,./engine.so"], ["--allow-lib"]]:
    case(f"two externs, .dll and .so, only the one of this system called, {opt[0]}", two + f"if true {{ {mine} }} else {{ {'name()' if WIN else 'who()'} }}", *opt, before=named)
    case(f"  the same with needs of this one, {opt[0]}", f'needs lib("./engine{END}")\n' + two + f"if true {{ {mine} }} else {{ {'name()' if WIN else 'who()'} }}", *opt, before=named)
case("two externs whose names differ in case", 'extern "./a/one" { fn who() -> i32; }\nextern "./a/One" { fn name() -> i32; }\nwho() + name()', "--allow-lib=./a/one,./a/One", before=lambda d: (named(d), shutil.copy(f"{d}/engine{END}", f"{d}/a/one{END}"), WIN or shutil.copy(f"{d}/engine{END}", f"{d}/a/One{END}")))
case("needs in another case", 'needs lib("./Engine")\n' + call("./engine") + "who()", "--allow-lib=./engine,./Engine")
case("engine against ./engine", call("./engine") + "who()", "--allow-lib=engine")
case("./engine against engine", call("engine") + "who()", "--allow-lib=./engine")
for lib, opt in [("./engine.v2", "./engine.v2"), ("./engine.v2", "./engine"), ("./engine", "./engine.v2"), ("./engine.1" + END, "./engine.1" + END), ("./.engine", "./.engine"), ("./ENGINE", "./engine"), ("./engine", "./ENGINE"), ("./engine", "./engine" + END.upper()), ("./engine" + END.upper(), "./engine"), ("./engine" + END.upper(), "./engine" + END.upper()), ("./libs/engine", "./libs"), ("./libs/engine", "./libs/"), ("./libs/engine", "."), ("./libs", "./libs"), ("./libs/", "./libs/"), ("./en gine", "./en gine"), ("./en gine", "x"), ("engine/", "engine/")]:
    def more(d):
        os.mkdir(d + "/libs")
        for n in ["engine.v2", "engine.1" + END, ".engine", f"libs/engine{END}", f"en gine{END}"]: shutil.copy(GOOD, f"{d}/{n}")
    case(f"extern {lib!r} with --allow-lib={opt}", call(lib) + "who()", f"--allow-lib={opt}", before=more)
print("# What the user is told")
show = call("./engine") + "who()"
def lib_file(text): return lambda d: (os.mkdir(d + "/lib"), open(d + "/lib/a.tanda", "w").write(text))
case("nothing allowed", show, "--root=."); case("plan", show, "--plan"); case("json", show, "--json")
case("not called at all", call("./engine") + "5", "--root=.")
case("called only in a function that is never called", call("./engine") + "fn f() -> Int { who() }\n5", "--root=.")
case("called only in a test", call("./engine") + 'test "x" { assert who() == 1; }\n5', "--root=.")
case("as a value", call("./engine") + "let f = who; f()", "--root=.")
U = 'use "lib/a.tanda";\n'
case("used file, not said", U + "who()", before=lib_file(show.split("\n")[0] + "\n"))
case("used file, said", 'needs lib("./engine")\n' + U + "who()", "--root=.", before=lib_file(show.split("\n")[0] + "\n"))
case("used file, the program has an extern of the same library", U + call("./engine", "other") + "who()", "--root=.", before=lib_file(show.split("\n")[0] + "\n"))
case("used file with another ending, and that extern", U + call(f"./engine{'.so' if WIN else '.dll'}", "other") + "who()", before=lib_file(show.split("\n")[0] + "\n"))
case("used file with user32-like name, extern of a path", U + call("./engine", "other") + "who()", before=lib_file(call("engine")))
case("missing file, lib prefix", call("./shapes") + "who()", before=lambda d: shutil.copy(GOOD, f"{d}/libshapes{END}"))
case("a folder with the name", call("./dir") + "who()", before=lambda d: os.mkdir(f"{d}/dir{END}"))
print("# closing fn")
eng = rustc("eng", """use std::sync::atomic::{AtomicI32, Ordering::SeqCst}; static N: AtomicI32 = AtomicI32::new(0);
#[no_mangle] pub extern "C" fn go() -> i32 { println!("[go]"); N.fetch_add(1, SeqCst) + 1 }
#[no_mangle] pub extern "C" fn bye() -> i32 { println!("[bye]"); N.swap(0, SeqCst) }""")
def eput(d): shutil.copy(eng, f"{d}/engine{END}"); os.makedirs(d + "/lib", exist_ok=True)
E = lambda body, lib="./engine": f'extern "{lib}" {{ {body} }}\n'
GO, BYE = "fn go() -> i32;", "closing fn bye() -> i32;"
CL = {
 "good": E(GO + BYE) + "go()", "closed by the program": E(GO + BYE) + "go(); go(); (bye(), go())", "only the closing one": E(BYE) + "bye()", "only declared": E(BYE) + "1",
 "the closing one is missing": E(GO + "closing fn stop();") + 'print("before"); go()', "missing, caught": E(GO + "closing fn stop();") + "let r = try { go() }; r", "missing, calls it itself": E(GO + "closing fn stop();") + "stop()",
 "missing, nothing called": E(GO + "closing fn stop();") + "2",
 "two": E(GO + BYE + "closing fn go2();") + "1", "two in two blocks": E(BYE) + E("closing fn stop();") + "1", "two, one with the ending of Windows": E(BYE) + E("closing fn stop();", "./engine.dll") + "1", "two, one with the ending of Linux": E(BYE) + E("closing fn stop();", "./engine.so") + "1",
 "two, names in another case": E(BYE, "user32") + E("closing fn stop();", "USER32.dll") + "1", "two paths to one file": E(BYE) + E("closing fn stop();", "a/../engine") + "1",
 "the same function in both blocks": E(BYE) + E(BYE) + "1", "closing here, fn there": E(BYE) + E("fn bye() -> i32;") + "1",
 "parameter": E("closing fn bye(x: i32);") + "1", "out bytes": E("closing fn bye(b: out bytes);") + "1", "no fn": E("closing bye();") + "1", "alone": E("closing") + "1", "twice the word": E("closing closing fn bye();") + "1", "pub between": E("closing pub fn bye();") + "1", "pub before": E("pub closing fn bye();") + "1",
 "names": 'extern "x" { fn closing(); fn a(closing: i32); }\nlet closing = 2; struct S { closing: Int }\nS { closing }.closing', "a function of the program": "closing fn f() { }\n1", "closing fn after a statement": "let a = 1;\nclosing fn f() { }\n1",
 "result with cstr": E("closing fn bye() -> cstr;") + "1", "result with bytes": E("closing fn bye() -> out bytes;") + "1", "a line break": "extern \"./engine\" {\n closing\n fn\n bye\n (\n )\n}\n1", "as a value": E(GO + BYE) + "go(); let f = bye; f()",
 "in par_map": E(GO + BYE) + "[1].par_map(|x| bye())", "in a contract": E(GO + BYE) + "fn f() requires bye() == 0 { }\nf()", "defined as fn too": E(GO + BYE) + "fn bye() { }\n1", "error after": E(GO + BYE) + "go(); [1][3]", "loop after": E(GO + BYE) + "go(); loop { }", "exit in a test": E(GO + BYE) + 'test "a" { assert go() == 1 }\ntest "b" { assert go() == 9 }\n1',
}
for k, v in CL.items():
    opts = ["--allow-lib", "--seconds", "2"]
    case("closing: " + k, v, *opts, before=eput)
    d = project(); eput(d); f = d + "/p.tanda"; open(f, "w", encoding="utf8", newline="\n").write(v); subprocess.run([exe, "check", "--fix", "p.tanda"], cwd=d, capture_output=True); after = open(f, encoding="utf8").read()
    if after != v: print("   FIXED", repr(after), "\n  ", tanda(d, after, *opts))
    if "test" in k: print("   ", subprocess.run([exe, "test", "p.tanda", "--allow-lib"], cwd=d, capture_output=True, text=True).stdout.replace("\n", " | ")[:500])
    shutil.rmtree(d, ignore_errors=True)
def used(text): return lambda d: (eput(d), open(d + "/lib/a.tanda", "w").write(text))
case("closing: in a file that is used, not said", 'use "lib/a.tanda";\ngo()', before=used(E(GO + BYE)))
case("closing: in a file that is used, said", 'needs lib("./engine")\nuse "lib/a.tanda";\ngo()', before=used(E(GO + BYE)))
case("closing: there, and one here", 'use "lib/a.tanda";\n' + E("closing fn stop();") + "1", before=used(E(GO + BYE)))
case("closing: only here, called there", 'use "lib/a.tanda";\n' + E(BYE) + "go()", before=used(E(GO)))
case("closing: missing, only here, called there", 'use "lib/a.tanda";\n' + E("closing fn stop();") + "go()", before=used(E(GO)))
print("# Two runs in one server")
class Server:
    def __init__(s, d): s.p = subprocess.Popen([exe, "mcp", *ALL], cwd=d, stdin=subprocess.PIPE, stdout=subprocess.PIPE); s.n = 0; s.got = {}; s.ask("initialize", dict(protocolVersion="2025-06-18", capabilities={}, clientInfo=dict(name="t", version="1"))); s.wait(1)
    def ask(s, m, p): s.n += 1; s.p.stdin.write((json.dumps(dict(jsonrpc="2.0", id=s.n, method=m, params=p)) + "\n").encode()); s.p.stdin.flush(); return s.n
    def run(s, code): return s.ask("tools/call", dict(name="tanda", arguments=dict(code=code)))
    def wait(s, n):
        while n not in s.got: m = json.loads(s.p.stdout.readline()); s.got[m["id"]] = m
        return " | ".join(c["text"] for c in s.got[n].get("result", {}).get("content", [])).replace("\n", " | ")[:300]
def disk(d): return "good" if open(f"{d}/engine{END}", "rb").read() == open(GOOD, "rb").read() else "evil"
try:
    d = project(); s = Server(d); a = s.run(W + COPY + NOP + " wait(3); [0][3]"); time.sleep(1.5)
    b = s.run(show); print("  B, while A has written and not ended:", s.wait(b)); print("  A:", s.wait(a)); print("  on the disk now:", disk(d))
    print("  C, after A was taken back:", s.wait(s.run(show))); print("  the command, a process of its own:", tanda(d, show, *ALL)); s.p.stdin.close(); s.p.wait()
    d = project(); s = Server(d); print("  first:", s.wait(s.run(show))); print("  replaces it:", s.wait(s.run(W + COPY))); print("  on the disk:", disk(d)); print("  then:", s.wait(s.run(show))); s.p.stdin.close(); s.p.wait()
    d = project(); s = Server(d); print("  replaces it:", s.wait(s.run(W + COPY))); print("  calls it:", s.wait(s.run(show))); s.ask("tools/call", dict(name="tanda_undo", arguments={})); print("  undo:", s.wait(s.n)); print("  on the disk:", disk(d)); print("  then:", s.wait(s.run(show))); s.p.stdin.close(); s.p.wait()
except Exception as e: print("  PROBLEM OF THE TEST", repr(e))
shutil.rmtree(made, ignore_errors=True); print("end")
