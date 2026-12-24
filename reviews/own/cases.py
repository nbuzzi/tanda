import json, os, re, subprocess, sys, resource
own, base = sys.argv[1:3]
def limit(): resource.setrlimit(resource.RLIMIT_AS, (3 << 30, 3 << 30))
def run(t, *a):
    try: r = subprocess.run([t, *a], capture_output=True, text=True, timeout=60, preexec_fn=limit); return (r.stdout + r.stderr).strip()
    except subprocess.TimeoutExpired: return 'TIMEOUT'
def read(name):
    for part in re.split(r'^=== ', open('review/' + name).read(), flags=re.M)[1:]:
        head, text = part.split('\n', 1); text = '\n'.join(l for l in text.split('\n') if not l.startswith('## '))
        name, want = head.rsplit(' | ', 1); yield name, want.strip(), text
P = '/tmp/own-case.tanda'
print('######## cases')
for name, want, text in read('cases.txt'):
    open(P, 'w').write(text); got = run(own, P)
    fine = want == '?' or got == want or re.match(r'[CR]0', want) and got.startswith(want)
    flat = lambda s: ' / '.join(s.split('\n'))[:330]
    print(('ok   ' if fine and want != '?' else 'LOOK ' if want == '?' else 'WRONG') + f" {name}: {flat(got)}" + ('' if fine else f"   instead of {want}"))
    if name in ('mut parameter that does not change',) or 'before' in name or 'slice with' in name or 'name' in name: print('      main:', flat(run(base, P)))
print('######## fixes')
for name, want, text in read('fixes.txt'):
    open(P, 'w').write(text); first = run(own, 'check', P).split('\n'); said = [l for l in first if re.match(r'[CP]\d', l)]
    fixed = run(own, 'check', '--fix', P); now = open(P).read(); value = run(own, P)
    state = 'ok   ' if value == want else ('no fix' if now == text else 'WRONG')
    print(f"{state} {name}: {' || '.join(said)[:420]}")
    if now != text: print('      after the fixes:', now.strip().replace('\n', ' / ')[:300], '=>', value.replace('\n', ' / ')[:200], '' if value == want else f'  (meant {want})')
