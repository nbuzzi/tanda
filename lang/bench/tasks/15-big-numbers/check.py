import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
import csv
import io

import make
from taskkit import check_main, need, same_tree, text_of


def check(root, answer):
    tree, balances = make.project()
    text = text_of(root, "balances.csv")
    same_tree(root, {**tree, "balances.csv": text}, but=["balances.csv"])
    rows = [row for row in csv.reader(io.StringIO(text)) if row]
    need(rows[:1] == [["account", "balance"]], "the columns should be account,balance")
    expected = [[str(account), str(balances[account])] for account in sorted(balances)]
    need(len(rows) - 1 == len(expected), f"{len(rows) - 1} accounts in place of {len(expected)}")
    for row, right in zip(rows[1:], expected):
        need(row == right, f"{row} should be {right}")


if __name__ == "__main__":
    check_main(check)
