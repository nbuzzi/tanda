import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
import re

from taskkit import read_tree, solve_main


def count(root, pattern=r"\bTODO\b", vendor=False):
    text = "\n".join(data.decode() for path, data in read_tree(root).items() if vendor or not path.startswith("vendor/"))
    return len(re.findall(pattern, text)), len(re.findall(pattern + r"(?!\()", text))


def solve(root):
    return "Our own code:\n\n**%d/%d**" % count(root)


def with_vendor(root):
    return "%d/%d" % count(root, vendor=True)


def with_names_of_variables(root):
    return "%d/%d" % count(root, pattern="TODO")


if __name__ == "__main__":
    solve_main(solve, [with_vendor, with_names_of_variables])
