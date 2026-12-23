import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
import re

import make
from taskkit import Wrong, check_main, need, plain, same_tree


def check(root, answer):
    tree, (total, nameless) = make.project()
    same_tree(root, tree)
    found = re.findall(r"(\d+)\s*/\s*(\d+)", (plain(answer) or [""])[-1])
    if not found:
        raise Wrong("the last line has no two numbers")
    need([(str(total), str(nameless))] == found, f"it is {total}/{nameless} and not {'/'.join(found[-1])}")


if __name__ == "__main__":
    check_main(check)
