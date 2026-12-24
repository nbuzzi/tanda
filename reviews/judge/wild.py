"""Programs in which many kinds of jobs wait, types are tried and taken back, defaults come late and open types become one. Half of them are wrong."""
import random
def program(r):
    n = [0]
    def new(p): n[0] += 1; return f'{p}{n[0]}'
    def ex(vs, d=0):
        x = r.random(); v = lambda: r.choice(vs) if vs and r.random() < .85 else r.choice(['1', '2.5', '"x"', 'None', '[]', '{:}', 'true', '0..3', 'Ok(1)', 'Err("e")', '{x: 1}', '[1]', '{"a": 1}', '"a\\n1".csv()', '"1".json()', '"[1]".jsonl()'])
        if d > 2 or x < .25: return v()
        e = lambda: ex(vs, d + 1)
        if x < .5: return f'({e()} {r.choice(["+", "+", "-", "*", "/", "%", "==", "<", "!="])} {e()})'
        if x < .55: return f'(-{e()})'
        if x < .62: return f'[{e()}, {e()}]'
        if x < .67: return f'(if {e()} == {e()} {{ {e()} }} else {{ {e()} }})'
        if x < .78: return r.choice([f'{v()}.len()', f'{v()}.abs()', f'{v()}.sum()', f'{v()}.trim()', f'{v()}.first()', f'{v()}.or({e()})', f'{v()}.is_ok()', f'{v()}.get({e()})', f'{v()}.contains({e()})', f'{v()}.keys()', f'{v()}.rev()', f'{v()}.to_json()', f'{v()}.max({e()})', f'{v()}.split(",")'])
        if x < .83: return f'{v()}[{e()}]'
        if x < .86: return f'{v()}.{r.choice(["x", "y", "0", "1"])}'
        if x < .89: return r.choice([f'Some({e()})', f'Ok({e()})', f'Err({e()})', f'({e()}, {e()})', f'{{x: {e()}, y: {e()}}}'])
        if x < .91: return f'{v()}?'
        if x < .94: return f'f"{{{v()}}}"'
        p = new('p'); 
        if x < .97: return f'{v()}.map(|{p}| {ex(vs + [p], d + 1)})'
        return f'(|{p}| {ex(vs + [p], d + 1)})({e()})'
    def block(vs, d, most):
        vs = list(vs); out = []
        for _ in range(r.randint(1, most)):
            x = r.random(); v = new('v'); e = lambda: ex(vs)
            if x < .3: out.append(f'let mut {v} = {e()};'); vs.append(v)
            elif x < .42: out.append(f'let {v}: {r.choice(["Int", "Float", "Str", "Json", "[Int]", "[Float]", "Option<Int>", "Result<Int, Str>", "{Str: Int}", "Bool", "(Int, Str)"])} = {e()};'); vs.append(v)
            elif x < .5 and d < 3: p = new('p'); out.append(f'let {v} = |{p}| {{ {block(vs + [p], d + 1, 3)} {ex(vs + [p])} }};' + (f' let {v}r = {v}({e()});' if r.random() < .6 else '')); vs.append(v)
            elif x < .58 and d < 3: p = new('p'); out.append(f'for {p} in {e()} {{ {block(vs + [p], d + 1, 3)} }}')
            elif x < .66: out.append(f'match {e()} {{ {r.choice(["0", "1 | 2", "0..3", chr(34) + "x" + chr(34), "1.5", "None", "true"])} => {{ {block(vs, d + 1, 2) if d < 3 else ""} }} _ => {{ }} }}')
            elif x < .72: p = new('p'); out.append(f'if let {r.choice(["Some", "Ok", "Err"])}({p}) = {e()} {{ {block(vs + [p], d + 1, 2) if d < 3 else ""} }}')
            elif x < .84 and vs: a = r.choice(vs); out.append(r.choice([f'{a} = {e()};', f'{a} += {e()};', f'{a}.push({e()});', f'{a}[{e()}] = {e()};']))
            elif x < .9 and len(vs) > 1: a, b = r.sample(vs, 2); out.append(f'let {v} = [{a}, {b}];'); vs.append(v)
            else: out.append(f'print({e()});')
        return ' '.join(out)
    start = [new('s') for _ in range(r.randint(1, 3))]
    head = ' '.join(f'let mut {s} = {r.choice(["[]", "None", "{:}", "[]", "Ok(1)", "Err(1)"])};' for s in start)
    return f'{head} {block(start, 0, 6)} {ex(start) if r.random() < .5 else ""}'
if __name__ == '__main__':
    import sys; out, seed, count = sys.argv[1], int(sys.argv[2]), int(sys.argv[3]); r = random.Random(seed); known = open(out).read()
    fixed = int(open(out + '.n').read()); texts = known.split('\0'); tail = texts[fixed:]; mixed = texts[:fixed]
    for i in range(count):
        mixed.append(program(r))
        if i < len(tail): mixed.append(tail[i])
    open(out, 'w').write('\0'.join(mixed))
