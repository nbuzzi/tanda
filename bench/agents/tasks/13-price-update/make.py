import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
import csv
import io

from taskkit import NOUNS, make_main, rng_for, write_tree

HEAD = ["code", "name", "price", "stock", "supplier_ref"]


def table(rows):
    out = io.StringIO()
    csv.writer(out, lineterminator="\n").writerows(rows)
    return out.getvalue()


def project():
    """The files, the rows that catalog.csv has to have, and how many codes are unknown."""
    rng = rng_for("13")
    codes = ["00123", "123", "0123", "1E5", "100000", "00007", "7", "007"]
    codes += [f"{rng.randrange(10**6):0{rng.choice([1, 5, 8])}}" for _ in range(3000)]
    codes += [f"{rng.randrange(1, 99)}E{rng.randrange(1, 9)}" for _ in range(60)]
    codes = list(dict.fromkeys(codes))
    rng.shuffle(codes)
    known, unknown = codes[:2600] + ["00123", "123", "1E5", "007"], codes[2600:]
    known = list(dict.fromkeys(known))
    unknown = [code for code in unknown if code not in known]
    rows = []
    for code in known:
        name = rng.choice(["{} box", "{}, large", 'The "{}" set', "{} 1/2\n(old packaging)", "{} café"]).format(rng.choice(NOUNS).capitalize())
        rows.append([code, name, f"{rng.randrange(1, 900)}.{rng.randrange(100):02}", str(rng.randrange(500)), f"{rng.randrange(9999):06}"])
    updates = [[code, f"{rng.randrange(1, 900)}.{rng.randrange(10)}0"] for code in rng.sample(known, 500) + ["00123", "1E5", "007"]]
    updates += [[code, f"{rng.randrange(1, 900)}.50"] for code in unknown[:60] + unknown[:5]]
    rng.shuffle(updates)
    prices = dict(updates)
    after = [[row[0], row[1], prices.get(row[0], row[2]), *row[3:]] for row in rows]
    tree = {"catalog.csv": table([HEAD, *rows]), "updates.csv": table([["code", "price"], *updates]), "README.md": "# Catalog\n"}
    return tree, [HEAD, *after], len(set(prices) - set(known))


if __name__ == "__main__":
    make_main(lambda root: write_tree(root, project()[0]))
