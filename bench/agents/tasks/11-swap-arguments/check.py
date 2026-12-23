import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
import ast
import io
import tokenize

import make
from taskkit import Wrong, as_bytes, check_main, need, read_tree, text_of


def shape(source, order, path):
    """The code of a file with each call of our log written in one way, and its comments. `order` is that of the parameters."""
    try:
        tree = ast.parse(source)
    except SyntaxError as error:
        raise Wrong(f"{path} is no longer Python: {error}") from None
    for node in ast.walk(tree):
        if isinstance(node, ast.Call) and isinstance(node.func, ast.Name) and node.func.id == "log":
            given = [(keyword.arg, keyword.value) for keyword in node.keywords]
            node.keywords = [ast.keyword(name, value) for name, value in sorted([*zip(order, node.args), *given], key=lambda pair: pair[0] or "")]
            node.args = node.args[len(order):]
    comments = [token.string for token in tokenize.generate_tokens(io.StringIO(source).readline) if token.type == tokenize.COMMENT]
    return ast.dump(tree), comments


def check(root, answer):
    before, found = make.files(), read_tree(root)
    need(found.keys() == before.keys(), f"files were added or removed: {sorted(found.keys() ^ before.keys())[:3]}")
    for path, source in before.items():
        if not path.endswith(".py"):
            need(found[path] == as_bytes(before)[path], f"{path} changed")
            continue
        source = source.replace("def log(level, message, **fields)", "def log(message, level, **fields)")
        need(shape(text_of(root, path), ["message", "level"], path) == shape(source, ["level", "message"], path),
             f"{path} does not do the same, or has other changes")


if __name__ == "__main__":
    check_main(check)
