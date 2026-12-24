"""Only what Windows can answer about libraries. From the folder of the repository, after `cargo build -p tanda-cli`:
     python review/win.py target/debug/tanda.exe
It needs rustc, about 2 minutes and 200 MB, changes nothing outside of its own temporary folders, and starts no more than two tanda.exe at once."""
import os, signal, sys
here = os.path.dirname(os.path.abspath(__file__))
exec(open(os.path.join(here, "last.py"), encoding="utf8").read().replace("shutil.rmtree(made, ignore_errors=True)", "").replace("os.path.abspath(__file__)", "os.path.join(here, 'x')"))
if not WIN: sys.exit("only for Windows")
W = "needs write, exec\n"
print("# Written under one name, loaded under another (never 666)")
def junction(d, at, to): subprocess.run(["cmd", "/c", "mklink", "/J", at.replace("/", "\\"), to.replace("/", "\\")], cwd=d, capture_output=True)
def short(d):
    import ctypes; b = ctypes.create_unicode_buffer(600); os.makedirs(d + "/a long folder name"); shutil.copy(GOOD, d + "/a long folder name/engine.dll")
    ctypes.windll.kernel32.GetShortPathNameW(d + "/a long folder name", b, 600); return os.path.basename(b.value.rstrip("\\/"))
def both(title, prepare, to, lib):
    d = project(); x = prepare(d); to, lib = (t.replace("@", x or "") for t in (to, lib))
    case(f"{title}: writes {to}, loads {lib}", W + call(lib) + f'copy("store/evil.bin", "{to}"); who()', d=d); shutil.rmtree(d, ignore_errors=True)
def in_l(d): os.mkdir(d + "/lib1"); shutil.copy(GOOD, d + "/lib1/engine.dll"); junction(d, "j", "lib1")
both("case of letters", lambda d: None, "ENGINE.DLL", "./engine"); both("case of letters, other way", lambda d: None, "engine.dll", "./EnGiNe")
both("junction", in_l, "j/engine.dll", "./lib1/engine"); both("junction, other way", in_l, "lib1/engine.dll", "./j/engine"); both("beside, through a junction", in_l, "j/helper.dll", "./lib1/engine")
both("short name", short, "@/engine.dll", "./a long folder name/engine"); both("short name, other way", short, "a long folder name/engine.dll", "./@/engine")
both("hard link", lambda d: os.link(d + "/engine.dll", d + "/hard.dll"), "hard.dll", "./engine")
print("# Stop while a library is being loaded for 8 s: when does the process end, and is x taken back?")
SLOW = rustc("slow", who(1) + '\n#[used] #[link_section = ".CRT$XCU"] static B: extern "C" fn() = b; extern "C" fn b() { std::thread::sleep(std::time::Duration::from_secs(8)) }')
for twice in (False, True):
    d = project(); shutil.copy(SLOW, d + "/slow.dll"); open(d + "/p.tanda", "w").write('needs write\n' + call("./slow") + 'write("x", "1"); who()')
    p = subprocess.Popen([exe, "p.tanda", "--allow-lib"], cwd=d, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.PIPE, creationflags=subprocess.CREATE_NEW_PROCESS_GROUP)
    t = time.time(); time.sleep(3); there = os.path.exists(d + "/x"); p.send_signal(signal.CTRL_BREAK_EVENT)
    if twice: time.sleep(1.5); p.send_signal(signal.CTRL_BREAK_EVENT)
    try: out, err = p.communicate(timeout=30); end = f"exit {p.returncode} {time.time() - t:.1f} s after the start"
    except subprocess.TimeoutExpired: p.kill(); out, err = p.communicate(); end = "NO END in 30 s, killed"
    print(f"## {'two stops' if twice else 'one stop'} at 3 s: {end}; x was there: {there}, is there: {os.path.exists(d + '/x')}; {out[:80]!r} {err[:160]!r}", flush=True); shutil.rmtree(d, ignore_errors=True)
shutil.rmtree(made, ignore_errors=True); print("end of win")
