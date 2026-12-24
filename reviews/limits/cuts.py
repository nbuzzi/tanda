"""Lists that a builtin cuts out of one text: 10 million are given, one more is an error that try catches (R004), and nothing of it is left. What a program makes by itself stays R009. main ends with R009 in all of them (the control)."""
exec(open('review/common.py').read()); N = 10_000_000; wrong = ended = 0
# the text for @ values, and the call
CUTS = {'lines': ('"\\n".repeat(@)', 't.lines()'), 'lines with \\r\\n': ('"a\\r\\n".repeat(@)', 't.lines()'), 'words': ('"a ".repeat(@)', 't.words()'), 'chars': ('"é".repeat(@)', 't.chars()'), 'split': ('",".repeat(@ - 1)', 't.split(",")'), 'find_all': ('"ab".repeat(@)', 't.find_all("a")'), 'find_all, empty fits': ('"b".repeat(@ - 1)', 't.find_all("a*")'),
        'jsonl': ('"1\\n".repeat(@)', 't.jsonl::<Int>()'), 'csv': ('"a\\n" + "1\\n".repeat(@)', 't.csv()'), 'json': ('"[" + "1,".repeat(@ - 1) + "1]"', 't.json::<[Int]>()'), 'json as Json': ('"[" + "1,".repeat(@ - 1) + "1]"', 't.json::<Json>().list()'), 'yaml': ('"[" + "1,".repeat(@ - 2) + "1]"', 't.yaml::<[Int]>()'), 'toml': ('"a = [" + "1,".repeat(@ - 1) + "1]"', 't.toml::<{Str: [Int]}>()["a"]'), 'bytes.list': ('"a".repeat(@).bytes()', 't.list()')}
only = sys.argv[3].split(',') if len(sys.argv) > 3 else None
for name, (text, call) in CUTS.items():
    if only and name not in only: continue
    old = '[]' if name == 'csv' else '[7]' if 'Int' in call or 'bytes' in name else '[old]' if 'Json' in call else '["old"]'
    for n in (N - 1, N, N + 1):
        gives = n - 1 if name == 'yaml' else n; over = n > N
        source = f'let old: Json = 7; let t = {text.replace("@", str(n))};\nlet mut xs = {old}; let mut n = 5;\nlet r = try {{ xs = {call}; n = xs.len(); }}; print(r.is_ok()); print(xs.len()); print(n); match r {{ Ok(v) => {{ }} Err(e) => print(e) }}'
        a = run(own, source, '--seconds', '80'); out = a[1].split('\n')
        good = a[0] == 0 and (out[:3] == ['false', '0' if name == 'csv' else '1', '5'] if over else out[:3] == ['true', str(gives), str(gives)])
        wrong += not good; print(f'{"right" if good else "WRONG"} {name} {n}: {a[3]:.1f} s {a[4]} MB' + ('' if good and not over else f' exit {a[0]} {out[-1][:110]!r} {a[2][:150]!r}'), flush=True)
        if over: b = run(main, source, '--seconds', '80'); ended += b[0] == 1 and 'R009' in b[1] + b[2]
        if over and good:
            ten = run(own, f'let t = {text.replace("@", str(n))}; let old: Json = 7; let mut xs = {old}; let mut e = 0; for i in 0..10 {{ match try {{ xs = {call}; }} {{ Ok(v) => {{ }} Err(w) => {{ e += 1; }} }} }} (e, xs.len())', '--seconds', '80'); print(f'      10 times: {ten[3]:.1f} s {ten[4]} MB {ten[1][:60]} {ten[2][:120]}', flush=True)
print(f'wrong {wrong}. CONTROL: main ends with R009 in {ended}')
if not only:
    print('######## what a program makes by itself: R009, not caught')
    for name, body in {'push': 'let mut xs = (0..@).map(|x| 1); xs.push(1);', 'insert': 'let mut xs = (0..@).map(|x| 1); xs.insert(0, 1);', 'extend': 'let mut xs = (0..@).map(|x| 1); xs.extend([1]);', '+': 'let xs = (0..@).map(|x| 1); let ys = xs + [1];', '+=': 'let mut xs = (0..@).map(|x| 1); xs += [1];', 'a range': 'let xs = (0..@ + 1).map(|x| x);', 'flatten': 'let a = (0..@).map(|x| 1); let xs = [a, [1]].flatten();', 'flat_map': 'let xs = (0..@ / 2 + 1).flat_map(|x| [x, x]);', 'an index of a map': 'let mut m = {0: 0}; for i in 0..@ + 1 { m[i] = i; }',
        'lines that fit, then more': 'let t = "\\n".repeat(@); let mut xs = t.lines(); xs.extend("a\\nb".lines());', 'lines + lines': 'let t = "\\n".repeat(@); let xs = t.lines() + "a".lines();', 'a text that is too large': 'let t = "a".repeat(268435457);', 'replace makes it too large': 'let t = "a".repeat(100000000).replace("a", "bbb");'}.items():
        a = run(own, 'let r = try { ' + body.replace('@', str(N)) + ' }; print("CAUGHT")', '--seconds', '80'); print('right' if a[0] == 1 and 'R009' in a[1] + a[2] and 'CAUGHT' not in a[1] else 'WRONG', name, a[0], a[1][:80], a[2][:130], f'{a[3]:.1f} s {a[4]} MB', flush=True)
