import csv
import json
from collections import defaultdict

with open("customers.json", encoding="utf-8") as file:
    country = {c["id"]: c["country"] for c in json.load(file)}
totals = defaultdict(int)
unknown = 0
with open("orders.csv", encoding="utf-8", newline="") as file:
    rows = csv.reader(file)
    next(rows)
    for _, customer, cents in rows:
        name = country.get(int(customer))
        if name is None:
            unknown += 1
        else:
            totals[name] += int(cents)
for name, cents in sorted(totals.items()):
    print(name, cents)
print("unknown", unknown)
