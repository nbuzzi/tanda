import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
import re

from taskkit import read_tree, solve_main, write_tree


def rename(data, encoding):
    return re.sub(r"Acme\.Core\b", "Acme.Shared", data.decode(encoding)).encode(encoding)


def solve(root):
    for path, data in read_tree(root).items():
        # latin-1 gives every byte back as it was
        write_tree(root, {path: rename(data, "utf-16-le" if path.endswith(".rc") else "latin-1")})


def forgets_utf16(root):
    for path, data in read_tree(root).items():
        write_tree(root, {path: rename(data, "latin-1")})


def loses_line_ends(root):
    solve(root)
    for path, data in read_tree(root / "src").items():
        write_tree(root / "src", {path: data.replace(b"\r\n", b"\n")})


def loses_marks(root):
    solve(root)
    for path, data in read_tree(root / "src").items():
        write_tree(root / "src", {path: data.decode("utf-8-sig")})


if __name__ == "__main__":
    solve_main(solve, [forgets_utf16, loses_line_ends, loses_marks])
