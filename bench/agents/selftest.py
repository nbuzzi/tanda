"""Tests the tasks without an agent: each check has to refuse the untouched folder and the wrong solutions, and accept the right one.

usage: selftest.py [--tanda PATH] [part of a task's name]
With the language's own program, its solutions (solve.tanda) are tried as well: what a task needs has to exist in the language."""
import argparse
import json
import os
import re
import subprocess
import sys
import tempfile
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import taskkit

TASKS = Path(__file__).resolve().parent / "tasks"


def script(task, name, *args):
    return subprocess.run([sys.executable, "-B", str(task / name), *map(str, args)], capture_output=True, timeout=120)


def solve_in_tanda(tanda, task, root):
    """Runs solve.tanda in the folder and gives back what an agent would read, without the list of changed files."""
    done = subprocess.run([tanda, "--json", "--allow-exec=git", "--root", root, task / "solve.tanda"], capture_output=True, timeout=120)
    result = json.loads(done.stdout)
    if not result["ok"]:
        raise RuntimeError(f"solve.tanda failed: {result['errors']}")
    value = result["value"]
    return "\n".join(result["printed"] + ([] if value is None else [str(value)])).encode()


def try_out(task, work, *action):
    """Makes the folder, lets solve.py act on it when asked to, and gives back the exit code and the words of the check."""
    root, answer = work / "project", work / "answer.txt"
    made = script(task, "make.py", root)
    if made.returncode:
        raise RuntimeError(f"make.py failed: {made.stderr.decode()}")
    said = b"I looked at it."
    if action[:1] == ("tanda",):
        said = solve_in_tanda(action[1], task, root)
    elif action:
        solved = script(task, "solve.py", root, *action[1:])
        if solved.returncode:
            raise RuntimeError(f"solve.py {action[1:]} failed: {solved.stderr.decode()}")
        said = solved.stdout
    answer.write_bytes(said)
    before = taskkit.read_tree(root)
    done = script(task, "check.py", root, answer)
    if taskkit.read_tree(root) != before:
        raise RuntimeError("check.py changed the folder")
    return done.returncode, (done.stdout + done.stderr).decode(errors="replace").strip(), before


def test(task, tanda=None):
    """The problems of one task, what happened in each case, and how many files it has."""
    problems, notes = [], []
    prompt = (task / "prompt.txt").read_text(encoding="utf-8")
    if re.search(r"\b(tanda|mcp|grep|sed|jq|bash|tool|script)\b", prompt, re.I):
        problems.append("the prompt names a tool")
    count = int(script(task, "solve.py", ".", "count").stdout)
    cases = [("untouched", 1, []), ("solved", 0, ["solve"])] + [(f"wrong {n}", 1, ["wrong", n]) for n in range(count)]
    if tanda and (task / "solve.tanda").is_file():
        cases.append(("solved in tanda", 0, ["tanda", tanda]))
    trees = []
    for name, expected, action in cases:
        with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as folder:
            code, said, tree = try_out(task, Path(folder), *action)
        trees.append(tree)
        notes.append(f"{name}: {said}")
        if code != expected:
            problems.append(f"{name}: exit {code} in place of {expected}: {said[:300]}")
    # The same folder each time, or runs could not be compared.
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as folder:
        script(task, "make.py", Path(folder, "project"))
        if taskkit.read_tree(Path(folder, "project")) != trees[0]:
            problems.append("make.py does not always make the same folder")
    return problems, notes, count, trees[0]


def test_answers():
    """Reading an answer accepts the usual ways to write a number, and nothing vague."""
    for text, value in [("45", "45"), ("**45**", "45"), ("It is:\n\n45 seconds.\n", "45"), ("1,234", "1234"), ("| 12.5 |", "12.5"), ("`-3`", "-3")]:
        assert taskkit.last_number(text) == value, text
    for text in ["", "forty", "45 or 90", "v2", "\n\n"]:
        try:
            taskkit.last_number(text)
        except taskkit.Wrong:
            continue
        raise AssertionError(f"{text!r} is no answer")


def main():
    start = time.monotonic()
    test_answers()
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("wanted", nargs="?", default="", help="part of a task's name")
    parser.add_argument("--tanda", type=os.path.abspath, help="the program tanda")
    options = parser.parse_args()
    wanted = options.wanted
    tasks = [task for task in sorted(TASKS.iterdir()) if wanted in task.name and (task / "make.py").is_file()]
    failed = wrong = 0
    with ThreadPoolExecutor(os.cpu_count() or 4) as pool:
        for task, (problems, notes, count, tree) in zip(tasks, pool.map(lambda task: test(task, options.tanda), tasks)):
            failed += bool(problems)
            wrong += count
            size = sum(map(len, tree.values()))
            print(f"{'FAIL' if problems else 'ok  '} {task.name:24} {len(tree):4} files {size / 1000:7.0f} KB  {count} wrong solutions refused")
            for line in problems + (notes if wanted else []):
                print(f"       {line}")
    print(f"{len(tasks) - failed} of {len(tasks)} tasks are sound, {wrong} wrong solutions, {time.monotonic() - start:.1f} s")
    sys.exit(1 if failed or not tasks else 0)


if __name__ == "__main__":
    main()
