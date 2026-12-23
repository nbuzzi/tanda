import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
import json

from taskkit import make_main, rng_for, write_tree

FIRST = 2**53


def project():
    """The files, and the balances."""
    rng = rng_for("15")
    accounts = [FIRST + 1 + step for step in range(12)] + [rng.randrange(FIRST, 2**62) for _ in range(28)] + [17, 4096]
    bookings, balances = [], {}
    for number in range(20000):
        booking = {"tx": FIRST * 3 + number, "account": rng.choice(accounts), "amount": rng.randrange(-10**14, 10**15) | 1}
        if rng.random() < 0.3:
            booking["text"] = rng.choice(["rent", "salary", "tx 9007199254740993", "back to \"17\""])
        bookings.append(booking)
        balances[booking["account"]] = balances.get(booking["account"], 0) + booking["amount"]
    bookings += rng.sample(bookings, 400)
    rng.shuffle(bookings)
    return {"ledger.jsonl": "".join(json.dumps(booking) + "\n" for booking in bookings)}, balances


if __name__ == "__main__":
    make_main(lambda root: write_tree(root, project()[0]))
