"""tanda with the same process number each time, as the first process of a container: killed in a save(), then started again."""
from common import *
import uuid
def image():
    """Only a public base image that is there already; nothing is fetched."""
    names = subprocess.run(['docker', 'images', '--format', '{{.Repository}}:{{.Tag}}'], capture_output=True, text=True).stdout.split()
    for n in names:
        if n.split(':')[0] in ('debian', 'ubuntu', 'python', 'node', 'rust', 'postgres') and 'alpine' not in n and '<none>' not in n:
            if subprocess.run(['docker', 'run', '--rm', '--pull=never', '--network=none', '--cpus=1', '--memory=1g', '-v', f'{TANDA}:/tanda:ro', '--entrypoint', '/tanda', n, '--version'], capture_output=True).returncode == 0: return n
    print('no usable base image is there; names:', [n for n in names if '/' not in n]); sys.exit()
if __name__ == '__main__':
    lib()
    IMAGE = image(); print('image', IMAGE)
    def ns(d, code, env={}):
        name = 'tanda-rvsave-' + uuid.uuid4().hex[:8]
        e = [x for k, v in env.items() for x in ('-e', f'{k}={v}')]
        cmd = ['docker', 'run', '--rm', '--pull=never', '--name', name, '--network=none', '--cpus=1', '--memory=1g', '--user', f'{os.getuid()}:{os.getgid()}', '-v', f'{d}:/w', '-v', f'{TANDA}:/tanda:ro', '-v', f'{LIB}:{LIB}:ro', '-w', '/w', *e, '--entrypoint', '/tanda', IMAGE, '--seconds', '0', '-e', code]
        try: return subprocess.run(cmd, capture_output=True, text=True, timeout=60)
        except subprocess.TimeoutExpired: subprocess.run(['docker', 'kill', name], capture_output=True); return subprocess.CompletedProcess(cmd, -1, '', 'TIMEOUT')
    code = 'needs write\nfor i in 1..=3 { write("a", f"{i}\\n"); write("b", f"{i}\\n"); write("c", f"{i}\\n"); save(); }\nprint("fine")'
    d = fresh(lambda d: None)
    p = ns(d, code); print('first start:', p.returncode, p.stdout.strip()[:80], p.stderr.strip()[:300])
    for n in range(4, 40):
        ns(d, code, {'LD_PRELOAD': LIB, 'FP_N': n}); left = [f for f in os.listdir(d) if 'tmp' in f]
        if len(left) == 3: break
    print('killed at', n, 'left', left)
    for i in range(6):
        p = ns(d, code); print('  start again', i + 1, '-> exit', p.returncode, p.stdout.strip()[:20], p.stderr.strip()[:140].replace('\n', ' / '), '| left', len([f for f in os.listdir(d) if 'tmp' in f]))
    shutil.rmtree(d)
