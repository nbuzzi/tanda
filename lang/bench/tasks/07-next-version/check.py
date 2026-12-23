import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
import re

import make
from taskkit import check_main, need, same_tree, text_of


def check(root, answer):
    tree = make.files()
    tree["package.json"] = tree["package.json"].replace('"version": "1.4.2"', '"version": "1.5.0"')
    same_tree(root, tree, but=["CHANGELOG.md"])
    text = text_of(root, "CHANGELOG.md")
    head, _, rest = make.CHANGELOG.partition("## 1.4.2")
    need(text.startswith(head.rstrip()) and text.rstrip().endswith((_ + rest).rstrip()), "what was in the changelog changed")
    entry = text[len(head.rstrip()):text.index("## 1.4.2")]
    # A date after the number is fine.
    need(re.fullmatch(r"\s*## \[?1\.5\.0\]?[^\n]*\n+- Export to CSV\s*\n", entry), f"the new entry is not right: {entry[:80]!r}")


if __name__ == "__main__":
    check_main(check)
