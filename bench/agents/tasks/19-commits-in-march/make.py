import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
from collections import Counter

from taskkit import git_import, make_main, python_module, rng_for

PEOPLE = ["Ana Paz", "Bruno Silva", "Carla Berg", "Dmitri Orlov", "Eva Lind"]
DAY = 86400
START = 1738411200  # 2025-02-01 12:00 UTC
MARCH = range(START + 28 * DAY, START + 59 * DAY)


def project():
    """The commits, and how many each person wrote that count."""
    rng = rng_for("19")
    made, counts, side = [], Counter(), 0
    # Three a day at noon, from February to April. The first and the last day of March have commits that count.
    for number in range(89 * 3):
        name, when = rng.choice(PEOPLE), START + number // 3 * DAY + number % 3 * 60
        email = rng.choice([f"{name.split()[0].lower()}@example.com", f"{name.replace(' ', '.').lower()}@mail.example.com"])
        folder = rng.choice(["api", "api", "web", "jobs"])
        paths = [f"{folder}/{rng.choice(['orders', 'stock', 'users'])}/m{rng.randrange(9)}.py"]
        if rng.random() < 0.15:
            paths.append(f"web/api/m{rng.randrange(9)}.py")
        commit = {"name": name, "email": email, "when": when, "text": rng.choice(["Fix the api", "Clean up", "New rules", "Follow the review"]),
                  "files": {path: python_module(rng, 2) for path in paths}}
        if rng.random() < 0.2:
            commit["by"] = (other := rng.choice(PEOPLE), f"{other.split()[0].lower()}@example.com")
        if number % 20 == 10:
            side = number
            commit["on"] = f"side{number}"
        elif number % 20 == 12:
            # A merge brings the files of the other branch, so it changes the folder too.
            commit.update(merge=side, files=made[side]["files"], text=f"Merge side{side}")
        made.append(commit)
        if when in MARCH and folder == "api" and "merge" not in commit:
            counts[name] += 1
    return made, counts


if __name__ == "__main__":
    make_main(lambda root: git_import(root, project()[0]))
