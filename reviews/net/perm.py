from lib import *
# a real server on both families; a hit means the program reached it
hits = []
def serve(fam, ip):
    s = socket.socket(fam); s.bind((ip, PORT)); s.listen(50)
    def go():
        while True:
            try: c, a = s.accept()
            except OSError: return
            hits.append(ip)
            c.settimeout(1)
            try: c.recv(4096); c.sendall(b'HTTP/1.1 200 OK\r\ncontent-length: 2\r\nconnection: close\r\n\r\nok')
            except OSError: pass
            c.close()
    threading.Thread(target=go, daemon=True).start()
PORT = free(); serve(socket.AF_INET, '127.0.0.1')
try: serve(socket.AF_INET6, '::1')
except OSError as e: print('no ::1', e)
P = PORT
names = ['localhost','LOCALHOST','LocalHost','localhost.','127.0.0.1','127.1','127.0.1','2130706433','0x7f000001','0x7f.1','0177.0.0.1','017700000001','0x7F.0.0.1','127.0.0.1.','0.0.0.0','0','[::1]','[::]','[0:0:0:0:0:0:0:1]','[::0001]','[::ffff:127.0.0.1]','[::ffff:7f00:1]','[::127.0.0.1]','[::1%lo]','[::1%25lo]','[fe80::1%1]','[64:ff9b::7f00:1]','ｌocalhost','loc\u00adalhost','l\u2460ocalhost','１２７.0.0.1','127\u30020.0.1','127。0。0。1','loc%61lhost','%6cocalhost','localhost%00','localhost%2e','127.0.0.1%2f','a@localhost','localhost#','localhost?','localhost\\','localhost/',' localhost','localhost ','\tlocalhost','local\nhost','']
allow = {'localhost': '--allow-net=localhost', '127.0.0.1': '--allow-net=127.0.0.1', '[::1]': '--allow-net=[::1]', 'other': '--allow-net=example.invalid', 'none': None, 'port': f'--allow-net=localhost:{P+1 if P<65535 else 1}', '*.0.1': '--allow-net=*.localhost'}
esc = lambda s: json.dumps(s, ensure_ascii=False)
for a, opt in allow.items():
    opts = [opt] if opt else []
    items = ', '.join(esc(f'{n}:{P}') for n in names)
    for kind in ('connect', 'http', 'udp'):
        body = {'connect': 'connect(x).close(); "REACHED"', 'http': 'request("GET", "http://" + x + "/", "", {:}).body + " REACHED"', 'udp': 'let u = udp(); u.send_to(x, "x"); u.close(); "SENT"'}[kind]
        hits.clear()
        c, o, t = run(f'needs net\nlet out = [{items}].map(|x| match try {{ {body} }} {{ Ok(v) => v, Err(e) => e }}); out.to_json()', *opts, '--seconds', '60', '--all')
        time.sleep(.1)
        print(f'### allow {a} {kind} hits={len(hits)} exit={c}')
        try: res = json.loads(o.splitlines()[-1])
        except Exception: print(o[:500]); continue
        for n, r in zip(names, res):
            r = r.replace(str(P), 'P').replace(str(P+1), 'Q')
            if a in ('localhost', '127.0.0.1') or 'REACHED' in r or 'SENT' in r: print(f'   {n!r:32} {r[:170]}')
