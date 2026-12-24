"""Measures an app with a native engine: the cost of calls, how exact 60 turns a second are, and what grows. Only for Linux.
usage: python3 trial/measure/measure.py PATH_TO_TANDA [calls] [turns] [memory]"""
import os
import resource
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
TANDA = str(Path(sys.argv[1]).resolve())
WANTED = sys.argv[2:] or ["calls", "turns", "memory"]
ALLOW = ["--seconds", "0", "--allow-lib=./libengine.so"]


def load() -> str:
    return f"load {os.getloadavg()[0]:.1f} of {os.cpu_count()} processors"


def used() -> float:
    u = resource.getrusage(resource.RUSAGE_CHILDREN)
    return u.ru_utime + u.ru_stime


with tempfile.TemporaryDirectory() as folder:
    for file in [*HERE.glob("*.tanda"), *(HERE.parent / "app").glob("*.tanda")]:
        if file.is_file():  # `.tanda` is the folder of the journal
            shutil.copy(file, folder)
    subprocess.run(["sh", HERE.parent / "engine" / "build.sh", folder], check=True)
    if "calls" in WANTED:
        print(f"== calls, {load()}", flush=True)
        subprocess.run([TANDA, *ALLOW, "calls.tanda"], cwd=folder, check=True)
    if "turns" in WANTED:
        print(f"== 60 turns a second, {load()}", flush=True)
        before = used()
        subprocess.run([TANDA, *ALLOW, "turns.tanda", "--", "30"], cwd=folder, check=True)
        print(f"processor: {used() - before:.2f} s in 30 s", flush=True)
    if "memory" in WANTED:
        print(f"== memory, {load()}", flush=True)
        begin = time.time()
        run = subprocess.Popen([TANDA, *ALLOW, "memory.tanda"], cwd=folder, stdout=subprocess.PIPE, text=True)
        for line in run.stdout:
            try:
                status = Path(f"/proc/{run.pid}/status").read_text()
                rss = next((x.split()[1] for x in status.splitlines() if x.startswith("VmRSS")), "-")
            except OSError:
                rss = "-"
            print(f"{line.strip()}\t{rss} KB\t{time.time() - begin:.1f} s", flush=True)
        print(f"exit {run.wait()}")
