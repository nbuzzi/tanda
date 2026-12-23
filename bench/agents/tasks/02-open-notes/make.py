import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
from taskkit import make_main, python_module, rng_for, write_tree

WORK = ["handle an empty list", "remove after the migration", "ask support about this case", "cover with a test",
        "read the limit from the settings", "this is slow for large customers", "same as in the web client"]
OWNERS = ["ana", "bruno", "carla", "dmitri"]


def project():
    """The files, and how many notes our own code has: all, without a name."""
    rng = rng_for("02")
    tree, counts = {}, [0, 0]

    def note(own):
        owner = rng.random() < 0.6
        if own:
            counts[0] += 1
            counts[1] += not owner
        name = f"({rng.choice(OWNERS)})" if owner else ""
        return f"TODO{name}{rng.choice([':', ':', ' -', ''])} {rng.choice(WORK)}"

    for number in range(150):
        lines = python_module(rng, 5).split("\n")
        if rng.random() < 0.45:
            for _ in range(rng.randrange(1, 4)):
                at = rng.choice([i for i, line in enumerate(lines) if line.startswith("    ") and "TODO" not in line and '"""' not in line])
                lines[at] = f"{lines[at]}  # {note(True)}" if rng.random() < 0.3 else f"{lines[at][:4]}# {note(True)}\n{lines[at]}"
        if number % 25 == 0:
            lines.append('TODO_STATES = ["open", "done"]\n\n\ndef count_todos(todos):\n    return len([t for t in todos if t in TODO_STATES])\n')
        tree[f"src/{rng.choice(['orders', 'stock', 'users', 'mail'])}/part_{number:03}.py"] = "\n".join(lines)
    for number in range(60):
        folder = "vendor/widgets" if number % 3 == 0 else "web"
        body = [f"export function view{number}(items) {{", "  const shown = items.filter(Boolean);", "  return shown.length;", "}", ""]
        if rng.random() < 0.6:
            body.insert(1, f"  // {note(folder == 'web')}")
        tree[f"{folder}/view{number:02}.ts"] = "\n".join(body)
    for number in range(20):
        mark = f"<!-- {note(True)} -->\n" if number % 4 == 0 else ""
        tree[f"web/pages/page{number:02}.html"] = f"<main>\n{mark}<h1>Page {number}</h1>\n</main>\n"
    tree["docs/guide.md"] = "# Guide\n\nWrite code that others can read.\n"
    return tree, counts


if __name__ == "__main__":
    make_main(lambda root: write_tree(root, project()[0]))
