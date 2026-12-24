import re, sys
exec(open('review/cases.py').read().split("print('######## cases')")[0]); flat = lambda s: ' / '.join(s.split('\n'))[:330]
for name, want, text in read('more.txt'):
    open(P, 'w').write(text); a = run(own, P); m = run(base, P); run(own, 'check', '--fix', P); now = open(P).read()
    print(f"{'LOOK ' if want == '?' else 'ok   ' if want in a else 'WRONG'} {name}: {flat(a)}\n      main: {flat(m)[:150]}"); 
    if now != text: print('      after the fix:', flat(now), '=>', flat(run(own, P)))
for name, want, text in read('fixes.txt'):
    open(P, 'w').write(text); first = text; steps = []
    for turn in range(4):
        run(own, 'check', '--fix', P); now = open(P).read()
        if now == first: break
        first = now
    if turn > 1: print('takes', turn, 'calls of --fix:', name)
