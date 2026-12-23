import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
import subprocess
from collections import Counter

from taskkit import solve_main


def people(root, *options, form="%an", since="2025-03-01T00:00:00Z", path="api"):
    names = subprocess.run(["git", "-C", str(root), "log", f"--format={form}", f"--since={since}", "--until=2025-03-31T23:59:59Z", *options, "--", path],
                           capture_output=True, text=True, check=True).stdout.splitlines()
    return "\n".join(f"{name}: {count}" for name, count in Counter(names).most_common())


def solve(root):
    return people(root, "--no-merges")


def loses_the_first_day(root):
    return people(root, "--no-merges", since="2025-03-01T18:00:00Z")


def who_committed(root):
    return people(root, "--no-merges", form="%cn")


def with_merges(root):
    return people(root, "--full-history", "-m", "--first-parent")


if __name__ == "__main__":
    solve_main(solve, [loses_the_first_day, who_committed, with_merges])
