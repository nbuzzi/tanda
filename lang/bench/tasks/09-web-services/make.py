import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
from taskkit import NOUNS, make_main, rng_for, write_tree


def files(done=False):
    """The project before the change, or after it."""
    rng = rng_for("09")
    tree = {"README.md": "# Services\n\nOne folder per service, each with a `deploy.yaml`.\n"}
    for number, name in enumerate(f"{noun}-{part}" for noun in NOUNS for part in ["front", "api", "worker", "sync"]):
        tier = rng.choice(["web", "web", "worker", "batch"])
        replicas, limit = rng.choice([1, 2, 2, 5]), rng.choice(["256Mi", "512Mi", "2Gi"])
        if done and tier == "web":
            replicas, limit = 3, "1Gi"
        written = rng.choice([tier, tier, f'"{tier}"', f"{tier}  # see the list of tiers"])
        note = rng.choice(["", "", "  # raised after the sale in May"])
        old = rng.choice(["", "", "# tier: web until 2024\n", "# replicas: 4\n"])
        why = rng.choice(["", "    # memory: 4Gi was too much\n"])
        resources = (f"resources:\n  requests:\n    cpu: 100m\n    memory: 128Mi\n  limits:\n    cpu: {rng.choice([1, 2])}\n"
                     f"{why}    memory: {limit}{rng.choice(['', '   # per replica'])}\n")
        parts = [f"tier: {written}\n", f"replicas: {replicas}{note}\n", resources,
                 f"env:\n  - name: TIER_NAME\n    value: web\n  - name: REPLICAS_SEEN\n    value: \"{rng.randrange(1, 4)}\"\n"]
        if number % 3 == 0:
            rng.shuffle(parts)
        tree[f"services/{name}/deploy.yaml"] = f"# {name}\nname: {name}\n{old}{''.join(parts)}"
        tree[f"services/{name}/notes.txt"] = f"{name}: replicas: 2, memory: 512Mi when it started\n"
    return tree


if __name__ == "__main__":
    make_main(lambda root: write_tree(root, files()))
