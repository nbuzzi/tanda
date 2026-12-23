import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
from taskkit import make_main, python_module, rng_for, write_tree

DISCOUNTS = '''"""How much a customer gets off, in percent."""

BASE = 2
MOST = 25
BY_ORDERS = [(500, 15), (100, 9), (20, 4)]


def by_orders(orders):
    """The first step that the customer reaches."""
    for least, percent in BY_ORDERS:
        if orders >= least:
            return percent
    return 0


def by_years(years):
    """One percent per full year after the first."""
    return max(0, years - 1)


def discount_for(orders, years, coupon=None):
    """A coupon replaces the steps for orders, the years always count."""
    percent = coupon.percent if coupon else by_orders(orders)
    return min(MOST, BASE + percent + by_years(years))
'''


def files():
    rng = rng_for("05")
    tree = {"src/billing/discounts.py": DISCOUNTS}
    for folder in ["billing", "orders", "stock", "mail"]:
        for part in ["api", "store", "rules", "export", "checks"]:
            tree[f"src/{folder}/{part}.py"] = python_module(rng)
    return tree


if __name__ == "__main__":
    make_main(lambda root: write_tree(root, files()))
