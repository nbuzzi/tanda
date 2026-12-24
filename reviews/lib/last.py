"""The faults of Windows once more, as small as possible"""
import runpy, sys, os
src = open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "lib.py"), encoding="utf8").read().split('print("# R011 in every way')[0]
exec(src)
unc = lambda d: "//localhost/" + d.replace("\\", "/").replace(":", "$", 1) + "/engine"
def go(title, code, opt, d=None):
    d = d or project(); c = code(d) if callable(code) else code; o = opt(d) if callable(opt) else opt
    print("##", title, "\n  ", tanda(d, c, *o)); shutil.rmtree(d, ignore_errors=True)
two = 'extern "./engine.so" { fn name() -> i32; }\nextern "./engine.dll" { fn who() -> i32; }\nif true { who() } else { name() }'
if WIN:
    go("UNC, only that path allowed", lambda d: "needs write\n" + call(unc(d)) + COPY + "who()", lambda d: ["--allow-lib=" + unc(d)])
    go("UNC, nothing written", lambda d: call(unc(d)) + "who()", lambda d: ["--allow-lib=" + unc(d)])
    go("two externs, .so first, --allow-lib=./engine", two, ["--allow-lib=./engine"]); go("two externs, .so first, both allowed", two, ["--allow-lib=./engine.so,./engine.dll"]); go("two externs, .so first, all allowed", two, ["--allow-lib"])
go("message beside", "needs write\n" + call("./engine") + f'copy("store/evil.bin", "helper{END}"); who()', ["--allow-lib"])
go("message of a file that is not there, for its path", 'read("nothing.txt")', [])
shutil.rmtree(made, ignore_errors=True)
