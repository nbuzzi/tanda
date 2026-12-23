import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
import csv

from taskkit import solve_main


def update(root, key=str, price=str, last=True):
    def read(name):
        with open(root / name, encoding="utf-8", newline="") as file:
            return list(csv.reader(file))

    prices = {}
    for code, value in read("updates.csv")[1:]:
        if last or key(code) not in prices:
            prices[key(code)] = price(value)
    head, *rows = read("catalog.csv")
    known = {key(row[0]) for row in rows}
    with open(root / "catalog.csv", "w", encoding="utf-8", newline="") as file:
        csv.writer(file, lineterminator="\n").writerows([head, *([row[0], row[1], prices.get(key(row[0]), row[2]), *row[3:]] for row in rows)])
    return f"The prices are in. Codes that we do not have:\n\n**{len(prices.keys() - known)}**"


def solve(root):
    return update(root)


def codes_as_numbers(root):
    return update(root, key=float)


def prices_as_numbers(root):
    return update(root, price=float)


def first_price_counts(root):
    return update(root, last=False)


if __name__ == "__main__":
    solve_main(solve, [codes_as_numbers, prices_as_numbers, first_price_counts])
