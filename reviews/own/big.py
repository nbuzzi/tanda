import subprocess, sys, time, resource
own, base = sys.argv[1:3]
def go(name, text, both=False):
    path = '/tmp/own-big.tanda'; open(path, 'w').write(text)
    for which, t in [('own', own)] + ([('main', base)] if both else []):
        code = f"import resource,subprocess,sys\nresource.setrlimit(resource.RLIMIT_AS,(3<<30,3<<30))\nr=subprocess.run(['timeout','60',{t!r},'check',{path!r}],capture_output=True,text=True)\nprint(r.returncode,resource.getrusage(resource.RUSAGE_CHILDREN).ru_maxrss//1024,(r.stdout+r.stderr)[:230].replace(chr(10),' / '))"
        t0 = time.time(); r = subprocess.run([sys.executable, '-c', code], capture_output=True, text=True)
        out = (r.stdout or r.stderr[-200:]).strip().split(' ', 2)
        print(f"{name:44} {which:4} {len(text):8} bytes {time.time()-t0:6.1f} s  exit {out[0]}  {out[1] if len(out) > 1 else '?'} MB  {out[2] if len(out) > 2 else ''}", flush=True)
for k in (1, 60, 120, 240):
    tup = '(' + ', '.join(['1'] * k) + ',)' if k > 1 else '1'
    go(f'two ways from a type of {k} parts', f"fn f<T>(x: T, n: Int) -> Int {{ if n == 0 {{ 0 }} else {{ f([x], n - 1) + f(Some(x), n - 1) }} }}\nf({tup}, 3)")
body = '; '.join(f'let y{i} = (x, x, x)' for i in range(400))
for k in (1, 60, 240):
    tup = '(' + ', '.join(['1'] * k) + ')' if k > 1 else '1'
    go(f'wide body, letters turn, {k} parts', f"fn f<A, B, C, D, E, F>(a: A, b: B, c: C, d: D, e: E, g: F, n: Int) -> Int {{ let x = a; {body}; if n == 0 {{ 0 }} else {{ f(b, a, c, d, e, g, n - 1) + f(b, c, d, e, g, a, n - 1) }} }}\nf({tup}, \"a\", 1.5, true, [1], [\"a\"], 3)")
for n in (300, 1000, 3000, 8000):
    chain = ''.join(f"fn f{i}<T>(x: T) -> Bool {{ f{i+1}(x) }}\n" for i in range(n)) + f"fn f{n}<T>(x: T) -> Bool {{ x == x }}\nf0(1)"
    go(f'chain of {n}, the need at the end', chain)
for n in (1000, 3000, 8000):
    chain = f"fn f{n}<T>(x: T) -> Bool {{ x == x }}\n" + ''.join(f"fn f{i}<T>(x: T) -> Bool {{ f{i+1}(x) }}\n" for i in reversed(range(n))) + "f0(1)"
    go(f'the same, the other way round {n}', chain)
for n in (100, 400):
    go(f'{n} functions that all call each other', ''.join(f"fn f{i}<T>(x: T) -> Bool {{ {' && '.join(f'f{j}(x)' for j in range(n) if j % 10 == i % 10 or j == i + 1)} && x == x }}\n" for i in range(n)) + "f0(1)")
for n in (50, 250):
    ls = ', '.join(f'T{i}' for i in range(n)); ps = ', '.join(f'x{i}: T{i}' for i in range(n)); rot = ', '.join(f'x{(i+1) % n}' for i in range(n))
    go(f'{n} letters that go round', f"fn f<{ls}>({ps}, n: Int) -> Bool {{ if n == 0 {{ x0 == x0 && x0 < x0 }} else {{ f({rot}, n - 1) }} }}\nf({', '.join(['1'] * n)}, 3)")
for d in (10, 30, 60):
    go(f'{d} for in each other, not lent', 'let xs = [1];\n' + ''.join(f'for a{i} in xs {{ ' for i in range(d)) + ' '.join(f'print({i});' for i in range(2000)) + '}' * d, True)
    go(f'{d} match in each other, not lent', 'let o = Some(1);\n' + ''.join(f'if let Some(a{i}) = o {{ ' for i in range(d)) + ' '.join(f'print({i});' for i in range(2000)) + '}' * d, True)
for n in (200, 800):
    go(f'{n} uses in {40} open turns', 'let mut g = [1];\n' + ''.join(f'let mut a{i} = [1];' for i in range(40)) + ''.join(f'for x{i} in &mut a{i} {{ x{i} += 1; ' for i in range(40)) + ' '.join(f'g.push(g.len());' for i in range(n * 10)) + '}' * 40)
x = '1'
go('a generic call in itself, pairs, 7 deep', 'fn p<T>(x: T) -> (T, T) { (x, x) }\n' + 'p(' * 7 + '1' + ')' * 7)
go('a generic call in itself, pairs, 20 deep', 'fn p<T>(x: T) -> (T, T) { (x, x) }\n' + 'p(' * 20 + '1' + ')' * 20)
go('the same without a T, 20 lets', 'let a0 = 1;\n' + ''.join(f'let a{i+1} = (a{i}, a{i});' for i in range(20)), True)
for k in (9, 10, 11, 22):
    go(f'a pair of the pair before, {k} times', 'let a0 = 1;\n' + ''.join(f'let a{i+1} = (a{i}, a{i});' for i in range(k)))
wide = 'let w = (' + ', '.join(['1'] * 1900) + ');\n'
for n in (1000, 2400, 2700): go(f'{n} expressions of 1,900 parts', wide + 'let mut v = w;' + 'v = w;' * (n // 2))
for n in (400, 500, 600): go(f'a copy with {n} * 2 expressions of 250 parts', f"fn f<T>(x: T) -> T {{ let mut y = x; {'y = x; y = x; y = x; y = x;' * n} y }}\nf(({', '.join(['1'] * 249)}))")
go('20 levels of map over pairs', 'let x0 = [1];\n' + ''.join(f'let x{i+1} = x{i}.map(|q| (q, [q]));' for i in range(20)))
V = 'struct V { n: Int } impl V { fn add(self, o: V) -> V { V { n: self.n + o.n } } }\n'
for n in (1000, 4000): go(f'{n} lets with an own +, known late', V + 'let f = |a| { let a0 = a; ' + ''.join(f'let a{i+1} = a{i} + a{i};' for i in range(n)) + f' a{n} }};\nf(V {{ n: 1 }});')
