"""deep.py EXE OLD PART..."""
import json, os, resource, subprocess, sys, tempfile, time
exe, old, parts = os.path.abspath(sys.argv[1]), os.path.abspath(sys.argv[2]), sys.argv[3:]
def run(files, *args, which=exe, stdin=None, limit=120, stack=None, cut=200, mem=3400):
    if isinstance(files, str): files = {"p.tanda": files}
    with tempfile.TemporaryDirectory() as d:
        for n, t in files.items(): open(os.path.join(d, n), "w", encoding="utf8").write(t)
        def pre():
            resource.setrlimit(resource.RLIMIT_AS, (mem << 20, mem << 20)); resource.setrlimit(resource.RLIMIT_CORE, (0, 0))
            if stack: resource.setrlimit(resource.RLIMIT_STACK, (stack << 10, stack << 10))
        t = time.time()
        p = subprocess.Popen([which, *(args or ["p.tanda"])], cwd=d, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE, preexec_fn=pre)
        try: o, e = p.communicate((stdin or "").encode(), timeout=limit); code = p.returncode
        except subprocess.TimeoutExpired: p.kill(); o, e = p.communicate(); code = "TIMEOUT"
        dt = time.time() - t
        text = (o + b" " + e).decode("utf8", "replace").strip().replace("\n", " | ")
        return code, dt, text if len(text) < cut else text[:cut * 2 // 3] + " ~~ " + text[-cut // 3:]
def show(name, r, bad=False):
    code, dt, text = r
    print(f"{'BAD ' if bad or code not in (0, 1, 2) else 'ok  '}{name}: [{code}] {dt:.1f}s {text}", flush=True)
ITEM = """struct Item { value: Int, next: Option<Item> }
fn chain(n: Int, first: Int) -> Item { let mut it = Item { value: first, next: None }; for i in 1..n { it = Item { value: i, next: Some(it) }; } it }
"""
TREE = """enum Tree { Leaf(Int), Node(Tree, Tree) }
fn full(d: Int) -> Tree { if d == 0 { Tree::Leaf(1) } else { Tree::Node(full(d - 1), full(d - 1)) } }
"""
N = 1000000
def deep():
    pre = ITEM + f"let a = chain({N}, 0); let b = chain({N}, 0); let c = chain({N}, 5);\n"
    for code in ["a == b", "a != c", "a", "Some(a)", "[a, b]", "(a, 1)", "{x: a}", "{1: a}", "print(a)", 'f"{a}".len()', "str(a)", "a.to_json()", "a.to_json_pretty()", "a.to_yaml()",
        "let j: Json = a; j", "[a].to_json()", "assert a == c", 'assert a == c, "no"', "assert a != b", "a.next.unwrap()", "a.next?.value", "[a, b, c].unique().len()", "[c, b].contains(a)", "[c, b].index_of(a)",
        "[a, b, c].filter(|x| x == a).len()", "let f = |n: Int| if a == b { n } else { 0 }; f(3)", "let f = |n: Int| a; [1, 2, 3, 4].par_map(f).len()", "[a, b, c].par_map(|x| x == a)", "[a, b, c].par_map(|x| x.next)",
        "let mut m = {1: a}; m[1].value = 7; m[1] == a", "let mut d = a; d.next = None; d == a", "let r: Result<Int, Item> = Err(a); r", "let r: Result<Int, Item> = Err(a); r?", "let r: Result<Int, Item> = Err(a); r.unwrap()", "let r: Result<Int, Item> = Ok(1); r",
        "try { assert a == c }", "match a { Item { next: Some(x), .. } => x == b, _ => true }", "a in [b]", "[(a, 2), (b, 1)].sort_by(|x| x.1).len()", "[a, b].group_by(|x| x.value).len()", "[[a], [b]].flat_map(|x| x).len()", "[a, b].zip([b, c]).len()", "[a, b].reverse().len()",
        "a.next.or(b) == b", "fail(f\"{a}\")", "let x: Str = a; x", "{a: a, b: b} == {a: b, b: a}", "[a, b].map(|x| f\"{x}\".len())", "{1: a}.values().len()", "{1: a} == {1: b}", "[a] + [b]", "{..a, value: 3}.value"]:
        show(code, run(pre + code + "\n"))
    one = ITEM + f"fn need(a: Item) -> Item requires a == chain({N}, 5) {{ a }}\nfn gives(a: Item) -> Item ensures result == chain({N}, 5) {{ a }}\n"
    show("requires", run(one + f"need(chain({N}, 0))")); show("ensures", run(one + f"gives(chain({N}, 0))"))
    show("function chain", run("struct F { f: fn(Int) -> Int, next: Option<F> }\nlet mut f = F { f: |x| x, next: None };\nfor i in 0..1000000 { let g = f; f = F { f: |x| if x < 0 { (g.f)(x) } else { x }, next: Some(g) }; }\n(f.f)(3)"))
    show("closures only", run("let mut f = |x: Int| x; for i in 0..1000000 { let g = f; f = |x| if x < 0 { g(x) } else { x }; } f(3)"))
    show("map chain", run("struct D { d: {Str: D} }\nfn mk() -> D { let mut d = D { d: {:} }; for i in 0..1000000 { d = D { d: {\"a\": d} }; } d }\nmk() == mk()"))
    show("result chain", run("struct D { r: Result<Int, D> }\nfn mk() -> D { let mut d = D { r: Ok(1) }; for i in 0..1000000 { d = D { r: Err(d) }; } d }\nmk() == mk()"))
    t = ITEM + f"test \"deep\" {{ assert chain({N}, 0) == chain({N}, 5) }}\ntest \"fine\" {{ assert chain({N}, 0) == chain({N}, 0) }}\ntest \"err\" {{ let r: Result<Int, Item> = Err(chain({N}, 0)); r?; }}\n1"
    show("tanda test", run(t, "test", "p.tanda", cut=700)); show("test json", run(t, "test", "--json", "p.tanda", cut=700))
    for a in (["--json", "p.tanda"], ["plan", "p.tanda"], ["--json", "plan", "p.tanda"]): show("result " + str(a), run(ITEM + f"chain({N}, 0)", *a))
    call = lambda i, s: json.dumps({"jsonrpc": "2.0", "id": i, "method": "tools/call", "params": {"name": "tanda", "arguments": {"code": s}}})
    init = json.dumps({"jsonrpc": "2.0", "id": 0, "method": "initialize", "params": {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "r", "version": "1"}}})
    lst = json.dumps({"jsonrpc": "2.0", "id": 9, "method": "tools/list"})
    show("mcp", run("1", "mcp", stdin="\n".join([init, lst, call(1, ITEM + f"chain({N}, 0)"), call(2, ITEM + f"assert chain({N}, 0) == chain({N}, 5)"), call(3, ITEM + f"[1, 2].par_map(|i| chain({N}, i))"), call(4, "1 + 1")]) + "\n", cut=2600))
    for kb in (256, 1024): show(f"main thread {kb} KB", run(ITEM + f"chain({N}, 0) == chain({N}, 0)", stack=kb)); show(f"main thread {kb} KB result", run(ITEM + f"chain({N}, 0)", stack=kb))
def clock():
    big = TREE + "let a = full(18); let b = full(18);\n"
    S = ["p.tanda", "--seconds", "3"]
    for code in ["for i in 0..100000 { if a != b { print(1); } }", "for i in 0..100000 { if [a, b].unique().len() != 1 { print(1); } }", "for i in 0..100000 { if ![b].contains(a) { print(1); } }", "for i in 0..100000 { let s = f\"{a}\"; }", "for i in 0..100000 { let s: Json = a; }", "for i in 0..100000 { let s = a.to_json(); }",
        "let xs = [a, b, a, b]; for i in 0..100000 { let s = xs.sort_by(|t| if t == a { 1 } else { 2 }); }", "[0; 100000].map(|x| a == b).len()", "[0; 100000].par_map(|x| a == b).len()"]:
        r = run(big + code, *S, limit=100); show("clock " + code, r, r[0] == "TIMEOUT" or r[1] > 12)
    flat = "struct P { x: Int, y: [Int] }\nfn mk() -> [[P]] { [(0..200000).map(|i| P { x: i, y: [i] })] }\nlet a = mk(); let b = mk();\nfor i in 0..100000 { if a != b { print(1); } }"
    for n, w in (("new", exe), ("main", old)):
        r = run(flat, *S, which=w, limit=100); show("clock of a list in a list, " + n, r, r[0] == "TIMEOUT" or r[1] > 12)
def share():
    src = "enum T { Leaf, Node(T, T) }\nfn mk(w: Int, d: Int, k: Int) -> T { let mut row = [T::Leaf; w]; for l in 0..d { let r = row; row = (0..w).map(|i| T::Node(r[k * i % w], r[(k * i + 1) % w])); } row[0] }\n"
    prog = 'import resource,subprocess,sys;p=subprocess.run(sys.argv[1:]);print("memory",resource.getrusage(resource.RUSAGE_CHILDREN).ru_maxrss//1024,"MB","code",p.returncode)'
    for w, d in ((499, 20), (997, 20), (1999, 22), (3989, 26)):
        files = {"p.tanda": src + f"mk({w}, {d}, 2) == mk({w}, {d}, 3)"}
        with tempfile.TemporaryDirectory() as t:
            open(t + "/p.tanda", "w").write(files["p.tanda"]); s = time.time()
            r = subprocess.run([sys.executable, "-c", prog, exe, "p.tanda", "--steps", "1000000", "--seconds", "5"], cwd=t, capture_output=True, preexec_fn=lambda: resource.setrlimit(resource.RLIMIT_AS, (3400 << 20, 3400 << 20)))
            print(f"share width {w} levels {d}: {time.time() - s:.1f}s {(r.stdout + r.stderr).decode().strip()[-300:]!r}", flush=True)
def check():
    cases = open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "types.txt"), encoding="utf8").read().split("### ")[1:]
    for c in cases:
        title, body = c.split("\n", 1); files, name = {}, "p.tanda"
        for line in body.split("\n"):
            if line.startswith("## "): name = line[3:]
            else: files[name] = files.get(name, "") + line + "\n"
        show(title, run(files, cut=600))
for p in parts: print("== " + p, flush=True); globals()[p]()
