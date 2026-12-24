"""measure.py PART WORK VERSION... : counted instructions (callgrind) and peak memory of each program. Results go to WORK/results-PART.json"""
import json, os, re, resource, shutil, subprocess, sys, time
from concurrent.futures import ThreadPoolExecutor
from threading import Lock
lock = Lock()
here = os.path.dirname(os.path.abspath(__file__)); root = os.path.dirname(here)
part, work, versions = sys.argv[1], os.path.abspath(sys.argv[2]), sys.argv[3:]
bench = os.path.join(os.path.dirname(root), "bench/speed/tanda")
theirs = ["start","log_count","csv_group","json_csv_join","rename_text","word_freq","json_rewrite","map_keys","join_text","sort_ints"]
own = os.path.join(root, "vmspeed") if part.startswith("p2") else here
if part.startswith("p2"): theirs = sorted(f[:-6] for f in os.listdir(bench) if f.endswith(".tanda"))
mine = sorted(f[:-6] for f in os.listdir(own) if f.endswith(".tanda"))
which = os.environ.get("ONLY")
names = [("bench/" + n, os.path.join(bench, n + ".tanda")) for n in theirs] + [("own/" + n, os.path.join(own, n + ".tanda")) for n in mine]
if which: names = [n for n in names if re.search(which, n[0])]
writes = re.compile("rename_text|json_rewrite|files_(edit|new|move|try)|file_large|edit_10000|append_10000")
os.makedirs(work, exist_ok=True)
data = {"bench": os.path.join(work, "data-bench"), "own": os.path.join(work, "data-own")}
if not os.path.exists(data["own"] + "/log.txt"): subprocess.run([sys.executable, here + "/gen.py", data["own"]], check=True)
if not os.path.exists(data["bench"] + "/ready"):
    sys.path.insert(0, os.path.dirname(bench)); from pathlib import Path; import run
    p = Path(data["bench"]); p.mkdir(parents=True, exist_ok=True); run.make_tree(p, run.make_inputs(p)); (p / "ready").write_text("")
file = os.path.join(work, f"results-{part}.json")
res = json.load(open(file)) if os.path.exists(file) else {}
def one(job):
    (name, prog), v = job
    key = f"{name} {v}"
    if key in res: return
    exe = os.path.join(root, "bin", "tanda-" + v); src = data[name.split("/")[0]]
    def folder(n):
        if not writes.search(name): return src
        d = os.path.join(work, f"tmp-{name.replace('/', '_')}-{v}-{n}"); shutil.rmtree(d, ignore_errors=True); shutil.copytree(src, d); return d
    d = folder(1); t = time.time()
    p = subprocess.Popen([exe, "--seconds", "900", prog], cwd=d, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    out = p.stdout.read(); _, status, use = os.wait4(p.pid, 0)
    wall = time.time() - t
    state = ""
    if d != src:
        import hashlib
        h = hashlib.sha256()
        for a, ds, fs in os.walk(d):
            ds[:] = sorted(x for x in ds if x != ".tanda")
            for f in sorted(fs): h.update(f.encode()); h.update(open(os.path.join(a, f), "rb").read())
        state = h.hexdigest()[:12]; shutil.rmtree(d)
    d = folder(2)
    c = subprocess.run(["valgrind", "--tool=callgrind", "--callgrind-out-file=/dev/null", exe, "--seconds", "3000", prog], cwd=d, capture_output=True, text=True)
    m = re.search(r"Collected : (\d+)", c.stderr)
    sys_ = subprocess.run(["strace", "-f", "-c", "-o", "/dev/stdout", exe, "--seconds", "900", prog], cwd=folder(3), capture_output=True, text=True).stdout if writes.search(name) and shutil.which("strace") else ""
    s = re.search(r"\s(\d+)\s+\d*\s*total", sys_)
    for n in (2, 3):
        if d != src: shutil.rmtree(os.path.join(work, f"tmp-{name.replace('/', '_')}-{v}-{n}"), ignore_errors=True)
    new = {"ir": int(m[1]) if m else None, "kb": use.ru_maxrss, "out": out.decode(errors="replace")[-300:], "code": status, "state": state, "sys": int(s[1]) if s else None, "why": "" if m else c.stderr[-300:]}
    with lock:
        res[key] = new
        with open(file + ".new", "w") as f: json.dump(res, f)
        os.replace(file + ".new", file)
    print(key, res[key]["ir"], res[key]["kb"], f"{wall:.1f}", flush=True)
with ThreadPoolExecutor(2) as pool: list(pool.map(one, [(n, v) for n in names for v in versions]))
print("done")
