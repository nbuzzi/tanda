import subprocess, sys, tempfile, os
sys.stdout.reconfigure(encoding="utf8")
N = "\u00a0"
P = {
 "another result": f"'a: for x in [1] {{ print(x) }} //'{N}+ \"b\"",
 "print, another result": f"print('a: for x in [1] {{ }} //'{N}\n)",
 "nbsp": f"['a: for b'{N}, 'c'].len()",
 "without nbsp": "['a: for b' , 'c'].len()",
 "word in a list": "'a: for c in ['if'] { break 'a; }\n1",
 "other word in a list": "'a: for c in ['x'] { break 'a; }\n1",
 "words in/or/and": "'a: for c in ['in'] { break 'a; }\n1",
 "word compared": "let s = \"x\"; 'a: loop { if s == 'if' { break 'a; } break 'a; }\n1",
 "word compared on lines": "let s = \"x\";\n'a: loop {\n  if s == 'if' { break 'a; }\n  break 'a;\n}\n1",
 "split comma": "'a: for c in \"a,b\".split(',') { if c == 'b' { break 'a; } print(c); }",
 "hole": "f\"{'a: loop { loop { break 'a 5; } }}\"",
 "hole on the way": "f\"{loop { 'a: loop { break 'a; } break 1; }}\"",
 "while Some": "let mut xs = [1]; while Some(x) = xs.pop() { print(x) }",
}
sys.argv[1:] = [os.path.abspath(a) for a in sys.argv[1:]]
for exe in sys.argv[1:]:
    print("=====", "main" if "old" in exe else "branch")
    for k, v in P.items():
        for fix in (0, 1):
            with tempfile.TemporaryDirectory() as d:
                f = d + "/p.tanda"; open(f, "w", encoding="utf8", newline="\n").write(v)
                if fix:
                    subprocess.run([exe, "check", "--fix", "p.tanda"], cwd=d, capture_output=True); w = open(f, encoding="utf8").read()
                    if w == v: continue
                    print("   FIXED", ascii(w))
                r = subprocess.run([exe, "p.tanda", "--seconds", "2"], cwd=d, capture_output=True, stdin=subprocess.DEVNULL); t = (r.stdout + r.stderr).decode("utf8").strip().replace("\n", " | ")[:220]
                print(f"{k}: {ascii(v)}\n   [{r.returncode}] {ascii(t)}")
print("===== default values over files")
LIB = 'const WIDE = 3;\nconst LONG = WIDE * 2;\nstruct P { x: Int }\nfn a(t: Str, n: Int = WIDE) -> Str { t.repeat(n) }\nfn b(n: Int = LONG, p: Option<P> = None) -> Int { n }\nfn c(xs: [Int] = [WIDE, 1]) -> Int { xs.len() }\n'
U = {
 "own const with the same name": 'const WIDE = 1;\na("x")', "other": "b() + c()", "value": 'let f = a; f("x")', "map": '["x", "y"].map(a)',
 "too many": 'a("x", 1, 2)', "local with the name": 'let WIDE = 9; a("x")', "lambda": '["x", "y"].map(|t| a(t))', "par_map": '["x"].par_map(|t| a(t))',
}
exe = sys.argv[1]
for k, v in U.items():
    with tempfile.TemporaryDirectory() as d:
        open(d + "/lib.tanda", "w", newline="\n").write(LIB); src = 'use "lib.tanda";\n' + v; open(d + "/p.tanda", "w", newline="\n").write(src)
        r = subprocess.run([exe, "p.tanda", "--seconds", "2"], cwd=d, capture_output=True, stdin=subprocess.DEVNULL)
        print(k, "|", ascii(v), "\n   ", r.returncode, ascii((r.stdout + r.stderr).decode("utf8").strip())[:250])
