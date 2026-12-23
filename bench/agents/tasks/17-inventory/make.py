import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
from taskkit import NOUNS, make_main, rng_for, write_tree


def project():
    """The files, and the rows of the inventory."""
    rng = rng_for("17")
    tree, rows = {}, []
    names = [f"{noun}-{part}" for noun in NOUNS for part in ["api", "web", "jobs", "sync"]]
    for name in names:
        version = f"{rng.randrange(1, 4)}.{rng.choice(['0', '1', '10', '2', '20', '3.1'])}"
        region, port, metrics = rng.choice(["de", "no", "us", "br", "no"]), rng.randrange(3000, 9000), rng.randrange(9000, 9999)
        owner = rng.choice(["ana", "bruno", "team-7", "0042", ""])
        quote = rng.choice(["", "", '"', "'"])
        network = rng.choice([
            f"network:\n  port: {port}\n  host: 0.0.0.0\n",
            f"network:\n  host: 0.0.0.0\n  # port: 80 was the old one\n  port: {port}  # behind the proxy\n",
            f"network: {{host: 0.0.0.0, port: {port}}}\n",
        ])
        parts = [f"version: {quote}{version}{quote}{rng.choice(['', '  # next is 9.9'])}\n", f"region: {region}\n", network,
                 f"metrics:\n  port: {metrics}\n  path: /metrics\n", f"depends:\n  - name: {rng.choice(names)}\n    version: 0.1\n"]
        if owner:
            parts.append(f"owner: {chr(34) + owner + chr(34) if owner == '0042' else owner}\n")
        elif rng.random() < 0.5:
            parts.append("# owner: nobody yet\n")
        rng.shuffle(parts)
        file = f"{rng.randrange(16**4):04x}-{name.split('-')[0]}-{name.split('-')[1]}"
        tree[f"services/{file}.yaml"] = f"name: {name}\n{''.join(parts)}"
        rows.append([name, version, region, str(port), owner])
    tree["README.md"] = "# Services\n\nThe name of a file says nothing, the name inside counts.\n"
    return tree, sorted(rows)


if __name__ == "__main__":
    make_main(lambda root: write_tree(root, project()[0]))
