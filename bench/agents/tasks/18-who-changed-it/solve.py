import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
import subprocess

from taskkit import solve_main


def search(root, file, name="%an"):
    log = subprocess.run(["git", "-C", str(root), "log", "-p", f"--format=commit %h {name}", "--", file], capture_output=True, text=True, check=True).stdout
    for part in log.split("\ncommit "):
        if "\n-MAX_RETRIES = 5" in part and "\n+MAX_RETRIES = 3" in part:
            return part.splitlines()[0].removeprefix("commit ")


def solve(root):
    return f"It was this one:\n\n`{search(root, 'app/settings.py')}`"


def other_file(root):
    return search(root, "app/worker.py")


def who_committed(root):
    return search(root, "app/settings.py", "%cn")


if __name__ == "__main__":
    solve_main(solve, [other_file, who_committed])
