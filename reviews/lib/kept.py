"""A file of the user that the run has written and a library or a program has changed after that: are the old contents still somewhere? python3 kept.py EXE"""
import os
src = open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "closing.py"), encoding="utf8").read().split('print("# What the closing function does')[0].replace('fs::write("f", "by the library")', 'fs::write("old", "by the library")')
exec(src)
def kept(d):
    found = []
    for b, _, fs in os.walk(d):
        for f in fs:
            if open(os.path.join(b, f), "rb").read() == b"old": found.append(os.path.relpath(os.path.join(b, f), d))
    return found
for title, code, do in [("the closing function writes over it, error", H + BAD, "write"), ("the closing function writes over it, good end", H + OK, "write"), ("a started program writes over it, error", 'needs write, exec\nwrite("old", "new"); exec("sh", ["-c", "echo p > old"]); fail("x")', ""), ("a started program writes over it, good end", 'needs write, exec\nwrite("old", "new"); exec("sh", ["-c", "echo p > old"]); 5', "")]:
    d = proj(); put_(d, "do", do); put_(d, "p.tanda", code); r = subprocess.run([exe, "p.tanda", "--allow-lib", "--allow-exec"], cwd=d, capture_output=True, text=True, stdin=subprocess.DEVNULL, timeout=60)
    print(f"## {title}: [{r.returncode}] {r.stderr.strip()[:200]!r}\n   old={get(d, 'old')!r}, the old contents are in {kept(d)}; undo: {undo(d)} -> old={get(d, 'old')!r}", flush=True)
