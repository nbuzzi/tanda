import subprocess, sys, time, resource
new, base = sys.argv[1:3]
def go(t, text, *a):
    open('/tmp/settle-hand.tanda', 'w').write(text); t0 = time.time()
    c = "import resource,subprocess,sys\nresource.setrlimit(resource.RLIMIT_AS,(2<<30,2<<30))\nr=subprocess.run(['timeout','40']+sys.argv[1:],capture_output=True,text=True)\nprint(r.returncode,resource.getrusage(resource.RUSAGE_CHILDREN).ru_maxrss//1024,(r.stdout+r.stderr)[:260].replace(chr(10),' / '))"
    r = subprocess.run([sys.executable, '-c', c, t, *a, '/tmp/settle-hand.tanda'], capture_output=True, text=True); return time.time() - t0, r.stdout.strip()
CASES = """let f = |a, b| { let y = a / b; let p: Int = a; let q: Int = b; let z: Float = y; (y / 2, z) }; f(7, 2)
let f = |a, b| { let y = a / b; let p: Int = a; let q: Int = b; let z = [y, 0.5]; (y / 2, z) }; f(7, 2)
let f = |a, b| { let y = a / b; let p: Int = a; let q: Int = b; let z = if true { y } else { 0.5 }; (y / 2, z) }; f(7, 2)
let f = |a, b| { let y = a / b; let p: Int = a; let q: Int = b; let z: Json = y; y }; f(7, 2)
let f = |a, b| { let y = a + b; let p: Str = a; let z: Json = y; print(y); print(f"{[y]}"); y }; f("a", "b")
let f = |a: Int, b: Int| { let y = a / b; let z: Float = y; (y / 2, z) }; f(7, 2)
let mut xs = []; let g = |i| xs[i]; xs.push(7); g(0)
let f = |a| { let n: Int = a * 2; let v = if true { a } else { 0.5 }; v }; f(3)
let f = |a, b| { let n: Str = a + b; a + 1 }; f("a", "b")
let f = |a, b| { let n: Int = a - 1.5; n }; f(1, 2)
let f = |a| { let n: Int = -a; let z: Float = a; z / 2 }; f(3)
let f = |a, b| { let n: Float = a / b; n }; f(7, 2)
let f = |a, b| { let n: Json = a / b; n }; f(7, 2)
let f = |a, b| { let n: [Int] = a + b; n }; f([1], 0..2)
let f = |a, b| { let n: [Int] = a + b; n }; f(0..2, 0..2)
let f = |a, b| { match a + b { "x" => 1, _ => 2 } }; f("a", 1)
let f = |a, b| { match a % b { 0 => 1, _ => 2 } }; f(1.5, 1)
let f = |a, b| { match a % b { 0 => 1, _ => 2 } }; f({k: 1}.k, 1)
[].fold(0, |s, x| s + x)
[].fold(0.0, |s, x| s + x * 2)
let s: Int = [].map(|x| x * 2).sum(); s
let s: Float = [].map(|x| x * 2).sum(); s
let mut t = None; if let Some(n) = t { match n % 2 { 0 => {}, _ => {} } } t = Some(2.5); t
let mut m = {:}; for (k, v) in m { let s: Str = k + v; } m["a"] = 1; m
fn f(x: Float) -> Float { x } let g = |a, b| { let y = a / b; let p: Int = a + b; (f(y), y) }; g(7, 2)
let g = |a, b| { let y = a / b; let p: Int = a + b; let r = {x: y}; let q: {x: Float} = r; q }; g(7, 2)""".split('\n')
print('#### by hand')
for text in CASES:
    a, b = go(new, text)[1].split(' ', 2)[-1], go(base, text)[1].split(' ', 2)[-1]
    print(('same ' if a == b else 'OTHER') + ' ' + text + '\n      new:  ' + a + ('' if a == b else '\n      main: ' + b))
print('#### time and memory')
def big(name, text):
    for w, t in (('new', new), ('main', base)):
        s, out = go(t, text, 'check'); o = out.split(' ', 2) + ['', '']; print(f"{name:46} {w:4} {s:6.2f} s exit {o[0]} {o[1]:>5} MB {o[2][:110]}", flush=True)
for n in (300, 1000, 3000, 8000):
    big(f'{n} lets, each of the one before', 'for i in [] { let a0 = i + 1; ' + ''.join(f'let a{k+1} = a{k} + a{k};' for k in range(n)) + f' match a{n} {{ 0 => {{}}, _ => {{}} }} }}')
    big(f'{n} open results in a list of Float', 'for i in [] { let v: [Float] = [' + ', '.join(['i * i'] * n) + ']; }')
    big(f'{n} open results as Json', 'for i in [] { ' + 'let v: Json = i * i;' * n + ' }')
    big(f'{n} open results in blocks with else', 'for i in [] { ' + 'if true { i * i } else { i };' * n + ' }')
    big(f'{n} open, one by one a pattern', 'for i in [] { ' + ''.join(f'for j{k} in [] {{ match j{k} % 3 {{ 0 => {{}}, _ => {{}} }} }}' for k in range(n)) + ' }')
    big(f'{n} that never get known', 'let f = |a, b| { ' + 'let c = a.x + b.y;' * n + ' 1 };')
for d in (50, 150, 400):
    big(f'{d} operators in one expression', 'for i in [] { match ' + ' + '.join(['i'] * d) + ' { 0 => {}, _ => {} } }')
    big(f'{d} brackets in one expression', 'for i in [] { let v: Float = ' + '(' * min(d, 60) + 'i' + ' + i)' * min(d, 60) + '; }')
