"""Programs in Rust, judged by rustc and what they print. The same text goes to Tanda, with `check --fix` where it is refused: accepted then, and the same output?"""
import collections, json, os, random, re, resource, subprocess, sys
tanda, count, seed0 = sys.argv[1], int(sys.argv[2]), int(sys.argv[3])
def limit(): resource.setrlimit(resource.RLIMIT_AS, (3 << 30, 3 << 30))
def sh(*a, t=200): return subprocess.run(a, capture_output=True, text=True, timeout=t, preexec_fn=limit)
DECL = '''#[derive(Clone, Debug)]
struct E { life: i64, kind: i64 }
#[derive(Clone, Debug)]
struct V { x: i64 }
struct W { es: Vec<E>, log: Vec<i64>, hero: E, opt: Option<E>, at: V, sum: i64 }
impl std::ops::Add for V { type Output = V; fn add(self, o: V) -> V { V { x: self.x + o.x } } }
impl std::ops::Mul<i64> for V { type Output = V; fn mul(self, k: i64) -> V { V { x: self.x * k } } }
fn hurt(e: &mut E, k: i64) -> bool { e.life -= k; e.life > 0 }
fn count(mut n: i64) -> i64 { let mut c = 0; while n > 0 { n /= 2; c += 1; } c }
impl W {
  fn hit(&mut self, i: usize, k: i64) -> i64 { self.es[i].life -= k; if self.es[i].life < 0 { self.sum += 1; } self.es[i].life }
  fn all(&mut self, k: i64) { for e in self.es.iter_mut() { e.life += k; self.sum += e.life; } }
  fn total(&self) -> i64 { let mut s = 0; for e in &self.es { s += e.life; } s + self.sum }
}
'''
def program(r):
    n = [0]
    def name(p): n[0] += 1; return f'{p}{n[0]}'
    k = lambda: str(r.randint(1, 5)); idx = lambda: r.choice(['0', '1', 'i', 'i', 'i % 3'])
    def uses(e, most=3):
        out = []
        for _ in range(r.randint(1, most)):
            out.append(r.choice([f'{e}.life -= {k()};', f'{e}.life += {k()};', f'if {e}.life <= {k()} {{ {e}.kind = {k()}; }}', f'println!("{{}}", {e}.life);', f'{e}.kind = {e}.life * 2;', f'hurt({e}, {k()});', f's += {e}.life;', f'*{e} = E {{ life: {k()}, kind: 0 }};', 'i = (i + 1) % 3;', f'let c = {e}.clone(); println!("{{}}", c.kind);', f'if {e}.kind == 1 {{ {e}.life = 0; }}']))
        return ' '.join(out)
    def stmt():
        e = name('e'); x = r.randrange(19)
        if x < 5: return 'let in a let', f'let {e} = &mut {r.choice(["w.es[" + idx() + "]"] * 3 + ["w.hero"])}; {uses(e, 4)}'
        if x == 5: return 'iter_mut', f'for {e} in {r.choice(["w.es.iter_mut()", "&mut w.es"])} {{ {uses(e)} }}'
        if x == 6: return 'enumerate', f'for (j, {e}) in w.es.iter_mut().enumerate() {{ {uses(e)} println!("{{}}", j); }}'
        if x == 7: return 'get_mut', f'if let Some({e}) = w.es.get_mut({idx()}) {{ {uses(e)} }}'
        if x == 8: return 'last_mut or find', f'if let Some({e}) = w.es.{r.choice(["last_mut()", "iter_mut().find(|q| q.life > 2)", "first_mut()"])} {{ {uses(e)} }}'
        if x == 9: return 'option', r.choice([f'match &mut w.opt {{ Some({e}) => {{ {uses(e)} }} None => {{ s += 1; }} }}', f'if let Some({e}) = &mut w.opt {{ {uses(e)} }}', f'if let Some({e}) = w.opt.as_mut() {{ {uses(e)} }}'])
        if x == 10: return 'numbers', r.choice([f'for {e} in w.log.iter_mut() {{ *{e} += {k()}; }}', f'let {e} = &mut w.log[{idx()}]; *{e} += {k()}; println!("{{}}", {e});', f'let {e} = &mut s; *{e} += {k()}; println!("{{}}", *{e} + 1);'])
        if x == 11: return 'method', f'println!("{{}}", w.hit({idx()}, {k()})); w.all({k()}); println!("{{}}", w.total());'
        if x == 12: return 'function', f'if hurt(&mut w.es[{idx()}], {k()}) {{ s += 1; }} println!("{{}}", count(s));'
        if x == 13: return 'copy', f'let mut {e} = w.hero.clone(); {uses("(&mut " + e + ")") if False else e + ".life += 1;"} println!("{{}}", {e}.life);'
        if x == 14: return 'operator', r.choice(['w.at = w.at.clone() + V { x: 2 };', 'let q = w.at.clone() * 3 + w.at.clone(); println!("{}", q.x);', 'w.at = w.at.clone() * 2; println!("{}", w.at.x);'])
        if x == 15: return 'for_each', f'w.es.iter_mut().for_each(|{e}| {e}.life += {k()});'
        if x == 16: return 'closure', f'let mut {e} = |q: i64| s += q; {e}(2); {e}(3);'
        if x == 17: a = name('a'); return 'two lets', f'let {e} = &mut w.hero; let {a} = &mut w.es[{idx()}]; {a}.life -= 1; {e}.life += {a}.life; println!("{{}}", {e}.life);'
        return 'let from a let', f'let {e} = &mut w.es[{idx()}]; let b = {e}; b.life += {k()}; println!("{{}}", b.life);'
    kinds, body = [], []
    for _ in range(r.randint(1, 3)):
        kd, t = stmt()
        if r.random() < .3: t = f'for _ in 0..2 {{ {t} }}'
        kinds.append(kd); body.append(t)
    nl = '\n  '
    start = 'let mut w = W { es: vec![E { life: 3, kind: 0 }, E { life: 6, kind: 1 }, E { life: 1, kind: 2 }], log: vec![4, 5, 6], hero: E { life: 9, kind: 7 }, opt: Some(E { life: 2, kind: 2 }), at: V { x: 1 }, sum: 0 };\n  let mut s: i64 = 0; let mut i: usize = 1;'
    end = 'for e in &w.es { println!("{} {}", e.life, e.kind); } for x in &w.log { println!("{}", x); } println!("{} {} {} {} {}", w.hero.life, w.hero.kind, w.at.x, w.sum, s); println!("{}", i); if let Some(e) = &w.opt { println!("{}", e.life); }'
    return kinds, f'fn main() {{\n  {start}\n  {nl.join(body)}\n  {end}\n}}\n'
progs = [program(random.Random(seed0 + i)) for i in range(count)]; alive = list(range(count)); D = '/tmp/own-rust'; os.makedirs(D, exist_ok=True); out = {}
for turn in range(8):
    text, start = '#![allow(warnings)]\n', []
    for i in alive:
        start.append((text.count('\n') + 1, i)); text += f'mod p{i} {{\n{DECL}pub {progs[i][1]}}}\n'
    text += 'fn main() { std::panic::set_hook(Box::new(|_| {}));\n' + ''.join(f'println!("@@{i}"); if std::panic::catch_unwind(p{i}::main).is_err() {{ println!("PANIC"); }}\n' for i in alive) + '}\n'
    open(D + '/a.rs', 'w').write(text); r = subprocess.run(['rustc', '--edition', '2021', '--error-format', 'short', '-o', D + '/a', D + '/a.rs'], capture_output=True, text=True, timeout=300)
    if r.returncode == 0: break
    lines = [int(m) for m in re.findall(r'a\.rs:(\d+):\d+: error', r.stderr)]
    if not lines: print('rustc:', r.stderr[-500:]); sys.exit()
    bad = {max((s, i) for s, i in start if s <= l)[1] for l in lines if l < start[-1][0] + 60}; alive = [i for i in alive if i not in bad]
else: print('rustc was not content after 8 turns'); sys.exit()
for part in sh(D + '/a').stdout.split('@@')[1:]:
    i, o = part.split('\n', 1); out[int(i)] = o
print('programs', count, 'accepted by rustc', len(alive)); c = collections.Counter(); P = D + '/a.tanda'
def said(*a): r = sh(*a, t=60); return [l for l in (r.stdout + '\n' + r.stderr).split('\n') if re.match(r'[CP]\d+ ', l)]
open(P, 'w').write(DECL + 'fn main() { }'); print('the part that all have:', said(tanda, 'check', P) or 'accepted')
for i in alive:
    kinds, text = progs[i]; kind = kinds[0] if len(kinds) == 1 else ' + '.join(sorted(set(kinds))) if len(set(kinds)) == 1 else 'several'; open(P, 'w').write(DECL + text)
    first = said(tanda, 'check', P); how = 'as written'
    if first:
        sh(tanda, 'check', '--fix', P, t=60); how = 'after --fix' if open(P).read() != DECL + text else 'no fix'
    left = said(tanda, 'check', P)
    if left:
        c[f'{how}, refused: {left[0].split(" ")[0]}'] += 1; c[f' refused, {how}: {kind}'] += 1; w = re.sub(r'\b[a-z]+\d+\b|\d+|".*?"', '_', left[0])[:110]; c['   message: ' + w] += 1; continue
    got = sh(tanda, P, t=60); same = got.stdout.strip() == out[i].strip(); k = f'{how}, accepted: ' + ('SAME AS RUST' if same else 'OTHER THAN RUST'); c[k] += 1; c[f' {k}: {kind}'] += 1
    if not same and c[k] <= 5: print(f'== {k} seed {seed0 + i} {kinds}\n first: {first[:2]}\n' + text[text.index('usize = 1;') + 11:text.index('  for e in &w.es { println!("{} {}"')] + ' now:\n' + (open(P).read().split('usize = 1;')[-1].split('  for e in')[0][:900]) + f'\n rust {out[i].split()}\n here {(got.stdout + got.stderr[:200]).split()}')
for k in sorted(c, key=lambda k: (k[0] == ' ', -c[k])): print(f'{c[k]:6} {k}')
