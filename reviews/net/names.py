# inside of a container of its own: names with several and changing addresses
import sys; sys.path.insert(0, '/r'); from lib import *
def hosts(*l): open('/etc/hosts', 'w').write('127.0.0.1 localhost\n' + ''.join(f'{a} {n}\n' for a, n in l))
def server(ip, port, tag, backlog=50):
    s = socket.socket(); s.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1); s.bind((ip, port)); s.listen(backlog)
    def go():
        while True:
            c, _ = s.accept(); c.sendall(tag); c.close()
    threading.Thread(target=go, daemon=True).start()
print('resolver order', end=' '); hosts(('127.0.0.2', 'two.test'), ('127.0.0.1', 'two.test')); print([a[4][0] for a in socket.getaddrinfo('two.test', 80, type=socket.SOCK_STREAM)])
server('127.0.0.1', 7001, b'one\n')
show('first refuses, second answers', 'needs net\nconnect("two.test:7001").read_line()', '--allow-net=two.test')
# 127.0.0.2:7001 is silent: its queue is full
f = socket.socket(); f.bind(('127.0.0.2', 7001)); f.listen(0); keep = []
for _ in range(4):
    k = socket.socket(); k.setblocking(False)
    try: k.connect(('127.0.0.2', 7001))
    except OSError: pass
    keep.append(k)
show('first is silent, second answers', 'needs net\nlet c = clock(); let r = try { connect("two.test:7001").read_line() }; print(clock() - c); r', '--allow-net=two.test', '--seconds', '55')
t = time.time()
try: print('python, 3 s for each:', socket.create_connection(('two.test', 7001), 3).recv(9), f'{time.time()-t:.1f}s')
except OSError as e: print(e)
# a name that changes
hosts(('127.0.0.3', 'moves.test')); server('127.0.0.3', 7002, b'three\n'); server('127.0.0.4', 7002, b'four\n')
p = start('needs net("moves.test")\nlet a = connect("moves.test:7002").read_line(); let c = clock(); while clock() - c < 1.5 { } (a, connect("moves.test:7002").read_line())', '--allow-net=moves.test'); time.sleep(.7); hosts(('127.0.0.4', 'moves.test')); print('moves:', p.communicate()[0].decode())
show('only the name is allowed', 'needs net\nconnect("127.0.0.4:7002").read_line()', '--allow-net=moves.test')
show('only the address is allowed', 'needs net\nconnect("moves.test:7002").read_line()', '--allow-net=127.0.0.4')
hosts(('127.0.0.1', 'evil.test'), ('127.0.0.1', 'good.test.evil.test'), ('127.0.0.1', 'xgood.test'), ('127.0.0.1', 'a.good.test'), ('127.0.0.1', 'good.test'))
for n in ('good.test', 'GOOD.test', 'good.test.', 'a.good.test', 'xgood.test', 'good.test.evil.test', 'a.good.test.'):
    for rule in ('good.test', '*.good.test', 'good.test:7001', 'good.test.'): print(f'{rule:16} {n:22}', run(f'needs net\nconnect("{n}:7001").read_line()', '--allow-net=' + rule)[1].splitlines()[0][:120])
