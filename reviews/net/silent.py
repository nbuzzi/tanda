# In a container of its own, without a network: names with several addresses, the first of them silent.
import sys; sys.path.insert(0, '/r'); from lib import *
def hosts(*l): open('/etc/hosts', 'w').write('127.0.0.1 localhost\n' + ''.join(f'{a} {n}\n' for a, n in l))
def silent(ip, port):
    f = socket.socket(); f.bind((ip, port)); f.listen(0)
    for _ in range(4):
        k = socket.socket(); k.setblocking(False)
        try: k.connect((ip, port))
        except OSError: pass
        KEEP.append(k)
    KEEP.append(f); return f
def answers(ip, port, tag):
    s = socket.socket(); s.bind((ip, port)); s.listen(50); came = []
    def go():
        while True: c, _ = s.accept(); came.append(c); c.sendall(tag)
    threading.Thread(target=go, daemon=True).start(); return came
KEEP = []
hosts(('127.0.0.1', 'two.test'), ('127.0.0.2', 'two.test'))
print('order', [a[4][0] for a in socket.getaddrinfo('two.test', 7003, type=socket.SOCK_STREAM)])
f = silent('127.0.0.1', 7003); second = answers('127.0.0.2', 7003, b'second\n')
ASK = 'needs net\nlet c = clock(); let r = try { connect("two.test:7003").read_line() }; print(clock() - c); r'
for allow in ('two.test', 'two.test:7003', 'two.test,127.0.0.1', 'two.test,127.0.0.2', '127.0.0.1', '127.0.0.2', '127.0.0.1,127.0.0.2'):
    n = len(second); show('first silent, second answers; it was reached ' , ASK, '--allow-net=' + allow, '--seconds', '40'); print('   connections at the second address:', len(second) - n)
# both answer in the end: the one that lost has to be closed
port = 7004; f = silent('127.0.0.1', port); second = answers('127.0.0.2', port, b'second\n')
p = start(f'needs net\nlet s = connect("two.test:{port}"); let l = s.read_line(); let c = clock(); while clock() - c < 6.0 {{ }} l', '--allow-net=two.test'); time.sleep(1); f.settimeout(4); left = 0
try:
    for _ in range(8):
        c, _ = f.accept(); c.settimeout(1.5)
        try: end = c.recv(1)
        except socket.timeout: end = 'OPEN'
        except OSError as e: end = repr(e)
        print('   the silent one took a connection, then:', end)
except OSError: pass
print(p.communicate()[0].decode()[:200])
# all silent: 30 s together
hosts(('127.0.0.1', 'none.test'), ('127.0.0.2', 'none.test')); silent('127.0.0.1', 7005); silent('127.0.0.2', 7005)
show('nobody answers', 'needs net\nconnect("none.test:7005")', '--allow-net=none.test', '--seconds', '50')
# many addresses, the last answers; and the time together
many = [(f'127.0.1.{i}', 'many.test') for i in range(1, 41)]
hosts(*many)
print('many.test has', len(socket.getaddrinfo('many.test', 7010, type=socket.SOCK_STREAM)), 'addresses')
for a, _ in many[:-1]: silent(a, 7010)
last = answers(many[-1][0], 7010, b'last\n')
show('39 silent, one answers', 'needs net\nlet c = clock(); let s = connect("many.test:7010").read_line(); (clock() - c, s)', '--allow-net=many.test', '--seconds', '50')
p = start('needs net\nconnect("many.test:7010")', '--allow-net=many.test', '--seconds', '50'); time.sleep(1.5); import signal; n = fds(p.pid); t = time.time(); p.send_signal(signal.SIGINT); print('stop while many are tried:', p.communicate()[0].decode()[:150], f'{time.time() - t:.2f}s, files open before {n}')
