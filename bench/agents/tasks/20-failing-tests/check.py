import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
import tempfile

import make
from taskkit import check_main, need, read_tree, run_python, same_tree, write_tree


def check(root, answer):
    same_tree(root, make.files(), but=["billing/dates.py", "billing/pages.py"])
    with tempfile.TemporaryDirectory() as folder:
        write_tree(folder, {**read_tree(root), "tests/test_more.py": make.MORE})
        done = run_python("-m", "unittest", cwd=folder)
    need(done.returncode == 0 and "Ran 6 tests" in done.stderr, f"the tests do not pass: {done.stderr.strip()[-200:]}")


if __name__ == "__main__":
    check_main(check)
