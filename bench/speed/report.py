#!/usr/bin/env python3
"""Makes Markdown from results.json: python3 bench/speed/report.py [results.json] > table.md"""
import json
import sys
from pathlib import Path

NAMES = {"tanda": "Tanda", "tanda-native": "Tanda --native", "tanda-llvm": "Tanda --llvm", "tanda-llvm-release": "Tanda --llvm --release", "python": "Python", "node": "Node.js", "rust": "Rust", "go": "Go"}
GROUPS = {"work": "Work: what agents do", "core": "Core: the language itself"}


def number(x: float) -> str:
    return f"{x:,.1f}" if x < 10 else f"{x:,.0f}"


def ran(cell) -> bool:
    return bool(cell) and "error" not in cell


def compare(tanda: dict, other: dict, by: str) -> tuple[str, str]:
    """`faster`, `slower` or `unclear`, and how much by the median. It is unclear when the middle halves of the runs overlap."""
    a, b = tanda[by], other[by]
    faster = a["median"] < b["median"]
    ratio = b["median"] / a["median"] if faster else a["median"] / b["median"]
    text = f"{ratio:.1f}x {'faster' if faster else 'slower'}"
    if a["q1"] <= b["q3"] and b["q1"] <= a["q3"]:
        return "unclear", text
    return "faster" if faster else "slower", text


def table(head: list[str], rows: list[list[str]]) -> str:
    marks = [":--"] + ["--:"] * (len(head) - 1)
    return "\n".join("| " + " | ".join(row) + " |" for row in [head, marks, *rows])


def report(data: dict) -> str:
    if data["format"] != 1:
        sys.exit(f"this program reads format 1, not {data['format']}")
    programs = data["programs"]
    languages = [k for k in NAMES if any(k in p["languages"] for p in programs)]
    against = [k for k in languages if k != "tanda"] if "tanda" in languages else []
    machine, load, versions = data["system"], data["load"], data["versions"]
    out = []

    if data["preliminary"]:
        out.append("**Preliminary.** Measured with a build from before the release. These numbers will change.")
    if not data["quiet"]:
        out.append(
            f"**The machine was not quiet.** Other programs used {load['others_before']:.0%} of the processors before and "
            f"{load['others_during']:.0%} during the runs. Times are longer than they should be, and small differences mean nothing. "
            "The time from start to end suffers most; the processor time suffers less, but leaves out waiting for files.")
    out.append(
        f"{data['date']}, {machine['processor']}, {machine['cores']} cores{' of a virtual machine' if machine['virtual_machine'] else ''}, "
        f"{machine['memory_gb']:g} GB, {machine['os']}. " + ", ".join(f"{NAMES[k]} {versions[k]}" for k in languages) + ".")

    def rows(group, show):
        out = []
        for p in programs:
            if p["group"] == group:
                cells = [show(p["languages"][k]) if ran(p["languages"].get(k)) else "failed" for k in languages]
                out.append((p, [f"`{p['name']}` {p['about']}", *cells]))
        return out

    def times(title, note, what):
        out.append(f"## {title}\n\n{note}")
        for group, title in GROUPS.items():
            lines = []
            for p, cells in rows(group, lambda c: number(c[what]["median"])):
                for k in against:
                    a, b = p["languages"].get("tanda"), p["languages"].get(k)
                    verdict, text = compare(a, b, what) if ran(a) and ran(b) else ("", "")
                    cells.append(f"unclear, {text}" if verdict == "unclear" else text)
                lines.append(cells)
            if lines:
                out.append(table([title, *(NAMES[k] for k in languages), *(f"Tanda against {NAMES[k]}" for k in against)], lines))

    def from_source():
        """Only when run.py was asked for it: for the languages that build first, the build of the one program and its run."""
        built = [k for k in languages if any("build_ms" in p["languages"].get(k, {}) for p in programs)]
        if not built:
            return
        names = " and ".join(NAMES[k] for k in built)
        settings = data["settings"].get("build_settings", {})
        how = "; ".join(f"{NAMES[k]}: `{settings[k]}`" for k in built if k in settings)
        out.append(
            "## From source to result\n\n"
            f"What one waits for a program that was just written: for {names} the build of that one program and then its run, as `build + run = both`; "
            "for the others the run, which reads and checks the source each time. Medians of the time from start to end, in milliseconds.\n\n"
            f"The build is that of one program after its source changed, with the settings of the binary whose run is measured{how and f' ({how})'}, "
            "and with everything else built before: the crates of Rust, the standard library of Go. It is not the first build on a machine, which "
            "builds those too and takes much longer. With other settings a build is shorter and the program slower"
            + (": `lto` alone makes the build of Rust several times longer than Cargo's plain `--release`. " if "lto" in settings.get("rust", "") else ". ")
            + "The README says more. And a program that runs many times is built once; for it, the tables above count. "
            f"Each build was timed {data['settings'].get('build_runs', '?')} times, so only large differences mean something.")
        for group, title in GROUPS.items():
            lines = []
            for p in (p for p in programs if p["group"] == group):
                cells, both = [f"`{p['name']}`"], {}
                for k in languages:
                    cell = p["languages"].get(k)
                    if not ran(cell):
                        cells.append("failed")
                    elif k not in built:
                        cells.append(number(cell["wall_ms"]["median"]))
                    elif "build_ms" not in cell:
                        cells.append("build failed")
                    else:
                        build, run = cell["build_ms"]["median"], cell["wall_ms"]["median"]
                        both[k] = build + run
                        cells.append(f"{number(build)} + {number(run)} = {number(build + run)}")
                tanda = p["languages"].get("tanda")
                for k in built if "tanda" in languages else []:
                    if ran(tanda) and k in both:
                        a, b = tanda["wall_ms"]["median"], both[k]
                        cells.append(f"{b / a:.1f}x faster" if a < b else f"{a / b:.1f}x slower")
                    else:
                        cells.append("")
                lines.append(cells)
            if lines:
                head = [title, *(NAMES[k] for k in languages), *(f"Tanda against {NAMES[k]}, from source" for k in built if "tanda" in languages)]
                out.append(table(head, lines))

    def simple(title, note, show):
        out.append(f"## {title}\n\n{note}")
        out.append(table(["", *(NAMES[k] for k in languages)], [cells for group in GROUPS for _, cells in rows(group, show)]))

    if against:
        out.append(
            "## In short\n\nBy the time from start to end, and by the processor time of all threads. Where the two disagree, both count. "
            "*Unclear*: the middle halves of the runs overlap, and the number is only that of the medians.")
        lines = []
        for k in against:
            for what, title in (("wall_ms", "time"), ("cpu_ms", "processor time")):
                found = {"faster": [], "slower": [], "unclear": []}
                for p in programs:
                    a, b = p["languages"].get("tanda"), p["languages"].get(k)
                    if ran(a) and ran(b):
                        verdict, text = compare(a, b, what)
                        found[verdict].append(f"`{p['name']}` " + (text if verdict == "unclear" else text.split()[0]))
                lines.append([f"Against {NAMES[k]}, {title}", *(", ".join(v) or "none" for v in found.values())])
        out.append(table(["Tanda is", "faster", "slower", "unclear"], lines).replace("--:", ":--"))
        failed = [f"`{p['name']}`: {p['languages']['tanda']['error']}" for p in programs if "error" in p["languages"].get("tanda", {})]
        if failed:
            out.append("**Tanda failed** in " + "; ".join(failed))

    times("Time", "From start to end, with the start of the program itself. Median in milliseconds, less is better.", "wall_ms")
    times("Processor time", "Of all threads together, median in milliseconds. Other programs on the machine disturb it less, and waiting for files is not in it.", "cpu_ms")
    from_source()
    llvm = [k for k in languages if any("first_ms" in p["languages"].get(k, {}) for p in programs)]
    if llvm:
        out.append(
            "## The first run with LLVM\n\nThe times above are with the code already kept. These are with none, when `clang` "
            f"{versions.get('clang', '')} has to make it: median of {data['settings'].get('first_runs', '?')} runs from start to end, in milliseconds.")
        out.append(table(["", *(NAMES[k] for k in llvm)], [
            [f"`{p['name']}`", *(number(c["first_ms"]["median"]) if "first_ms" in (c := p["languages"].get(k, {})) else "failed" for k in llvm)]
            for p in programs]))
    simple("Memory", "Most memory in use at one moment, median in MB.", lambda c: number(c["peak_mb"]))
    simple("Size of the program", "Bytes of source, without empty lines and comments.",
           lambda c: f"{c['source_bytes']:,}")
    simple("Spread", "Fastest run, the middle half of the runs in milliseconds, and how many runs.",
           lambda c: f"{number(c['wall_ms']['min'])}; {number(c['wall_ms']['q1'])} to {number(c['wall_ms']['q3'])}; {c['runs']}")
    return "\n\n".join(out) + "\n"


if __name__ == "__main__":
    file = Path(sys.argv[1]) if len(sys.argv) > 1 else Path(__file__).with_name("results.json")
    sys.stdout.reconfigure(encoding="utf-8")
    print(report(json.loads(file.read_text(encoding="utf-8"))), end="")
