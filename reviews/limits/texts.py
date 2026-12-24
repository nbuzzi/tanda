"""TOML and YAML with several mistakes, short texts with very many brackets, and TOML against another reader (tomllib)."""
exec(open('review/common.py').read()); import collections, random, re
try: import tomllib
except ImportError: tomllib = None
def read(tool, kind, text, **k):
    with open(f'{D}/t', 'w', encoding='utf-8', newline='') as f: f.write(text)
    return run(tool, f'needs read\nlet r = try {{ let j: Json = read("t").{kind}(); j.to_json() }}; match r {{ Ok(v) => print("ok " + v), Err(e) => print("ERR " + e) }}', **k)
key = lambda n, c='k': '.'.join([c] * n)
print('######## several mistakes: which one is told (that the depth is told first is decided)')
BAD = {'no value': 'a = ', 'key twice': 'z = 1\nz = 2', 'not closed': 'b = [1, 2', 'word': 'c = hello', 'deep brackets': 'd = ' + '[' * 81 + ']' * 81, 'long key': key(81, 'e') + ' = 1', 'long header': f'[{key(81, "h")}]', 'deep together': f'[{key(79, "g")}]\n{key(79, "f")} = {{{key(79, "f")} = {{{key(40, "f")} = 1}}}}'}
for a in BAD: r = read(own, 'toml', 'ok = 1\n' + BAD[a] + '\n'); print(f'{a:14} alone: {r[1][:160]}')
odd = 0; later = []
for a in BAD:
    for b in BAD:
        if a == b: continue
        text = 'ok = 1\n' + BAD[a] + '\nother = 2\n' + BAD[b] + '\n'; r = read(own, 'toml', text); m = re.match(r'ERR TOML (\d+):(\d+): (.*)', r[1], re.S); line = int(m[1]) if m else None; first = 2 + BAD[a].count('\n')
        ok = r[0] == 0 and m and line <= text.count('\n') + 1 and int(m[2]) <= max(map(len, text.split('\n'))) + 1; odd += not ok
        if not ok: print(f'WRONG: {a}, then {b}: {r[0]} {r[1][:130]} {r[2][:200]}')
        elif line > first + 1: later.append(f'{a} < {b}')
print('without a place or worse:', odd, '| the later one is told:', later)
Y = {'no value': 'a: [1', 'key twice': 'z: 1\nz: 2', 'tab': 'b:\n\t- 1', 'no anchor': 'c: *x', 'deep': 'd: ' + '- ' * 257 + '1', 'deep brackets': 'e: ' + '[' * 256 + ']' * 256, 'tag': 'f: !foo 1', 'deep lines': '\n'.join(' ' * i + 'k:' for i in range(258))}
for a in Y: r = read(own, 'yaml', Y[a] + '\n'); print(f'{a:14} alone: {r[0]} {r[1][:130]} {r[2][:100]}')
for a in Y:
    for b in Y:
        if a != b:
            r = read(own, 'yaml', Y[a] + '\n' + Y[b] + '\n')
            if not (r[0] == 0 and re.match(r'ERR YAML \d+:\d+: ', r[1]) or r[1].startswith('ERR ') and r[0] == 0 and 'twice' in r[1]): print('LOOK', a, 'then', b, r[0], r[1][:150], r[2][:150])
print('######## the place of the first level that is one too many, TOML')
for h, k1, k2, b in [(10, 79, 79, 79), (79, 79, 79, 18), (79, 79, 79, 19), (79, 79, 79, 40), (1, 79, 79, 79), (0, 79, 79, 79), (79, 79, 79, 20), (60, 79, 79, 60)]:
    for third in (0, 30):
        value = '[' * b + '1' + ']' * b
        if third: value = '{' + f'{key(third, "x")} = ' + value + '}'
        head = f'[{key(h, "h")}]\n' if h else ''; text = f'{head}{key(k1, "a")} = {{{key(k2, "b")} = {value}}}\n'; around = 1 + h + (k1 - 1) + 1 + (k2 - 1) + third
        depth = around + b; r = read(own, 'toml', text); m = re.match(r'ERR TOML (\d+):(\d+): (.*)', r[1]); there = text.split('\n')[int(m[1]) - 1][int(m[2]) - 1:][:12] if m else ''
        want = 257 - around; expect = text.split('\n')[1 if h else 0].index('[') + want if b >= want > 0 else None
        print(f'{h:3} {k1} {k2} {third:2} {b:2}: {depth} levels, {"right" if (depth <= 256) == r[1].startswith("ok") else "LOOK"} {r[1][:75]!r} there: {there!r}' + (f' the bracket is at column {expect}' if expect else ''))
print('######## very many brackets')
for kind, piece, n in [(k, p, n) for k, ps in {'json': ['[', '{"a":', '[[],', '"\\\\'], 'yaml': ['[', '{a: ', '- ', '? ', '&a [', '- &a ', '{? '], 'toml': ['a.', 'a = [', '[', '[[', 'a = {', 'a={b.c={', '[a]\n', 'a.b.c = {', '[a.', '{', "a = '''"]}.items() for p in ps for n in (1000, 200000, 2000000)]:
    prefix = 'a = ' if kind == 'toml' and piece in ('[', '{') else ''; a = read(own, kind, prefix + piece * n, wait=25); flag = 'right' if a[0] == 0 and a[1].startswith('ERR ') and len(a[1]) < 400 else 'LOOK'
    b = read(main, kind, prefix + piece * n, wait=25) if flag == 'LOOK' or a[3] > 3 or a[4] > 900 else None
    if n > 200000 or flag == 'LOOK': print(f'{flag} {kind} {piece!r} x {n}: exit {a[0]} {a[3]:.2f} s {a[4]} MB {a[1][:110]!r} {a[2][:100]!r}' + (f' | main: exit {b[0]} {b[3]:.2f} s {b[4]} MB {(b[1] + b[2])[:90]!r}' if b else ''), flush=True)
print('######## random TOML: own against tomllib and against main'); r = random.Random(5); c = collections.Counter(); t0 = time.time(); shown = 0
def val(d):
    x = r.random()
    if d <= 0 or x < .3: return r.choice(['1', '2.5', '"s"', "'[{.='", 'true', '"""\n]\n"""'])
    if x < .65: n = r.choice([1, 2, 78, 79, 80, 3]); return '[' * n + val(d - 1) + ']' * n
    return '{' + ', '.join(f'{key(r.choice([1, 2, 60, 78, 79, 80, 81]), "pqr"[i])} = {val(d - 1)}' for i in range(r.randint(1, 2))) + '}'
def levels(v):
    best = 0; left = [(v, 0)]
    while left:
        x, d = left.pop()
        if isinstance(x, (list, dict)): d += 1; best = max(best, d); left.extend((y, d) for y in (x.values() if isinstance(x, dict) else x))
    return best
while tomllib and time.time() - t0 < float(sys.argv[3]):
    text = ''
    for i in range(r.randint(1, 5)):
        x = r.random(); text += (f'[{key(r.choice([1, 40, 78, 79, 80, 81]), "h")}.s{i}]' if x < .2 else f'[[l{r.randint(0, 1)}]]' if x < .3 else f'{key(r.choice([1, 2, 50, 78, 79, 80, 81]), "abcd"[r.randrange(4)])}.t{i} = {val(4)}' if x < .9 else r.choice(['a = ', '] ', 'b = [', '= 1', 'x = {a = 1', 'é = 1', '"\\q" = 1'])) + r.choice(['\n', '\n', '\r\n'])
    a, b = read(own, 'toml', text), read(main, 'toml', text); same = a[1] == b[1]
    try: v = tomllib.loads(text); d = levels(v)
    except Exception as e: v = d = None
    ok = a[1].startswith('ok ')
    if a[0] != 0 or not ok and not a[1].startswith('ERR TOML '): verdict = 'LOOK crash or no error'
    elif ok: verdict = 'both read it, the same' if v is not None and json.loads(a[1][3:]) == v else 'LOOK read otherwise than tomllib'
    else:
        m = re.match(r'ERR TOML (\d+):(\d+): (.*)', a[1], re.S); lines = text.split('\n'); inside = m and int(m[1]) <= len(lines) and int(m[2]) <= len(lines[int(m[1]) - 1]) + 1
        verdict = 'refused, ' + ('too deep' if 'nested' in a[1] else 'a mistake') + (', tomllib too' if v is None else f', tomllib reads it, {"over" if d > 256 else "under"} 256 levels') + ('' if inside else ' LOOK place is not in the text')
        if v is not None and d <= 256 and '80 levels' not in a[1]: verdict = 'LOOK ' + verdict
    c[verdict] += 1; c['main: ' + ('the same' if same else 'R009, ends the program' if b[0] == 1 and 'R009' in b[2] else 'another')] += 1
    if verdict.startswith('LOOK') and shown < 5: shown += 1; print(verdict, repr(text[:500]), a[:3])
[print(f'{n:6} {k}') for k, n in sorted(c.items())]
