import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
import difflib
import re
import tempfile

import make
from taskkit import as_bytes, check_main, need, read_tree, run_python, text_of, write_tree

RUN = """
import importlib, pathlib, sys
sys.path.insert(0, sys.argv[1])
for file in sorted(pathlib.Path(sys.argv[1], "app").glob("m*.py")):
    print(file.stem, importlib.import_module("app." + file.stem).run())
"""
OLD = r"utils[./]dates|from utils import[^\n]*\bdates\b|from \.dates|from \. import[^\n]*\bdates\b"


def results(root):
    done = run_python("-I", "-c", RUN, root)
    need(done.returncode == 0, f"the modules do not run: {done.stderr.strip()[-200:]}")
    return done.stdout


def check(root, answer):
    before, found = as_bytes(make.files()), read_tree(root)
    expected = (before.keys() - {"utils/dates.py"}) | {"common/time/dates.py"}
    extra = found.keys() - expected - {"common/time/__init__.py"}
    need(not extra and not expected - found.keys(), f"not the right files: {sorted(extra or expected - found.keys())[:3]}")
    need(found["common/time/dates.py"] == before["utils/dates.py"], "the module itself changed")
    for path in sorted(expected & before.keys()):
        if found[path] == before[path]:
            need(not re.search(OLD, before[path].decode()), f"{path} still has the old place")
            continue
        old, new = before[path].decode(), text_of(root, path)
        need(not re.search(OLD, new), f"{path} still has the old place")
        for line in difflib.ndiff(old.splitlines(), new.splitlines()):
            touched = "dates" in line or line[2:].startswith(("import ", "from ")) or not line[2:].strip()
            need(line[0] not in "+-" or touched, f"{path} has a change that was not asked for: {line[2:60]}")
    need("common/time/dates.py" in text_of(root, "docs/layout.md"), "the docs do not name the new place")
    with tempfile.TemporaryDirectory() as folder:
        write_tree(folder, before)
        need(results(folder) == results(root), "the modules give other results")


if __name__ == "__main__":
    check_main(check)
