"""Ways to stop a run, and what is left."""
from common import *
import re, collections
lib()
W = 'needs write, exec\n'
O = ['--allow-exec', '--seconds', '0']
def alive(mark):
    """Only our own: the exact command `sleep MARK`, whose number is made for this run."""
    out = []
    for l in subprocess.run(['ps', '-eo', 'pid,ppid,stat,args'], capture_output=True, text=True).stdout.splitlines()[1:]:
        pid, ppid, st, args = l.split(None, 3)
        if args == f'sleep {mark}' and not st.startswith('Z'): out.append(l)
    return out
def killmark(mark):
    for l in alive(mark): os.kill(int(l.split()[0]), 9)
def one(name, code, send, rounds, wait_text='up', wrap=None):
    c = collections.Counter(); left = 0
    for r in range(rounds):
        d = fresh(lambda d: put(d, 'a', '0\n')); mark = f'86{os.getpid()}{r:03d}.0625'
        cmd = [TANDA, *O, '-e', code.replace('MARK', mark)]
        p = subprocess.Popen((wrap or []) + cmd, cwd=d, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, start_new_session=True)
        for _ in range(600):
            if os.path.exists(d + '/up'): break
            time.sleep(.01)
        time.sleep(.05); t0 = time.time(); send(p)
        try: out = p.communicate(timeout=20)
        except subprocess.TimeoutExpired: p.kill(); out = ('', 'HANGS 20 s'); p.stdout.close(); p.stderr.close()
        took = time.time() - t0; time.sleep(.05)
        a = alive(mark); t = files(tree(d)); temp = tree(d).get('TEMP', 0)
        c[(p.returncode, out[1].strip().replace('\n', ' / ')[:160], 'a=' + str(brief(t).get('a')), f'temp={temp}', f'left running={len(a)}', 'journal open=' + str(sum(1 for x in (os.listdir(d + '/.tanda/undo') if os.path.isdir(d + '/.tanda/undo') else []) if x[0] == '0' )))] += 1
        killmark(mark); shutil.rmtree(d)
    print(f'\n### {name} ({rounds} runs)'); [print('  ', n, 'x', k) for k, n in c.most_common(8)]; sys.stdout.flush()
S = signal
EXEC = W + 'write("a","1\\n"); write("up",""); exec("sh",["-c","sleep MARK & sleep MARK"]);'
kill = lambda *s: (lambda p: [os.kill(p.pid, x) for x in s])
group = lambda *s: (lambda p: [os.killpg(p.pid, x) for x in s])
only = sys.argv[1:] if __name__ == "__main__" else ["nothing"]
def go(key, *a, **k):
    if not only or key in only: one(key + ': ' + a[0], *a[1:], **k)
go('term', 'one SIGTERM in exec', EXEC, kill(S.SIGTERM), 20)
go('hup', 'one SIGHUP in exec', EXEC, kill(S.SIGHUP), 10)
go('int', 'one SIGINT in exec', EXEC, kill(S.SIGINT), 10)
go('twice', 'SIGTERM twice in a row in exec', EXEC, kill(S.SIGTERM, S.SIGTERM), 40)
go('hupcont', 'SIGHUP and SIGTERM together', EXEC, kill(S.SIGHUP, S.SIGTERM), 40)
go('timeout', 'timeout 1 tanda ...', EXEC, lambda p: None, 30, wrap=['timeout', '1'])
go('timeoutk', 'plain sh waits: sh -c "tanda ...; true", Ctrl+C to the group', EXEC, group(S.SIGINT), 10, wrap=['sh', '-c', '"$@"; true', 'x'])
go('nohup', 'nohup tanda, then SIGHUP', W + 'write("up",""); save(); wait(1.5); write("a","1\\n");', kill(S.SIGHUP), 5, wrap=['nohup'])
for sig, key in ((S.SIGHUP, 'HUP'), (S.SIGINT, 'INT'), (S.SIGTERM, 'TERM')):
    for ign in (True, False):
        w = ['sh', '-c', ("trap '' " + key + '; ' if ign else '') + 'exec "$@"', 'x']
        go('ignored', f'SIG{key}, ' + ('ignored at the start' if ign else 'not ignored') + ', in wait', W + 'write("up",""); save(); wait(1.5); write("a","1\\n");', kill(sig), 5, wrap=w)
        go('ignored', f'SIG{key}, ' + ('ignored at the start' if ign else 'not ignored') + ', in exec', W + 'write("a","1\\n"); write("up",""); exec("sh",["-c","sleep MARK & sleep 1.5"]);', kill(sig), 5, wrap=w)
go('nohupctl', 'control: nohup sleep, then SIGHUP', '', kill(S.SIGHUP), 1, wrap=['nohup', 'sh', '-c', 'touch up; sleep 1; echo survived >&2', 'x'])
go('daemon', 'a program that left another one running, then SIGTERM in wait', W + 'exec("sh",["-c","sleep MARK >/dev/null 2>&1 &"]); write("up",""); save(); wait(100);', kill(S.SIGTERM), 5)
go('setsid', 'a program that starts one in a session of its own, then SIGTERM in exec', W + 'write("a","1\\n"); write("up",""); exec("sh",["-c","setsid sleep MARK & sleep MARK"]);', kill(S.SIGTERM), 5)
go('wait', 'SIGTERM in wait', W + 'write("up",""); save(); write("a","1\\n"); wait(100);', kill(S.SIGTERM), 20)
go('loop', 'SIGTERM in a loop that saves', W + 'write("up",""); let mut i = 0; loop { i += 1; write("a", "1\\n"); write("a2", f"{i}\\n"); write("up", f"{i}\\n"); save(); }', kill(S.SIGTERM), 60)
go('looptwice', 'SIGTERM twice in a loop that saves', W + 'write("up",""); let mut i = 0; loop { i += 1; write("a", "1\\n"); write("a2", f"{i}\\n"); write("up", f"{i}\\n"); save(); }', kill(S.SIGTERM, S.SIGTERM), 60)
go('kill', 'SIGKILL in exec', EXEC, kill(S.SIGKILL), 3)
