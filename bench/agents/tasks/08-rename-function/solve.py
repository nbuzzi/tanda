import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
import re

from taskkit import read_tree, solve_main, write_tree


def rename(root, pattern, legacy=False):
    for path, data in read_tree(root).items():
        if legacy or not path.startswith("legacy/"):
            write_tree(root, {path: re.sub(pattern, "fetch_user", data.decode())})


def solve(root):
    rename(root, r"(?<![\w\"'])get_user(?!\w)")


def also_the_event(root):
    rename(root, r"\bget_user\b")


def also_longer_names(root):
    rename(root, r"(?<![\w\"'])get_user")


def also_legacy(root):
    rename(root, r"(?<![\w\"'])get_user(?!\w)", legacy=True)


if __name__ == "__main__":
    solve_main(solve, [also_the_event, also_longer_names, also_legacy])
