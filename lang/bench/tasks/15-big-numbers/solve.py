import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
import json

from taskkit import solve_main, write_tree


def balances(root, number=int, once=True, order=int):
    seen, totals = set(), {}
    for line in (root / "ledger.jsonl").read_text().splitlines():
        booking = json.loads(line, parse_int=number)
        if once and booking["tx"] in seen:
            continue
        seen.add(booking["tx"])
        totals[booking["account"]] = totals.get(booking["account"], 0) + booking["amount"]
    lines = [f"{int(account)},{int(totals[account])}\n" for account in sorted(totals, key=order)]
    write_tree(root, {"balances.csv": "account,balance\n" + "".join(lines)})


def solve(root):
    balances(root)


def as_floats(root):
    balances(root, number=float)


def counts_twice(root):
    balances(root, once=False)


def sorts_as_text(root):
    balances(root, order=str)


if __name__ == "__main__":
    solve_main(solve, [as_floats, counts_twice, sorts_as_text])
