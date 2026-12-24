"""Measures an app with a native engine: the cost of calls, how exact 60 turns a second are, and what grows.
usage: python3 trial/measure/measure.py PATH_TO_TANDA [calls] [turns] [memory]
On Windows, from "x64 Native Tools Command Prompt", which has the compiler."""
import os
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
SECONDS = 30

if os.name == "nt":
    import ctypes
    from ctypes import wintypes

    KERNEL = ctypes.WinDLL("kernel32", use_last_error=True)

    class Memory(ctypes.Structure):
        _fields_ = [("size", wintypes.DWORD), ("faults", wintypes.DWORD)] + [
            (n, ctypes.c_size_t) for n in ("peak", "working", "a", "b", "c", "d", "pages", "peak_pages")
        ]

    KERNEL.K32GetProcessMemoryInfo.argtypes = [wintypes.HANDLE, ctypes.POINTER(Memory), wintypes.DWORD]
    KERNEL.GetProcessTimes.argtypes = [wintypes.HANDLE] + [ctypes.POINTER(ctypes.c_uint64)] * 4

    def load() -> str:
        """How busy all processors are during one second"""

        def now() -> list[int]:
            times = [ctypes.c_uint64() for _ in range(3)]
            KERNEL.GetSystemTimes(*map(ctypes.byref, times))
            return [t.value for t in times]  # idle, kernel with idle, user

        first = now()
        time.sleep(1)
        idle, kernel, user = (b - a for a, b in zip(first, now()))
        return f"{100 * (1 - idle / (kernel + user)):.0f} % of {os.cpu_count()} processors busy"

    def memory(run: subprocess.Popen) -> str:
        found = Memory(size=ctypes.sizeof(Memory))
        done = KERNEL.K32GetProcessMemoryInfo(int(run._handle), ctypes.byref(found), found.size)
        return f"{found.working // 1024} KB, private {found.pages // 1024} KB" if done else "-"

    def used(run: subprocess.Popen) -> float:
        times = [ctypes.c_uint64() for _ in range(4)]
        KERNEL.GetProcessTimes(int(run._handle), *map(ctypes.byref, times))
        return (times[2].value + times[3].value) / 1e7

else:
    import resource

    def load() -> str:
        return f"load {os.getloadavg()[0]:.1f} of {os.cpu_count()} processors"

    def memory(run: subprocess.Popen) -> str:
        try:
            lines = Path(f"/proc/{run.pid}/status").read_text().splitlines()
        except OSError:
            return "-"
        found = {x.split(":")[0]: x.split()[1] for x in lines if x.startswith(("VmRSS", "RssAnon"))}
        return f"{found.get('VmRSS', '-')} KB, private {found.get('RssAnon', '-')} KB"

    def used(run: subprocess.Popen) -> float:
        """Of all children that have ended; only the last one is asked for, so the caller subtracts."""
        u = resource.getrusage(resource.RUSAGE_CHILDREN)
        return u.ru_utime + u.ru_stime


with tempfile.TemporaryDirectory() as folder:
    for file in [*HERE.glob("*.tanda"), *(HERE.parent / "app").glob("*.tanda")]:
        if file.is_file():  # `.tanda` is the folder of the journal
            shutil.copy(file, folder)
    engine = HERE.parent / "engine"
    build = ["cmd", "/c", str(engine / "build.bat")] if os.name == "nt" else ["sh", str(engine / "build.sh")]
    subprocess.run([*build, folder], check=True)

    def start(*what: str) -> subprocess.Popen:
        return subprocess.Popen([TANDA, *ALLOW, *what], cwd=folder, stdout=subprocess.PIPE, encoding="utf-8")

    def end(run: subprocess.Popen) -> None:
        if run.wait() != 0:
            sys.exit(f"it ended with {run.returncode}")

    if "calls" in WANTED:
        print(f"== calls, {load()}", flush=True)
        run = start("calls.tanda")
        print(run.stdout.read(), end="")
        end(run)
        print(f"after: {load()}", flush=True)
    if "turns" in WANTED:
        print(f"== 60 turns a second, {load()}", flush=True)
        before = 0.0 if os.name == "nt" else used(None)
        run = start("turns.tanda", "--", str(SECONDS))
        print(run.stdout.read(), end="")
        end(run)
        print(f"processor: {used(run) - before:.2f} s in {SECONDS} s; after: {load()}", flush=True)
    if "memory" in WANTED:
        print(f"== memory, {load()}", flush=True)
        begin = time.time()
        run = start("memory.tanda")
        for line in run.stdout:
            shown = memory(run) if line.startswith("turn ") else ""
            print(f"{line.strip()}\t{shown}\t{time.time() - begin:.1f} s", flush=True)
        end(run)
