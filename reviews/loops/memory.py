"""Memory after many turns, and whether something shared makes each change copy. python memory.py EXE"""
import subprocess, sys, tempfile, os, resource, time, json
exe = sys.argv[1]
BIG = 'let big = "0123456789abcdef".repeat(4000);'
P = {
 "continue label out of for over a list": "{B} let mut n = 0; 'a: while n < N { n += 1; let xs = [big + f\"{n}\", big]; for x in xs { let y = x + \"!\"; if y.len() > 3 { continue 'a; } } }",
 "break label out of two loops in try": "{B} let mut n = 0; while n < N { n += 1; 'a: loop { let k = big + f\"{n}\"; for c in [k, k] { try { let z = c + \"x\"; if z.len() > 5 { break 'a; } }; } } }",
 "break value": "{B} let mut n = 0; while n < N { n += 1; let v = loop { let t = big + f\"{n}\"; break [t]; }; if v.len() != 1 { print(\"?\"); } }",
 "break label value out of for": "{B} let mut n = 0; while n < N { n += 1; let v = 'a: loop { for c in [n, 2] { let t = big + f\"{c}\"; break 'a Some(t); } }; if v.is_none() { print(\"?\"); } }",
 "while let": "{B} let mut n = 0; while n < N { n += 1; let mut xs = [big + f\"{n}\", big]; while let Some(x) = xs.pop() { if x.len() < 3 { break; } } }",
 "continue label out of while let value": "{B} let mut n = 0; 'a: while n < N { n += 1; let t = big + f\"{n}\"; while let Some(x) = { let u = t + \"1\"; if u.len() > 3 { continue 'a; } Some(u) } { } }",
 "jump in the middle of a list literal": "{B} let mut n = 0; 'a: while n < N { n += 1; loop { let v = [big + f\"{n}\", if n > 0 { continue 'a; } else { \"\" }]; } }",
 "one loop that goes on, jump from inside": "{B} let mut n = 0; 'a: loop { for x in [big + f\"{n}\"] { n += 1; if n < N { continue 'a; } break 'a; } }",
}
# Time for each change must not grow with the size of the list, as long as nobody else has it.
S = {
 "plain push": "for i in 0..T { xs.push(i); }",
 "push after continue 'a out of for over it": "'a: for i in 0..T { xs.push(i); for x in xs { continue 'a; } }",
 "push after break out of for over it (one loop)": "for i in 0..T { xs.push(i); for x in xs { break; } }",
 "push after continue 'a in try": "'a: for i in 0..T { xs.push(i); for x in xs { try { continue 'a; }; } }",
 "push after continue 'a out of a list literal": "'a: for i in 0..T { xs.push(i); loop { let k = [xs, if i >= 0 { continue 'a; } else { [] }]; } }",
 "same, one loop": "for i in 0..T { xs.push(i); let k = [xs, if i >= 0 { continue; } else { [] }]; }",
 "push after continue 'a out of a call": "'a: for i in 0..T { xs.push(i); loop { two(xs, if i >= 0 { continue 'a; } else { 1 }); } }",
 "same call, one loop": "for i in 0..T { xs.push(i); two(xs, if i >= 0 { continue; } else { 1 }); }",
 "push after a match on it": "'a: for i in 0..T { xs.push(i); loop { match Some(xs) { Some(y) => { if y.len() > 1 { continue 'a; } }, None => { } } } }",
 "match, one loop": "for i in 0..T { xs.push(i); match Some(xs) { Some(y) => { if y.len() > 1 { continue; } }, None => { } } }",
 "push after while let Some(y) = Some(xs)": "'a: for i in 0..T { xs.push(i); while let Some(y) = Some(xs) { if y.len() > 1 { break; } } }",
 "value of a loop, then changed": "for i in 0..T { xs = loop { break xs; }; xs.push(i); }",
 "same without a loop": "for i in 0..T { xs = { xs }; xs.push(i); }",
 "let from a loop, changed": "let mut ys = loop { break xs; }; xs = []; for i in 0..T { ys.push(i); }",
 "break 'a with it out of for": "for i in 0..T { xs = 'a: loop { for z in 0..2 { break 'a xs; } }; xs.push(i); }",
 "same with if": "for i in 0..T { xs = if i >= 0 { xs } else { [] }; xs.push(i); }",
}
def run(code, *more):
    with tempfile.NamedTemporaryFile("w", suffix=".tanda", delete=False, encoding="utf8") as f: f.write(code)
    t = time.time(); pid = os.posix_spawn(exe, [exe, f.name, "--seconds", "200", *more], os.environ)
    _, st, use = os.wait4(pid, 0); os.unlink(f.name)
    return use.ru_maxrss // 1024, time.time() - t, st
for k, p in P.items():
    print("RESULT memory", k, [(n, "%d MB %.1fs %d" % run(p.replace("{B}", BIG).replace("N", str(n)))) for n in (1000, 100_000)], flush=True)
small = "let mut n = 0; let mut last = \"\"; 'a: while n < 1000000 { n += 1; let xs = [f\"{n}\", \"b\"]; for x in xs { try { let v = loop { break x + \"c\"; }; last = v; if n > 0 { continue 'a; } }; } } print(last);"
print("RESULT a million turns", run(small.replace("1000000", "1000")), run(small), flush=True)
for k, p in S.items():
    row = []
    for size in (1000, 300_000):
        row.append("%.2fs %d" % run(f"fn two(a: [Int], b: Int) -> Int {{ b }}\nlet mut xs = (0..{size}).map(|x| x); {p.replace('T', '3000')} print(\"\");")[1:])
    print("RESULT shared", k, row, flush=True)
