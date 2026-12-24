"""Programs whose types stay open for long: what each name is stays hidden, and most of them are right when the types are written."""
import random, sys, re, glob
VAL = {'Int': ['7', '2', '-3', '5'], 'Float': ['1.5', '2.0', '-0.5'], 'Str': ['"ab"', '"x"'], 'LI': ['[1, 2]', '[3]'], 'Json': ['{k: 3}.k', '[1, 2.5]'], 'Bytes': ['"ab".bytes()']}
TY = {'LI': '[Int]', 'LF': '[Float]'}; ty = lambda t: TY.get(t, t)
CONTROL = ['for i in [] { match i % 3 { 0 => { }, _ => { } } let v = if true { i } else { 3.5 }; }',
 'for i in [] { let n: Int = i % 3; let v = [i, 3.5]; }', 'for i in [] { match -i { 1 => { }, _ => { } } let v: Json = i; let w: Float = i; }']
def program(r):
    n = r.randint(1, 3); vs = [(a, r.choice(['Int'] * 6 + ['Float'] * 2 + ['Str'] * 3 + ['LI', 'Json', 'Bytes'])) for a in 'abc'[:n]]; params = list(vs); body = []; k = 0
    def var(t):
        xs = [v for v, u in vs if u == t]; return r.choice(xs) if xs and r.random() < .85 else None
    def ex(t, d=0):
        if d < 3 and r.random() < .55:
            x = r.random()
            if t in ('Int', 'Float') and x < .8:
                a, b = (t, t) if t == 'Int' else r.choice([('Int', 'Float'), ('Float', 'Int'), ('Float', 'Float')]); op = r.choice('++--*/%')
                return f"({ex(a, d+1)} {op} {ex(b, d+1)})"
            if t in ('Int', 'Float') and x < .87: return f"(-{ex(t, d+1)})"
            if t in ('Str', 'LI', 'Bytes') and x < .8: return f"({ex(t, d+1)} + {ex(t, d+1)})"
            if x < .92: return f"(if true {{ {ex(t, d+1)} }} else {{ {ex(t, d+1)} }})"
            if t != 'Json': return f"[{ex(t, d+1)}, {ex(t, d+1)}][0]"
        v = var(t)
        if v: return v
        if t == 'Float' and r.random() < .5 and d == 0: return ex('Int', 1)
        return r.choice(VAL[t]) if t != 'LI' or r.random() < .7 else r.choice(['[]', '0..3'])
    def lit(t): return {'Int': r.choice(['0', '1 | 2', '0..3', '-1']), 'Str': '"x"', 'Float': r.choice(['1.5', '0.5'])}[t]
    for _ in range(r.randint(2, 6)):
        x = r.random(); k += 1; v = f"v{k}"; t = r.choice(['Int', 'Int', 'Float', 'Str', 'LI']); have = t; s = None
        if x < .22: s = f"let {v} = {ex(t)};"
        elif x < .37: s = f"let {v}: {ty(t)} = {ex(t)};"
        elif x < .47: s = f"let {v}: Float = {ex('Int')};"; have = 'Float'
        elif x < .55: s = f"let {v}: Json = {ex(t)};"; have = 'Json'
        elif x < .65: u = r.choice(['Int', 'Int', 'Str', 'Float']); w = r.choice(['Int', 'Float']); s = f"let {v} = match {ex(u)} {{ {lit(u)} => {ex(t)}, _ => {ex(w if t == 'Float' else t)} }};"
        elif x < .73: a, b = r.sample(['Int', 'Float'], 2); s = f"let {v} = if true {{ {ex(a)} }} else {{ {ex(b)} }};"; have = 'Float'
        elif x < .8: a, b = r.sample(['Int', 'Float'], 2); s = f"let {v} = [{ex(a)}, {ex(b)}][{r.randint(0, 1)}];"; have = 'Float'
        elif x < .86: u = r.choice(['Int', 'Str']); s = f"let {v} = {ex(u)} {r.choice(['==', '<', '!='])} {ex(u)};"; have = 'Bool'
        elif x < .92: s = f"let {v} = |q| q + {ex(t)}; let w{k} = {v}({ex(t)});"; have = 'Fn'
        elif x < .96: s = f"let {v} = match ({ex('Int')}, {ex('Str')}) {{ (0, _) => {ex(t)}, (_, \"x\") => {ex(t)}, _ => {ex(t)} }};"
        else: a, u = r.choice(params); s = f"let {v} = {a};"; have = u
        body.append(s); vs.append((v, have))
    if r.random() < .12 and body: # Something wrong
        i = r.randrange(len(body)); body[i] = re.sub(r'\b[abc]\b', lambda m: r.choice(['"s"', '1.5', '2', 'a']), body[i], count=1)
    res = '(' + ', '.join([v for v, t in vs if t != 'Fn'] + ['0']) + ')'; inner = ' '.join(body)
    if r.random() < .75:
        args = ', '.join(r.choice(VAL[t]) for _, t in params)
        mk = lambda ps: f"let f = |{ps}| {{ {inner} {res} }};\nf({args})"
        return mk(', '.join(a for a, _ in params)), mk(', '.join(f"{a}: {ty(t)}" for a, t in params))
    late = ''; kind = r.randint(0, 2); a0, t0 = params[0]
    def head(known): 
        out = ''
        for a, t in params:
            if kind == 0: out += (f"let l{a}: [{ty(t)}] = []; " if known else f"let mut l{a} = []; ") + f"for {a} in l{a} {{ "
            elif kind == 1: out += (f"let l{a}: Option<{ty(t)}> = None; " if known else f"let mut l{a} = None; ") + f"if let Some({a}) = l{a} {{ "
            else: out += (f"let l{a}: {{Str: {ty(t)}}} = {{:}}; " if known else f"let mut l{a} = {{:}}; ") + f"for (k{a}, {a}) in l{a} {{ "
        return out
    return tuple(f"{head(known)}{inner} let z = {res}; {'}' * n} 1" for known in (False, True))
if __name__ == '__main__':
    out, seed, n, root = sys.argv[1], int(sys.argv[2]), int(sys.argv[3]), sys.argv[4]; texts = list(CONTROL)
    for p in glob.glob(root + '/**/*.tanda', recursive=True): texts.append(open(p).read())
    for p in glob.glob(root + '/crates/cli/tests/binary/cases/*.txt'):
        for part in re.split(r'^=== ', open(p).read(), flags=re.M)[1:]: texts.append(re.split(r'^--- ', part.split('\n', 1)[1], flags=re.M)[0])
    for p in glob.glob(root + '/**/*.md', recursive=True) + glob.glob(root + '/site/src/**/*.mdx', recursive=True): texts += re.findall(r'```(?:tanda|rust)[^\n]*\n(.*?)```', open(p).read(), flags=re.S)
    for p in glob.glob(root + '/crates/*/tests/*.rs'):
        texts += [m.replace('\\"', '"').replace('\\n', '\n').replace('{{', '{').replace('}}', '}') for m in re.findall(r'"((?:[^"\\]|\\.)*)"', open(p).read(), flags=re.S) if len(m) > 12]
    # Texts with the types of the parameters of lambdas and of lets taken away
    more = [re.sub(r'(let (?:mut )?\w+): [^=;\n{}]+ =', r'\1 =', t) for t in texts] + [re.sub(r'\[[\d., ]+\]', '[]', t) for t in texts]
    texts += [t for t in more if t not in texts]; fixed = len(texts); r = random.Random(seed)
    for _ in range(n): texts += program(r)
    open(out, 'w').write('\0'.join(t.replace('\0', '') for t in texts)); open(out + '.n', 'w').write(str(fixed))
