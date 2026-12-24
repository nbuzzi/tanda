"""The key of a lent place is read, moved, shadowed or changed inside of the body. The same change written out says what is right."""
import collections, itertools, random, subprocess, time, resource, sys, re
tanda, how = sys.argv[1], sys.argv[2]
def limit(): resource.setrlimit(resource.RLIMIT_AS, (3 << 30, 3 << 30))
def run(text):
    open(f'/tmp/own-keys-{how}.tanda', 'w').write(text)
    try: p = subprocess.run([tanda, f'/tmp/own-keys-{how}.tanda'], capture_output=True, text=True, timeout=20, preexec_fn=limit); return (p.stdout + p.stderr).strip()
    except subprocess.TimeoutExpired: return 'TIMEOUT'
# name: type, two keys, what stands before, the key as it is written in the place, a variable in it that can get another value
KEYS = {
 'name': ('Str', '"aa"', '"bb"', 'let mut k = "a" + "a";', 'k', 'k = "zz";'),
 'name that is not mut': ('Str', '"aa"', '"bb"', 'let k = "a" + "a";', 'k', ''),
 'field': ('Str', '"aa"', '"bb"', 'struct R { key: Str, n: Int } let mut r = R { key: "a" + "a", n: 1 };', 'r.key', 'r.key = "zz"; r = R { key: "y", n: 2 };'),
 'part of a tuple': ('Str', '"aa"', '"bb"', 'let mut t = ("a" + "a", 1);', 't.0', 't = ("zz", 2);'),
 'item of a list': ('Str', '"aa"', '"bb"', 'let mut ks = ["a" + "a", "bb"];', 'ks[0]', 'ks[0] = "zz"; ks = [];'),
 'result of a call': ('Str', '"aa"', '"bb"', 'fn mk(s: Str) -> Str { s + s } let mut s = "a";', 'mk(s)', 's = "zz";'),
 'built in place': ('Str', '"aa"', '"bb"', 'let mut s = "a";', '(s + s)', 's = "zz";'),
 'text with parts': ('Str', '"aa"', '"bb"', 'let mut s = "a";', 'f"{s}a"', 's = "zz";'),
 'a text that grows': ('Str', '"aa"', '"bb"', 'let mut s = "a"; s += "a";', 's', 's += "zz";'),
 'value of an option': ('Str', '"aa"', '"bb"', 'let mut o = Some("a" + "a");', 'o.or("q")', 'o = None;'),
 'a tuple': ('(Str, Int)', '("aa", 1)', '("bb", 2)', 'let mut k = ("a" + "a", 1);', 'k', 'k = ("zz", 3);'),
 'a tuple built in place': ('(Str, Int)', '("aa", 1)', '("bb", 2)', 'let mut s = "a" + "a";', '(s, 1)', 's = "zz";'),
 'an enum case with values': ('C', 'C::A("aa", 1)', 'C::A("bb", 2)', 'let mut k = C::A("a" + "a", 1);', 'k', 'k = C::B;'),
 'a list': ('[Int]', '[1, 1]', '[2]', 'let mut k = [1] + [1];', 'k', 'k.push(3); k = [];'),
 'a number': ('Int', '7', '8', 'let mut k = 3 + 4;', 'k', 'k = 9;'),
}
BODIES = {
 'nothing': '', 'last use': 'let j = KEY;', 'moved twice': 'let j = KEY; let l = j; let q = [l];', 'in a list and a record': 'let q = [KEY]; let z = {a: KEY};',
 'given to a call': 'eat(KEY);', 'in a closure': 'let g = |n: Int| [KEY]; g(1);', 'moved in a loop': 'for i in 0..2 { let j = KEY; }', 'in a branch': 'let j = if v.len() > 100 { KEY } else { KEY };',
 'shadowed': 'let j = KEY; let k = 5; let s = 5; let q = k;', 'another value': 'let j = KEY; OTHER', 'another value first': 'OTHER let j = 1;', 'into a list from outside': 'seen.push(KEY);',
 'compared and shown': 'let same = KEY == KEY; let j = f"{KEY}";', 'mapped': 'let q = [1, 2].map(|i| KEY);', 'lent itself': 'let mut j = KEY; match &mut j { w => { w = KEY; } }',
}
# container: type of the map, its value, the way to the list, how the body stands
SHAPES = {
 'match': ('{T: [Int]}', '[1]', '', 'match &mut m[KEY] { v => { BODY v.push(9); END } }'),
 'if let': ('{T: Option<[Int]>}', 'Some([1])', 'opt', 'if let Some(v) = &mut m[KEY] { BODY v.push(9); END }'),
 'for over a list in it': ('{T: [[Int]]}', '[[1]]', '[0]', 'for v in &mut m[KEY] { BODY v.push(9); END }'),
 'a list in a record in the map': ('{T: P}', 'P { xs: [[1]], n: 1 }', '.xs[0]', 'for v in &mut m[KEY].xs { BODY v.push(9); END }'),
 'a record with a pattern': ('{T: P}', 'P { xs: [[1]], n: 1 }', '.xs', 'match &mut m[KEY] { P { xs: v, n } => { n += 0; BODY v.push([9]); END } }', '[9]'),
 'two keys': ('{T: {T: [Int]}}', '{A: [1], B: [1]}', '[A]', 'match &mut m[KEY][KEY] { v => { BODY v.push(9); END } }'),
 'lent in what is lent': ('{T: {T: [Int]}}', '{A: [1], B: [1]}', '[A]', 'match &mut m[KEY] { u => { match &mut u[KEY] { v => { BODY v.push(9); END } } let last = 1; } }'),
 'two maps': ('{T: [Int]}', '[1]', '', 'match &mut m[KEY] { v => { match &mut w[KEY] { u => { BODY u.push(7); v.push(9); END } } } }'),
 'two arms': ('{T: Option<[Int]>}', 'Some([1])', 'opt', 'match &mut m[KEY] { Some(v) if v.len() > 5 => { let j = KEY; v = [j.to_json().len()]; } Some(v) => { BODY v.push(9); END } None => { let j = KEY; } }'),
 'a call': ('{T: [Int]}', '[1]', '', '{ let v = [1]; BODY } put(&mut m[K2], K2);'),
 'a call that fails': ('{T: [Int]}', '[1]', 'same', 'match &mut m[KEY] { v => { BODY putbad(&mut v, 1); } }'),
 'own operator': ('{T: V}', 'V { xs: [1] }', '.xs', '{ let v = [1]; BODY } m[K2] += V { xs: [9] };'),
 'own operator on a lent name': ('{T: V}', 'V { xs: [1] }', '.xs', 'match &mut m[KEY] { z => { let v = [1]; BODY z += V { xs: [9] }; END } }'),
}
LOOPS = {
 'the pairs': 'for (k, v) in &mut m { BODY v.push(9); END }', 'with positions': 'for (i, (k, v)) in m.iter_mut().enumerate() { BODY v.push(9); END }',
 'over the keys': 'for k in m.keys() { match &mut m[k] { v => { BODY v.push(9); END } } }', 'over keys and pairs': 'for k in m.keys() { match &mut m[k] { v => { let j = k; for (k, u) in &mut w { BODY u.push(7); } let q = k; v.push(9); END } } }',
}
HEAD = 'struct P { xs: [[Int]], n: Int } struct V { xs: [Int] } impl V { fn add(self, o: V) -> V { V { xs: self.xs + o.xs } } } enum C { A(Str, Int), B }\nfn eat(x: TYPE) -> Int { let y = x; 1 } fn put(v: &mut [Int], x: TYPE) { let y = [x]; v.push(9); } fn putbad(v: &mut [Int], n: Int) { v.push(n); fail("e"); }\n'
WRAPS = ('plain', 'try', 'try and an error', 'in a function', 'in a lambda')
count = collections.Counter(); refused = collections.Counter(); shown = 0
def one(name, key, shape, body, wrap, loop=False):
    global shown
    T, a, b, before, K, other = key; val, way, text = shape[1], shape[2], shape[3]
    if wrap == 'try and an error' and 'END' not in text and way != 'same' or way == 'same' and wrap != 'try and an error': return
    put = lambda s: s.replace('T:', T + ':').replace('A:', a + ':').replace('B:', b + ':').replace('[A]', f'[{a}]')
    mt, val = shape[0].replace('T:', T + ':'), val.replace('A:', a + ':').replace('B:', b + ':')
    head = HEAD.replace('TYPE', T); start = f'let mut m: {mt} = {{:}}; let mut w: {{{T}: [Int]}} = {{:}}; let mut seen: [{T}] = [];' + ''.join(f'w[{q}] = [1]; ' + (f'm[{q}] = {{:}}; m[{q}][{a}] = [1]; m[{q}][{b}] = [1];' if val[0] == '{' else f'm[{q}] = {val};') for q in (a, b)) + '\n'
    end = 'fail("e");' if wrap == 'try and an error' else ''
    inner = text.replace('BODY', body.replace('OTHER', '' if loop or 'K2' in text else other)).replace('END', end).replace('K2', 'KEY').replace('KEY', 'k' if loop else K)
    if loop: before = ''
    if 'try' in wrap: main = f'{before} let res = try {{ {inner} }};'
    elif wrap == 'in a function': head += f'fn work(m0: {mt}, w0: {{{T}: [Int]}}) -> ({mt}, {{{T}: [Int]}}) {{ let mut m = m0; let mut w = w0; let mut seen: [{T}] = []; {before} {inner} (m, w) }}\n'; main = 'let both = work(m, w); m = both.0; w = both.1;'
    elif wrap == 'in a lambda': main = f'{before if "struct" in before or "fn " in before else ""} let both = [m].par_map(|m0| {{ let mut m = m0; let mut w: {{{T}: [Int]}} = {{:}}; w[{a}] = [1]; w[{b}] = [1]; let mut seen: [{T}] = []; {"" if "struct" in before or "fn " in before else before} {inner} (m, w) }}); m = both[0].0; w = both[0].1;'
    else: main = f'{before} {inner}'
    if wrap == 'in a lambda' and ('struct' in before or 'fn ' in before): return
    if wrap == 'in a function' and ('struct' in before or 'fn ' in before): return
    text2 = head + start + main + '\nprint(m); print(w);'
    keys = [a, b] if loop and not end else [a]; ref = head + start
    for q in keys:
        if way == 'opt': ref += f'm[{q}] = Some([1, 9]);'
        elif way != 'same': w9 = way.replace('[A]', f'[{a}]'); ref += f'm[{q}]{w9}.push({shape[4] if len(shape) > 4 else 9});'
    if 'u.push(7)' in inner:
        ks = [a, b] if 'for (k, u)' in inner else [a]; times = len(keys) if 'for (k, u)' in inner else 1
        ref += ''.join(f'w[{q}].push(7);' for q in ks for _ in range(times))
    want, got = refs.setdefault(ref, None) or run(ref + '\nprint(m); print(w);'), run(text2); refs[ref] = want
    if re.match(r'[CP]\d', want): count['THE REFERENCE IS REFUSED'] += 1; refused['reference: ' + want.split('\n')[0][:130]] += 1; return
    if re.match(r'[CP]\d', got): count['refused'] += 1; refused[got.split('\n')[0][:90] + '  [' + name.split(' | ')[1] + ']'] += 1; return
    if got == want: count['right'] += 1; return
    count['WRONG'] += 1; count['of them with no key ()'] += 'no key ()' in got
    if shown < 6: shown += 1; print(f'== WRONG {name}\n{text2}\n   gives   {got[:300]!r}\n   instead of {want[:300]!r}', flush=True)
refs = {}
every = list(itertools.product(KEYS.items(), BODIES.items(), WRAPS)); random.Random(5).shuffle(every); began = time.time(); done = 0
if how in ('list', 'renamed'):
    # The first 952 ways of the round before, only with the body in which z gets a value of its own
    every = [x for x in every[:952] if x[1][0] == 'in a list and a record']; began += 10 ** 6
    if how == 'renamed': every = [(k, (b[0], b[1].replace('let z =', 'let zz =')), w) for k, b, w in every]
for (kn, key), (bn, body), wrap in every:
    if time.time() - began > (100 if how == "short" else 780): break
    done += 1
    if how == 'short' and kn not in ('name', 'a tuple', 'item of a list') : continue
    for sn, shape in SHAPES.items(): one(f'{kn} | {bn} | {sn} | {wrap}', key, shape, body, wrap)
    if kn.startswith('name') or kn.startswith('a tuple') or kn in ('an enum case with values', 'a list', 'a number'):
        for ln, text in LOOPS.items(): one(f'{kn} | {bn} | {ln} | {wrap}', key, ('{T: [Int]}', '[1]', '', text), body, wrap, True)
print(how, "ways of key, body and wrap done", done, "of", len(every), dict(count))
for text, n in refused.most_common(14 if how != 'short' else 3): print(f'   {n:5}  {text}')
