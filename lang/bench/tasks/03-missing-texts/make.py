import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
import json

from taskkit import make_main, rng_for, write_tree

PARTS = ["account", "cart", "catalog", "checkout", "common", "help", "orders", "search", "settings", "shipping"]
GROUPS = ["form", "summary", "errors", "buttons", "empty", "dialog"]
KEYS = ["title", "text", "label", "hint", "confirm", "cancel", "retry", "name", "email", "phone", "city", "total"]


def project():
    """The files, and what is missing as (file, key)."""
    rng = rng_for("03")
    tree, missing = {}, set()
    for part in PARTS:
        english = {}
        for group in rng.sample(GROUPS, 5):
            english[group] = {key: f"{part} {group} {key}" for key in rng.sample(KEYS, rng.randrange(6, 11))}
        english["help"] = {"more": {"title": "More help", "text": f"Write to us about {part}"}}
        tree[f"locales/en/{part}.json"] = english
        for language in ["es", "pt"]:
            copy = {group: {key: value if isinstance(value, dict) else f"{language}: {value}" for key, value in keys.items()}
                    for group, keys in english.items()}
            copy["help"] = {"more": dict(english["help"]["more"])}
            for _ in range(rng.choice([0, 1, 1, 2])):
                group = rng.choice([name for name in copy if name != "help"])
                key = rng.choice([key for key, value in copy[group].items() if value])
                if rng.random() < 0.3:
                    copy[group][key] = ""
                else:
                    del copy[group][key]
                missing.add((f"{language}/{part}.json", f"{group}.{key}"))
            if part == "help":
                del copy["help"]["more"]["text"]
                missing.add((f"{language}/{part}.json", "help.more.text"))
            if rng.random() < 0.4:
                copy["old"] = {"banner": "x", "notice": "y"}  # only there in this language, so nothing is missing
            groups = list(copy.items())
            rng.shuffle(groups)
            tree[f"locales/{language}/{part}.json"] = dict(groups)
    return {path: json.dumps(texts, indent=2) + "\n" for path, texts in tree.items()}, missing


if __name__ == "__main__":
    make_main(lambda root: write_tree(root, project()[0]))
