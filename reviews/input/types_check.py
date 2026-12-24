"""An own type with the name of a builtin one: usage types_check.py TANDA"""
import subprocess, sys, tempfile, json, os
T = os.path.abspath(sys.argv[1]); D = tempfile.mkdtemp(); bad = 0
def put(name, text): os.makedirs(os.path.dirname(os.path.join(D, name)) or D, exist_ok=True); open(os.path.join(D, name), 'w', encoding='utf-8').write(text)
def run(*a, given=b''):
    p = subprocess.run([T, *a], cwd=D, input=given, capture_output=True, timeout=60); return p.returncode, (p.stdout + p.stderr).decode('utf-8', 'replace').strip()
def say(good, name, text): global bad; bad += good is False; print('look ' if good is None else 'ok   ' if good else 'FAULT', name + ':', str(text)[:900 if ONLY else 420].replace('\n', ' / '), flush=True)
def ok(name, code, wants, given=b'one\ntwo\n', *o): put('p.tanda', code); c, t = run(*o, 'p.tanda', given=given); say(c == 0 and wants in t, name, (c, t))
ONLY = 'messages' in sys.argv or 'patterns' in sys.argv
if ONLY:
    real = run
    def ok(name, code, *a): put('p.tanda', code); c = real('check', 'p.tanda'); say(c[0] == 0, name, c)
    def run(*a, given=b''): return real(*a) if a[0] == 'check' else 'left out'
def msg(name, code): put('p.tanda', code); c, t = run('check', 'p.tanda'); say(None if c else False, name, (c, t))
if 'patterns' in sys.argv: ok = msg = lambda *a: None
S = 'struct Input { x: Int, line: Option<Str> }\n'; V = 'Input { x: 1, line: None }'
ok('fields, parameter, Option, list, map, tuple', S + f'fn f(i: Input, o: Option<Input>, l: [Input], m: {{Str: Input}}, t: (Input, Int)) -> Int {{ i.x + o.map(|i| i.x).or(0) + l[0].x + m["a"].x + t.0.x }}\nlet a = {V}; f(a, Some(a), [a], {{"a": a}}, (a, 1))', '5')
ok('both in one program', S + f'let i = input(); let mut a = {V}; if i.wait_line(5) {{ a.line = i.read_line(); }} let all = [i, input()]; let m = {{"k": i}}; (a, all.len(), m["k"].read_line(), a == {V})', '"one"')
ok('json', S + 'let a = "{\\"x\\": 4, \\"line\\": \\"q\\"}".json::<Input>(); (a.x, a.to_json(), "[{\\"x\\": 4, \\"line\\": null}]".json::<[Input]>().len())', '4')
ok('struct patterns and update', S + f'let a = Input {{ x: 7, ..{V} }}; let Input {{ x, line }} = a; x', '7')
ok('enum Tcp', 'enum Tcp { Open(Int), Closed }\nfn n(t: Tcp) -> Int { match t { Tcp::Open(n) => n, Tcp::Closed => 0 } }\nlet a = [Tcp::Open(3), Tcp::Closed]; (a.map(n).sum(), a[0] == Tcp::Open(3), Tcp::Open(4).n())', '3')
ok('enum Tcp beside connect', 'needs net("127.0.0.1"), listen\nenum Tcp { Open(Int), Closed }\nlet l = listen("0"); let s = connect(f"127.0.0.1:{l.port()}"); let b = l.accept(); s.write("hi\\n"); let t = Tcp::Open(b.read_line().or("").len()); s.close(); t == Tcp::Open(2)', 'true', b'', '--allow-net=127.0.0.1', '--allow-listen')
ok('enum with a variant close', 'enum Tcp { close, read(Int) }\nmatch Tcp::read(2) { Tcp::read(n) => n, Tcp::close => 0 }', '2')
ok('constant and nested', 'struct Udp { n: Int }\nstruct Both { u: Udp, l: [Udp] }\nlet b = Both { u: Udp { n: 1 }, l: [Udp { n: 2 }] }; b.u.n + b.l[0].n', '3')
ok('File of the program', 'struct File { path: Str }\nlet a = File { path: "x" }; let all = files("*.tanda"); (a.path, all.len() > 0, all[0].size > 0)', 'true')
ok('own method beside the builtin one', S + f'fn double(i: Input) -> Int {{ i.x * 2 }}\nlet i = input(); i.close(); {V}.double()', '2')
put('p.tanda', S + 'fn close(i: Input) -> Int { i.x }\nlet i = input(); i.close(); ' + V + '.close()'); say(None, 'own function close(i: Input), and input().close()', run('p.tanda', given=b''))
put('p.tanda', 'struct Mine { x: Int }\nfn close(i: Mine) -> Int { i.x }\nlet i = input(); i.close(); Mine { x: 1 }.close()'); say(None, '  the same with another name', run('p.tanda', given=b''))
# libraries
put('lib/lines.tanda', 'fn first(i: Input) -> Str { i.read_line().or("") }\nfn own() -> Input { input() }')
ok('a library that uses the builtin one', 'use "lib/lines.tanda";\nfirst(own())', 'one')
put('p.tanda', 'use "lib/lines.tanda";\n' + S + 'first(input())'); say(None, 'the program takes the name that its library uses', run('check', 'p.tanda'))
put('lib/game.tanda', S + f'fn make() -> Input {{ {V} }}')
ok('a library with an own one', 'use "lib/game.tanda";\nlet i = input(); (make().x, i.read_line())', 'one')
put('p.tanda', 'use "lib/game.tanda";\nuse "lib/lines.tanda";\nfirst(own())'); say(None, 'two libraries, one of each', run('check', 'p.tanda'))
# messages
for name, code in {
    'let': S + 'let i: Input = input(); 1', 'argument': S + 'fn f(i: Input) {}\nf(input())', 'result': S + 'fn f() -> Input { input() }\n1',
    'list for one': S + 'let i: Input = [input()]; 1', 'Option for one': S + 'fn f(i: Input) {}\nf(Some(input()))', 'one for Option': S + 'fn f(i: Option<Input>) {}\nf(input())',
    'field of the builtin one': S + 'input().x', 'method on the own one': S + V + '.read_line()', 'wait_line on the own one': S + V + '.wait_line(0)',
    '==': S + f'{V} == input()', 'one list': S + f'[{V}, input()].len()', 'if and else': S + f'let a = if true {{ {V} }} else {{ input() }}; 1', 'arms': S + f'let a = match 1 {{ 1 => input(), _ => {V} }}; 1',
    'closure': S + 'fn f(g: fn(Input) -> Int) -> Int { 1 }\nf(|i| i.wait_line(0))', 'function as a value': S + 'fn g(i: Input) -> Int { 1 }\n[input()].map(g)', 'assign': S + f'let mut a = {V}; a = input(); 1',
    'path of the builtin': S + 'Input::read_line(input())', 'enum path': 'enum Tcp { Open }\nTcp::read(1)', 'enum close': 'enum Tcp { Open }\nTcp::close(Tcp::Open)', 'pattern': S + 'match input() { Input { x, line } => x }',
    'json of the builtin': '"{}".json::<Input>()', 'File': 'struct File { path: Str }\nfn f(x: File) {}\nf(files("*")[0])', 'map': S + 'let m: {Str: Input} = {"a": input()}; 1', 'tuple': S + 'let m: (Input, Int) = (input(), 1); 1', 'wrong field': S + 'Input { y: 1 }',
    'record against builtin': 'struct Out { code: Int }\nneeds exec\nlet o: Out = exec("x", []); o.code'}.items(): msg('message, ' + name, code)
# patterns: what is an error for sure, and with which codes. `C040` has to stay wherever a case is missing and the pattern fits its value.
import re
E = 'enum A { X(Int), Y, Z }\nenum B { P(Int), Q }\nstruct R { a: Int, k: A }\nstruct T { a: Int }\n'
PATTERNS = [
    ('C040', 'match A::Y { A::X(_) => 1, A::Y => 2 }'), ('C040', 'match Some(1) { Some(x) => x }'), ('C040', 'match (A::Y, true) { (A::X(_), _) => 1, (_, true) => 2 }'),
    ('C040', 'match Some(A::Y) { Some(A::X(n)) => n, None => 0 }'), ('C040', 'match R { a: 1, k: A::Y } { R { a, k: A::X(n) } => n }'), ('C040', 'match {a: 1, k: A::Y} { {a, k: A::X(n)} => n }'),
    ('C040', 'let A::X(n) = A::X(1); n'), ('C040', 'let Some(n) = [1].first(); n'), ('C040', 'match 5 { 1 => 1, 2..=9 => 2 }'), ('C040', 'match "a" { "a" => 1 }'), ('C040', 'match true { true => 1 }'),
    ('C040', 'match "1".json() { 1 => 1 }'), ('C040', 'match try { 1 } { Ok(n) => n }'), ('C040', '[Some(1)].map(|x| match x { Some(n) => n })'), ('C040', 'fn f(x: Option<A>) -> Int { match x { Some(A::Y) | None => 1 } }\nf(None)'),
    ('C040', 'match Some(Some(1)) { Some(Some(x)) => x, None => 0 }'), ('C040', 'let f = |x: B| match x { B::P(n) => n }; f(B::Q)'), ('C040', 'let mut l: [A] = []; for x in l { match x { A::X(n) => print(n), A::Y => {} } }'),
    ('C041', 'match A::Y { B::P(n) => n }'), ('C041', 'match 1 { Some(x) => x }'), ('C041', 'match A::Y { B::P(n) => n, A::X(n) => n }'), ('C041', 'match (A::Y, A::Z) { (B::Q, A::X(_)) => 1 }'), ('C041', 'match T { a: 1 } { R { a, .. } => a }'),
    ('C041', 'match 1 { {a} => a }'), ('C041', 'let Some(n) = 5; n'), ('C041', 'match Some(1) { Some(Some(x)) => x, None => 0 }'), ('C041', 'match Some(1) { B::P(n) => n }'), ('C041', 'if let B::Q = A::Y { 1 } else { 2 }'),
    ('C040 C041', 'let a = match A::Y { B::P(n) => n, _ => 1 }; let b = match A::Y { A::Y => 1 }; a + b'), ('C040 C041', 'match A::Y { A::X(_) => match A::Y { A::Z => 1 }, B::Q => 2, _ => 3 }'),
    ('C010', 'match A::Y { A::W => 1, _ => 2 }'), ('C010', 'match A::Y { Nix::P => 1, _ => 2 }'), ('C020', 'match T { a: 1 } { T { b } => b }'), ('', 'match A::Y { A::X(n) => n, A::Y | A::Z => 2 }'), ('', 'match R { a: 1, k: A::Y } { R { k: A::X(n), .. } => n, R { a, .. } => a }'),
    ('', 'match T { a: 1 } { {a} => a }'), ('', 'match try { fail("x") } { Ok(n) => 1, Err(e) => 2 }'), ('', 'match "1".json() { 1 => 1, _ => 2 }'), ('', 'let x = if true { Some(1) } else { None }; match x { Some(n) => n, None => 0 }'),
    ('?', 'match A::Y { A::X(1, 2) => 1 }'), ('?', 'match A::Y { A::W => 1 }'), ('?', 'match Some(1) { Some => 1 }'), ('?', 'match fail("x") { Some(n) => 1 }'), ('?', 'fn f(x: Missing) -> Int { match x { Some(n) => 1 } }\n1'), ('?', 'struct Loop { l: Loop }\nfn f(x: Loop) -> Int { match x { Some(n) => 1 } }\n1'),
    ('?', 'match [] { [] => 1 }'), ('?', '|x| match x { Some(n) => n }'), ('?', 'let f = |x| match x { {a} => a }; f(T { a: 1 })'),
]
for want, text in PATTERNS:
    put('p.tanda', E + text); c, t = run('check', 'p.tanda'); codes = ' '.join(sorted(set(re.findall(r'\bC\d{3}\b', t))))
    say(None if want == '?' else codes == want, f'pattern [{codes}] wants [{want}] {text}', t if want == '?' or codes != want else '')
if ONLY: sys.exit()
# fmt
src = S + f'enum   Tcp {{Open( Int ),Closed}}\nlet i=input();let a={V};match Tcp::Open(1){{Tcp::Open(n)=>n,Tcp::Closed=>a.x}}'
put('f.tanda', src); a = run('fmt', 'f.tanda'); once = open(os.path.join(D, 'f.tanda'), encoding='utf-8').read(); run('fmt', 'f.tanda'); say(once == open(os.path.join(D, 'f.tanda'), encoding='utf-8').read() and run('f.tanda', given=b'')[0] == 0, 'fmt', (a, once))
# the language server
text = S + 'fn turn(i: Input) -> Bool { i.x > 0 }\nlet lines = input();\nlet mine = ' + V + ';\nlet f: File = files("*")[0];\nlines.wait_line(0);\nturn(mine)\n'
p = subprocess.Popen([T, 'lsp'], cwd=D, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL)
def send(m): b = json.dumps({'jsonrpc': '2.0', **m}).encode(); p.stdin.write(b'Content-Length: %d\r\n\r\n' % len(b) + b); p.stdin.flush()
def get(id):
    while True:
        n = 0
        while (h := p.stdout.readline().strip()): n = int(h.split(b':')[1]) if h.lower().startswith(b'content-length') else n
        if not n: return 'the server ended'
        m = json.loads(p.stdout.read(n))
        if m.get('id') == id: return m.get('result', m.get('error'))
uri = 'file:///tmp/a.tanda'; N = [0]
def ask(method, **more): N[0] += 1; send({'id': N[0], 'method': method, 'params': more}); return get(N[0])
def at(part, off): i = text.index(part) + off; return {'line': text[:i].count('\n'), 'character': i - (text.rfind('\n', 0, i) + 1)}
try:
    ask('initialize', processId=None, rootUri=None, capabilities={}); send({'method': 'initialized', 'params': {}}); send({'method': 'textDocument/didOpen', 'params': {'textDocument': {'uri': uri, 'languageId': 'tanda', 'version': 1, 'text': text}}})
    doc = {'uri': uri}; h = lambda part, off=1: json.dumps(ask('textDocument/hover', textDocument=doc, position=at(part, off)), ensure_ascii=False)
    for name, part, off in (('its own in a parameter', 'i: Input', 4), ('its own in a literal', '= Input {', 3), ('variable of the builtin type', 'lines = ', 1), ('variable of the own type', 'mine = ', 1), ('input()', 'input()', 1), ('wait_line', 'wait_line', 2), ('File', 'f: File', 4)): say(None, 'hover, ' + name, h(part, off))
    def labels(part, off): r = ask('textDocument/completion', textDocument=doc, position=at(part, off)); r = r.get('items', r) if isinstance(r, dict) else r; return [x['label'] for x in r or []]
    l = labels('i: Input', 4); say(l.count('Input') == 1, 'completion of types', [x for x in l if x in ('Input', 'Tcp', 'File', 'Hit')])
    l = labels('lines.wait', 6); say('wait_line' in l and 'turn' not in l, 'completion after lines.', l[:20]); l = labels('i.x', 2); say('x' in l and 'wait_line' not in l and 'read_line' not in l, 'completion after i.', l[:20])
    say(None, 'definition', ask('textDocument/definition', textDocument=doc, position=at('i: Input', 4))); say(None, 'errors', json.dumps(ask('textDocument/diagnostic', textDocument=doc))[:300])
except Exception as e: say(False, 'language server', repr(e))
p.kill(); print('faults:', bad)
