#!/usr/bin/env python3
"""Measures the running time, the memory and the size of the same programs in Tanda, Python, Node.js, native Rust and native Go.

    python3 bench/speed/run.py target/release/tanda

Linux, Python 3.11 or newer and Cargo; Node.js and Go when they are there. README.md says how it works and what the numbers do not show.
"""
import argparse
import datetime
import hashlib
import json
import os
import platform
import random
import re
import resource
import shutil
import signal
import statistics
import subprocess
import sys
import tempfile
import time
import tomllib
from pathlib import Path

HERE = Path(__file__).resolve().parent
FORMAT = 1
SEED = 20260101
LEAST_RUNS = 3
SECONDS = 120  # for one run
BUILDS = 3  # timed builds of each program, with --from-source
BUILD_SECONDS = 600  # for one build
FIRST = 3  # timed runs of each program with --llvm and no kept code
LLVM = ("tanda-llvm", "tanda-llvm-release")  # they need a `clang`, and are only measured when asked for
MODES = ("tanda", "tanda-native", *LLVM)
QUIET = 0.10  # other work may use this share of the processors
SOURCES = {"tanda": "tanda/{}.tanda", "tanda-native": "tanda/{}.tanda", "tanda-llvm": "tanda/{}.tanda", "tanda-llvm-release": "tanda/{}.tanda", "python": "python/{}.py", "node": "node/{}.mjs", "rust": "rust/src/bin/{}.rs", "go": "go/{}/main.go"}
# Go builds what is here with the Go that is here: it downloads no other version of itself, and the programs need no module.
GO = {"GOTOOLCHAIN": "local", "GOPROXY": "off", "GOWORK": "off", "GOFLAGS": ""}

# name, group, what it does, files that it reads
PROGRAMS = [
    ("start", "work", "start and print one word", []),
    ("log_count", "work", "count the lines with ERROR in a log of 50,000 lines", ["app.log"]),
    ("csv_group", "work", "group a CSV of 200,000 rows by region: count, sum, revenue", ["sales.csv"]),
    ("json_csv_join", "work", "join 100,000 orders (CSV) with 20,000 customers (JSON)", ["customers.json", "orders.csv"]),
    ("rename_text", "work", "replace a name in the 200 of 300 files that have it", ["tree"]),
    ("word_freq", "work", "the 20 most frequent of 800,000 words", ["book.txt"]),
    ("json_rewrite", "work", "read a JSON file of 20 MB, change every record, write it", ["users.json"]),
    ("fib", "core", "fib(30) by recursion: 1.3 million calls", []),
    ("int_loop", "core", "5 million steps with whole numbers", []),
    ("mandelbrot", "core", "300 x 300 points with floats", []),
    ("nbody", "core", "20,000 steps of 5 bodies: fields of records in a list", []),
    ("sort_ints", "core", "make and sort 1 million whole numbers", []),
    ("map_keys", "core", "put 1 million text keys in a map and find each one", []),
    ("join_text", "core", "make 1 million short texts and join them", []),
]
WRITES = {"rename_text", "json_rewrite"}


# ---- Inputs


def make_inputs(data: Path) -> dict[str, str]:
    """Writes the inputs, the same ones each time. Gives the texts of `tree`, which has to be made again before each run."""
    draw = random.Random(SEED).random  # Of all of `random`, only this one is promised to give the same numbers in every version.

    def below(n):
        return int(draw() * n)

    def pick(items):
        return items[below(len(items))]

    def text(name, content):
        (data / name).write_text(content, encoding="utf-8", newline="\n")

    services = ["auth", "billing", "search", "mailer", "gateway"]
    levels = ["INFO"] * 14 + ["DEBUG"] * 3 + ["WARN"] * 2 + ["ERROR"]
    lines = []
    for i in range(50_000):
        clock = f"{i // 3600 % 24:02}:{i // 60 % 60:02}:{i % 60:02}"
        lines.append(f"2026-03-01T{clock}Z {pick(levels)} {pick(services)}: request {below(10**6)} took {below(900)} ms\n")
    text("app.log", "".join(lines))

    regions = ["north", "south", "east", "west", "center", "coast", "hills", "lakes", "plains", "islands", "valley", "desert"]
    rows = ["id,region,product,units,price\n"]
    for i in range(200_000):
        rows.append(f"{i + 1},{pick(regions)},P{below(1000):04},{1 + below(20)},{below(9900) / 100 + 1:.2f}\n")
    text("sales.csv", "".join(rows))

    countries = ["AR", "BR", "CL", "DE", "ES", "FR", "IT", "JP", "MX", "PE", "PT", "UY"]
    customers = [{"id": i, "name": f"Customer {i}", "country": pick(countries)} for i in range(1, 20_001)]
    text("customers.json", json.dumps(customers, indent=1))
    rows = ["id,customer,cents\n"]
    for i in range(100_000):
        rows.append(f"{i + 1},{1 + below(20_400)},{100 + below(50_000)}\n")
    text("orders.csv", "".join(rows))

    letters = "bcdfglmnprstv"
    words = sorted({"".join(pick(letters) + pick("aeiou") for _ in range(1 + below(5))) for _ in range(30_000)})
    book = []
    for i in range(800_000):
        word = words[int(len(words) * draw() ** 3)]
        book.append(word.capitalize() if i % 12 == 0 else word)
    text("book.txt", "\n".join(" ".join(book[i : i + 12]) for i in range(0, len(book), 12)) + "\n")

    users = []
    for i in range(85_000):
        name = f"{pick(words).capitalize()} {pick(words).capitalize()}"
        users.append({
            "id": i + 1, "name": name, "email": f"user{i + 1}@example.com", "active": draw() < 0.7, "score": below(100),
            "balance": below(10**6) + 0.25, "tags": [pick(words) for _ in range(3)],
            "address": {"street": f"{pick(words)} {below(999)}", "city": pick(words).capitalize(), "country": pick(countries)}, "note": None,
        })
    text("users.json", json.dumps(users, separators=(",", ":")))

    tree = {}
    for i in range(300):
        lines = []
        for n in range(120):
            call = "fetchUser" if i % 3 and n % 40 == 7 else pick(words)
            lines.append(f"  const {pick(words)}{n} = {call}({below(1000)}, \"{pick(words)}\");\n")
        tree[f"tree/part{i % 20}/file{i}.js"] = f"export function part{i}() {{\n{''.join(lines)}}}\n"
    return tree


def make_tree(data: Path, tree: dict[str, str]):
    shutil.rmtree(data / "tree", ignore_errors=True)
    for name, content in tree.items():
        path = data / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(content, encoding="utf-8", newline="\n")


def seal(path: Path) -> dict:
    """Size and SHA-256 of a file, or of the names and contents of all files in a folder."""
    if not path.exists():
        return {"bytes": 0, "sha256": None}
    files = [path] if path.is_file() else sorted(p for p in path.rglob("*") if p.is_file())
    size, total = 0, hashlib.sha256()
    for file in files:
        content = file.read_bytes()
        size += len(content)
        if file != path:
            total.update(f"{file.relative_to(path).as_posix()}\0{len(content)}\0".encode())
        total.update(content)
    return {"bytes": size, "sha256": total.hexdigest()}


# ---- The machine


def processor_time() -> tuple[int, int]:
    """Busy and all time of all processors since the start of the system. Time taken by other virtual machines counts as busy."""
    parts = [int(n) for n in Path("/proc/stat").read_text().splitlines()[0].split()[1:9]]
    return sum(parts) - parts[3] - parts[4], sum(parts)


def own_time() -> float:
    """Seconds of processor time of this program and all that it has started and waited for."""
    both = [resource.getrusage(who) for who in (resource.RUSAGE_SELF, resource.RUSAGE_CHILDREN)]
    return sum(u.ru_utime + u.ru_stime for u in both)


def others(before: tuple[int, int], own_before: float) -> float:
    """The share of all processors that other programs have used since then."""
    busy, total = (now - then for now, then in zip(processor_time(), before))
    own = (own_time() - own_before) * os.sysconf("SC_CLK_TCK")
    return round(max(0.0, busy - own) / max(1, total), 3)


def system() -> dict:
    """What the numbers depend on. No name and no address of the machine."""
    info = Path("/proc/cpuinfo").read_text()
    model = re.search(r"^model name\s*:\s*(.+)$", info, re.M)
    memory = int(re.search(r"^MemTotal:\s*(\d+)", Path("/proc/meminfo").read_text(), re.M)[1])
    release = re.search(r'^PRETTY_NAME="?([^"\n]+)', Path("/etc/os-release").read_text(), re.M)
    return {
        "processor": model[1] if model else platform.machine(),
        "cores": os.cpu_count(),
        "memory_gb": round(memory / 2**20, 1),
        "os": release[1] if release else "Linux",
        "kernel": platform.release(),
        "virtual_machine": bool(re.search(r"^flags\s*:.*\bhypervisor\b", info, re.M)),
    }


def version(*command, **more) -> str:
    done = subprocess.run([str(c) for c in command], capture_output=True, text=True, env={**os.environ, **more})
    return (done.stdout or done.stderr).strip().split("\n")[0]


def build_go(go: str):
    """All programs in Go, each one a binary in go/bin, with the settings that `go build` has by itself."""
    done = subprocess.run([go, "build", "-o", "bin/", "./..."], cwd=HERE / "go", env={**os.environ, **GO}, capture_output=True, text=True)
    if done.returncode:
        sys.exit(f"{done.stderr.strip()}\nThe programs in Go do not build with {go}. --languages without go measures the others.")


# ---- Running


class Failed(Exception):
    pass


def tanda_output(text: str, writes: bool) -> str:
    """Tanda always lists the changed files after the result. The other programs do not, so these lines are taken off before comparing."""
    lines = text.split("\n")
    while writes and lines and re.fullmatch(r"[~+] \S+( [+-]\d+)*|\.\.\. \d+ more lines.*|note: .*|", lines[-1]):
        lines.pop()
    return "\n".join(lines)


def measured(measure: str, command: list[str], out: Path, folder: Path, env: dict, seconds: int) -> list:
    """Runs a command under `measure`. Wall, user and system time in microseconds, peak memory in KiB, and what it wrote to the error
    output. What it printed is in `out`."""
    process = subprocess.Popen(
        [measure, str(out), *command], cwd=folder, env=env, text=True, stdout=subprocess.PIPE, stderr=subprocess.PIPE, start_new_session=True)
    try:
        line, errors = process.communicate(timeout=seconds)
    except subprocess.TimeoutExpired:
        os.killpg(process.pid, signal.SIGKILL)
        process.communicate()
        raise Failed(f"took more than {seconds} s") from None
    if process.returncode:
        raise Failed(f"could not be measured: {errors.strip()[:300]}")
    wall, user, kernel, peak, code = map(int, line.split())
    if code:
        raise Failed(f"exit code {code}: {errors.strip()[:300]}")
    return [wall, user, kernel, peak, errors]


def build_time(name: str, language: str, work: Path, measure: str) -> float:
    """Milliseconds to build one program again after its source changed, with the settings of the binary that is measured. What it
    needs besides is already built: the crates for Rust, the standard library for Go."""
    if language == "rust":
        # Cargo builds a program again when its file is newer than the last build, and of all the programs only that one.
        folder, binary = HERE / "rust", HERE / "rust/target/release" / name
        os.utime(HERE / SOURCES["rust"].format(name))
        command = ["cargo", "build", "--release", "--quiet", "--offline", "--locked", "--bin", name]
    else:
        # Go keeps what it compiled under the content of the source. The date of a file makes no difference to it, and a copy with
        # the same content is not compiled again. So the program is copied with one more line, a comment that no build before had:
        # Go compiles this one package, takes the standard library from its cache, and links.
        folder, binary = work / "go", work / "go/bin" / name
        (folder / name).mkdir(parents=True, exist_ok=True)
        shutil.copy(HERE / "go/go.mod", folder)
        source = (HERE / SOURCES["go"].format(name)).read_text(encoding="utf-8")
        (folder / name / "main.go").write_text(f"{source}\n// {os.urandom(8).hex()}\n", encoding="utf-8")
        command = ["go", "build", "-o", str(binary), f"./{name}"]
    before = binary.stat().st_mtime_ns if binary.exists() else None
    wall, *_ = measured(measure, command, work / "output", folder, {**os.environ, **GO}, BUILD_SECONDS)
    if not binary.exists() or binary.stat().st_mtime_ns == before:
        raise Failed("the build made no new binary")
    return wall / 1000


def build_settings() -> dict:
    """What decides how long a build takes, for the report: the profile of Cargo. `go build` has no such choice."""
    profile = tomllib.loads((HERE / "rust/Cargo.toml").read_text(encoding="utf-8")).get("profile", {}).get("release", {})
    return {"rust": "cargo build --release" + "".join(f", {key} = {json.dumps(value)}" for key, value in profile.items()), "go": "go build"}


class Bench:
    def __init__(self, work: Path, commands: dict, tree: dict[str, str]):
        self.work, self.data, self.commands, self.tree = work, work / "data", commands, tree
        self.expected = {}

    def reset(self, name: str):
        """Every run finds the same files."""
        if name in WRITES:
            for folder in (".tanda", ".ail"):
                shutil.rmtree(self.data / folder, ignore_errors=True)
            (self.data / "out.json").unlink(missing_ok=True)
        if name == "rename_text":
            make_tree(self.data, self.tree)

    def run(self, name: str, language: str, cold: bool = False) -> dict:
        """One run. Its output, and the files that it leaves, have to be those of the first run of this program. `cold` starts with a home
        folder that is empty, so that --llvm has no kept code."""
        self.reset(name)
        out = self.work / "output"
        home = self.work
        if cold:
            home = self.work / "cold"
            shutil.rmtree(home, ignore_errors=True)
            home.mkdir()
        env = {"PATH": os.environ["PATH"], "HOME": str(home), "LANG": "C.UTF-8"}
        if language in LLVM:
            env |= {"TANDA_LLVM_TIMES": "1", **{k: os.environ[k] for k in ("TANDA_CLANG",) if k in os.environ}}
        wall, user, kernel, peak, errors = measured(self.commands["measure"], self.commands[language](name), out, self.data, env, SECONDS)
        text = out.read_text(encoding="utf-8")
        if language in MODES:
            text = tanda_output(text, name in WRITES)
        got = {"output": text.rstrip("\n")}
        if name in WRITES:
            got["files"] = seal(self.data / ("tree" if name == "rename_text" else "out.json"))["sha256"]
        first = self.expected.setdefault(name, got)
        if got != first:
            if got["output"] == first["output"]:
                raise Failed("it left other files than the first program")
            raise Failed(f"the output is {got['output'][:80]!r}, and that of the first program {first['output'][:80]!r}")
        run = {"wall_ms": wall / 1000, "cpu_ms": (user + kernel) / 1000, "peak_mb": peak / 1024}
        if compile_ms := re.search(r"^llvm: compile ([0-9.]+) ms$", errors, re.M):
            run["compile_ms"] = float(compile_ms[1])
            run["run_ms"] = run["wall_ms"] - run["compile_ms"]
        return run


def plan_runs(times: dict, runs: int, seconds: float) -> dict:
    """How often each one runs. When the time is not enough, those that take the most lose runs first, down to 3."""
    plan = dict.fromkeys(times, runs)
    while sum(times[k] * n for k, n in plan.items()) > seconds:
        more = [k for k, n in plan.items() if n > LEAST_RUNS]
        if not more:
            break
        plan[max(more, key=lambda k: times[k] * plan[k])] -= 1
    return plan


def order(plan: dict, seed: int) -> list:
    """Rounds in random order. Those with fewer runs are spread over all rounds."""
    shuffle, rounds, out = random.Random(seed).shuffle, max(plan.values()), []
    for r in range(rounds):
        turn = [k for k, n in plan.items() if (r + 1) * n // rounds > r * n // rounds]
        shuffle(turn)
        out += turn
    return out


def spread(values: list[float]) -> dict:
    low, middle, high = statistics.quantiles(values, n=4, method="inclusive") if len(values) > 1 else values * 3
    names = {"median": middle, "min": min(values), "q1": low, "q3": high, "max": max(values)}
    return {k: round(v, 2) for k, v in names.items()}


def source_size(path: Path) -> dict:
    """Without empty lines and lines that are only a comment."""
    lines = [line.rstrip() for line in path.read_text(encoding="utf-8").splitlines()]
    lines = [line for line in lines if line.strip() and not line.strip().startswith(("//", "#!", "# "))]
    return {"source_lines": len(lines), "source_bytes": sum(len(line.encode()) + 1 for line in lines)}


# ---- The whole


def arguments():
    p = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    p.add_argument("tanda", type=Path, help="the binary of the language")
    p.add_argument("--ending", default=".tanda", help="ending that the binary wants for its programs (default .tanda)")
    p.add_argument("--only", help="only these programs: fib,start")
    p.add_argument("--languages", help="only these: tanda,python,node,rust,go; tanda-native, tanda-llvm and tanda-llvm-release are measured apart too")
    p.add_argument("--runs", type=int, default=10, help="counted runs of each program in each language (default 10)")
    p.add_argument("--minutes", type=float, default=8, help="for all counted runs together; slow programs run less often to fit (default 8)")
    p.add_argument("--out", type=Path, default=HERE / "results.json")
    p.add_argument("--work", type=Path, help="folder for inputs, on the disk to measure (default: a temporary one, removed at the end)")
    p.add_argument("--preliminary", action="store_true", help="mark the results as not those of a release")
    p.add_argument("--allow-busy", action="store_true", help="measure on a busy machine too; the results say so")
    p.add_argument("--from-source", action="store_true", help=f"also measure, for Rust and Go, how long one program takes to build, {BUILDS} times each")
    p.add_argument("--check", action="store_true", help="run everything once and only compare the outputs")
    args = p.parse_args()
    if args.runs < LEAST_RUNS:
        p.error(f"--runs has to be at least {LEAST_RUNS}")
    if not args.tanda.is_file():
        p.error(f"there is no file {args.tanda}")
    return args


def main():
    args = arguments()
    if not sys.platform.startswith("linux") or sys.maxsize < 2**32:
        sys.exit("run.py reads /proc and the resource usage of 64-bit Linux, and works only there")
    if not shutil.which("cargo"):
        sys.exit("run.py needs cargo, for the native programs and for the tool that measures")

    signal.signal(signal.SIGTERM, lambda *_: sys.exit(143))  # so that the temporary folder goes away
    before, own = processor_time(), own_time()
    time.sleep(3)
    load = {"others_before": others(before, own), "load_average_before": round(os.getloadavg()[0], 1)}
    if not args.check and load["others_before"] > QUIET:
        print(f"Other programs use {load['others_before']:.0%} of the processors; up to {QUIET:.0%} is quiet.")
        if not args.allow_busy:
            sys.exit("Nothing was measured. Wait, or use --allow-busy, which marks the results.")

    subprocess.run(["cargo", "build", "--release", "--quiet"], cwd=HERE / "rust", check=True)
    native = HERE / "rust/target/release"
    work = Path(tempfile.mkdtemp(prefix="tanda-speed-", dir=args.work))
    try:
        results = measure_all(args, work, native, load)
    finally:
        shutil.rmtree(work, ignore_errors=True)
    if results is None:
        return
    args.out.write_text(json.dumps(results, indent=1, ensure_ascii=False) + "\n", encoding="utf-8")
    print(f"{args.out}: " + ("quiet machine" if results["quiet"] else "NOT a quiet machine, and the results say so"))


def measure_all(args, work: Path, native: Path, load: dict):
    (work / "data").mkdir()
    (work / "tanda").mkdir()
    for path in (HERE / "tanda").glob("*.tanda"):
        shutil.copy(path, work / "tanda" / (path.stem + args.ending))
    binary, node, go = str(args.tanda.resolve()), shutil.which("node"), shutil.which("go")
    commands = {
        "python": lambda name: [sys.executable, str(HERE / "python" / f"{name}.py")],
        "tanda": lambda name: [binary, str(work / "tanda" / (name + args.ending))],
        "tanda-native": lambda name: [binary, "--native", str(work / "tanda" / (name + args.ending))],
        "tanda-llvm": lambda name: [binary, "--llvm", str(work / "tanda" / (name + args.ending))],
        "tanda-llvm-release": lambda name: [binary, "--llvm", "--release", str(work / "tanda" / (name + args.ending))],
        "node": lambda name: [node, str(HERE / "node" / f"{name}.mjs")],
        "rust": lambda name: [str(native / name)],
        "go": lambda name: [str(HERE / "go/bin" / name)],
        "measure": str(native / "measure"),
    }
    tanda_ver = version(binary, "--version").split()[-1]
    versions = {"tanda": tanda_ver, "tanda-native": tanda_ver, "python": platform.python_version(), "rust": version("rustc", "--version").split()[1]}
    # Only when they are asked for: they need a `clang`.
    if asked := [k for k in LLVM if args.languages and k in args.languages.split(",")]:
        versions |= dict.fromkeys(asked, tanda_ver)
        versions["clang"] = version(os.environ.get("TANDA_CLANG") or "clang", "--version").split("version ")[1].split()[0]
    if node:
        versions["node"] = version(node, "--version").lstrip("v")
    if go:
        versions["go"] = version(go, "env", "GOVERSION", **GO).removeprefix("go")
    # The first one gives the expected output, so Python comes first.
    languages = [k for k in ("python", *MODES, "node", "rust", "go") if k in versions]
    if args.languages:
        languages = [k for k in languages if k in args.languages.split(",")]
    if "go" in languages:
        build_go(go)
    programs = [p for p in PROGRAMS if not args.only or p[0] in args.only.split(",")]
    if not languages or not programs:
        sys.exit("no such language or program, or it is not installed")

    print("inputs", flush=True)
    tree = make_inputs(work / "data")
    make_tree(work / "data", tree)
    inputs = {name: seal(work / "data" / name) for p in programs for name in p[3]}
    bench = Bench(work, commands, tree)

    # The warm-up: it fills the cache of the disk, compares the outputs and says how long each one takes.
    times, broken = {}, {}
    for name, *_ in programs:
        for language in languages:
            start = time.monotonic()
            try:
                run = bench.run(name, language)
                times[name, language] = time.monotonic() - start
                print(f"  {name:14}{language:8}{run['wall_ms']:10.1f} ms", flush=True)
            except Failed as error:
                broken[name, language] = str(error)
                print(f"  {name:14}{language:8} FAILED: {error}", flush=True)
    if args.check:
        print(f"{len(times)} of {len(times) + len(broken)} are right")
        if broken:
            sys.exit(1)
        return None
    if not times:
        sys.exit("nothing works")

    plan = plan_runs(times, args.runs, args.minutes * 60)
    turns = order(plan, SEED)
    print(f"{len(turns)} runs, about {sum(times[k] for k in turns) / 60:.1f} minutes", flush=True)
    counted = {k: [] for k in plan}
    before, own = processor_time(), own_time()
    for name, language in turns:
        if (name, language) in broken:
            continue
        try:
            counted[name, language].append(bench.run(name, language))
        except Failed as error:
            broken[name, language] = str(error)
            print(f"  {name} {language} FAILED: {error}", flush=True)

    # The builds come after all runs and in rounds too. They are no part of --minutes.
    builds, unbuilt = {}, {}
    if args.from_source:
        waits = [(name, language) for name, language in plan if language in ("rust", "go") and (name, language) not in broken]
        print(f"{len(waits) * BUILDS} builds", flush=True)
        for name, language in order(dict.fromkeys(waits, BUILDS), SEED):
            if (name, language) in unbuilt:
                continue
            try:
                builds.setdefault((name, language), []).append(build_time(name, language, work, commands["measure"]))
            except Failed as error:
                unbuilt[name, language] = str(error)
                print(f"  {name} {language} build FAILED: {error}", flush=True)
    # What a first run with --llvm costs, when clang has to make the code. These are no part of --minutes either.
    first, firstless = {}, {}
    cold = [(name, language) for name, language in plan if language in LLVM and (name, language) not in broken]
    if cold:
        print(f"{len(cold) * FIRST} first runs", flush=True)
    for name, language in order(dict.fromkeys(cold, FIRST), SEED):
        if (name, language) in firstless:
            continue
        try:
            first.setdefault((name, language), []).append(bench.run(name, language, cold=True)["wall_ms"])
        except Failed as error:
            firstless[name, language] = str(error)
            print(f"  {name} {language} first run FAILED: {error}", flush=True)
    load |= {"others_during": others(before, own), "load_average_after": round(os.getloadavg()[0], 1)}

    def result(name, language):
        size = source_size(HERE / SOURCES[language].format(name))
        if (name, language) in broken:
            return {"error": broken[name, language], **size}
        runs = counted[name, language]
        times = {what: spread([r[what] for r in runs]) for what in ("wall_ms", "cpu_ms", "compile_ms", "run_ms") if what in runs[0]}
        if (name, language) in unbuilt:
            times["build_error"] = unbuilt[name, language]
        elif (name, language) in builds:
            times["build_ms"] = spread(builds[name, language])
        if (name, language) in firstless:
            times["first_error"] = firstless[name, language]
        elif (name, language) in first:
            times["first_ms"] = spread(first[name, language])
        return {"runs": len(runs), **times, "peak_mb": round(statistics.median(r["peak_mb"] for r in runs), 1), **size}

    return {
        "format": FORMAT,
        "preliminary": args.preliminary,
        "quiet": max(load["others_before"], load["others_during"]) <= QUIET,
        "date": datetime.datetime.now(datetime.timezone.utc).date().isoformat(),
        "system": system(),
        "load": load,
        "versions": versions,
        "tanda_binary_mb": round(args.tanda.stat().st_size / 2**20, 1),
        "settings": {
            "runs": args.runs, "least_runs": LEAST_RUNS, "warm_up_runs": 1, "minutes": args.minutes, "seed": SEED,
            **({"build_runs": BUILDS, "build_settings": build_settings()} if args.from_source else {}),
            **({"first_runs": FIRST} if cold else {}),
        },
        "inputs": inputs,
        "programs": [
            {"name": name, "group": group, "about": about, "languages": {k: result(name, k) for k in languages}}
            for name, group, about, _ in programs
        ],
    }


if __name__ == "__main__":
    main()
