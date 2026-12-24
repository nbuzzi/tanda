"""Changes through a name with a try around, against the same without. When something is copied, the last column grows with the size."""
import subprocess, sys, time, resource
tanda = sys.argv[1]
def limit(): resource.setrlimit(resource.RLIMIT_AS, (3 << 30, 3 << 30))
def one(text):
    open('/tmp/own-speed.tanda', 'w').write(text); best = 99; out = ''
    for _ in range(3):
        t = time.time()
        try: p = subprocess.run([tanda, '/tmp/own-speed.tanda', '--steps', '2000000000'], capture_output=True, text=True, timeout=30, preexec_fn=limit)
        except subprocess.TimeoutExpired: return 30, 'TIMEOUT'
        best = min(best, time.time() - t); out = (p.stdout + p.stderr).strip()[:80]
    return best, out
HEAD = "struct E { life: Int, log: [Int] } fn hit(e: &mut E, k: Int) { e.life -= k; } let mut es = [E { life: 9, log: [1] }]; for i in 1..%d { es.push(E { life: i, log: [i] }); }\n"
END = " let mut s = 0; for e in es { s += e.life + e.log.len(); } s"
KINDS = {
 'a number of each enemy, 40 rounds': ("for k in 0..40 {{ {a} for e in &mut es {{ e.life -= 1; }} {b} }}", 5000, 20000),
 'a list in each enemy, 40 rounds': ("for k in 0..40 {{ {a} for e in &mut es {{ e.log.push(k); }} {b} }}", 5000, 20000),
 'the try inside of each turn': ("for k in 0..40 {{ for e in &mut es {{ {a} e.log.push(k); {b} }} }}", 5000, 20000),
 'the whole list lent once for each enemy': ("{a} for i in 0..es.len() {{ match &mut es {{ all => {{ all[i].life -= 1; }} }} }} {b}", 5000, 20000),
 'written out with an index': ("{a} for k in 0..40 {{ for i in 0..es.len() {{ es[i].log.push(k); }} }} {b}", 5000, 20000),
 'a call with &mut on the name': ("{a} for k in 0..40 {{ for e in &mut es {{ hit(&mut e, 1); }} }} {b}", 5000, 20000),
 'an error after each change': ("for k in 0..40 {{ for i in 0..es.len() {{ {a} match &mut es[i] {{ e => {{ e.log.push(k); {f} }} }} {b} }} }}", 5000, 20000),
}
for name, (body, *sizes) in KINDS.items():
    for n in sizes:
        r = [one(HEAD % n + body.format(a=a, b=b, f=f) + END) for a, b, f in (('', '', ''), ('let r = try {', '};', 'fail("e");' if '{f}' in body else ''))]
        print(f"{name:42} {n:6}  without {r[0][0]*1000:7.0f} ms  with try {r[1][0]*1000:7.0f} ms  x{r[1][0]/r[0][0]:.2f}  {'same' if r[0][1] == r[1][1] else 'DIFFERENT'} {r[0][1]} {r[1][1] if r[0][1] != r[1][1] else ''}", flush=True)
