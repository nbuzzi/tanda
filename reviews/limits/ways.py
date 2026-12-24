"""Every way that I know to make deeper data: 256 levels in all are given, 257 are an error that try catches, and nothing deeper is ever there. On main the same error ends the program (the control)."""
exec(open('review/common.py').read()); bad = ended = 0
TYPES = 'struct S { j: Json, n: Int }\nenum E { No, One(Json), Two(Int, Json) }\nstruct T { p: (Int, Json) }\n'
rows = [l.rstrip('\n').split('|', 2) for l in open('review/ways.txt') if l.strip()]
for name, more, code in rows:
    more = int(more); got = []
    for n in (256 - more, 257 - more):
        text = HELP + TYPES + f'let r = said(try {{ {code.replace("@", str(n))} }});\nlet mut most = 0; let mut lev = 0; for c in r.chars() {{ if c == "[" || c == "{{" {{ lev += 1; }} if c == "]" || c == "}}" {{ lev -= 1; }} most = max(most, lev); }}\nprint(r[..min(r.len(), 90)]); print(most); print(said(try {{ let again: Json = [deep(255)]; "after" }}));'
        got.append(run(own, text)); got.append(run(main, text))
    a, a_main, b, b_main = got; x, y = a[1].split('\n'), b[1].split('\n')
    levels = '256' if name != 'to_yaml' else x[-2] if len(x) > 1 else ''
    good = a[0] == 0 and x[0].startswith('ok ') and x[-2:] == [levels, 'ok after'] and b[0] == 0 and y[0].startswith('ERR ') and 'nested' in y[0] and y[-1] == 'ok after'
    ended += b_main[0] == 1 and 'R009' in b_main[2] + b_main[1]; bad += not good
    print(f'{"right" if good else "WRONG"} {name}: {y[0][:90]}' + ('' if good else f'\n   256: exit {a[0]} {a[1][-300:]!r} {a[2][:300]!r}\n   257: exit {b[0]} {b[1][-300:]!r} {b[2][:300]!r}') + ('' if b_main[0] == 1 and 'R009' in b_main[2] + b_main[1] else f'\n   main 257: exit {b_main[0]} {b_main[1][:120]!r} {b_main[2][:160]!r}'))
print(f'{len(rows)} ways, wrong {bad}. CONTROL: main ends with R009 in {ended}')
print('######## what is a constant'); 
for n in (255, 256, 257): c = run(own, f'const A: Json = {"[" * n}1{"]" * n};\nlet a = A; a.to_json().len()'); print(n, c[0], c[1][:120], c[2][:160])
for text in ('const A: Json = [1.0 / 0.0]; A', 'const A: Json = {"a": "x".bytes()}; A'): c, m = run(own, text), run(main, text); print(text, '| here', c[0], c[1][:100], c[2][:170], '| main', m[0], m[1][:100], m[2][:170])
print('######## what try must not catch, and what goes on')
END = ' }; print("CAUGHT");'
for name, args, body, code in [('steps', ['--steps', '5000'], 'loop { }', 'R009'), ('steps, in many trys', ['--steps', '5000'], 'loop { let q = try { let a: Json = [deep(256)]; }; }', 'R009'), ('time', ['--seconds', '1'], 'loop { }', 'R009'), ('time, all of it in caught errors', ['--seconds', '2'], 'loop { let q = try { let a: Json = ("[".repeat(1000000)).json(); }; }', 'R009'), ('time in one long text', ['--seconds', '1'], 'let t = "[" + "0,".repeat(9000000) + "0]"; loop { let a: [Int] = t.json(); }', 'R009'),
    ('calls', [], 'down(1);', 'R009'), ('a text that is too large', [], 'let t = "abc".repeat(1000000000);', 'R009'), ('a list that is too large', [], 'let t = (0..20000000).map(|x| x);', 'R009'), ('push without end', [], 'let mut xs = [1]; loop { xs.extend(xs); }', 'R009'), ('data that is endless by sharing', [], 'let mut j: Json = [1, 1]; for i in 0..60 { j = [j, j]; } let t = j.to_json();', 'R009'),
    ('lines of a text, over 10 million', [], 'let t = "a\\n".repeat(10000001).lines();', 'R009'), ('par_map in par_map', [], 'let a = [1].par_map(|a| [1].par_map(|a| [1].par_map(|a| [1].par_map(|a| [1].par_map(|a| [1].par_map(|a| [1].par_map(|a| [1].par_map(|a| [1].par_map(|a| 1)))))))));', 'R009')]:
    text = 'fn down(n: Int) -> Int { down(n + 1) }\n' + HELP + 'let r = try { ' + body + END; c = run(own, text, *args, gb=3.4); print('right' if c[0] == 1 and code in c[1] + c[2] and 'CAUGHT' not in c[1] else 'WRONG', name, c[0], c[1][:100], c[2][:150], f'{c[3]:.1f} s {c[4]} MB')
