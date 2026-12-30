#!/usr/bin/env python3
"""How many requests `web_serve` answers, and how long one takes, without and with `--workers`.

    python3 bench/serve/run.py --tanda after=target/release/tanda [--tanda before=PATH_OF_AN_OLDER_BUILD]

Writes results.json and the table of README.md. Each client keeps one connection and asks again as soon as it has its answer.
"""
import argparse, asyncio, json, multiprocessing, os, platform, subprocess, sys, tempfile, time
from pathlib import Path

HERE = Path(__file__).resolve().parent
APP = """needs listen
@get("/small") fn small() -> Int { 1 }
@get("/compute") fn compute() -> Int { let mut s = 0; for i in 0..100000 { s = (s + i * i) % 1000003; } s }
@get("/wait") fn pause() -> Int { wait(0.01); 1 }
@get("/hash") fn hash() -> Int { password_hash("a password of a visitor").len() }
@get("/alone") fn alone() -> Int { rate_limit("k", 1000000000, 60); 1 }
web_serve("127.0.0.1:0")
"""
# name, what is asked, clients
CASES = [
    ("a handler that does nothing", ["/small"], 64),
    ("a handler that computes", ["/compute"], 32),
    ("a handler that waits 10 ms", ["/wait"], 32),
    ("password_hash", ["/hash"], 16),
    ("waits, and 1 of 10 runs alone", ["/wait"] * 9 + ["/alone"], 32),
    ("a quick request beside others that wait", ["/wait", "/small"], 32),
]
WORKERS = [1, 4, 12]


async def client(port, paths, at, until, times):
    reader, writer = await asyncio.open_connection("127.0.0.1", port)
    while time.monotonic() < until:
        path = paths[at % len(paths)]
        at += 1
        began = time.perf_counter()
        writer.write(f"GET {path} HTTP/1.1\r\nHost: a\r\n\r\n".encode())
        head = await reader.readuntil(b"\r\n\r\n")
        if not head.startswith(b"HTTP/1.1 200 "):
            raise SystemExit(f"{path}: {head[:80]!r}")
        length = int(head.lower().split(b"content-length:")[1].split(b"\r\n")[0])
        await reader.readexactly(length)
        times.append((path, time.perf_counter() - began))
    writer.close()


def load(port, paths, first, clients, seconds, back):
    async def all_of_them():
        times = []
        until = time.monotonic() + seconds
        await asyncio.gather(*(client(port, paths, first + i, until, times) for i in range(clients)))
        return times

    back.put(asyncio.run(all_of_them()))


def measure(port, paths, clients, seconds):
    processes = min(4, clients)
    back = multiprocessing.Queue()
    all_of_them = [
        multiprocessing.Process(target=load, args=(port, paths, i, clients // processes, seconds, back))
        for i in range(processes)
    ]
    for one in all_of_them:
        one.start()
    times = [t for _ in all_of_them for t in back.get(timeout=seconds + 60)]
    for one in all_of_them:
        one.join()
    return times


def percentile(sorted_times, part):
    return round(sorted_times[min(len(sorted_times) - 1, int(len(sorted_times) * part))] * 1000, 2)


def serve(tanda, app, workers):
    options = ["--workers", str(workers)] if workers > 1 else []
    command = [tanda, "--allow-listen=127.0.0.1:0", "--seconds", "0", *options, str(app)]
    server = subprocess.Popen(command, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, cwd=app.parent, text=True)
    line = server.stdout.readline()
    if not line.startswith("listening "):
        server.kill()
        raise SystemExit(f"{tanda}: {line!r}")
    return server, int(line.rsplit(":", 1)[1])


def processor_seconds(server):
    """What the server has used of processors up to now. It says more than the clock on a computer that others use. Linux only."""
    try:
        fields = Path(f"/proc/{server.pid}/stat").read_text().rsplit(")", 1)[1].split()
    except OSError:
        return 0.0
    return (int(fields[11]) + int(fields[12])) / os.sysconf("SC_CLK_TCK")


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--tanda", action="append", required=True, metavar="NAME=PATH")
    parser.add_argument("--seconds", type=float, default=5)
    parser.add_argument("--rounds", type=int, default=3)
    parser.add_argument("--only", default="", help="only the cases with this in their name; writes nothing")
    args = parser.parse_args()
    builds = [one.split("=", 1) for one in args.tanda]
    rows = []
    with tempfile.TemporaryDirectory() as folder:
        app = Path(folder) / "app.tanda"
        app.write_text(APP)
        load_before = os.getloadavg()[0]
        # A build without the option can only be asked one at a time.
        setups = [(name, path, workers) for name, path in builds for workers in (WORKERS if name == builds[0][0] else [1])]
        for case, paths, clients in [one for one in CASES if args.only in one[0]]:
            rounds = [[] for _ in setups]
            used = [[] for _ in setups]
            # Round by round and not build by build, so that a computer that gets busy or quiet meanwhile does so for all of them.
            for turn in range(args.rounds):
                order = list(enumerate(setups))
                for at, (_, path, workers) in order if turn % 2 == 0 else order[::-1]:
                    server, port = serve(os.path.abspath(path), app, workers)
                    try:
                        rounds[at].append(measure(port, paths, clients, args.seconds))
                        used[at].append(processor_seconds(server) / max(1, len(rounds[at][-1])) * 1e6)
                    finally:
                        server.kill()
                        server.wait()
            for (name, _, workers), all_rounds, costs in zip(setups, rounds, used):
                # The round in the middle by how many it answered
                times = sorted(all_rounds, key=len)[len(all_rounds) // 2]
                row = {"case": case, "build": name, "workers": workers, "clients": clients,
                       "per_second": round(len(times) / args.seconds),
                       "rounds_per_second": [round(len(r) / args.seconds) for r in all_rounds]}
                shown = paths[-1:] if case.startswith("a quick") else sorted(set(paths))
                of = sorted(t for p, t in times if p in shown)
                row.update(p50_ms=percentile(of, 0.5), p99_ms=percentile(of, 0.99), processor_us=round(sorted(costs)[len(costs) // 2], 1))
                rows.append(row)
                print(row, file=sys.stderr)
        results = {"processors": os.cpu_count(), "system": platform.system(), "machine": platform.machine(),
                   "seconds": args.seconds, "rounds": args.rounds,
                   "load_before": round(load_before, 1), "load_after": round(os.getloadavg()[0], 1), "rows": rows}
    if args.only:
        return
    (HERE / "results.json").write_text(json.dumps(results, indent=1) + "\n")
    write_table(results)


def write_table(results):
    lines = [
        f"{results['processors']} processors, {results['system']} {results['machine']}. Each number is the middle one of "
        f"{results['rounds']} rounds of {results['seconds']:g} s. The load of the computer was {results['load_before']} before "
        f"and {results['load_after']} after.",
        "",
        "| Case | Clients | Build | Workers | Requests per second | p50 ms | p99 ms | Processor µs per request |",
        "|---|---:|---|---:|---:|---:|---:|---:|",
    ]
    lines += [
        f"| {r['case']} | {r['clients']} | {r['build']} | {r['workers']} | {r['per_second']} | {r['p50_ms']} | {r['p99_ms']} | {r['processor_us']} |"
        for r in results["rows"]
    ]
    readme = HERE / "README.md"
    text = readme.read_text(encoding="utf-8")
    start, end = "<!-- table -->\n", "<!-- end -->\n"
    before, rest = text.split(start)
    readme.write_text(before + start + "\n".join(lines) + "\n" + end + rest.split(end)[1], encoding="utf-8")


if __name__ == "__main__":
    main()
