import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
import csv
import io

import make
from taskkit import check_main, last_number, need, same_tree, text_of


def check(root, answer):
    tree, rows, unknown = make.project()
    same_tree(root, tree, but=["catalog.csv"])
    found = list(csv.reader(io.StringIO(text_of(root, "catalog.csv"), newline="")))
    need(len(found) == len(rows), f"{len(found)} rows in place of {len(rows)}")
    for number, (one, other) in enumerate(zip(found, rows), 1):
        need(one == other, f"row {number} is {one} and should be {other}")
    need(last_number(answer) == str(unknown), f"{unknown} codes are not in the catalog")


if __name__ == "__main__":
    check_main(check)
