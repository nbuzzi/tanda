import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
import re

from taskkit import solve_main, write_tree

LINE = r"^\S+ \w+ +\[(\w+)\] req=\S+ \w+ \S+ (\d{3}) ([\d.]+)(ms|s)$"


def summary(root, seconds=1000, error=lambda line, status: status >= 500):
    seen = {}
    for line in (root / "logs/app.log").read_text().splitlines():
        found = re.search(LINE, line)
        if found:
            entry = seen.setdefault(found[1], [0, 0, 0])
            entry[0] += 1
            entry[1] += error(line, int(found[2]))
            entry[2] = max(entry[2], round(float(found[3]) * (seconds if found[4] == "s" else 1)))
    rows = sorted(seen.items(), key=lambda pair: (-pair[1][1], pair[0]))
    write_tree(root, {"summary.csv": "service,requests,errors,slowest_ms\n" + "".join(f"{name},{a},{b},{c}\n" for name, (a, b, c) in rows)})


def solve(root):
    summary(root)


def forgets_seconds(root):
    summary(root, seconds=1)


def every_500_is_an_error(root):
    summary(root, error=lambda line, status: "500" in line or status > 500)


if __name__ == "__main__":
    solve_main(solve, [forgets_seconds, every_500_is_an_error])
