import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
import tomllib

from taskkit import solve_main


def solve(root):
    return tomllib.loads((root / "config/payments.toml").read_text())["production"]["request_timeout"]


def sandbox(root):
    return tomllib.loads((root / "config/payments.toml").read_text())["sandbox"]["request_timeout"]


if __name__ == "__main__":
    solve_main(solve, [sandbox])
