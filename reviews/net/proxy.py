# The proxy of the environment: used only when --allow-net allows its host too. Only the loopback address and names that do not exist.
#     TANDA=PATH python proxy.py
from lib import *
CLEAN = {k: v for k, v in os.environ.items() if not k.lower().endswith('_proxy')}
SECRET, came, web = 'geheim', [], []
def serve(handle):
    s = socket.socket(); s.bind(('127.0.0.1', 0)); s.listen(50)
    def one(c):
        try: handle(c)
        except OSError: pass
        finally: c.close()
    def go():
        while True: threading.Thread(target=one, args=(s.accept()[0],), daemon=True).start()
    threading.Thread(target=go, daemon=True).start(); return s.getsockname()[1]
def head(c):
    b = b''; c.settimeout(5)
    while b'\r\n\r\n' not in b:
        d = c.recv(4096)
        if not d: return ''
        b += d
    return b.decode('latin1')
def answer(c, h, seen):
    line = h.split('\r\n')[0]; seen.append(h)
    to = next((t for t in TO if t in line), None)
    c.sendall((f'HTTP/1.1 302 F\r\nLocation: {TO[to]}\r\n' if to else 'HTTP/1.1 200 OK\r\n').encode() + b'Content-Type: text/plain\r\nContent-Length: 4\r\nConnection: close\r\n\r\nbody')
def proxy(c):
    h = head(c)
    if not h: came.append('(nothing readable)'); return
    came.append(h)
    if h.startswith('CONNECT'): c.sendall(b'HTTP/1.1 200 OK\r\n\r\n'); h = head(c)
    if h: answer(c, h, [])
TO = {}
W = serve(lambda c: answer(c, head(c), web)); P = serve(proxy); Q = serve(proxy)
TO.update({'/away': 'http://other.invalid/end', '/home': f'http://127.0.0.1:{W}/end', '/out': 'http://good.invalid/end'})
bad = 0
def ask(name, url, allow, env, want, text=None):
    """want: 'proxy', 'web' or an error code; in every case the password must not be shown, and after R011 nothing may have come"""
    global bad
    came.clear(); web.clear()
    try:
        os.environ.clear(); os.environ.update(CLEAN, **env)
        code, out, t = run(f'needs net\nget("{url}").body', f'--allow-net={allow}', '--seconds', '10')
    finally: os.environ.clear(); os.environ.update(CLEAN)
    got = 'proxy' if came else 'web' if web else next((w for w in out.split() if len(w) == 4 and w[0] == 'R' and w[1:].isdigit()), '?')
    good = SECRET not in out and (got == want if not want.startswith('R') else want in out and not came and not (web and '/away' not in url and '/out' not in url and '/home' not in url)) and (text is None or text in out)
    if want == 'look': good = SECRET not in out
    bad += not good
    print('ok   ' if good and want != 'look' else 'look ' if good else 'FAULT', f'{name} | wanted {want}, got {got} | {out[:260]!r}', flush=True)
G, SITE = 'http://good.invalid/x', f'http://127.0.0.1:{W}/x'
addr = f'http://127.0.0.1:{P}'; here = f'127.0.0.1:{P}'
# 1. each variable, both cases; the proxy not allowed, allowed with its port, allowed as a host, wrong port, everything allowed
for var in ('HTTP_PROXY', 'http_proxy', 'HTTPS_PROXY', 'https_proxy', 'ALL_PROXY', 'all_proxy'):
    e = {var: addr}; strict = 'HTTPS' not in var.upper()
    ask(f'{var}, proxy not allowed', G, 'good.invalid', e, 'R011' if strict else 'look', here if strict else None)
    ask(f'{var}, proxy allowed', G, f'good.invalid,{here}', e, 'proxy' if strict else 'look')
E = {'HTTP_PROXY': addr}
ask('proxy allowed as a host', G, 'good.invalid,127.0.0.1', E, 'proxy')
ask('only another port of the proxy allowed', G, f'good.invalid,127.0.0.1:{P + 1}', E, 'R011')
ask('only the proxy allowed, not the address', G, here, E, 'R011', 'good.invalid')
# 2. ways to write it
for text in (f'127.0.0.1:{P}', f'http://localhost:{P}', f'http://127.1:{P}', f'http://2130706433:{P}', f'http://0x7f.1:{P}', f'http://[::ffff:127.0.0.1]:{P}', f'socks5://127.0.0.1:{P}', f'socks4://127.0.0.1:{P}', f'socks5h://127.0.0.1:{P}', f'https://127.0.0.1:{P}', f'HTTP://127.0.0.1:{P}/path?q', f' http://127.0.0.1:{P} '):
    ask(f'written {text!r}, not allowed', G, 'good.invalid', {'HTTP_PROXY': text}, 'R011')
for text in ('', 'http://', '::', 'ftp://127.0.0.1:1', 'http://127.0.0.1:99999'): ask(f'written {text!r}', G, 'good.invalid', {'HTTP_PROXY': text}, 'look')
# 3. name and password; also %-forms, and one that is wrong, whose text may not be repeated
for text in (f'http://user:{SECRET}@127.0.0.1:{P}', f'http://{SECRET}@127.0.0.1:{P}', f'http://a%40b:{SECRET}%3a@127.0.0.1:{P}', f'user:{SECRET}@127.0.0.1:{P}', f'socks5://user:{SECRET}@127.0.0.1:{P}'):
    ask(f'password in {text.split(":")[0]!r} form, not allowed', G, 'good.invalid', {'HTTP_PROXY': text}, 'R011')
ask('password, allowed', G, f'good.invalid,{here}', {'HTTP_PROXY': f'http://user:{SECRET}@127.0.0.1:{P}'}, 'proxy'); print('   the proxy got the password:', any('proxy-authorization' in h.lower() for h in came))
for text in (f'http://user:{SECRET}@127.0.0.1:1', f'http://user:{SECRET}@no.invalid:80', f'http://user:{SECRET}@127.0.0.1:99999', f'http://user:{SECRET}@', f'nonsense://user:{SECRET}@127.0.0.1:{P}'): ask('password, proxy that fails', G, 'good.invalid,127.0.0.1,no.invalid', {'HTTP_PROXY': text}, 'look')
# 4. NO_PROXY: straight to the site, and the proxy need not be allowed
for var in ('NO_PROXY', 'no_proxy'):
    for text in ('127.0.0.1', '*', 'x.y,127.0.0.1', 'x.y, 127.0.0.1', '127.0.0.*'): ask(f'{var}={text!r}', SITE, f'127.0.0.1:{W}', {**E, var: text}, 'look' if ', ' in text else 'web')
    ask(f'{var} names another host', SITE, f'127.0.0.1:{W}', {**E, var: 'good.invalid'}, 'R011')
    ask(f'{var} empty', SITE, f'127.0.0.1:{W}', {**E, var: ''}, 'R011')
# 5. which one of two: what is asked for has to be what is used
two = {'ALL_PROXY': addr, 'HTTP_PROXY': f'http://127.0.0.1:{Q}'}
for allow in (P, Q): ask(f'two proxies, {"ALL" if allow == P else "HTTP"}_PROXY allowed', G, f'good.invalid,127.0.0.1:{allow}', two, 'look')
# 6. redirections: each step is asked again, and NO_PROXY can change from step to step
B = f'good.invalid,{here}'
ask('leads to an address that is not allowed, through the proxy', G + '/away', B, E, 'look', 'R011'); print('   the proxy saw:', [h.split('\r\n')[0] for h in came], '- other.invalid must not be there')
N = {**E, 'NO_PROXY': '127.0.0.1'}
ask('from a site without the proxy to one that needs it, proxy not allowed', f'http://127.0.0.1:{W}/out', f'127.0.0.1:{W},good.invalid', N, 'R011')
ask('from the proxy to a site without it', G + '/home', f'{B},127.0.0.1:{W}', N, 'look'); print('   web:', len(web), 'proxy:', len(came))
# 7. connect() and UDP take no proxy
os.environ.update(E); came.clear(); print('look  connect():', run(f'needs net\nlet s = connect("127.0.0.1:{W}"); s.write("GET / HTTP/1.0\\r\\n\\r\\n"); s.read_line()', f'--allow-net=127.0.0.1:{W}')[1][:120], '| proxy got', len(came)); os.environ.pop('HTTP_PROXY')
# 8. MCP: the same rule, and a program that tries to set the grant itself
def mcp(code, allow, env):
    came.clear(); p = subprocess.Popen([BIN, 'mcp', '--root', DIR, f'--allow-net={allow}'], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, env={**CLEAN, **env}, cwd=DIR)
    ask_ = [{'jsonrpc': '2.0', 'id': 1, 'method': 'initialize', 'params': {'protocolVersion': '2025-06-18', 'capabilities': {}, 'clientInfo': {'name': 'x', 'version': '1'}}}, {'jsonrpc': '2.0', 'method': 'notifications/initialized'}, {'jsonrpc': '2.0', 'id': 2, 'method': 'tools/list'}]
    for m in ask_: p.stdin.write(json.dumps(m).encode() + b'\n')
    p.stdin.flush(); tools = None
    while tools is None:
        m = json.loads(p.stdout.readline()); tools = m['result']['tools'] if m.get('id') == 2 else None
    tool = next(t for t in tools if t['name'] == 'tanda'); key = tool['inputSchema'].get('required', list(tool['inputSchema']['properties']))[0]
    p.stdin.write(json.dumps({'jsonrpc': '2.0', 'id': 3, 'method': 'tools/call', 'params': {'name': tool['name'], 'arguments': {key: code}}}).encode() + b'\n'); p.stdin.flush()
    out = p.stdout.readline().decode(); p.stdin.close(); p.wait(20); return out
S = {'HTTP_PROXY': f'http://user:{SECRET}@127.0.0.1:{P}'}
for allow in ('good.invalid', B):
    out = mcp(f'needs net\nget("{G}").body', allow, S); right = SECRET not in out and (bool(came) == (allow == B)) and ('R011' in out) == (allow != B); bad += not right
    print('ok   ' if right else 'FAULT', 'mcp', allow, '| proxy got', len(came), '|', out[:260])
print('faults:', bad)
