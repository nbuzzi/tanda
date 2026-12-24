"""Late defaults: a job looks for a default and finds none, then another job, whose own type came from a default, joins its open type with one that has a default."""
import random, sys
r = random.Random(3); seen = {}
READ = ['"1".json()', '"a: 1".yaml()', '"a\\n1".csv()[0]', '"[1]".jsonl()[0]']
FIRST = ['let {p} = {a} + {a};', 'let {p} = {a}.len();', 'let {p} = {a}[0];', 'let {p} = {a}.x;', 'let {p} = -{a};', 'let {p} = {a}?;', 'for {p} in {a} {{ print({p}); }}', 'let {p} = {a} + 1;', 'let {p} = {a}.keys();', 'let {p} = {a}.map(|q| q);', 'let {p} = {a} == {a};', 'let {p} = {a} < {a};', 'let {p} = {a}.get("a");', 'let {p} = {a}.trim();']
JOIN = ['let {j} = {row}.values().fold({a}, |s, v| {c});', 'let {j} = {row}.values().fold({c}, |s, v| {a});', 'let {j} = {row}.keys().map(|v| {a}).fold({c}, |s, v| v);', 'let {j} = {row}.keys().fold({a}, |s, v| if true {{ s }} else {{ {c} }});', 'let {j} = {row}.values().fold([{a}], |s, v| [{c}]);', 'let {j} = {row}.keys().fold(({a}, 1), |s, v| ({c}, 2));', 'let {j} = {row}.get("a").map(|v| {a}).or({c});']
def program():
    n = r.randint(1, 3); names = [f'a{i}' for i in range(n)]; out = []
    for i, a in enumerate(names):
        body = [f'let row{i} = "a\\n1".csv()[0];', f'let c{i} = {r.choice(READ)};']; r.shuffle(body); body += [r.choice(FIRST).format(a=a, p=f'p{i}_{k}') for k in range(r.randint(1, 3))]; r.shuffle(body)
        join = r.choice(JOIN).format(j=f'j{i}', row=f'row{i}', a=a, c=r.choice([f'c{i}', f'c{i}', a, names[0]])); k = max(i_ for i_, s in enumerate(body) if s.startswith(('let row', 'let c')))
        body.insert(r.randint(k + 1, len(body)), join)
        if r.random() < .3: body.append(f'let l{i} = [{r.choice(names)}, {a}];')
        out.append(' '.join(body))
    inner = ' '.join(out)
    if r.random() < .3: inner = f'let g = |z| {{ {inner} z }}; let h = g({names[0]});'
    use = r.choice(['', '', f' f({", ".join(r.choice(["1", chr(34) + "x" + chr(34), "[1]", "2.5"]) for _ in names)});'])
    return f'let f = |{", ".join(names)}| {{ {inner} {r.choice(names + ["1"])} }};{use}'
texts = ['let f = |a| { let p = a + a; let row = "a\\n1".csv()[0]; let c = "1".json(); let j = row.values().fold(a, |s, v| c); p };'] + [program() for _ in range(30000)]
open('target/late', 'w').write('\0'.join(texts)); open('target/late.n', 'w').write('0')
