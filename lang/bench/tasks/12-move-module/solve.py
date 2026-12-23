import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
import re

from taskkit import read_tree, solve_main, write_tree


def move(root, rules):
    (root / "common/time").mkdir()
    (root / "utils/dates.py").rename(root / "common/time/dates.py")
    for path, data in read_tree(root).items():
        text = data.decode()
        for old, new in rules:
            text = re.sub(old, new, text)
        write_tree(root, {path: text})


RULES = [
    (r"from utils import dates, numbers", "from common.time import dates\nfrom utils import numbers"),
    (r"from utils import dates\b", "from common.time import dates"),
    (r"from \.dates", "from common.time.dates"),
    (r"utils\.dates", "common.time.dates"),
    (r"utils/dates", "common/time/dates"),
]


def solve(root):
    move(root, RULES)


def forgets_relative_imports(root):
    move(root, RULES[:2] + RULES[3:])


def leaves_the_old_one(root):
    move(root, RULES)
    write_tree(root, {"utils/dates.py": "from common.time.dates import *\n"})


def forgets_the_docs(root):
    move(root, RULES[:4])


if __name__ == "__main__":
    solve_main(solve, [forgets_relative_imports, leaves_the_old_one, forgets_the_docs])
