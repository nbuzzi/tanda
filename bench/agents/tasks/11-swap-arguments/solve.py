import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
import ast
import re

from taskkit import read_tree, solve_main, write_tree


def swap(source):
    """Changes the text of the two arguments and leaves everything around them alone."""
    lines = source.splitlines(keepends=True)
    starts = [0]
    for line in lines:
        starts.append(starts[-1] + len(line.encode()))
    raw, changes = source.encode(), []
    for node in ast.walk(ast.parse(source)):
        if isinstance(node, ast.Call) and isinstance(node.func, ast.Name) and node.func.id == "log" and len(node.args) == 2:
            a, b = [(starts[x.lineno - 1] + x.col_offset, starts[x.end_lineno - 1] + x.end_col_offset) for x in node.args]
            changes += [(a, raw[b[0]:b[1]]), (b, raw[a[0]:a[1]])]
    for (start, end), text in sorted(changes, reverse=True):
        raw = raw[:start] + text + raw[end:]
    return raw.decode()


def solve(root):
    for path, data in read_tree(root).items():
        if path.endswith(".py"):
            source = swap(data.decode())
            if path == "app/logs.py":
                source = source.replace("def log(level, message,", "def log(message, level,")
            write_tree(root, {path: source})


def cuts_at_the_first_comma(root):
    solve(root)
    for path, data in make_again().items():
        write_tree(root, {path: re.sub(r"(?<![\w.])log\(([^,\n]+), ([^,\n]+)(,|\))", r"log(\2, \1\3", data)})


def forgets_the_definition(root):
    for path, data in read_tree(root).items():
        if path.endswith(".py"):
            write_tree(root, {path: swap(data.decode())})


def swaps_other_logs(root):
    solve(root)
    for path, data in read_tree(root).items():
        write_tree(root, {path: data.replace(b'self.log("info", "audit")', b'self.log("audit", "info")')})


def make_again():
    import make

    return make.files()


if __name__ == "__main__":
    solve_main(solve, [cuts_at_the_first_comma, forgets_the_definition, swaps_other_logs])
