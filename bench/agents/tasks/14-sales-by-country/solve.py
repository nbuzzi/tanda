import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
import csv
import json
from decimal import Decimal

from taskkit import solve_main, write_tree


def sales(root, key=str, states=("paid",), discounts=True):
    with open(root / "data/customers.csv", newline="") as file:
        country = {key(row["id"]): row["country"] for row in csv.DictReader(file)}
    totals = {}
    for order in json.loads((root / "data/orders.json").read_text()):
        if order["status"] in states and order["date"].startswith("2025-"):
            worth = sum(line["quantity"] * Decimal(line["price"]) for line in order["lines"])
            worth -= Decimal(order.get("discount") or 0) if discounts else 0
            place = country.get(key(order["customer"]["id"]), "unknown")
            totals[place] = totals.get(place, 0) + worth
    write_tree(root, {"sales.json": json.dumps({place: float(total) for place, total in totals.items()})})


def solve(root):
    sales(root)


def numbers_of_customers(root):
    sales(root, key=int)


def forgets_discounts(root):
    sales(root, discounts=False)


def refunds_too(root):
    sales(root, states=("paid", "refunded"))


if __name__ == "__main__":
    solve_main(solve, [numbers_of_customers, forgets_discounts, refunds_too])
