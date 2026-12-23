import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
from taskkit import make_main, rng_for, write_tree

SERVICES = ["account", "billing", "cart", "catalog", "checkout", "login", "mail", "search", "stock", "web"]


def project():
    """The files, and for each service [requests, errors, slowest]."""
    rng = rng_for("16")
    lines, seen, clock = [], {name: [0, 0, 0] for name in SERVICES}, 0
    chance = {name: rng.uniform(0.002, 0.03) for name in SERVICES}
    while len(lines) < 50000:
        clock += rng.randrange(1, 2400)
        at = f"2025-06-03T{clock // 3600000 % 24:02}:{clock // 60000 % 60:02}:{clock // 1000 % 60:02}.{clock % 1000:03}Z"
        name, kind = rng.choice(SERVICES), rng.random()
        if kind < 0.9:
            failed = rng.random() < chance[name]
            status = rng.choice([500, 502, 503]) if failed else rng.choice([200, 200, 200, 201, 304, 404, 422])
            took = min(int(rng.expovariate(1 / 90)) + 1, 990) if rng.random() < 0.97 else rng.randrange(100, 900) * 10
            spent = f"{took}ms" if took < 1000 else f"{took / 1000:.2f}s"
            level = "ERROR" if failed else "INFO "
            path = rng.choice(["/", "/items/500", "/items/17", "/list?limit=500", "/health"])
            lines.append(f"{at} {level} [{name}] req={rng.randrange(16**6):06x} {rng.choice(['GET', 'POST'])} {path} {status} {spent}")
            entry = seen[name]
            entry[0] += 1
            entry[1] += failed
            entry[2] = max(entry[2], took)
            if failed and rng.random() < 0.3:
                lines += ["Traceback (most recent call last):", f"  File \"{name}/main.py\", line {rng.randrange(20, 400)}, in answer",
                          f"TimeoutError: [{name}] no answer after 9999ms"]
        elif kind < 0.95:
            lines.append(f"{at} WARN  [{name}] slow answer from storage, 500 rows in {rng.randrange(100, 9999)}ms")
        else:
            lines.append(f"{at} INFO  [{name}] job cleanup finished in {rng.randrange(1, 60)}.{rng.randrange(10)}s")
    return {"logs/app.log": "\n".join(lines) + "\n"}, seen


if __name__ == "__main__":
    make_main(lambda root: write_tree(root, project()[0]))
