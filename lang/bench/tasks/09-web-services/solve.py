import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
import re

from taskkit import read_tree, solve_main, write_tree


def change(root, is_web=r'(?m)^tier: "?web\b', memory=r"(?m)(^  limits:\n(?:    .*\n)*?    memory: )\w+"):
    for path, data in read_tree(root / "services").items():
        text = data.decode()
        if path.endswith(".yaml") and re.search(is_web, text):
            text = re.sub(r"(?m)^(replicas: )\d+", r"\g<1>3", text)
            write_tree(root / "services", {path: re.sub(memory, r"\g<1>1Gi", text)})


def solve(root):
    change(root)


def believes_comments(root):
    change(root, is_web="tier: \"?web")


def requests_too(root):
    change(root, memory=r"(?m)(^    memory: )\w+")


def forgets_quoted_tiers(root):
    change(root, is_web=r"(?m)^tier: web")


if __name__ == "__main__":
    solve_main(solve, [believes_comments, requests_too, forgets_quoted_tiers])
