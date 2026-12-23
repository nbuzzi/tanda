import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
from taskkit import solve_main


def change(root, file, old, new):
    data = (root / file).read_bytes()
    (root / file).write_bytes(data.replace(old, new))


def solve(root):
    change(root, "package.json", b'"version": "1.4.2"', b'"version": "1.5.0"')
    change(root, "CHANGELOG.md", b"## 1.4.2", b"## 1.5.0\n\n- Export to CSV\n\n## 1.4.2")


def changes_a_dependency(root):
    solve(root)
    change(root, "package.json", b"1.4.2", b"1.5.0")


def at_the_end(root):
    change(root, "package.json", b'"version": "1.4.2"', b'"version": "1.5.0"')
    change(root, "CHANGELOG.md", b"- Reports per month\n", b"- Reports per month\n\n## 1.5.0\n\n- Export to CSV\n")


if __name__ == "__main__":
    solve_main(solve, [changes_a_dependency, at_the_end])
