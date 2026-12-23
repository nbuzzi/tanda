import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
import make
from taskkit import check_main, same_tree


def check(root, answer):
    tree = make.files()
    tree["src/server.py"] = tree["src/server.py"].replace("DEFAULT_PORT = 8080", "DEFAULT_PORT = 9090")
    same_tree(root, tree)


if __name__ == "__main__":
    check_main(check)
