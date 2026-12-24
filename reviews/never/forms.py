"""Ordinary programs of a known result, each way of tanda: run, check, --plan, a function called from Rust. main has to crash on those with a sum of texts."""
import json, os, resource, shutil, subprocess, sys, tempfile
own, main, embed_own, embed_main = [os.path.abspath(x) for x in sys.argv[1:5]]
def limit(): resource.setrlimit(resource.RLIMIT_AS, (3 << 30, 3 << 30)); resource.setrlimit(resource.RLIMIT_CORE, (0, 0))
def run(args, cwd=None):
    try: r = subprocess.run(args, capture_output=True, text=True, timeout=30, preexec_fn=limit, cwd=cwd); return r.returncode, r.stdout.strip(), r.stderr.strip()
    except subprocess.TimeoutExpired: return 'TIMEOUT', '', ''
# body of f, what it gives (an error code when it ends with one)
F = [('"a" + fail("no")', 'R008'), ('fail("no") + "a"', 'R008'), ('"a" + { return "b"; }', 'b'), ('({ return "b"; }) + "a"', 'b'), ('"a" + { return "b"; } + "c"', 'b'),
     ('"a" + ("b" + ({ return "c"; } + "d"))', 'c'), ('f"<{"a" + { return "b"; }}>"', 'b'), ('let s = "a" + { return "b"; }; s', 'b'),
     ('let mut s = "a"; s += "b" + { return s; }; s', 'a'), ('let mut s = "a"; s = s + "b" + { return s + "!"; }; s', 'a!'), ('let mut s = "a"; s = s + ("b" + { return s; }); s', 'a'),
     ('let mut s = "a"; for i in 0..3 { s += "b" + if i == 1 { continue; } else { "c" } + { if i == 2 { break; } "d" }; } s', 'abcd'),
     ('let mut s = "a"; for i in 0..3 { s += "b" + { continue; }; } s', 'a'), ('let mut s = "a"; while true { s = s + "b" + { break; }; } s', 'a'),
     ('let r = try { "a" + fail("no") }; match r { Ok(x) => x, Err(e) => "caught" }', 'caught'), ('let o: Option<Str> = None; let r = try { "a" + o? }; if r.is_ok() { "ok" } else { "caught" }', 'caught'),
     ('let n = 2; let s = match n { 1 => "one", 2 => "x" + { return "two"; }, _ => "" + fail("no") }; s', 'two'), ('let x = ([1] + { return "list"; }).len(); str(x)', 'list'), ('let x = ("a".bytes() + { return "bytes"; }).len(); str(x)', 'bytes'),
     ('let x: [[Int]] = [[1]] + [[2] + { return "in"; }]; "a"', 'in'), ('let g = |x: Str| "a" + { return x + "g"; }; g("b") + "c"', None), ('["x", "y"].map(|w| "<" + { return "m"; }).join("")', None),
     ('"é" + "a".repeat(3) + { return "ñ"; } + "b".repeat(2)', 'ñ'), ('let xs = ["a"]; (xs + { return "l"; })[0] + "z"', 'l'), ('{ return "1"; } + { return "2"; }', '1'), ('"a" + { return { return "in"; }; }', 'in'),
     ('if true { "a" + fail("no") } else { "b" }', 'R008'), ('"a" + if true { fail("no") } else { fail("yes") }', 'R008'), ('fail("a" + { return "b"; })', 'b'), ('const_() + { return "c"; }', 'c')]
HEAD = 'fn const_() -> Str { "k" }\n'
texts = [f'{HEAD}fn f() -> Str {{ {body} }}\n' for body, _ in F]; bad = 0; crashes = {'run': 0, 'check': 0, 'plan': 0, 'embed': 0}
def embedded(tool, texts):
    with tempfile.NamedTemporaryFile('w', suffix='.txt', delete=False) as f: f.write('\0'.join(texts))
    code, out, err = run([tool, f.name]); os.unlink(f.name); return code, out.split('\n'), err
code, called, err = embedded(embed_own, texts)
if code != 0 or len(called) != len(F): print('EMBED', code, err[-300:], len(called)); called = [f'embed exit {code}'] * len(F); bad += 1
for (body, want), text, call in zip(F, texts, called):
    d = tempfile.mkdtemp(); open(f'{d}/p.tanda', 'w').write(text + 'f()'); open(f'{d}/w.tanda', 'w').write('needs write\n' + text + 'write("n.txt", "x\\n"); f()')
    r, c, p = run([own, 'p.tanda'], d), run([own, 'check', 'p.tanda'], d), run([own, '--plan', 'w.tanda'], d); left = os.path.exists(f'{d}/n.txt')
    error = want and want.startswith('R0'); said = r[2] or r[1]
    good = want is None or (c[0] == 0 and not left and ((r[0] == 1 and want in said and want in (p[2] or p[1])) if error else (r[0] == 0 and r[1] == want and p[0] == 0 and p[1].split('\n')[0] == want and '+x' in p[1])) and call == want)
    crash = any(isinstance(x[0], int) and (x[0] < 0 or x[0] > 2) for x in (r, c, p))
    if want is None or not good or crash: print(('to read' if want is None else 'WRONG') + f'  {body}\n   want {want} | run {r} | check {c} | plan {p} | file left {left} | embed {call!r}'[:900])
    bad += want is not None and not good or crash
    for way, args in (('run', ['p.tanda']), ('check', ['check', 'p.tanda']), ('plan', ['--plan', 'w.tanda'])): x = run([main, *args], d); crashes[way] += isinstance(x[0], int) and (x[0] < 0 or x[0] > 2) or x[0] == 'TIMEOUT'
    x = embedded(embed_main, [text]); crashes['embed'] += x[0] != 0; shutil.rmtree(d)
print(f'{len(F)} programs, wrong on the branch: {bad}'); print(f'CONTROL main crashes on: {crashes}')
# Texts of the repository and random ones without such sums cannot differ: chain(e) and chain(a), chain(b) are the same when e has the type of a text or list.
