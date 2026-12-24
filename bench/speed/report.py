#!/usr/bin/env python3
"""Makes Markdown from results.json: python3 bench/speed/report.py [results.json] > table.md"""
import json
import sys
from pathlib import Path

from languages import NAMES

GROUPS = {"work": "Work: what agents do", "core": "Core: the language itself", "long": "Core with more work: starting the process counts less"}


def number(x: float) -> str:
    return f"{x:,.1f}" if x < 10 else f"{x:,.0f}"


def ran(cell) -> bool:
    return bool(cell) and "error" not in cell and "left_out" not in cell


def shown(cell, show) -> str:
    """What stands in a table: a value, or why there is none."""
    if ran(cell):
        return show(cell)
    return "failed" if cell and "error" in cell else "–"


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
    # Tanda in its two ways, and whatever is not Tanda
    tanda = [k for k in ("tanda", "tanda_native") if k in languages]
    against = [k for k in languages if k not in tanda]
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

    if data.get("options"):
        out.append("How each one was built and started: " + "; ".join(f"**{NAMES[k]}** {data['options'][k]}" for k in languages) + ".")
    missing = [f"{NAMES[k]}: {reason}" for k, reason in data.get("left_out", {}).items()]
    skipped = [f"`{p['name']}` in {NAMES[k]}: {cell['left_out']}" for p in programs for k, cell in p["languages"].items() if "left_out" in cell]
    failed = [f"`{p['name']}` in {NAMES[k]}: {cell['error']}" for p in programs for k, cell in p["languages"].items() if "error" in cell]
    for title, lines in (("Failed", failed), ("Left out, shown as –", missing + skipped)):
        if lines:
            out.append(f"**{title}**\n\n" + "\n".join(f"- {line}" for line in lines))

    def rows(group, show):
        return [[f"`{p['name']}` {p['about']}", *(shown(p["languages"].get(k), show) for k in languages)] for p in programs if p["group"] == group]

    def groups(show):
        for group, title in GROUPS.items():
            if lines := rows(group, show):
                out.append(table([title, *(NAMES[k] for k in languages)], lines))

    def comparison(what):
        for one in tanda:
            lines = []
            for p in programs:
                a, cells = p["languages"].get(one), [f"`{p['name']}`"]
                for k in against:
                    b = p["languages"].get(k)
                    verdict, text = compare(a, b, what) if ran(a) and ran(b) else ("", "–")
                    cells.append(f"unclear, {text}" if verdict == "unclear" else text)
                lines.append(cells)
            if against:
                out.append(table([f"{NAMES[one]} against", *(NAMES[k] for k in against)], lines))

    def simple(title, note, show):
        out.append(f"## {title}\n\n{note}")
        groups(show)

    if tanda and against:
        out.append(
            "## In short\n\nBy the time from start to end, and by the processor time of all threads. Where the two disagree, both count. "
            "*Unclear*: the middle halves of the runs overlap, and the number is only that of the medians.")
        for one in tanda:
            lines = []
            for k in against:
                for what, title in (("wall_ms", "time"), ("cpu_ms", "processor time")):
                    found = {"faster": [], "slower": [], "unclear": []}
                    for p in programs:
                        a, b = p["languages"].get(one), p["languages"].get(k)
                        if ran(a) and ran(b):
                            verdict, text = compare(a, b, what)
                            found[verdict].append(f"`{p['name']}` " + (text if verdict == "unclear" else text.split()[0]))
                    lines.append([f"Against {NAMES[k]}, {title}", *(", ".join(v) or "none" for v in found.values())])
            out.append(table([f"{NAMES[one]} is", "faster", "slower", "unclear"], lines).replace("--:", ":--"))

    simple("Time", "From start to end, with the start of the program itself. Median in milliseconds, less is better.", lambda c: number(c["wall_ms"]["median"]))
    comparison("wall_ms")
    simple("Processor time", "Of all threads together, median in milliseconds. Other programs on the machine disturb it less, and waiting for files is not in it.",
           lambda c: number(c["cpu_ms"]["median"]))
    comparison("cpu_ms")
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
