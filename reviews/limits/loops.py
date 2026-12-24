"""How much memory and time caught errors take, 1, 10 and 200 of them, and whether anything stays."""
exec(open('review/common.py').read()); import http.server, threading
with open(f'{D}/big', 'wb') as f: f.write(b'a' * (101 << 20))
CASES = [('text of 1 MB of brackets', '', 'let j: Json = t.json();', 'let t = "[".repeat(1000000);', (1, 10, 200)), ('a deep change of a list with 100,000 values', '', 'j["a"] = d;', 'let d = deep(256); let mut j: Json = {a: 1, b: (0..100000)};', (1, 10, 200, 20000)),
    ('the same with set and an alias', '', 'let mut c = j; c.set("a", d);', 'let d = deep(256); let mut j: Json = {a: 1, b: (0..100000)};', (1, 10, 200, 20000)), ('JSON, 10,000,001 numbers', '', 'let j: Json = t.json();', 'let t = "[" + "1,".repeat(10000000) + "1]";', (1, 10, 200)),
    ('YAML, aliases for 10^9 values', '', 'let j: Json = t.yaml();', 'let mut t = "a0: &a0 [1,1,1,1,1,1,1,1,1,1]\\n"; for i in 1..9 { let q = str(i - 1); t += "a" + str(i) + ": &a" + str(i) + " [" + (0..10).map(|k| "*a" + q).join(",") + "]\\n"; }', (1, 10, 200)), ('a file over 100 MB', 'needs read\n', 'let x = read_bytes("big");', '', (1, 10, 200)), ('one item of par_map is too deep', '', 'let q = [1, 2, 3, 4].par_map(|i| { let mut c = d; for k in 0..i { c = [c]; } c });', 'let d = deep(253);', (1, 10, 200, 5000))]
for name, needs, code, start, counts in CASES:
    for n in counts:
        a = run(own, needs + HELP + start + f'let mut e = 0; let mut last = ""; for i in 0..{n} {{ match try {{ {code} }} {{ Ok(_) => print("NO ERROR"), Err(w) => {{ e += 1; last = w; }} }} }} print(e); print(last[..min(last.len(), 90)]);', '--seconds', '80', wait=100)
        print(f'{"right" if a[0] == 0 and a[1].split(chr(10))[0] == str(n) else "LOOK"} {name}, {n} times: {a[3]:.2f} s, {a[4]} MB, {a[1][-110:]!r} {a[2][:160]!r}', flush=True)
        if a[0] != 0: break
print('######## the standard input'); a = run(own, 'needs read\nlet r = try { stdin() }; let q = try { stdin() }; match r { Ok(v) => print("NO ERROR"), Err(e) => print(e) } match q { Ok(v) => print("NO ERROR"), Err(e) => print(e) }', stdin=open(f'{D}/big', 'rb')); print(a[0], a[1][:200], a[2][:200], a[4], 'MB')
class H(http.server.BaseHTTPRequestHandler):
    def do_GET(s):
        s.send_response(200); s.send_header('Content-Type', 'text/plain'); s.end_headers()
        try:
            for _ in range(101): s.wfile.write(b'a' * (1 << 20))
        except OSError: pass
    def log_message(s, *a): pass
server = http.server.ThreadingHTTPServer(('127.0.0.1', 0), H); threading.Thread(target=server.serve_forever, daemon=True).start()
for tool in (own, main):
    for n in (1, 10): a = run(tool, f'needs net("127.0.0.1")\nlet mut last = ""; for i in 0..{n} {{ match try {{ get("http://127.0.0.1:{server.server_port}/") }} {{ Ok(v) => print("NO ERROR"), Err(e) => {{ last = e; }} }} }} last', '--allow-net=127.0.0.1'); print('answer of 101 MB,', 'here' if tool == own else 'main', n, 'times:', a[0], (a[1] + a[2])[:200].replace(str(server.server_port), 'PORT'), f'{a[3]:.1f} s {a[4]} MB')
