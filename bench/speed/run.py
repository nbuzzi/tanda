#!/usr/bin/env python3
"""Measures the running time, the memory and the size of the same programs in Tanda, Python, Rust and the other languages that are installed.

    python3 bench/speed/run.py target/release/tanda

64-bit Linux or Windows, Python 3.10 or newer and Cargo. README.md says how it works and what the numbers do not show.
"""
import argparse
import datetime
import hashlib
import json
import os
import random
import re
import shutil
import signal
import statistics
import subprocess
import sys
import tempfile
import time
from pathlib import Path

import machine
from languages import LANGUAGES, DoesNotBuild, LeftOut

HERE = Path(__file__).resolve().parent
FORMAT = 1
SEED = 20260101
LEAST_RUNS = 3
SECONDS = 120  # for one run
QUIET = 0.10  # other work may use this share of the processors

# name, group, what it does, files that it reads, the program that it runs when that has another name, and its arguments
PROGRAMS = [
    ("start", "work", "start and print one word", []),
    ("log_count", "work", "count the lines with ERROR in a log of 50,000 lines", ["app.log"]),
    ("csv_group", "work", "group a CSV of 200,000 rows by region: count, sum, revenue", ["sales.csv"]),
    ("json_csv_join", "work", "join 100,000 orders (CSV) with 20,000 customers (JSON)", ["customers.json", "orders.csv"]),
    ("rename_text", "work", "replace a name in the 200 of 300 files that have it", ["tree"]),
    ("word_freq", "work", "the 20 most frequent of 800,000 words", ["book.txt"]),
    ("json_rewrite", "work", "read a JSON file of 20 MB, change every record, write it", ["users.json"]),
    ("fib", "core", "fib(30) by recursion: 2.7 million calls", [], "fib", 30),
    ("int_loop", "core", "5 million steps with whole numbers", [], "int_loop", 5_000_000),
    ("mandelbrot", "core", "300 x 300 points with floats", [], "mandelbrot", 300),
    ("nbody", "core", "20,000 steps of 5 bodies: fields of records in a list", [], "nbody", 20_000),
    ("sort_ints", "core", "make and sort 1 million whole numbers", []),
    ("map_keys", "core", "put 1 million text keys in a map and find each one", []),
    ("join_text", "core", "make 1 million short texts and join them", []),
    # The same programs with more work, so that the start of the process does not hide the difference.
    ("fib_long", "long", "fib(38) by recursion: 126 million calls", [], "fib", 38),
    ("int_loop_long", "long", "100 million steps with whole numbers", [], "int_loop", 100_000_000),
    ("mandelbrot_long", "long", "1,500 x 1,500 points with floats", [], "mandelbrot", 1500),
    ("nbody_long", "long", "1 million steps of 5 bodies: fields of records in a list", [], "nbody", 1_000_000),
]
PROGRAMS = [(name, group, about, reads, more[0] if more else name, [str(n) for n in more[1:]]) for name, group, about, reads, *more in PROGRAMS]
WRITES = {"rename_text", "json_rewrite"}
MEASURE = str(HERE / "rust/target/release" / ("measure.exe" if machine.WINDOWS else "measure"))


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
    machine.remove(data / "tree")
    for name, content in tree.items():
        path = data / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(content, encoding="utf-8", newline="\n")


def seal(path: Path) -> dict:
    """Size and SHA-256 of a file, or of the names and contents of all files in a folder."""
    if not path.exists():
        return {"bytes": 0, "sha256": None}
    files = [path] if path.is_file() else sorted((p for p in path.rglob("*") if p.is_file()), key=lambda p: p.as_posix())
    size, total = 0, hashlib.sha256()
    for file in files:
        content = file.read_bytes()
        size += len(content)
        if file != path:
            total.update(f"{file.relative_to(path).as_posix()}\0{len(content)}\0".encode())
        total.update(content)
    return {"bytes": size, "sha256": total.hexdigest()}


# ---- Running


class Failed(Exception):
    pass


def tanda_output(text: str, writes: bool) -> str:
    """Tanda always lists the changed files after the result. The other programs do not, so these lines are taken off before comparing."""
    lines = text.split("\n")
    while writes and lines and re.fullmatch(r"[~+] \S+( [+-]\d+)*|\.\.\. \d+ more lines.*|note: .*|", lines[-1]):
        lines.pop()
    return "\n".join(lines)


class Bench:
    def __init__(self, work: Path, languages: dict, tree: dict[str, str]):
        self.work, self.data, self.languages, self.tree = work, work / "data", languages, tree
        self.env = machine.environment(work)
        self.programs = {name: (source, args) for name, _, _, _, source, args in PROGRAMS}
        self.expected = {}

    def reset(self, name: str):
        """Every run finds the same files."""
        if name in WRITES:
            for folder in (".tanda", ".ail"):
                machine.remove(self.data / folder)
            (self.data / "out.json").unlink(missing_ok=True)
        if name == "rename_text":
            make_tree(self.data, self.tree)

    def run(self, name: str, language: str) -> dict:
        """One run. Its output, and the files that it leaves, have to be those of the first run of this program."""
        self.reset(name)
        out = self.work / "output"
        process = subprocess.Popen(
            [MEASURE, str(out), *self.languages[language].command(*self.programs[name])], cwd=self.data, env=self.env,
            text=True, encoding="utf-8", errors="replace", stdout=subprocess.PIPE, stderr=subprocess.PIPE, start_new_session=not machine.WINDOWS)
        try:
            line, errors = process.communicate(timeout=SECONDS)
        except subprocess.TimeoutExpired:
            if machine.WINDOWS:
                subprocess.run(["taskkill", "/F", "/T", "/PID", str(process.pid)], capture_output=True)
            else:
                os.killpg(process.pid, signal.SIGKILL)
            process.communicate()
            raise Failed(f"took more than {SECONDS} s") from None
        if process.returncode:
            raise Failed(f"could not be measured: {errors.strip()[:300]}")
        wall, cpu, peak, code = map(int, line.split())
        if code:
            raise Failed(f"exit code {code}: {errors.strip()[:300]}")
        text = out.read_text(encoding="utf-8", errors="replace")
        if language.startswith("tanda"):
            text = tanda_output(text, name in WRITES)
        got = {"output": text.rstrip("\n")}
        if name in WRITES:
            got["files"] = seal(self.data / ("tree" if name == "rename_text" else "out.json"))["sha256"]
        first = self.expected.setdefault(name, got)
        if got != first:
            if got["output"] == first["output"]:
                raise Failed("it left other files than the first program")
            raise Failed(f"the output is {got['output'][:80]!r}, and that of the first program {first['output'][:80]!r}")
        return {"wall_ms": wall / 1000, "cpu_ms": cpu / 1000, "peak_mb": peak / 1024}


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


def source_size(paths: list[Path], comment: str) -> dict:
    """Without empty lines and lines that are only a comment."""
    lines = [line.rstrip() for path in paths for line in path.read_text(encoding="utf-8").splitlines()]
    lines = [line for line in lines if line.strip() and not line.strip().startswith((comment, "#!"))]
    return {"source_lines": len(lines), "source_bytes": sum(len(line.encode()) + 1 for line in lines)}


# ---- The whole


def arguments():
    p = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    p.add_argument("tanda", type=Path, help="the binary of the language")
    p.add_argument("--only", help="only these programs: fib,start")
    p.add_argument("--languages", help="only these: " + ",".join(LANGUAGES))
    p.add_argument("--native", action="store_true", help="also measure `tanda --native`, as a language of its own")
    p.add_argument("--runs", type=int, default=10, help="counted runs of each program in each language (default 10)")
    p.add_argument("--minutes", type=float, default=30, help="for all counted runs together; slow programs run less often to fit (default 30)")
    p.add_argument("--out", type=Path, default=HERE / "results.json")
    p.add_argument("--work", type=Path, help="folder for inputs, on the disk to measure (default: a temporary one, removed at the end)")
    p.add_argument("--preliminary", action="store_true", help="mark the results as not those of a release")
    p.add_argument("--allow-busy", action="store_true", help="measure on a busy machine too; the results say so")
    p.add_argument("--check", action="store_true", help="run everything once and only compare the outputs")
    args = p.parse_args()
    args.only = args.only.split(",") if args.only else [name for name, *_ in PROGRAMS]
    args.languages = args.languages.split(",") if args.languages else [k for k in LANGUAGES if k != "tanda_native"]
    if args.native and "tanda_native" not in args.languages:
        args.languages.append("tanda_native")
    for given, known, what in ((args.only, [name for name, *_ in PROGRAMS], "program"), (args.languages, LANGUAGES, "language")):
        if unknown := [name for name in given if name not in known]:
            p.error(f"there is no {what} {unknown[0]}; there are {', '.join(known)}")
    if args.runs < LEAST_RUNS:
        p.error(f"--runs has to be at least {LEAST_RUNS}")
    if not args.tanda.is_file():
        p.error(f"there is no file {args.tanda}")
    return args


def prepare(args, work: Path) -> tuple[dict, dict, dict, dict]:
    """Finds the languages and builds the programs. Nothing of this is counted.

    Gives the languages, those that are left out with the reason, and the same of single programs; and the programs that do not build."""
    languages, missing, skipped, broken = {}, {}, {}, {}
    for key, kind in LANGUAGES.items():
        if key not in args.languages:
            continue
        try:
            languages[key] = kind(args.tanda, work)
        except LeftOut as reason:
            missing[key] = str(reason)
            print(f"  {key} is left out: {reason}", flush=True)
            continue
        print(f"  {key} {languages[key].version}", flush=True)
        built = {}
        for name, _, _, _, source, _ in PROGRAMS:
            if name not in args.only:
                continue
            if source not in built:
                built[source] = None
                try:
                    languages[key].build(source)
                except (LeftOut, DoesNotBuild) as reason:
                    built[source] = reason
                    print(f"  {source} in {key}{' is left out' if isinstance(reason, LeftOut) else ''}: {reason}", flush=True)
            if built[source]:
                (skipped if isinstance(built[source], LeftOut) else broken)[name, key] = str(built[source])
    return languages, missing, skipped, broken


def main():
    args = arguments()
    if not machine.supported():
        sys.exit("run.py works on 64-bit Linux, and on Windows with an x86-64 processor")
    if not shutil.which("cargo"):
        sys.exit("run.py needs cargo, for the native programs and for the tool that measures")

    signal.signal(signal.SIGTERM, lambda *_: sys.exit(143))  # so that the temporary folder goes away
    look = machine.Load()
    time.sleep(3)
    load = {"others_before": look.others(), "load_average_before": machine.load_average()}
    if not args.check and load["others_before"] > QUIET:
        print(f"Other programs use {load['others_before']:.0%} of the processors; up to {QUIET:.0%} is quiet.")
        if not args.allow_busy:
            sys.exit("Nothing was measured. Wait, or use --allow-busy, which marks the results.")

    subprocess.run(["cargo", "build", "--release", "--locked", "--quiet", "--bin", "measure"], cwd=HERE / "rust", check=True)
    work = Path(tempfile.mkdtemp(prefix="tanda-speed-", dir=args.work)).resolve()
    try:
        results = measure_all(args, work, load)
    finally:
        machine.remove(work)
    if results is None:
        return
    args.out.write_text(json.dumps(results, indent=1, ensure_ascii=False) + "\n", encoding="utf-8", newline="\n")
    print(f"{args.out}: " + ("quiet machine" if results["quiet"] else "NOT a quiet machine, and the results say so"))


def measure_all(args, work: Path, load: dict):
    (work / "data").mkdir()
    print("languages", flush=True)
    languages, missing, skipped, broken = prepare(args, work)
    programs = [p for p in PROGRAMS if p[0] in args.only]
    if not languages:
        sys.exit("none of these languages is installed")

    print("inputs", flush=True)
    tree = make_inputs(work / "data")
    make_tree(work / "data", tree)
    inputs = {name: seal(work / "data" / name) for p in programs for name in p[3]}
    bench = Bench(work, languages, tree)

    # The warm-up: it fills the cache of the disk, compares the outputs and says how long each one takes.
    times = {}
    for name, *_ in programs:
        for language in languages:
            if (name, language) in skipped or (name, language) in broken:
                continue
            start = time.monotonic()
            try:
                run = bench.run(name, language)
                times[name, language] = time.monotonic() - start
                print(f"  {name:17}{language:13}" + ("the same" if args.check else f"{run['wall_ms']:10.1f} ms"), flush=True)
            except Failed as error:
                broken[name, language] = str(error)
                print(f"  {name:17}{language:13}FAILED: {error}", flush=True)
    if args.check:
        print(f"{len(times)} of {len(times) + len(broken)} are right, {len(skipped)} left out, {len(missing)} languages left out")
        if broken:
            sys.exit(1)
        return None
    if not times:
        sys.exit("nothing works")

    plan = plan_runs(times, args.runs, args.minutes * 60)
    turns = order(plan, SEED)
    print(f"{len(turns)} runs, about {sum(times[k] for k in turns) / 60:.1f} minutes", flush=True)
    counted = {k: [] for k in plan}
    look = machine.Load()
    for name, language in turns:
        if (name, language) in broken:
            continue
        try:
            run = bench.run(name, language)
            counted[name, language].append(run)
            look.ran(run["cpu_ms"])
        except Failed as error:
            broken[name, language] = str(error)
            print(f"  {name} {language} FAILED: {error}", flush=True)
    load |= {"others_during": look.others(), "load_average_after": machine.load_average()}

    def result(name, source, language):
        if (name, language) in skipped:
            return {"left_out": skipped[name, language]}
        size = source_size(languages[language].sources(source), languages[language].comment)
        if (name, language) in broken:
            return {"error": broken[name, language], **size}
        runs = counted[name, language]
        times = {what: spread([r[what] for r in runs]) for what in ("wall_ms", "cpu_ms")}
        return {"runs": len(runs), **times, "peak_mb": round(statistics.median(r["peak_mb"] for r in runs), 1), **size}

    return {
        "format": FORMAT,
        "preliminary": args.preliminary,
        "quiet": max(load["others_before"], load["others_during"]) <= QUIET,
        "date": datetime.datetime.now(datetime.timezone.utc).date().isoformat(),
        "system": machine.system(),
        "load": load,
        "versions": {key: language.version for key, language in languages.items()},
        "options": {key: language.options for key, language in languages.items()},
        "left_out": missing,
        "tanda_binary_mb": round(args.tanda.stat().st_size / 2**20, 1),
        "settings": {"runs": args.runs, "least_runs": LEAST_RUNS, "warm_up_runs": 1, "minutes": args.minutes, "seed": SEED},
        "inputs": inputs,
        "programs": [
            {"name": name, "group": group, "about": about, "source": source, "arguments": arguments, "languages": {k: result(name, source, k) for k in languages}}
            for name, group, about, _, source, arguments in programs
        ],
    }


if __name__ == "__main__":
    main()
