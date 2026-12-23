import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
from taskkit import make_main, rng_for, write_tree

PACKAGE = """{
  "name": "shop-reports",
  "version": "1.4.2",
  "private": true,
  "scripts": { "start": "node src/index.js" },
  "dependencies": {
    "left-grid": "1.4.2",
    "small-dates": "^2.0.1"
  }
}
"""
CHANGELOG = """# Changelog

## 1.4.2

- Fixed the total of empty reports

## 1.4.1

- Faster start

## 1.4.0

- Reports per month
"""


def files():
    rng = rng_for("07")
    tree = {"package.json": PACKAGE, "CHANGELOG.md": CHANGELOG, "src/index.js": 'require("./report").run();\n'}
    for number in range(10):
        tree[f"src/part{number}.js"] = f"exports.limit = {rng.randrange(100)};\n"
    tree["src/report.js"] = 'exports.run = () => console.log("report");\n'
    return tree


if __name__ == "__main__":
    make_main(lambda root: write_tree(root, files()))
