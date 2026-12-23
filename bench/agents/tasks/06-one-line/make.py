import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
from taskkit import make_main, python_module, rng_for, write_tree

SERVER = '''"""Starts the server."""
import os

DEFAULT_PORT = 8080
HEALTH_PORT = 8081
OLD_PORTS = [80, 8000]


def port():
    return int(os.environ.get("PORT", DEFAULT_PORT))


def main():
    print(f"listening on {port()}, health on {HEALTH_PORT}")


if __name__ == "__main__":
    main()
'''


def files():
    rng = rng_for("06")
    tree = {f"src/part{number}.py": python_module(rng) for number in range(12)}
    tree["src/server.py"] = SERVER
    tree["tests/data/ports.txt"] = "8080\n8081\n"
    return tree


if __name__ == "__main__":
    make_main(lambda root: write_tree(root, files()))
