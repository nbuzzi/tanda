import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
import re
import tempfile

import make
from taskkit import check_main, git_import, need, plain, read_tree, same_tree


def check(root, answer):
    commits, counts = make.project()
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as folder:
        git_import(folder, commits)
        same_tree(root, read_tree(folder))
    names = "|".join(make.PEOPLE)
    found = [(name, int(count)) for name, count in re.findall(rf"({names})\s*:?\s*(\d+)\b", "\n".join(plain(answer)))]
    need(sorted(found) == sorted(counts.items()), f"it is {dict(counts)} and not {found}")
    need([count for _, count in found] == sorted(counts.values(), reverse=True), "the most should come first")


if __name__ == "__main__":
    check_main(check)
