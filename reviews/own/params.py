import os, re, shutil, sys
exec(open('review/cases.py').read().split("print('######## cases')")[0]); norm = lambda s: re.sub(r'\s|(?<=\d),(?=\d)', '', s.replace('\n', ',')).strip('[]').replace(',', '')
def look(name, want, before, d='/tmp/own-params'):
    for turn in range(5):
        old = {f: open(f'{d}/{f}').read() for f in before}; run(own, 'check', '--fix', f'{d}/a.tanda')
        if {f: open(f'{d}/{f}').read() for f in before} == old: break
    now = '\n'.join(old.values()); got = run(own, f'{d}/a.tanda'); tests = run(own, 'test', f'{d}/a.tanda') if 'test "' in now else ''; fixed = now != '\n'.join(before.values())
    state = 'ok   ' if (norm(got) == norm(want) if want != '-' else not fixed) else 'WRONG'
    print(f"{state} {name}: {'after ' + str(turn) + ' calls of --fix' if fixed else 'no fix'}: {' / '.join(now.strip().split(chr(10)))[:330]} => {got[:170]!r}" + ('' if state == 'ok   ' else f'   (meant {want})') + (f'   tests: {tests[:120]!r}' if tests else ''))
shutil.rmtree('/tmp/own-params', ignore_errors=True); os.makedirs('/tmp/own-params')
for name, want, text in read('params.txt'): open('/tmp/own-params/a.tanda', 'w').write(text); look(name, want, {'a.tanda': text})
LEFT = 'fn left(ns: [Int]) -> Int { ns.push(4); ns.len() }\n'; PUT = 'fn put(ns: [Int]) { ns.push(4); }\n'
for name, want, a, b in [('other file, called there with a value', '2', 'use "b.tanda";\nleft([1])\n', LEFT), ('other file, called there with a place', '[1,4]', 'use "b.tanda";\nlet ys = [1];\nput(ys);\nys\n', PUT),
                         ('function here, a value in the other file', '2', 'use "b.tanda";\n' + LEFT + 'two()\n', 'fn two() -> Int { left([1]) }\n'), ('a place here, a value in the other file', '-', 'use "b.tanda";\n' + LEFT + 'let ys = [1];\nleft(ys) + two()\n', 'fn two() -> Int { left([1]) }\n')]:
    open('/tmp/own-params/a.tanda', 'w').write(a); open('/tmp/own-params/b.tanda', 'w').write(b); look(name, want, {'a.tanda': a, 'b.tanda': b})
