import subprocess, os, json, sys, re
exe=os.path.abspath("../../target/debug/tanda.exe")
def run(s):
    open("p.tanda","w",encoding="utf8",newline="\n").write(s)
    r=subprocess.run([exe,"p.tanda"],capture_output=True,text=True,encoding="utf8",stdin=subprocess.DEVNULL,timeout=60)
    return r.returncode,(r.stdout+r.stderr).strip().replace("\n"," | ")[:260]
sys.argv=["x","none","none"]
src=open("../model.py",encoding="utf8").read().split('if sys.argv[1] == "make":')[0]
g={}; exec(src,g)
for seed in (1,2):
    n=0
    for i in range(15000):
        m=g["Maker"](seed*1000003+i); b=[]; vs=[]
        for _ in range(m.r.randint(2,5)):
            m.size=0; st=m.stmt([],vs,None,5); b.append(st)
            if st[0]=="let" and st[2]=="int": vs.append(st[1])
        p=g["program"](b)
        # only the ones where an element of an empty list leaves a loop together with a Float
        names=re.findall(r"for (i\d+) in (?:\{ [^\n]*?\} )?\[\]",p)
        if not any(re.search(rf"break {x}( \+ \d+)?;",p) for x in names) or ".5" not in p: continue
        n+=1; c,t=run(p)
        if "C023" in t:
            at=int(re.search(r"C023 (\d+):(\d+)",t).group(1)); col=int(re.search(r"C023 (\d+):(\d+)",t).group(2))
            print("REFUSED seed",seed,"number",i,"at",(at,col),repr(p.split("\n")[at-1][max(0,col-160):col+10]),t[:120])
    print("seed",seed,"candidates run",n)
for s in ["for i in [] { let v = loop { if i % 3 == 0 { break i; } break 3.5; }; print(v); }",
 "for i in [1] { let v = loop { if i % 3 == 0 { break i; } break 3.5; }; print(v); }",
 "let e: [Int] = []; for i in e { let v = loop { if i % 3 == 0 { break i; } break 3.5; }; print(v); }",
 "for i in [] { let v = loop { if i % 3 == 0 { break 3.5; } break i; }; print(v); }",
 "for i in [] { let v = loop { if true { break i; } break 3.5; }; print(v); }",
 "for i in [] { let v = if i % 3 == 0 { i } else { 3.5 }; print(v); }",
 "for i in [1] { let v = if i % 3 == 0 { i } else { 3.5 }; print(v); }",
 "for i in [] { let v = [i, 3.5]; print(v); }",
 "for i in [1] { let v = [i, 3.5]; print(v); }",
 "for i in [] { let v = match i { 0 => i, _ => 3.5 }; print(v); }",
 "let f = |c: Bool| { let n = 1; loop { if c { break n; } break 3.5; } }; f(true)",
 "for i in [] { let v: Float = i; print(v); }",
 "for i in [] { let v: Str = i; print(v); }",
 "for i in [] { print(i + 1); print(i + 1.5); }",
 "for i in [1] { print(i + 1); print(i + 1.5); }",
]: print(run(s),"<-",s)
