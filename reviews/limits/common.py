import json, os, resource, subprocess, sys, tempfile, time
own, main = [os.path.abspath(x) for x in sys.argv[1:3]]; D = tempfile.mkdtemp(prefix='limits-'); sys.setrecursionlimit(20000)
def run(tool, text, *args, gb=3.4, wait=100, stdin=None):
    """exit code, output, errors, seconds, most memory in MB"""
    with open(f'{D}/p.tanda', 'w', encoding='utf-8') as f: f.write(text)
    def limit(): resource.setrlimit(resource.RLIMIT_AS, (int(gb * 2**30),) * 2); resource.setrlimit(resource.RLIMIT_CORE, (0, 0))
    out, err = open(f'{D}/out', 'w+b'), open(f'{D}/err', 'w+b'); t = time.time()
    p = subprocess.Popen([tool, *args, 'p.tanda'], stdout=out, stderr=err, stdin=stdin or subprocess.DEVNULL, preexec_fn=limit, cwd=D)
    while True:
        pid, status, use = os.wait4(p.pid, os.WNOHANG)
        if pid: break
        if time.time() - t > wait: p.kill(); _, status, use = os.wait4(p.pid, 0); status = None; break
        time.sleep(.002)
    p.returncode = 0; out.seek(0); err.seek(0); a, b = (f.read().decode('utf-8', 'replace').strip() for f in (out, err)); out.close(); err.close()
    return ('TIMEOUT' if status is None else os.waitstatus_to_exitcode(status)), a, b, time.time() - t, use.ru_maxrss // 1024
def crash(code): return code == 'TIMEOUT' or code < 0 or code > 2
HELP = '''fn deep(n: Int) -> Json { let mut k: Json = 1; for i in 0..n { k = [k]; } k }
fn said(r: Result<Str, Str>) -> Str { match r { Ok(v) => "ok " + v, Err(e) => "ERR " + e } }
'''
