"""30,000 programs of late.py, 10,000 where a list gets its item late from what has a default, 10,000 of wild.py"""
import os, random, sys
sys.path.insert(0, 'review'); os.makedirs('target', exist_ok=True)
import late, wild
r = random.Random(11)
USE = ['let b{i} = x.a;', 'let b{i} = x + x;', 'let b{i} = x + 1;', 'let b{i} = 1 + x;', 'let b{i} = -x;', 'let b{i} = x[0];', 'let b{i} = x["a"];', 'let b{i} = x == x;', 'let b{i} = x.len();', 'let b{i} = x.a.b;', 'for y in x {{ print(y); }}', 'let b{i} = x + s;']
GIVE = ['s.json()', 's.yaml()', '"1".json()', 's.json().a', 's.jsonl()[0]', '1', 's', 't', 't + 1', '{a: 1}', 's.trim()']
def second():
    out = []; n = r.randint(1, 3)
    for i in range(n): out.append((f'let mut r{i} = [];', f'for x in r{i} {{ {" ".join(r.choice(USE).format(i=f"{i}_{k}") for k in range(r.randint(1, 2)))} }}', f'r{r.randrange(i + 1)}.push({r.choice(GIVE)});', f'r{i} = r{r.randrange(i + 1)};' if r.random() < .3 else ''))
    order = [x[0] for x in out] + r.sample([y for x in out for y in x[1:]], 3 * n)
    return f'let f = |s, t| {{ {" ".join(order)} r{r.randrange(n)} }}; f' + r.choice(['', '("x", 1)', '("x", 2.5)'])
known = 'let f = |s| { let mut r = []; for x in r { let b = x.a; } r.push(s.json()); r };\nf'
w = random.Random(79); texts = late.texts + [known] + [second() for _ in range(10000)] + [wild.program(w) for _ in range(10000)]
open('target/judge', 'w', newline='', encoding='utf-8').write('\0'.join(texts)); print(len(texts), 'programs: 30,001 late, 10,001 list, 10,000 wild')
