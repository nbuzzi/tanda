from lib import *
# old peers of a game server
port = free()
p = start(f'''needs listen("{port}")
let u = listen_udp("{port}"); let (first, _) = u.receive(); u.reply(first, "hi"); let mut n = 0;
while n < 10000 {{ let (f, d) = u.receive(); if f == first {{ u.reply(f, "pong"); }} else {{ n += 1; if n % 100 == 0 {{ u.reply(f, "more"); }} }} }}
u.reply(first, "tick")''', f'--allow-listen={port}')
time.sleep(.5); player = socket.socket(socket.AF_INET, socket.SOCK_DGRAM); player.connect(('127.0.0.1', port)); player.send(b'join'); player.recv(9); player.settimeout(5)
for i in range(1, 10001):
    x = socket.socket(socket.AF_INET, socket.SOCK_DGRAM); x.bind((f'127.1.{i>>8}.{i&255}', 0)); x.sendto(b'x', ('127.0.0.1', port))
    if i % 100 == 0 and i < 10000: x.recv(9); player.send(b'ping'); player.recv(9)
    x.close()
print('## a player who plays all the time, after 10,000 others:', p.communicate()[0].decode()[:300].replace(DIR, 'DIR'))
