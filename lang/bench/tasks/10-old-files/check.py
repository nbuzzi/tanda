import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
import make
from taskkit import check_main, same_tree


def check(root, answer):
    same_tree(root, make.files("Acme.Shared"))


if __name__ == "__main__":
    check_main(check)
