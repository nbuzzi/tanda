"""Puts results of bench/agents/run.py into src/data/benchmarks.json, which the website reads. The numbers are computed by bench/agents/report.py.

usage: benchmarks.py [--data FILE] RESULTS.jsonl..."""
import argparse
import json
import math
import sys
from datetime import date
from pathlib import Path
from statistics import median

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parents[1] / "bench" / "agents"))
import report  # noqa: E402


def number(value):
    """JSON has no infinity and no NaN."""
    return round(value, 4) if math.isfinite(value) else None


def one(files):
    config, rows = report.load(files)
    about, cells = report.kinds(), {}
    for row in rows:
        if "broken" not in row:
            cells.setdefault((row["task"], row["arm"]), []).append(row)
    tasks = sorted(task for task in {task for task, _ in cells} if (task, "normal") in cells and (task, "tanda") in cells)
    if not tasks:
        raise report.Refused("no task has runs in both arms")
    pairs = [(cells[task, "normal"], cells[task, "tanda"]) for task in tasks]
    found = report.compare(pairs)
    normal, other, *_ = found["solved"]

    def side(runs):
        solved = report.solved(runs)
        tokens = [report.METRICS["all tokens"](row) for row in solved]
        return {"solved": len(solved), "runs": len(runs), "median": median(tokens) if tokens else None}

    with_it = [row for (task, arm), runs in cells.items() if arm == "tanda" and task in tasks for row in runs]
    used = sum(any(name.startswith("mcp__tanda") for name in row["tools"]) for row in with_it)

    return {
        "date": date.fromtimestamp(max(file.stat().st_mtime for file in files)).isoformat(),
        "model": config["model"], "agent": config["agent"], "system": config["system"], "tanda": config["tanda"]["version"], "build": config["tanda"]["sha256"],
        "word": report.verdict(pairs, found)[0],
        "used": {"used": used, "runs": len(with_it)},
        "solved": {"normal": number(normal), "tanda": number(other)},
        "metrics": [{"name": name, **{key: number(value) for key, value in zip(["value", "low", "high"], values)}} for name, values in found["ratios"].items()],
        "tasks": [{"task": task, "kind": about.get(task, ("?", ""))[0], "favorsNormal": bool(about.get(task, ("", ""))[1]), "normal": side(a), "tanda": side(b)}
                  for task, (a, b) in zip(tasks, pairs)],
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("files", nargs="+", type=Path)
    parser.add_argument("--data", type=Path, default=HERE.parent / "src" / "data" / "benchmarks.json")
    options = parser.parse_args()
    data = json.loads(options.data.read_text(encoding="utf-8"))
    run = one(options.files)
    # The same build and model again takes the place of the older entry.
    same = ("model", "agent", "build", "system")
    data["runs"] = [old for old in data["runs"] if any(old[key] != run[key] for key in same)] + [run]
    options.data.write_text(json.dumps(data, indent=2, ensure_ascii=False) + "\n", encoding="utf-8", newline="\n")
    print(f"{run['word']}: {len(run['tasks'])} tasks, model {run['model']}")


if __name__ == "__main__":
    try:
        main()
    except (report.Refused, OSError, KeyError) as reason:
        sys.exit(f"stopped: {reason!r}")
