import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
from taskkit import git_import, make_main, python_module, rng_for

PEOPLE = ["Ana Paz", "Bruno Silva", "Carla Berg", "Dmitri Orlov", "Eva Lind"]
# number of the commit -> the value from then on. Only one of them goes from 5 to 3.
SETTINGS = {0: 2, 17: 5, 41: 8, 58: 4, 79: 5, 96: 3, 113: 6, 131: 8}
WORKER = {0: 3, 22: 5, 64: 3, 120: 4}


def commits():
    rng = rng_for("18")
    made, limit = [], 30
    for number in range(160):
        name = rng.choice(PEOPLE)
        text = rng.choice(["Clean up", "Small fixes", "Follow the review", "Update the settings", "Better names", "Work on orders"])
        files = {f"app/{rng.choice(['orders', 'stock', 'mail', 'users'])}/m{rng.randrange(12)}.py": python_module(rng, 2)}
        if rng.random() < 0.2:
            limit = rng.choice([3, 5, 30, 50])
        value = SETTINGS[max(at for at in SETTINGS if at <= number)]
        files["app/settings.py"] = f"\"\"\"Settings.\"\"\"\n\nPAGE_LIMIT = {limit}\nMAX_RETRIES = {value}\nWAIT_RETRIES = {8 - value % 4}\n"
        files["app/worker.py"] = f"MAX_RETRIES = {WORKER[max(at for at in WORKER if at <= number)]}\n\n\ndef tries():\n    return range(MAX_RETRIES)\n"
        made.append({"name": name, "email": f"{name.split()[0].lower()}@example.com", "when": 1735725600 + number * 86400, "text": text,
                     "files": files, "by": ("Merge Bot", "bot@example.com")})
    return made


if __name__ == "__main__":
    make_main(lambda root: git_import(root, commits()))
