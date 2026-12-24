"""All texts of the repository of main, in both versions."""
import glob, os, re, subprocess, sys, resource
own, base = sys.argv[1:3]
def limit(): resource.setrlimit(resource.RLIMIT_AS, (3 << 30, 3 << 30))
def run(t, *a):
    try: r = subprocess.run([t, *a], capture_output=True, text=True, timeout=30, preexec_fn=limit, stdin=subprocess.DEVNULL); return f"{r.returncode} {r.stdout}{r.stderr}".strip()
    except subprocess.TimeoutExpired: return 'TIMEOUT'
root = sys.argv[3]; texts = []
for p in glob.glob(root + '/**/*.tanda', recursive=True):
    if '/target/' not in p: texts.append((p, open(p).read()))
for p in glob.glob(root + '/crates/cli/tests/binary/cases/*.txt'):
    for part in re.split(r'^=== ', open(p).read(), flags=re.M)[1:]:
        head, text = part.split('\n', 1); texts.append((os.path.basename(p) + ': ' + head, re.split(r'^--- ', text, flags=re.M)[0]))
for p in glob.glob(root + '/**/*.md', recursive=True) + glob.glob(root + '/site/src/**/*.mdx', recursive=True):
    if '/node_modules/' in p or '/target/' in p: continue
    for i, m in enumerate(re.finditer(r'```(?:tanda|rust)[^\n]*\n(.*?)```', open(p).read(), flags=re.S)): texts.append((f"{os.path.relpath(p, root)} #{i}", m[1]))
for p in glob.glob(root + '/crates/*/tests/*.rs') + glob.glob(root + '/crates/*/src/tests/*.rs'):
    if '/vm/' in p or 'lsp' in p: continue
    for i, m in enumerate(re.finditer(r'"((?:[^"\\]|\\.)*)"', open(p).read(), flags=re.S)):
        if len(m[1]) > 12: texts.append((f"{os.path.relpath(p, root)} text {i}", re.sub(r'\\\n\s*', '', m[1]).replace('\\"', '"').replace('\\n', '\n').replace('\\\\', '\\').replace('{{', '{').replace('}}', '}')))
os.makedirs('/tmp/own-old', exist_ok=True); P = '/tmp/own-old/a.tanda'; same = ran = other = 0
import time, random; t0 = time.time(); random.Random(1).shuffle(texts); done = 0
for name, text in texts[int(os.environ.get("FROM", "0")):]:
    if time.time() - t0 > float(sys.argv[4]): break
    done += 1
    open(P, 'w').write(text); wrong = None
    for more in ([], ['--steps', '9'], ['--steps', '60'], ['--steps', '1000']):
        a, b = run(own, P, '--read-only', '--json', *more), run(base, P, '--read-only', '--json', *more)
        if not more: ran += b.startswith('0 ') or '"R0' in b
        if a != b and not re.search(r'\bnow\(|clock\(', text): wrong = (more, a, b); break
    if wrong:
        other += 1; print(f"-- {name} {wrong[0]}\n   own:  {wrong[1][:300]!r}\n   main: {wrong[2][:300]!r}")
    else: same += 1
print('texts', len(texts), 'compared', done, 'same', same, 'different', other, 'that run in main', ran)
