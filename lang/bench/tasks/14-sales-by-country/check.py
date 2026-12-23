import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
import json

import make
from taskkit import Wrong, check_main, need, same_tree, text_of


def check(root, answer):
    tree, cents = make.project()
    text = text_of(root, "sales.json")
    same_tree(root, {**tree, "sales.json": text}, but=["sales.json"])
    try:
        found = json.loads(text)
    except ValueError as error:
        raise Wrong(f"sales.json is not JSON: {error}") from None
    need(isinstance(found, dict) and found.keys() == cents.keys(), f"the countries should be {sorted(cents)}")
    for country, amount in cents.items():
        value = found[country]
        need(isinstance(value, (int, float)) and not isinstance(value, bool), f"the amount of {country} is not a number")
        need(abs(value - amount / 100) < 0.005, f"{country} is {value} and should be {amount / 100}")


if __name__ == "__main__":
    check_main(check)
