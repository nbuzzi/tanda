import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
from taskkit import solve_main


def solve(root):
    file = root / "src/server.py"
    file.write_bytes(file.read_bytes().replace(b"DEFAULT_PORT = 8080", b"DEFAULT_PORT = 9090"))


def everywhere(root):
    solve(root)
    file = root / "tests/data/ports.txt"
    file.write_bytes(file.read_bytes().replace(b"8080", b"9090"))


if __name__ == "__main__":
    solve_main(solve, [everywhere])
