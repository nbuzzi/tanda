import csv
from collections import defaultdict

groups = defaultdict(lambda: [0, 0, 0.0])
with open("sales.csv", encoding="utf-8", newline="") as file:
    rows = csv.reader(file)
    next(rows)
    for _, region, _, units, price in rows:
        group = groups[region]
        group[0] += 1
        group[1] += int(units)
        group[2] += int(units) * float(price)
for region, (count, units, revenue) in sorted(groups.items(), key=lambda item: -item[1][2]):
    print(f"{region} {count} {units} {revenue:.2f}")
