import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
from taskkit import make_main, python_module, rng_for, write_tree


def files(name="get_user"):
    """The project, where the function has this name."""
    rng = rng_for("08")
    tree = {
        "core/users.py":
            f'"""Everything about users."""\nfrom core.events import emit\n\nUSERS = {{}}\n\n\ndef {name}(number):\n'
            f'    """Reads one user. {name} gives back None when it is not there."""\n    emit("get_user", number)\n    return USERS.get(number)\n\n\n'
            f"def get_user_name(number):\n    user = {name}(number)\n    return user[\"name\"] if user else \"\"\n\n\n"
            f"def forget_user(number):\n    USERS.pop(number, None)\n",
        "core/events.py": "SEEN = []\n\n\ndef emit(event, value):\n    SEEN.append((event, value))\n",
        "docs/users.md":
            f"# Users\n\nCall `{name}(number)` to read one, and `get_user_name(number)` for its name.\n\n"
            f"Each call of {name} sends the event \"get_user\".\n",
        "docs/events.md": "# Events\n\n| Event | When |\n|---|---|\n| \"get_user\" | a user was read |\n| \"sign_in\" | a user came in |\n",
    }
    for number in range(210):
        code = python_module(rng, 3)
        kind = rng.random()
        folder = rng.choice(["orders", "stock", "mail", "reports", "web", "jobs"])
        if kind < 0.25:
            code += f"\n\ndef owner_of_{number}(order):\n    # {name} reads the cache first\n    return {name}(order[\"owner\"])\n"
            code = f"from core.users import {name}\n\n{code}"
        elif kind < 0.35:
            code += (f"\n\ndef label_{number}(order):\n    user = users.{name}(order[\"owner\"])\n"
                     f"    return user and users.get_user_name(order[\"owner\"])\n")
            code = f"from core import users\n\n{code}"
        elif kind < 0.42:
            code += f"\n\ndef names_{number}(numbers):\n    return list(map({name}, numbers)), [get_user_name(n) for n in numbers]\n"
            code = f"from core.users import (\n    {name},\n    get_user_name,\n)\n\n{code}"
        elif kind < 0.48:
            quote = rng.choice("\"'")
            code += f"\n\ndef is_read_{number}(event):\n    return event == {quote}get_user{quote}\n"
        elif kind < 0.53:
            code += f"\n\ndef get_user_names_{number}(rows):\n    return [row[\"get_user_name\"] for row in rows]\n"
        tree[f"{folder}/m{number:03}.py"] = code
    tree["legacy/users.py"] = "def get_user(number, strict=False):\n    return {\"id\": number, \"strict\": strict}\n"
    for number in range(8):
        tree[f"legacy/page{number}.py"] = f"from legacy.users import get_user\n\n\ndef page(number):\n    return get_user(number, strict={number % 2 == 0})\n"
    return tree


if __name__ == "__main__":
    make_main(lambda root: write_tree(root, files()))
