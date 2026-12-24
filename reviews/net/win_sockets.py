"""Tests of the sockets of Tanda, for Windows and Linux. One file, only the standard library.

    python win_sockets.py PATH_TO_TANDA [NAME ...]

Listens only on 127.0.0.1 and ::1, so no firewall asks. Ends after 9 minutes at the latest, with everything it started. On Windows all
of it together may use 2 GB at most. Each line begins with ok, FAULT or look. Names choose tests; without one all run.
"""
import json, os, signal, socket, struct, subprocess, sys, tempfile, threading, time

WIN = os.name == 'nt'
SECONDS = 540
MEMORY = 2 << 30
NET, LISTEN = '--allow-net=127.0.0.1', '--allow-listen'


def limit():
    """This process and all its children in one job: a limit of memory, and nothing outlives it."""
    if not WIN:
        return 'no limit of memory here'
    import ctypes
    from ctypes import wintypes as w

    class Basic(ctypes.Structure):
        _fields_ = [('a', ctypes.c_int64), ('b', ctypes.c_int64), ('flags', w.DWORD), ('c', ctypes.c_size_t), ('d', ctypes.c_size_t),
                    ('e', w.DWORD), ('f', ctypes.c_size_t), ('g', w.DWORD), ('h', w.DWORD)]

    class Extended(ctypes.Structure):
        _fields_ = [('basic', Basic), ('io', ctypes.c_uint64 * 6), ('process', ctypes.c_size_t), ('job', ctypes.c_size_t),
                    ('peak_process', ctypes.c_size_t), ('peak_job', ctypes.c_size_t)]

    k = ctypes.WinDLL('kernel32', use_last_error=True)
    k.CreateJobObjectW.restype = k.GetCurrentProcess.restype = w.HANDLE
    k.CreateJobObjectW.argtypes = [w.LPVOID, w.LPCWSTR]
    k.SetInformationJobObject.argtypes = [w.HANDLE, ctypes.c_int, w.LPVOID, w.DWORD]
    k.AssignProcessToJobObject.argtypes = [w.HANDLE, w.HANDLE]
    job, info = k.CreateJobObjectW(None, None), Extended()
    info.basic.flags = 0x200 | 0x2000   # memory of the job, and all end when its last handle closes
    info.job = MEMORY
    if not (job and k.SetInformationJobObject(job, 9, ctypes.byref(info), ctypes.sizeof(info)) and k.AssignProcessToJobObject(job, k.GetCurrentProcess())):
        raise SystemExit(f'no limit of memory: error {ctypes.get_last_error()}')
    limit.job = job
    return f'at most {MEMORY >> 20} MB for all'


def rss(pid):
    if not WIN:
        return int(open(f'/proc/{pid}/statm').read().split()[1]) * os.sysconf('SC_PAGE_SIZE') >> 20
    import ctypes
    from ctypes import wintypes as w
    k = ctypes.WinDLL('kernel32')
    k.OpenProcess.restype = w.HANDLE
    k.OpenProcess.argtypes = [w.DWORD, w.BOOL, w.DWORD]
    k.K32GetProcessMemoryInfo.argtypes = [w.HANDLE, w.LPVOID, w.DWORD]
    k.CloseHandle.argtypes = [w.HANDLE]
    h, m = k.OpenProcess(0x1000, False, pid), (ctypes.c_size_t * 10)()
    k.K32GetProcessMemoryInfo(h, m, ctypes.sizeof(m))
    k.CloseHandle(h)
    return m[2] >> 20


def say(good, name, text):
    print(f'{"look " if good is None else "ok   " if good else "FAULT"} {name}: {text}', flush=True)


def start(code, *opts):
    with tempfile.NamedTemporaryFile('w', suffix='.tanda', dir=DIR, delete=False, encoding='utf-8') as f:
        f.write(code)
    p = subprocess.Popen([TANDA, *opts, '--root', DIR, f.name], cwd=DIR, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    RUNNING.append(p)
    return p


def end(p, timeout=30):
    """Exit code and output, without the name of the folder"""
    try:
        out = p.communicate(timeout=timeout)[0]
    except subprocess.TimeoutExpired:
        p.kill()
        out = b'KILLED: it did not end. ' + p.communicate()[0]
    RUNNING.remove(p)
    return p.returncode, out.decode('utf-8', 'replace').strip().replace(DIR, 'DIR')


def run(code, *opts, timeout=60):
    t = time.time()
    return (*end(start(code, *opts), timeout), time.time() - t)


def free():
    with socket.socket() as s:
        s.bind(('127.0.0.1', 0))
        return s.getsockname()[1]


def dial(port, wait=10):
    until = time.time() + wait
    while True:
        try:
            return socket.create_connection(('127.0.0.1', port), 5)
        except OSError:
            if time.time() > until:
                raise
            time.sleep(0.02)


def short(text):
    return ' / '.join(text.splitlines())[:230]


# ---- the ten ----

def full():
    """1: a server with 1000 connections open goes on, and the error can be caught."""
    port = free()
    p = start(f'''needs listen("{port}")
let l = listen("{port}"); let mut all = []; let mut missed = 0;
while missed < 2 {{ match try {{ l.accept() }} {{ Ok(s) => {{ all.push(s); }}, Err(e) => {{ missed += 1; print(e); }} }} }}
all[0].close(); all[1].close();
let again = l.accept(); again.write("room");
f"{{all.len()}} open, and room again"''', f'--allow-listen={port}', '--seconds', '60')
    cs = []
    try:
        for _ in range(1010):
            cs.append(dial(port, 10 if not cs else 1))
    except OSError:
        pass
    code, out = end(p, 70)
    say(code == 0 and 'room again' in out, 'full', f'{len(cs)} clients, exit {code}: {short(out)}')
    [c.close() for c in cs]


def unread():
    """2: what was written before close() arrives, also when not everything was read. And close() has an end."""
    for extra, answer in ((200_000, 20), (200_000, 1_000_000), (3_000_000, 1_000_000)):
        port, whole, n = free(), 0, 10
        p = start(f'''needs listen("{port}")
let l = listen("{port}"); let x = "y".repeat({answer});
for _ in 0..{n} {{ let s = l.accept(); s.read_line(); s.write(x); s.close(); }}''', f'--allow-listen={port}', '--seconds', '50')
        for _ in range(n):
            got, c = 0, dial(port)
            c.settimeout(10)
            # As browsers do: read also while sending, and after sending failed
            sender = threading.Thread(target=lambda: quiet(lambda: c.sendall(b'POST\n' + b'x' * extra)), daemon=True)
            sender.start()
            try:
                while d := c.recv(65536):
                    got += len(d)
            except OSError:
                pass
            whole += got == answer
            c.close()
        code, out = end(p, 60)
        say(whole == n, 'unread', f'{extra} bytes not read, answer of {answer}: whole {whole} of {n}, exit {code} {short(out)}')
    # The other side never stops sending
    port, stop = free(), threading.Event()
    p = start(f'''needs listen("{port}")
let l = listen("{port}"); let all = (0..20).map(|_| l.accept()); let c = clock(); all[0].close(); let one = clock() - c;
print(f"{{one:.2f}}")''', f'--allow-listen={port}', '--seconds', '60')
    cs = [dial(port) for _ in range(20)]
    for c in cs:
        def flood(c=c):
            while not stop.is_set() and quiet(lambda: c.sendall(b'z' * 65536)):
                pass
        threading.Thread(target=flood, daemon=True).start()
    t = time.time()
    code, out = end(p, 70)
    took = time.time() - t
    stop.set()
    [c.close() for c in cs]
    say(code == 0 and took < 10, 'unread', f'20 senders without an end: one close() and the end of the run took {took:.1f} s; close() alone {short(out)} s')


def quiet(f):
    try:
        f()
        return True
    except OSError:
        return False


def localhost():
    """3: the example of SPEC.md is quick."""
    code, out, _ = run('''needs net("localhost"), listen("0")
let l = listen("0");
(0..5).map(|_| { let c = clock(); let s = connect(f"localhost:{l.port()}"); l.accept().close(); s.close(); ((clock() - c) * 1000).round() }).to_json()''', '--allow-net=localhost', LISTEN)
    say(code == 0 and max(json.loads(out)) < 300, 'localhost', f'ms for each connection: {short(out)}')
    code, out, _ = run('''needs net("localhost"), listen("[::1]:0")
let l = listen("[::1]:0"); let c = clock(); let s = connect(f"localhost:{l.port()}"); l.accept().close(); ((clock() - c) * 1000).round()''', '--allow-net=localhost', '--allow-listen=[::1]:0')
    say(code == 0 and float(out) < 1000, 'localhost', f'when only ::1 answers, ms: {short(out)}')


def small_reads():
    """4: a read keeps what came, and not the room for more."""
    port, n = free(), 5000
    p = start(f'''needs listen("{port}")
let l = listen("{port}"); let s = l.accept(); let mut all = [];
for _ in 0..{n} {{ all.push(s.read(65536)); s.write("k"); }} s.read(1); all.len()''', f'--allow-listen={port}', '--seconds', '50')
    c = dial(port)
    c.setsockopt(socket.IPPROTO_TCP, socket.TCP_NODELAY, 1)
    before = rss(p.pid)
    for _ in range(n):
        c.sendall(b'x')
        c.recv(1)
    after = rss(p.pid)
    c.close()
    code, _ = end(p)
    say(code == 0 and after - before < 60, 'small_reads', f'{n} reads of 1 byte kept: from {before} to {after} MB')


def peers():
    """5: who goes on sending is not forgotten, however many others come. Who was silent longest is."""
    port = free()
    p = start(f'''needs listen("{port}")
let u = listen_udp("{port}"); let (first, _) = u.receive(); u.reply(first, "hi"); let mut n = 0; let mut quiet = "";
while n < 10100 {{
  let (f, d) = u.receive();
  if f == first {{ u.reply(f, "pong"); }} else {{ n += 1; if n == 1 {{ quiet = f; }} if n % 50 == 0 {{ u.reply(f, "more"); }} }}
}}
let old = match try {{ u.reply(quiet, "x") }} {{ Ok(_) => "known", Err(e) => e }};
u.reply(first, "tick"); old''', f'--allow-listen={port}', '--seconds', '120')
    time.sleep(1)
    player = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    player.settimeout(5)
    player.connect(('127.0.0.1', port))
    player.send(b'join')
    last = player.recv(9)
    try:
        for i in range(1, 10101):
            with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as x:
                x.settimeout(5)
                x.bind((f'127.1.{i >> 8}.{i & 255}', 0))
                x.sendto(b'x', ('127.0.0.1', port))
                if i % 50 == 0:
                    x.recv(9)
                    if i < 10100:
                        player.send(b'ping')
                        player.recv(9)
        last = player.recv(9)
    except OSError as e:
        last = repr(e)
    code, out = end(p, 20)
    say(code == 0 and last == b'tick', 'peers', f'the player got {last}, exit {code}; the first silent one: {short(out)}')


def real_error():
    """6: the error of a later item ends an earlier one that waits, and is the one that is shown."""
    head = 'needs listen\nlet l = listen("0"); let u = listen_udp("0");\n'
    for name, wait in {'accept': 'l.accept();', 'try accept': 'let _ = try { l.accept() };', 'wait': 'l.wait(100);', 'receive': 'u.receive();'}.items():
        code, out, took = run(head + '[0, 1, 2].par_map(|i| { if i != 1 { ' + wait + ' } else { u.wait(0.3); fail("the real error") } })', LISTEN, '--seconds', '15')
        say(code == 1 and 'the real error' in out and took < 5, 'real_error', f'{name}: {took:.1f} s, {short(out)}')
    code, out, took = run(head + 'let r = try { [0, 1].par_map(|i| { if i == 0 { l.accept(); } else { fail("caught") } }) }; let after = l.wait(0.1); (r.is_err(), after)', LISTEN, '--seconds', '15')
    say(code == 0 and took < 5, 'real_error', f'par_map inside of try, and waiting after it still works: {took:.1f} s, {short(out)}')


def listen_again():
    """7: the port is free after close(), also when another thread waited."""
    bad, first = 0, ''
    for _ in range(5):
        port = free()
        code, out, _ = run(f'''needs listen("{port}")
let l = listen("{port}");
[0, 1].par_map(|i| {{ if i == 0 {{ let _ = try {{ l.accept() }}; return 0; }} l.wait(0.2); l.close(); listen("{port}").port() }})''', f'--allow-listen={port}', '--seconds', '10')
        bad += code != 0
        first = first or (out if code else '')
    say(bad == 0, 'listen_again', f'failed {bad} of 5 {short(first)}')


def stranger():
    """8: wait() sees the good packet behind one of a stranger."""
    code, out, _ = run('''needs listen, net("127.0.0.1")
let s = listen_udp("0"); let other = listen_udp("0"); let u = udp();
u.send_to(f"127.0.0.1:{s.port()}", "x"); let (from, _) = s.receive();
(0..100).filter(|_| { other.send_to(from, "a"); other.send_to(from, "b"); s.reply(from, "good"); let seen = u.wait(0); let got = u.receive().1.text(); !seen || got != "good" }).len()''', NET, LISTEN)
    say(out == '0', 'stranger', f'wait(0) false or a wrong packet: {short(out)} of 100')


def send_to():
    """9: send_to costs about what reply does."""
    def cost(what, times):
        out = run(f'''needs listen, net("127.0.0.1", "localhost")
let s = listen_udp("0"); let u = udp(); let at = f"127.0.0.1:{{s.port()}}"; let name = f"localhost:{{s.port()}}"; u.send_to(at, "x");
let c = clock(); for _ in 0..{times} {{ {what}; }} (clock() - c) * 1000000 / {times}''', '--allow-net=127.0.0.1,localhost', LISTEN)[1]
        try:
            return float(out)
        except ValueError:
            return float('inf')
    reply, address, name = cost('u.reply(at, "x")', 5000), cost('u.send_to(at, "x")', 5000), cost('u.send_to(name, "x")', 1000)
    say(address < reply * 4, 'send_to', f'microseconds for each packet: reply {reply:.1f}, to an address {address:.1f}, to a name {name:.1f}')


def long_line():
    """10: the limit of a line is one number, however the line comes."""
    found, mega = {}, 1 << 20
    for size in (mega - 1, mega, mega + 1, mega + 4000, mega + 8191, mega + 20000):
        for parts in (1, 7):
            port = free()
            p = start(f'needs listen("{port}")\nlet l = listen("{port}"); let s = l.accept(); match try {{ s.read_line() }} {{ Ok(x) => "taken", Err(e) => "refused" }}', f'--allow-listen={port}', '--seconds', '20')
            c, data = dial(port), b'x' * size + b'\n'
            step = len(data) // parts + 1
            for i in range(0, len(data), step):
                if not quiet(lambda: c.sendall(data[i:i + step])):
                    break
                time.sleep(0.01)
            found.setdefault(size - mega, set()).add(end(p)[1])
            c.close()
    good = all(got == ({'taken'} if over <= 0 else {'refused'}) for over, got in found.items())
    say(good, 'long_line', 'bytes over 1 MB: ' + ', '.join(f'{over:+d} {"/".join(sorted(got))}' for over, got in found.items()))


# ---- more ----

def many(clients=64, seconds=8):
    """64 clients that keep their connections, and a server of 16 threads. Python is the slow part here: only who is served counts."""
    port = free()
    p = start(f'''needs listen("{port}")
let l = listen("{port}");
fn serve(s: Tcp) {{ loop {{ if s.read_line().is_none() {{ return; }} s.write("pong\\n"); }} }}
(0..16).par_map(|_| {{ loop {{ let s = l.accept(); let _ = try {{ serve(s) }}; s.close(); }} 1 }})''', f'--allow-listen={port}', '--seconds', '60')
    dial(port).close()
    count, broke, until = [0] * clients, [0] * clients, time.time() + seconds

    def client(i):
        s = None
        while time.time() < until:
            try:
                s = s or socket.create_connection(('127.0.0.1', port), 1)
                s.sendall(b'ping\n')
                if s.recv(9) != b'pong\n':
                    raise OSError('closed')
                count[i] += 1
            except OSError:
                broke[i] += 1
                s = s and s.close()
                time.sleep(0.05)
        s and s.close()
    ts = [threading.Thread(target=client, args=(i,)) for i in range(clients)]
    [t.start() for t in ts]
    [t.join() for t in ts]
    alive = p.poll() is None
    p.kill()
    _, out = end(p)
    say(None if alive else False, 'many', f'{clients} clients: {sum(n > 0 for n in count)} served, {sum(count)} answers in {seconds} s, no answer within 1 s or refused {sum(broke)} times; server {"goes on" if alive else "DEAD " + short(out)}')


WAITS = {
    'accept': 'listen("0").accept()',
    'read': 'let l = listen("0"); let a = connect(f"127.0.0.1:{l.port()}"); let b = l.accept(); a.read(1)',
    'read_line': 'let l = listen("0"); let a = connect(f"127.0.0.1:{l.port()}"); let b = l.accept(); b.write("half"); a.read_line()',
    'write': 'let l = listen("0"); let a = connect(f"127.0.0.1:{l.port()}"); let b = l.accept(); loop { a.write("0123456789abcdef".repeat(100000)); }',
    'receive': 'listen_udp("0").receive()',
    'par_map': 'let l = listen("0"); (0..16).par_map(|_| l.accept().read(1))',
}


def ctrl_c():
    """Ctrl+C ends every wait soon, with code 130 and no file changed."""
    for name, code in WAITS.items():
        text = f'needs write("changed"), listen, net("127.0.0.1")\nwrite("changed", "1");\n{code}'
        if WIN:
            # In a console of its own without a window, so the signal reaches nobody else
            helper = subprocess.run([sys.executable, os.path.abspath(__file__), TANDA, '--helper', DIR, text], capture_output=True, text=True, timeout=60, creationflags=0x08000000)
            try:
                exit_code, took, out = json.loads(helper.stdout)
            except ValueError:
                say(None, 'ctrl_c', f'{name}: the test itself failed: {short(helper.stdout + helper.stderr)}')
                continue
        else:
            exit_code, took, out = interrupt(text)
        out = out.replace(DIR, 'DIR')
        good = exit_code == 130 and took < 2 and not os.path.exists(os.path.join(DIR, 'changed')) and 'R0' not in out
        say(good, 'ctrl_c', f'{name}: {took:.2f} s, exit {exit_code}, {short(out)}')


def interrupt(text):
    p = start(text, NET, LISTEN, '--seconds', '40')
    time.sleep(1.5)
    t = time.time()
    if WIN:
        import ctypes
        k = ctypes.WinDLL('kernel32')
        k.SetConsoleCtrlHandler(None, True)    # after the start: children take over who ignores it
        k.GenerateConsoleCtrlEvent(0, 0)
    else:
        p.send_signal(signal.SIGINT)
    code, out = end(p, 15)
    return code, time.time() - t, out


ALL = [full, unread, localhost, small_reads, peers, real_error, listen_again, stranger, send_to, long_line, many, ctrl_c]


def main():
    global TANDA, DIR, RUNNING
    if len(sys.argv) < 2 or not os.path.isfile(sys.argv[1]):
        sys.exit(__doc__)
    TANDA, RUNNING = os.path.abspath(sys.argv[1]), []
    if sys.argv[2:3] == ['--helper']:
        import ctypes
        ctypes.WinDLL('kernel32').SetConsoleCtrlHandler(None, False)
        DIR = sys.argv[3]
        print(json.dumps(interrupt(sys.argv[4])))
        return
    print(limit())

    def late():
        print(f'FAULT all: not done after {SECONDS} s', flush=True)
        [p.kill() for p in list(RUNNING)]
        os._exit(1)
    clock = threading.Timer(SECONDS, late)
    clock.daemon = True
    clock.start()
    begin = time.time()
    with tempfile.TemporaryDirectory(prefix='tanda-net-', ignore_cleanup_errors=True) as folder:
        DIR = os.path.realpath(folder)
        for test in [t for t in ALL if not sys.argv[2:] or t.__name__ in sys.argv[2:]]:
            try:
                test()
            except Exception as e:      # one broken test does not hide the others
                say(None, test.__name__, f'the test itself failed: {e!r}')
            for p in list(RUNNING):
                p.kill()
                end(p)
    print(f'done in {time.time() - begin:.0f} s')


if __name__ == '__main__':
    main()
