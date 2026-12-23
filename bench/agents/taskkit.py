"""What the tasks share: building a folder, comparing it with what it should be, and reading the agent's final answer."""
import os
import random
import re
import subprocess
import sys
import traceback
from pathlib import Path

IGNORED = {".git", ".tanda", "__pycache__", ".pytest_cache"}


class Wrong(Exception):
    """The agent did not solve the task. The text says why."""


def need(condition, reason):
    if not condition:
        raise Wrong(reason)


# Folders

def write_tree(root, files):
    """Writes {path: text or bytes}. Text becomes UTF-8 with the line ends it has, on every system."""
    for path, content in files.items():
        target = Path(root, path)
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_bytes(content if isinstance(content, bytes) else content.encode("utf-8"))


def read_tree(root):
    """{path: bytes} of a folder, without what Git, Python and `tanda undo` keep there for themselves."""
    found = {}
    for folder, folders, names in os.walk(root):
        folders[:] = [name for name in folders if name not in IGNORED]
        for name in names:
            path = Path(folder, name)
            if path.suffix != ".pyc":
                found[path.relative_to(root).as_posix()] = path.read_bytes()
    return found


def as_bytes(files):
    return {path: content if isinstance(content, bytes) else content.encode("utf-8") for path, content in files.items()}


def same_tree(root, expected, but=()):
    """Every file is there with exactly these bytes, and no other file. Paths in `but` are left to the caller."""
    found, expected = read_tree(root), as_bytes(expected)
    for reason, paths in [
        ("missing", expected.keys() - found.keys()),
        ("left over or not asked for", found.keys() - expected.keys()),
        ("not as it should be", {path for path in expected.keys() & found.keys() if expected[path] != found[path]}),
    ]:
        paths = sorted(paths - set(but))
        need(not paths, f"{len(paths)} files {reason}: {', '.join(paths[:3])}")


def text_of(root, path):
    """The text of a file that the agent wrote, without a BOM and with \\n as line end."""
    target = Path(root, path)
    need(target.is_file(), f"{path} is not there")
    try:
        return target.read_bytes().decode("utf-8-sig").replace("\r\n", "\n")
    except UnicodeDecodeError:
        raise Wrong(f"{path} is not UTF-8") from None


# Answers

def plain(answer):
    """The lines of an answer without Markdown marks and empty lines."""
    lines = (re.sub(r"^\s*[-\u2022]\s+|[*`|]+", " ", line).strip() for line in answer.splitlines())
    return [line for line in lines if line]


def last_number(answer):
    """The one number in the last line, as text. `1,234` is 1234."""
    lines = plain(answer)
    need(lines, "there is no answer")
    numbers = re.findall(r"(?<![\w.])-?\d{1,3}(?:,\d{3})+(?![\w,])|(?<![\w.])-?\d+(?:\.\d+)?", lines[-1])
    need(len(numbers) == 1, f"the last line should have one number: {lines[-1][:80]!r}")
    return numbers[0].replace(",", "")


def same_items(found, expected, what):
    """Compares two collections as sets and says what is missing or too much."""
    found, expected = set(found), set(expected)
    need(not expected - found, f"{len(expected - found)} {what} missing, such as {sorted(expected - found)[:1]}")
    need(not found - expected, f"{len(found - expected)} {what} too many, such as {sorted(found - expected)[:1]}")


def run_python(*args, **more):
    """Runs Python on what the agent left. Code that does not end is a wrong solution."""
    try:
        return subprocess.run([sys.executable, "-B", *map(str, args)], capture_output=True, text=True, timeout=60, **more)
    except subprocess.TimeoutExpired:
        raise Wrong("the code does not end") from None


# Commands of the three scripts of a task

def make_main(build):
    """make.py FOLDER: fills a new folder."""
    root = Path(sys.argv[1])
    root.mkdir(parents=True, exist_ok=True)
    need(not any(root.iterdir()), f"{root} is not empty")
    build(root)


def check_main(check):
    """check.py FOLDER ANSWER_FILE: exit 0 when solved, 1 when not, 2 when the check itself broke."""
    try:
        check(Path(sys.argv[1]), Path(sys.argv[2]).read_text(encoding="utf-8"))
    except Wrong as reason:
        print(f"no: {reason}")
        sys.exit(1)
    except Exception:
        traceback.print_exc()
        sys.exit(2)
    print("ok")


def solve_main(solve, wrong=()):
    """solve.py FOLDER [N]: solves the task, or makes the mistake number N, and prints the answer."""
    sys.stdout.reconfigure(encoding="utf-8")
    if sys.argv[2:] == ["count"]:
        print(len(wrong))
        return
    action = wrong[int(sys.argv[2])] if len(sys.argv) > 2 else solve
    print(action(Path(sys.argv[1])) or "Done.")


# Git

def git_import(root, commits):
    """Creates a repository from commits, always with the same hashes, and gives back the hashes.

    A commit is a dict with `name`, `email`, `when` (seconds), `text`, `files` ({path: text, or None to delete}), and if needed
    `by` (a committer), `on` (a branch, main when not given) and `merge` (the position of the second parent)."""
    out = []

    def data(text):
        raw = text.encode("utf-8")
        out.append(b"data %d\n%s\n" % (len(raw), raw))

    heads = {}
    for mark, commit in enumerate(commits, 1):
        branch = commit.get("on", "main")
        author = f"{commit['name']} <{commit['email']}> {commit['when']} +0000"
        committer = f"{commit['by'][0]} <{commit['by'][1]}> {commit['when']} +0000" if "by" in commit else author
        out.append(f"commit refs/heads/{branch}\nmark :{mark}\nauthor {author}\ncommitter {committer}\n".encode())
        data(commit["text"])
        parent = heads.get(branch, heads.get("main"))
        if parent:
            out.append(b"from :%d\n" % parent)
        if "merge" in commit:
            out.append(b"merge :%d\n" % (commit["merge"] + 1))
        for path, text in commit["files"].items():
            if text is None:
                out.append(f"D {path}\n".encode())
            else:
                out.append(f"M 100644 inline {path}\n".encode())
                data(text)
        heads[branch] = mark

    def git(*args, **more):
        clean = {**os.environ, "GIT_CONFIG_GLOBAL": os.devnull, "GIT_CONFIG_NOSYSTEM": "1"}
        for name in ("GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE"):
            clean.pop(name, None)
        return subprocess.run(["git", "-C", str(root), *args], check=True, capture_output=True, env=clean, **more).stdout

    git("init", "-q", "-b", "main")
    git("config", "core.autocrlf", "false")
    git("fast-import", "--quiet", "--export-marks=.git/marks", input=b"".join(out))
    git("reset", "-q", "--hard", "main")
    marks = dict(line.split() for line in Path(root, ".git/marks").read_text().splitlines())
    Path(root, ".git/marks").unlink()
    return [marks[f":{mark}"] for mark in range(1, len(commits) + 1)]


# Code that stands around what matters

NOUNS = "order invoice customer product basket shipment refund coupon stock ticket account address report payment session".split()
VERBS = "load store merge split group clean validate render export count filter sort".split()


def python_module(rng, funcs=4):
    """A module of a normal size that has nothing to do with the task. Its functions have distinct names."""
    names = rng.sample([f"{verb}_{noun}s" for verb in VERBS for noun in NOUNS], funcs)
    parts = [f'"""{rng.choice(VERBS).capitalize()} {rng.choice(NOUNS)} records."""\n\nLIMIT = {rng.randrange(10, 500)}\n']
    for name in names:
        noun = name.split("_")[1]
        low, step = rng.randrange(1, 9), rng.randrange(2, 7)
        parts.append(rng.choice([
            f"def {name}({noun}, limit=LIMIT):\n"
            f'    """Gives back at most `limit` of them."""\n'
            f"    chosen = [item for item in {noun} if item is not None]\n"
            f"    if len(chosen) > limit:\n"
            f"        chosen = chosen[:limit]\n"
            f"    return chosen\n",
            f"def {name}({noun}, start={low}):\n"
            f"    total = start\n"
            f"    for position, item in enumerate({noun}):\n"
            f"        if position % {step} == 0:\n"
            f"            total += len(str(item))\n"
            f"    return total\n",
            f"def {name}({noun}):\n"
            f"    # Keys are compared without case.\n"
            f"    seen = {{}}\n"
            f"    for item in {noun}:\n"
            f"        key = str(item).lower()\n"
            f"        seen[key] = seen.get(key, 0) + {low}\n"
            f"    return seen\n",
        ]))
    return "\n\n".join(parts)


def rng_for(task):
    return random.Random(f"tanda-bench-{task}")
