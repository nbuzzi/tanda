"""Compare one warmed-up JSON route over loopback. Run with the documented dependencies."""
import argparse
import http.client
import importlib.metadata
import json
import platform
import random
import socket
import statistics
import subprocess
import sys
import time
from datetime import date
from pathlib import Path

ROOT = Path(__file__).resolve().parent


def request(port):
    started = time.perf_counter_ns()
    with_client = http.client.HTTPConnection("127.0.0.1", port, timeout=3)
    try:
        with_client.request("GET", "/health", headers={"Connection": "close"})
        response = with_client.getresponse()
        body = response.read()
        elapsed_ms = (time.perf_counter_ns() - started) / 1_000_000
        if response.status != 200 or body != b'{"ok":true}':
            raise ValueError(f"unexpected response: HTTP {response.status} {body!r}")
        return elapsed_ms
    finally:
        with_client.close()


def start(command):
    with socket.socket() as reserve:
        reserve.bind(("127.0.0.1", 0))
        port = reserve.getsockname()[1]
    process = subprocess.Popen(command(port), cwd=ROOT, stdout=subprocess.DEVNULL)
    try:
        for _ in range(100):
            if process.poll() is not None:
                raise RuntimeError(f"server exited: {command(port)!r}")
            try:
                request(port)
                return process, port
            except OSError:
                time.sleep(0.05)
        raise RuntimeError(f"server never became ready: {command(port)!r}")
    except BaseException:
        stop(process)
        raise


def stop(process):
    if process.poll() is None:
        process.terminate()
        try:
            process.wait(timeout=5)
        except subprocess.TimeoutExpired:
            process.kill()
            process.wait()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--tanda", type=Path, required=True)
    parser.add_argument("--rounds", type=int, default=5)
    parser.add_argument("--requests", type=int, default=500)
    parser.add_argument("--warmup", type=int, default=200)
    parser.add_argument("--out", type=Path, required=True)
    options = parser.parse_args()
    if min(options.rounds, options.requests, options.warmup) < 1:
        parser.error("rounds, requests, and warmup must be positive")

    tanda = str(options.tanda.resolve())
    run_version = lambda command: subprocess.check_output(command, cwd=ROOT, text=True).strip()
    versions = {
        "Tanda": run_version([tanda, "--version"]).removeprefix("tanda "),
        "Express": run_version(["node", "-p", "require('express/package.json').version"]),
        "FastAPI": importlib.metadata.version("fastapi"),
    }
    commands = {
        "Tanda": lambda port: [tanda, "server.tanda", f"--allow-listen=127.0.0.1:{port}", "--seconds", "0", "--", str(port)],
        "Express": lambda port: ["node", "express.mjs", str(port)],
        "FastAPI": lambda port: [
            sys.executable, "-m", "uvicorn", "api:app", "--host", "127.0.0.1", "--port", str(port), "--no-access-log",
        ],
    }
    servers = {}
    try:
        for name, command in commands.items():
            servers[name] = start(command)
            for _ in range(options.warmup):
                request(servers[name][1])
        samples = {name: [] for name in servers}
        rates = {name: [] for name in servers}
        order = list(servers)
        rng = random.Random(37)
        for _ in range(options.rounds):
            rng.shuffle(order)
            for name in order:
                started = time.perf_counter()
                batch = [request(servers[name][1]) for _ in range(options.requests)]
                rates[name].append(options.requests / (time.perf_counter() - started))
                samples[name].extend(batch)
    finally:
        for process, _ in servers.values():
            stop(process)

    cpu = next(
        (line.split(":", 1)[1].strip() for line in Path("/proc/cpuinfo").read_text().splitlines()
         if line.startswith("model name")),
        platform.machine(),
    ) if Path("/proc/cpuinfo").is_file() else platform.machine()
    system = platform.freedesktop_os_release().get("PRETTY_NAME", platform.system()) if sys.platform == "linux" else platform.system()
    report = {
        "date": date.today().isoformat(),
        "system": system,
        "cpu": cpu,
        "node": run_version(["node", "--version"]),
        "python": platform.python_version(),
        "uvicorn": importlib.metadata.version("uvicorn"),
        "rounds": options.rounds,
        "requestsPerRound": options.requests,
        "warmup": options.warmup,
        "results": [{
            "name": name,
            "version": versions[name],
            "medianMs": round(statistics.median(samples[name]), 3),
            "p95Ms": round(sorted(samples[name])[(len(samples[name]) * 95 + 99) // 100 - 1], 3),
            "requestsPerSecond": round(statistics.median(rates[name])),
        } for name in versions],
    }
    options.out.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")


if __name__ == "__main__":
    main()
