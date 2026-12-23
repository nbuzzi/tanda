import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
from taskkit import make_main, python_module, rng_for, write_tree

DATES = '''"""Days are counted from 2000-01-01."""
import datetime

START = datetime.date(2000, 1, 1)


def iso(days):
    return (START + datetime.timedelta(days=days)).isoformat()


def weekday(days):
    return (START + datetime.timedelta(days=days)).strftime("%w")
'''


def files():
    rng = rng_for("12")
    tree = {
        "utils/__init__.py": "",
        "utils/dates.py": DATES,
        "utils/words.py": "from .dates import iso\n\n\ndef stamp(text, days):\n    return f\"{iso(days)} {text}\"\n",
        "utils/numbers.py": "def twice(value):\n    return value * 2\n",
        "common/__init__.py": "",
        "common/money.py": "def cents(value):\n    return round(value * 100)\n",
        "app/__init__.py": "",
        "docs/layout.md": "# Layout\n\n- `utils/dates.py`: days as text\n- `utils/words.py`: stamps\n- `common/money.py`: amounts\n",
    }
    for number in range(130):
        code, days = python_module(rng, 3), rng.randrange(9000)
        head, body = rng.choice([
            ("from utils.dates import iso", f"iso({days})"),
            ("from utils.dates import iso, weekday as day_name", f"iso({days}) + day_name({days})"),
            ("import utils.dates", f"utils.dates.iso({days})"),
            ("import utils.dates as dates", f"dates.weekday({days})"),
            ("from utils import dates", f"dates.iso({days})"),
            ("from utils import dates, numbers", f"dates.iso(numbers.twice({days}))"),
            ("import importlib", f"importlib.import_module(\"utils.dates\").iso({days})"),
        ] if rng.random() < 0.4 else [
            ("from utils.words import stamp", f"stamp(\"x\", {days})"),
            ("from utils import numbers", f"numbers.twice({days})"),
            ("from common import money", f"money.cents({days})"),
            ("import datetime", f"datetime.date(2020, 1, 1).isoformat() + \"{days}\""),
        ])
        tree[f"app/m{number:03}.py"] = f"{head}\n\n{code}\n\ndef run():\n    return {body}\n"
    return tree


if __name__ == "__main__":
    make_main(lambda root: write_tree(root, files()))
