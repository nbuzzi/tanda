"""Random programs whose types stay open for long, in both versions, and against the same program with the types written."""
import collections, os, random, re, resource, subprocess, sys, time
new, base, seconds, seed = sys.argv[1], sys.argv[2], float(sys.argv[3]), int(sys.argv[4])
def limit(): resource.setrlimit(resource.RLIMIT_AS, (2 << 30, 2 << 30))
P = f'/tmp/settle-{os.getpid()}.tanda'
def run(t, text, *a):
    open(P, 'w').write(text)
    try: r = subprocess.run([t, P, '--json', *a], capture_output=True, text=True, timeout=30, preexec_fn=limit)
    except subprocess.TimeoutExpired: return 'TIMEOUT'
    return f"{r.returncode} {r.stdout}{r.stderr[:300]}"
VAL = {'Int': ['7', '2', '-3', '0', '5'], 'Float': ['1.5', '2.0', '-0.5'], 'Str': ['"ab"', '"x"', '"7"'], '[Int]': ['[1, 2]', '[3]'], 'Json': ['{k: 3}', '[1, 2.5]'], 'Bytes': ['"ab".bytes()'], 'Bool': ['true'], '[Float]': ['[1.5]'], 'Option<Int>': ['Some(3)', 'None']}
def program(r):
    n = r.randint(1, 4); names = 'abcd'[:n]; types = [r.choice(['Int'] * 5 + ['Float', 'Float', 'Str', 'Str', '[Int]', 'Json', 'Bytes', '[Float]', 'Option<Int>']) for _ in names]
    vs = list(names); body = []; k = 0
    def atom(): 
        x = r.random()
        if x < .72: return r.choice(vs)
        return r.choice(['0', '1', '2', '3', '7', '0.5', '2.0', '"x"', '[1]', '-1', '[]', '0..2'] if x < .97 else ['None', 'true', '{:}'])
    def ex(d=0):
        x = r.random()
        if d > 2 or x < .3: return atom()
        if x < .83: return f"({ex(d+1)} {r.choice('+++-*//%%')} {ex(d+1)})"
        if x < .88: return f"(-{ex(d+1)})"
        if x < .92: return f"[{ex(d+1)}, {ex(d+1)}]"
        if x < .96: return f"(if true {{ {ex(d+1)} }} else {{ {ex(d+1)} }})"
        return r.choice([f"{r.choice(vs)}.len()", f"{r.choice(vs)}.abs()", f"{r.choice(vs)}.to_str()", f"[{ex(d+1)}][0]", f"Some({ex(d+1)}).or({ex(d+1)})", f"[{ex(d+1)}].map(|q| q + {atom()})[0]"])
    T = lambda: r.choice(['Int', 'Int', 'Float', 'Float', 'Str', 'Json', 'Json', '[Int]', '[Float]', 'Option<Float>', '[Json]'])
    for _ in range(r.randint(2, 7)):
        x = r.random(); k += 1; v = f"v{k}"; new_ = True
        if x < .3: s = f"let {v} = {ex()};"
        elif x < .55: s = f"let {v}: {T()} = {ex()};"
        elif x < .67: i = r.randrange(n); s = f"let {v}: {types[i]} = {names[i]};"
        elif x < .82:
            pats = r.choice(['0', '1 | 2', '0..3', '"x"', '1.5', '"x" | "y"', '-1']); s = f"let {v} = match {ex()} {{ {pats} => {ex(2)}, _ => {ex(2)} }};"
        elif x < .88: s = f"if let {r.choice(['0', '1', chr(34) + 'x' + chr(34)])} = {ex()} {{ print(1); }}"; new_ = False
        elif x < .94: s = f"if {ex()} {r.choice(['==', '<', '>=', '!='])} {ex()} {{ print(2); }}"; new_ = False
        else: s = f"let {v} = match ({ex(1)}, {ex(1)}) {{ (0, _) => {ex(2)}, _ => {ex(2)} }};"
        body.append(s)
        if new_: vs.append(v)
    res = '(' + ', '.join(vs) + (',' if len(vs) == 1 else '') + ')'; inner = ' '.join(body); args = ', '.join(r.choice(VAL[t]) for t in types)
    form = r.random(); ps = ', '.join(names); typed = ', '.join(f"{a}: {t}" for a, t in zip(names, types))
    if form < .7: mk = lambda p: f"let f = |{p}| {{ {inner} print({res}); {len(names)} }};\nf({args})"; return mk(ps), mk(typed)
    head = ''.join(f"for {a} in [] {{ " for a in names); known = ''.join(f"for {a} in {{ let e: [{t}] = []; e }} {{ " for a, t in zip(names, types))
    return f"{head}{inner} print({res}); {'}' * n}", f"{known}{inner} print({res}); {'}' * n}"
count = collections.Counter(); t0 = time.time()
def tell(kind, *texts):
    count[kind] += 1
    if count[kind] <= 9: print(f"== {kind} seed {seed}\n" + '\n'.join(t[:700] for t in texts), flush=True)
fine = lambda out: not re.search(r'"code":\s*"[CP]', out)
code = lambda out: re.findall(r'"code":\s*"(\w+)"', out)
while time.time() - t0 < seconds:
    seed += 1; text, typed = program(random.Random(seed)); a, b = run(new, text), run(base, text); count['programs'] += 1
    if 'TIMEOUT' in (a, b) or 'panicked' in a: tell('timeout or panic', text, a, b)
    if fine(b): count['right on main'] += 1
    if a == b:
        if fine(a):
            for s in ('3', '11', '25'):
                if run(new, text, '--steps', s) != run(base, text, '--steps', s): tell('steps differ', text, s); break
            c = run(new, typed)
            if fine(c) and c != a: tell('both unlike the typed twin', text, a, c)
        continue
    c = run(new, typed); like = 'as typed' if c == a else 'typed as main' if c == b else 'typed is another'
    if fine(a) and fine(b): tell('BOTH RUN, OTHER RESULT, ' + like, text, 'new:  ' + a, 'main: ' + b, 'typed: ' + c)
    elif fine(b): tell('REFUSED NOW, ' + ('typed refused too' if not fine(c) else 'typed is right'), text, 'new:  ' + a, 'main: ' + b, 'typed: ' + c)
    elif fine(a): tell('accepted now, ' + like, text, 'new:  ' + a, 'main: ' + b)
    elif code(a) != code(b): tell('other codes', text, 'new:  ' + a, 'main: ' + b)
    else: tell('other message', text, 'new:  ' + a, 'main: ' + b)
print('seeds up to', seed, dict(count))
