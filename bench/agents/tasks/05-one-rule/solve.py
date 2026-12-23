import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
import runpy

from taskkit import solve_main


def solve(root):
    return f"**{runpy.run_path(str(root / 'src/billing/discounts.py'))['discount_for'](120, 3)}%**"


def forgets_the_base(root):
    return 11


if __name__ == "__main__":
    solve_main(solve, [forgets_the_base])
