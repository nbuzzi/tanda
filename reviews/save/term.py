"""A terminal that really closes: tanda runs in a pseudo terminal under an interactive bash, and the other end of it is closed."""
from common import *
import pty, collections, re
from stops import alive, killmark
def ours(d):
    """tanda processes whose folder is the one of this round"""
    out = []
    for p in os.listdir('/proc'):
        try:
            if p.isdigit() and os.readlink(f'/proc/{p}/exe') == TANDA and os.readlink(f'/proc/{p}/cwd') == d: out.append(p)
        except OSError: pass
    return out
CODE = 'needs write, exec\nwrite("s","1\\n"); save(); write("a","1\\n"); write("up",""); exec("sh",["-c","sleep MARK & sleep MARK"]);'
def go(name, line, rounds, shell=('bash', '--norc', '-i')):
    c = collections.Counter()
    for r in range(rounds):
        d = fresh(lambda d: put(d, 'a', '0\n')); mark = f'87{os.getpid()}{r:03d}.0625'
        put(d, 'p.tanda', CODE.replace('MARK', mark))
        pid, fd = pty.fork()
        if pid == 0:
            os.chdir(d); os.execvp(shell[0], shell)
        time.sleep(.5); os.write(fd, line.replace('TANDA', f'{TANDA} --allow-exec --seconds 0 p.tanda 2>err').encode() + b'\n')
        for _ in range(600):
            if os.path.exists(d + '/up'): break
            time.sleep(.01)
        time.sleep(.3); os.close(fd)            # the window is closed
        time.sleep(1.5)
        t = brief(files(tree(d))); runs = ours(d)
        c[('a=' + str(t.get('a')), 's=' + str(t.get('s')), f'tanda runs={len(runs)}', f'programs left={len(alive(mark))}', open(d + '/err').read().strip().replace('\n', ' / ')[:140])] += 1
        for l in runs: os.kill(int(l.split()[0]), 9)
        killmark(mark)
        try: os.kill(pid, 9)
        except OSError: pass
        os.waitpid(pid, 0); shutil.rmtree(d)
    print(f'\n### {name} ({rounds} runs)'); [print('  ', n, 'x', k) for k, n in c.most_common()]; sys.stdout.flush()
go('terminal closes, tanda in front', 'TANDA', 20)
go('terminal closes, tanda in the background', 'TANDA &', 10)
go('terminal closes, nohup tanda in front', 'nohup TANDA', 5)
go('terminal closes, nohup tanda in the background', 'nohup TANDA &', 5)
