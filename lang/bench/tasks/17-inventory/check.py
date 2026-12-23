import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
import csv
import io

import make
from taskkit import check_main, need, same_tree, text_of


def check(root, answer):
    tree, expected = make.project()
    text = text_of(root, "inventory.csv")
    same_tree(root, {**tree, "inventory.csv": text}, but=["inventory.csv"])
    rows = [row for row in csv.reader(io.StringIO(text)) if row]
    need(rows[:1] == [["name", "version", "region", "port", "owner"]], "the columns are not the ones asked for")
    need(len(rows) - 1 == len(expected), f"{len(rows) - 1} services in place of {len(expected)}")
    for row, right in zip(rows[1:], expected):
        need(row == right, f"{row} should be {right}")


if __name__ == "__main__":
    check_main(check)
