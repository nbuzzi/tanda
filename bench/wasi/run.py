"""Compares Tanda on the server directly on the system and as WebAssembly (WASI). Writes a table in Markdown.

usage: python3 bench/wasi/run.py TANDA SMALL WASM WASMTIME

TANDA is the command. SMALL and WASM are this folder built for this system and for wasm32-wasip2, from the same source. Needs wrk, on Linux,
on a computer that does nothing else:

    cargo build --release && cargo build --release --target wasm32-wasip2      # in bench/wasi

The programs are then in target/release/tanda-wasi and target/wasm32-wasip2/release/tanda-wasi.wasm.
"""
import re
import socket
import statistics
import subprocess
import sys
import tempfile
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
PORT = 8790
ADDRESS = f"127.0.0.1:{PORT}"
SECONDS, ROUNDS = 3, 3


def answers() -> bool:
    try:
        with socket.create_connection(("127.0.0.1", PORT), 1) as s:
            s.sendall(b"GET /health HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n")
            return b"200 OK" in s.recv(1000)
    except OSError:
        return False


def memory(pid: int) -> float:
    return int(re.search(r"VmRSS:\s+(\d+)", Path(f"/proc/{pid}/status").read_text())[1]) / 1024


def load(path: str) -> float:
    out = subprocess.run(["wrk", "-t2", "-c32", f"-d{SECONDS}s", f"http://{ADDRESS}{path}"], capture_output=True, text=True, check=True).stdout
    if "Non-2xx" in out:
        sys.exit(f"{path} failed: {out}")
    return float(re.search(r"Requests/sec:\s+([\d.]+)", out)[1])


def main() -> None:
    tanda, small, wasm, wasmtime = (str(Path(p).resolve()) for p in sys.argv[1:])
    folder = tempfile.mkdtemp()
    ready = f"{folder}/tanda.cwasm"
    subprocess.run([wasmtime, "compile", wasm, "-o", ready], check=True)
    run = [wasmtime, "run", "-S", "inherit-network", "--dir", f"{HERE}::/app"]
    ways = {
        "`tanda`, the command": ([tanda], str(HERE), ["--seconds", "0", f"--allow-listen={PORT}", "--"]),
        "The small host, on the system": ([small], str(HERE), []),
        "The same host as WASI, compiled before": ([*run, "--allow-precompiled", ready], "/app", []),
        "The same host as WASI, compiled at the start": ([*run, "-C", "cache=n", wasm], "/app", []),
    }
    print("| | Prints a line | First answer | Memory at rest | after the load | `/health` | `/rows` | `/work` |")
    print("|---|---|---|---|---|---|---|---|")
    for name, (command, at, options) in ways.items():
        hello = []
        for _ in range(10):
            start = time.perf_counter()
            subprocess.run([*command, f"{at}/hello.tanda"], check=True, stdout=subprocess.DEVNULL)
            hello.append(time.perf_counter() - start)
        first = []
        for _ in range(5):
            start = time.perf_counter()
            server = subprocess.Popen([*command, f"{at}/server.tanda", *options, ADDRESS], stdout=subprocess.DEVNULL)
            while not answers():
                if time.perf_counter() - start > 20:
                    server.kill()
                    sys.exit(f"{name}: no answer after 20 s")
                time.sleep(0.0005)
            first.append(time.perf_counter() - start)
            if len(first) < 5:
                server.kill()
                server.wait()
        rest = memory(server.pid)
        speed = [statistics.median(load(path) for _ in range(ROUNDS)) for path in ("/health", "/rows", "/work")]
        after = memory(server.pid)
        server.kill()
        server.wait()
        ms = [f"{statistics.median(times) * 1000:.1f} ms" for times in (hello, first)]
        print(f"| {name} | {' | '.join(ms)} | {rest:.1f} MB | {after:.1f} MB | " + " | ".join(f"{s:,.0f}/s" for s in speed) + " |", flush=True)


if __name__ == "__main__":
    main()
