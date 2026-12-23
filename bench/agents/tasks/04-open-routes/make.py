import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
from taskkit import NOUNS, make_main, python_module, rng_for, write_tree

ACTIONS = ["", "/<id>", "/<id>/history", "/<id>/lock", "/export", "/search", "/<id>/notes", "/totals"]


def project():
    """The files, and the open routes as (method, path)."""
    rng = rng_for("04")
    tree, open_routes, number = {}, set(), 0
    for version in ["v1", "v2", "admin"]:
        for noun in NOUNS:
            parts = [f'"""Routes for {noun}s."""\nfrom api.base import bp, login_required, public, role_required\n']
            for action in rng.sample(ACTIONS, rng.randrange(4, 7)):
                number += 1
                method, path = rng.choice(["GET", "GET", "POST", "DELETE"]), f"/{version}/{noun}s{action}"
                route = f'@bp.route("{path}", methods=["{method}"])'
                if rng.random() < 0.25:
                    route = f'@bp.route(\n    "{path}",\n    methods=["{method}"],\n)'
                if number % 31 == 0:
                    guard = rng.choice(["# @login_required", "", "# @public would be wrong here, see the login ticket"])
                    open_routes.add((method, path))
                else:
                    guard = rng.choice(["@login_required"] * 5 + ['@role_required("admin")'] * 2 + ["@public"])
                marks = [mark for mark in ([guard, route] if rng.random() < 0.3 else [route, guard]) if mark]
                if rng.random() < 0.2:
                    marks.append(f"@bp.limit({rng.randrange(5, 60)})")
                parts.append("\n".join(marks) + f"\ndef {method.lower()}_{noun}_{number}(**values):\n    return find_{noun}(values)\n")
            parts.append(f"def find_{noun}(values):\n    # No @login_required here: it is not a route.\n    return values.get(\"id\")\n")
            tree[f"api/{version}/{noun}s.py"] = "\n\n".join(parts)
    tree["api/base.py"] = (
        '"""What every route uses."""\nfrom web import Blueprint\nfrom web.guards import login_required, public, role_required\n\n'
        'bp = Blueprint("api")\n__all__ = ["bp", "login_required", "public", "role_required"]\n')
    for index in range(150):
        tree[f"core/{rng.choice(NOUNS)}/m{index:03}.py"] = python_module(rng)
    return tree, open_routes


if __name__ == "__main__":
    make_main(lambda root: write_tree(root, project()[0]))
