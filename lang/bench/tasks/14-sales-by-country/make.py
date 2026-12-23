import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
import json

from taskkit import make_main, rng_for, write_tree

COUNTRIES = ["AR", "BR", "CL", "DE", "ES", "NO", "UY"]


def project():
    """The files, and the cents per country."""
    rng = rng_for("14")
    numbers = list(dict.fromkeys(f"{rng.randrange(1, 3000):0{rng.choice([1, 4])}}" for _ in range(900)))
    country = {number: rng.choice(COUNTRIES) for number in numbers[:-40]}
    lines = ["id,name,country,since"]
    lines += [f'{number},"{rng.choice(["Paz", "Silva", "Berg"])}, {rng.choice(["Ana", "Leo", "Kim"])}",{country[number]},{rng.randrange(2010, 2025)}'
              for number in country]
    orders, cents = [], {}
    for order in range(6000):
        customer = rng.choice(numbers)
        status = rng.choice(["paid", "paid", "paid", "open", "cancelled", "refunded"])
        date = f"{rng.choice([2024, 2025, 2025, 2026])}-{rng.randrange(1, 13):02}-{rng.randrange(1, 29):02}"
        items = [(rng.randrange(1, 9), rng.randrange(100, 90000)) for _ in range(rng.randrange(1, 5))]
        off = rng.randrange(1, 100) if rng.random() < 0.2 else None
        entry = {"id": 100000 + order, "customer": {"id": customer}, "status": status, "date": date,
                 "lines": [{"sku": f"{rng.randrange(99999):05}", "quantity": quantity, "price": f"{price // 100}.{price % 100:02}"} for quantity, price in items]}
        if off:
            entry["discount"] = f"0.{off:02}"
        elif rng.random() < 0.1:
            entry["discount"] = None
        orders.append(entry)
        if status == "paid" and date.startswith("2025"):
            place = country.get(customer, "unknown")
            cents[place] = cents.get(place, 0) + sum(quantity * price for quantity, price in items) - (off or 0)
    tree = {"data/orders.json": json.dumps(orders, indent=1) + "\n", "data/customers.csv": "\n".join(lines) + "\n"}
    return tree, cents


if __name__ == "__main__":
    make_main(lambda root: write_tree(root, project()[0]))
