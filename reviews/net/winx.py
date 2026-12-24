from lib import *
A = ['--allow-listen=0,[::1]:0', '--allow-net']
H = 'needs listen("0", "[::1]:0"), net\n'
T = lambda a: 'let t = (0..8).map(|_| { let c = clock(); let s = connect(' + a + '); let b = l.accept(); s.close(); b.close(); ((clock() - c) * 1000).round() }); t.to_json()'
show('SPEC example: connect to localhost, ms each', H + 'let l = listen("0"); ' + T('f"localhost:{l.port()}"'), *A)
show('the same to 127.0.0.1', H + 'let l = listen("0"); ' + T('f"127.0.0.1:{l.port()}"'), *A)
show('[::1]', H + 'let l = listen("[::1]:0"); ' + T('f"[::1]:{l.port()}"'), *A)
show('nobody answers', H + 'let c = clock(); let r = try { connect("127.0.0.1:9") }; print(clock() - c); r', *A)
print('localhost is', [a[4][0] for a in socket.getaddrinfo('localhost', 80, type=socket.SOCK_STREAM)])
port = free()
show('same port twice', f'needs listen\nlet a = listen("{port}"); listen("{port}")', f'--allow-listen={port}')
show('udp same port twice', f'needs listen\nlet a = listen_udp("{port}"); listen_udp("{port}")', f'--allow-listen={port}')
