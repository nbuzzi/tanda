import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
import json

from taskkit import solve_main


def flat(value, path=""):
    if isinstance(value, dict):
        for key, inner in value.items():
            yield from flat(inner, f"{path}.{key}" if path else key)
    else:
        yield path, value


def missing(root, empty_counts=True, turned=False):
    lines = []
    for file in sorted((root / "locales/en").iterdir()):
        for language in ["es", "pt"]:
            here = dict(flat(json.loads(file.read_text())))
            there = dict(flat(json.loads((root / "locales" / language / file.name).read_text())))
            keys = set(here) ^ set(there) if turned else [key for key in here if key not in there or empty_counts and not there[key]]
            lines += [f"{language}/{file.name} {key}" for key in keys]
    return "\n".join(lines)


def solve(root):
    return missing(root)


def forgets_empty_ones(root):
    return missing(root, empty_counts=False)


def both_ways(root):
    return missing(root, turned=True)


if __name__ == "__main__":
    solve_main(solve, [forgets_empty_ones, both_ways])
