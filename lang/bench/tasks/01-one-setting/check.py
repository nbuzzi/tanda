import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
import make
from taskkit import check_main, last_number, need, same_tree


def check(root, answer):
    same_tree(root, make.files())
    need(last_number(answer) == "45", "the answer is 45")


if __name__ == "__main__":
    check_main(check)
