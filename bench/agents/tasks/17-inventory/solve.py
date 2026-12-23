import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
import re

from taskkit import solve_main, write_tree


def inventory(root, value=lambda text: text, port=r"(?m)^network:(?:\n  (?!port).*)*?(?:\n  | \{.*?)port: (\d+)"):
    rows = []
    for file in (root / "services").iterdir():
        text = file.read_text()
        row = [re.search(rf"(?m)^{key}: [\"']?([^\"'\s]*)", text) for key in ["name", "version", "region", "owner"]]
        name, version, region, owner = [value(found[1]) if found else "" for found in row]
        rows.append([name, version, region, re.search(port, text)[1], owner])
    write_tree(root, {"inventory.csv": "name,version,region,port,owner\n" + "".join(",".join(row) + "\n" for row in sorted(rows))})


def solve(root):
    inventory(root)


def as_yaml_reads_it(root):
    def value(text):
        if text == "no":
            return "False"
        return str(float(text)) if re.fullmatch(r"\d+\.\d+", text) else text

    inventory(root, value=value)


def first_port(root):
    inventory(root, port=r"port: (\d+)")


if __name__ == "__main__":
    solve_main(solve, [as_yaml_reads_it, first_port])
