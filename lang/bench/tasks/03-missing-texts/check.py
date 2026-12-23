import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
import re

import make
from taskkit import check_main, plain, same_items, same_tree


def check(root, answer):
    tree, missing = make.project()
    same_tree(root, tree)
    found = re.findall(r"\b((?:en|es|pt)/\w+\.json)[\s:]+([\w.]+\w)", "\n".join(plain(answer)))
    same_items(found, missing, "texts")


if __name__ == "__main__":
    check_main(check)
