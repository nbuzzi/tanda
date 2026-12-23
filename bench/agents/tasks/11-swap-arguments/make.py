import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
from taskkit import make_main, python_module, rng_for, write_tree

MESSAGES = ['"started"', '"done (a, b)"', 'f"{len(rows)} rows, {name}"', '"could not read " + name', '", ".join(rows)',
            '"it\'s empty"', 'describe(name, rows)', '"level, message"']


def files():
    rng = rng_for("11")
    tree = {
        "app/logs.py":
            '"""Our own log."""\nLINES = []\n\n\ndef log(level, message, **fields):\n    """Keeps one line."""\n'
            '    extra = "".join(f" {key}={value}" for key, value in fields.items())\n    LINES.append(f"[{level}] {message}{extra}")\n',
        "app/__init__.py": "",
        "README.md": "# App\n\nRun it with `python -m app`.\n",
    }
    for number in range(120):
        code = python_module(rng, 3)
        if rng.random() < 0.6:
            body = []
            for _ in range(rng.randrange(2, 6)):
                level, message = rng.choice(['"info"', '"error"', "level", 'level or "debug"']), rng.choice(MESSAGES)
                body.append(rng.choice([
                    f"    log({level}, {message})\n",
                    f"    log({level}, {message}, user=name, count=len(rows))\n",
                    f"    log(\n        {level},  # how bad it is\n        {message},\n    )\n",
                    f"    log(level={level}, message={message})\n",
                    f"    if rows:\n        log({level}, {message}, first=rows[0])\n",
                ]))
            code = (f"import math\n\nfrom app.logs import log\nfrom app.words import describe\n\n\n{code}\n\n"
                    f"def report_{number}(rows, name, level=\"info\"):\n{''.join(body)}    return math.log(len(rows) + 1, 2)\n")
        elif rng.random() < 0.3:
            code += (f"\n\nclass Audit{number}:\n    def log(self, level, message):\n        self.last = (level, message)\n\n"
                     f"    def run(self):\n        self.log(\"info\", \"audit\")\n        return self.last\n")
        tree[f"app/m{number:03}.py"] = code
    tree["app/words.py"] = "def describe(name, rows):\n    return f\"{name}: {rows}\"\n"
    return tree


if __name__ == "__main__":
    make_main(lambda root: write_tree(root, files()))
