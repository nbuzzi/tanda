import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
import ast
import re

from taskkit import solve_main

GUARDS = {"login_required", "role_required", "public"}


def solve(root):
    lines = []
    for file in sorted((root / "api").rglob("*.py")):
        for node in ast.walk(ast.parse(file.read_text())):
            if isinstance(node, ast.FunctionDef):
                marks = [mark.func if isinstance(mark, ast.Call) else mark for mark in node.decorator_list]
                route = [mark for mark in node.decorator_list if isinstance(mark, ast.Call) and getattr(mark.func, "attr", "") == "route"]
                if route and not any(isinstance(mark, ast.Name) and mark.id in GUARDS for mark in marks):
                    lines.append(f"- `{route[0].keywords[0].value.elts[0].value} {route[0].args[0].value}`")
    return "These routes are open:\n\n" + "\n".join(lines)


def believes_comments(root):
    lines = []
    for file in sorted((root / "api").rglob("*.py")):
        for block in file.read_text().split("\n\n\n"):
            route = re.search(r'route\(\s*"([^"]+)",\s*methods=\["(\w+)"', block)
            if route and not re.search("@(login_required|role_required|public)", block):
                lines.append(f"{route[2]} {route[1]}")
    return "\n".join(lines)


def one_too_many(root):
    return solve(root) + "\n- `GET /v1/orders`"


if __name__ == "__main__":
    solve_main(solve, [believes_comments, one_too_many])
