import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
import re
import tempfile

import make
from taskkit import check_main, git_import, need, plain, read_tree, same_tree


def check(root, answer):
    commits = make.commits()
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as folder:
        hashes = git_import(folder, commits)
        same_tree(root, read_tree(folder))
    last = (plain(answer) or [""])[-1]
    named = re.findall(r"\b[0-9a-f]{7,40}\b", last)
    need(len(named) == 1, f"the last line should have one hash: {last[:80]!r}")
    need(hashes[96].startswith(named[0]), f"it was commit {hashes[96][:10]} and not {named[0][:10]}")
    found = [name for name in [*make.PEOPLE, "Merge Bot"] if name in last]
    need(found == [commits[96]["name"]], f"the author is {commits[96]['name']}")


if __name__ == "__main__":
    check_main(check)
