import subprocess, os
def run(exe,s):
    open("p.tanda","w",encoding="utf8",newline="\n").write(s)
    r=subprocess.run([exe,"p.tanda"],capture_output=True,text=True,encoding="utf8",stdin=subprocess.DEVNULL,timeout=60)
    return r.returncode,(r.stdout+r.stderr).strip().replace("\n"," | ")[:170]
new=os.path.abspath("../../target/debug/tanda.exe"); old=os.path.abspath("../target-old/debug/tanda.exe")
for s in [
"for i in [] { match i % 3 { 0 => { }, _ => { } } let v = loop { if true { break i; } break 3.5; }; }",
"for i in [1] { match i % 3 { 0 => { }, _ => { } } let v = loop { if true { break i; } break 3.5; }; }",
"for i in [] { match i % 3 { 0 => { }, _ => { } } let v = if true { i } else { 3.5 }; }",
"for i in [1] { match i % 3 { 0 => { }, _ => { } } let v = if true { i } else { 3.5 }; }",
"for i in [] { match i { 0 => { }, _ => { } } let v = if true { i } else { 3.5 }; }",
"for i in [] { match i { 0 => { }, _ => { } } let v: Float = i; }",
"for i in [] { match i { 0 => { }, _ => { } } let v = [i, 3.5]; }",
"for i in [] { let v = [i, 3.5]; match i { 0 => { }, _ => { } } }",
"for i in [] { let v = if true { i } else { 3.5 }; if i % 3 == 0 { } }",
"for i in [] { if i % 3 == 0 { } let v = if true { i } else { 3.5 }; }",
"for i in [1.5] { match i { 0 => { }, _ => { } } }",
"for i in [1.5] { match i % 3 { 0 => { }, _ => { } } }",
]: print(run(new,s), run(old,s) if os.path.exists(old) else "", "<-",s)
