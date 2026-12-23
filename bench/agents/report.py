"""Reads the results of run.py and says, in short Markdown, if the language keeps its promise: a third of the tokens.

usage: report.py NAME... [--out FILE]     (NAME is that of run.py, or a path to a .jsonl)"""
import argparse
import json
import math
import random
import sys
from collections import Counter
from pathlib import Path
from statistics import median

HERE = Path(__file__).resolve().parent
CLAIM = 1 / 3
# Below this no verdict is given.
MIN_TASKS, MIN_RUNS = 10, 3
# The language may solve this much less, as a share of all runs, before that alone refutes it.
MARGIN = 0.05
SAMPLES = 4000
# What each kind of token costs, in input tokens. The proportions are those of the Claude models with a cache of five minutes.
PRICE = {"input": 1, "cache_write": 1.25, "cache_read": 0.1, "output": 5}
METRICS = {
    "all tokens": lambda row: sum(row["tokens"].values()),
    "tokens by price": lambda row: sum(row["tokens"][kind] * price for kind, price in PRICE.items()),
    "output tokens": lambda row: row["tokens"]["output"],
    "turns": lambda row: row["turns"] or 0,
    "seconds": lambda row: row["seconds"],
}


class Refused(Exception):
    """The results cannot be read together."""


# Reading

def load(files):
    """The configuration and the rows of several files. They may differ in the language only when one of them has no runs with it."""
    config, rows = {}, []
    for file in files:
        lines = file.read_text(encoding="utf-8").split("\n")
        lines.pop()  # empty, or cut off while it was written
        if not lines:
            raise Refused(f"{file.name} is empty")
        own = json.loads(lines[0])["config"]
        changed = [key for key in config.keys() & own.keys() if config[key] != own[key]]
        if changed:
            raise Refused(f"{file.name} was measured with another {', '.join(sorted(changed))}")
        config |= own
        rows += [json.loads(line) for line in lines[1:]]
    # A run that was broken and done again counts once.
    latest = {}
    for row in rows:
        key = (row["task"], row["arm"], row["rep"])
        if "broken" in latest.get(key, {"broken": 1}):
            latest[key] = row
        elif "broken" not in row:
            raise Refused(f"the run {' '.join(map(str, key))} is there twice")
    return config, list(latest.values())


def kinds():
    """{task: (kind, who should win)}"""
    tasks = {file.parent.name: json.loads(file.read_text()) for file in HERE.glob("tasks/*/task.json")}
    return {name: (task["kind"], task["favors"]) for name, task in tasks.items()}


# Numbers

def measure(row, metrics):
    """What a run used in each metric, and at the end 1 if it solved its task."""
    return [*(value(row) for value in metrics.values()), int(row["success"])]


def total(cells):
    """The sum over the tasks of the mean of their runs."""
    means = [[sum(column) / len(runs) for column in zip(*runs)] for runs in cells]
    return [sum(column) for column in zip(*means)]


def ratios(normal, other):
    """Use per solved task, the other arm over normal. A failed run is paid for and solves nothing, so a cheap failure is no saving."""
    *spent, solved = normal
    *spent_other, solved_other = other
    if not solved:
        return [0.0 if solved_other else math.nan] * len(spent)
    if not solved_other:
        return [math.inf] * len(spent)
    return [(b / solved_other) / (a / solved) if a else math.nan for a, b in zip(spent, spent_other)]


def interval(values):
    values = sorted(value for value in values if not math.isnan(value))
    if not values:
        return math.nan, math.nan
    return values[int(len(values) * 0.025)], values[min(int(len(values) * 0.975), len(values) - 1)]


def compare(pairs, metrics=METRICS, samples=SAMPLES):
    """`pairs` has (runs of normal, runs of the other arm) for each task. For each metric the ratio and its 95 % interval, and the same for
    the difference in solved runs. A sample draws tasks, and then runs inside of each: tasks differ much more than runs."""
    rng = random.Random(1)
    pairs = [tuple([measure(row, metrics) for row in runs] for runs in pair) for pair in pairs]
    drawn, shares = [], []
    for _ in range(samples):
        sample = [[rng.choices(runs, k=len(runs)) for runs in pair] for pair in rng.choices(pairs, k=len(pairs))]
        normal, other = map(total, zip(*sample))
        drawn.append(ratios(normal, other))
        shares.append((other[-1] - normal[-1]) / len(pairs))
    normal, other = map(total, zip(*pairs))
    columns = zip(metrics, ratios(normal, other), zip(*drawn))
    return {
        "ratios": {name: (now, *interval(column)) for name, now, column in columns},
        "solved": (normal[-1] / len(pairs), other[-1] / len(pairs), *interval(shares)),
    }


def verdict(pairs, found):
    """One word and one sentence."""
    now, low, high = found["ratios"]["all tokens"]
    _, _, price_high = found["ratios"]["tokens by price"]
    normal, other, _, worse_high = found["solved"]
    enough = sum(min(map(len, pair)) >= MIN_RUNS for pair in pairs)
    lost = sum(all(row["success"] for row in a) and not any(row["success"] for row in b) for a, b in pairs)
    numbers = f"{share(now)} of the tokens per solved task (95 % interval {share(low)} to {share(high)})"
    if enough < MIN_TASKS:
        return "too few runs", (f"There are too few runs to decide: {enough} tasks have {MIN_RUNS} runs in both arms and {MIN_TASKS} are needed; "
                                f"so far it is {numbers}.")
    if not normal:
        return "undecided", "The normal tools solved nothing, so there is nothing to compare with, and the measurement itself has to be looked at."
    if worse_high < 0 or other < normal - MARGIN or lost:
        some = f", and never solves {lost} {'task' if lost == 1 else 'tasks'} that the normal tools always solve" if lost else ""
        return "no", f"The claim does not hold, because the agent solves less with the language: {share(other)} in place of {share(normal)} of the runs{some}."
    if low > 1:
        return "no", f"The claim is false, and the language costs more than it saves: {numbers}."
    if low > CLAIM:
        saves = "although it does save something" if high < 1 else "and it is not even sure that anything is saved"
        return "no", f"The claim of a third is false, {saves}: {numbers}."
    if high > CLAIM:
        return "undecided", f"It cannot be decided yet, a third lies inside of the interval: {numbers}."
    if price_high > CLAIM:
        return "undecided", f"The claim holds for the number of tokens but not surely for their price: {numbers}, by price up to {share(price_high)}."
    return "yes", f"The claim holds: {numbers}, and the agent solves {share(other)} of the runs in place of {share(normal)}."


# Writing

def share(value):
    return "–" if math.isnan(value) else "∞" if math.isinf(value) else f"{value * 100:.0f} %"


def short(value):
    return f"{value / 1e6:.2f}M" if value >= 1e6 else f"{value / 1000:.1f}k" if value >= 1000 else f"{value:.0f}"


def spread(rows):
    """Median and the whole spread of the tokens of these runs."""
    values = [METRICS["all tokens"](row) for row in rows]
    return f"{short(median(values))} ({short(min(values))}–{short(max(values))})" if values else "–"


def table(head, rows):
    lines = [head, ["---"] * len(head), *rows]
    return "\n".join("| " + " | ".join(map(str, line)) + " |" for line in lines)


def solved(runs):
    return [row for row in runs if row["success"]]


def compare_arm(arm, cells, about):
    """The part of the report about one arm against `normal`."""
    tasks = sorted(task for task in {task for task, _ in cells} if (task, "normal") in cells and (task, arm) in cells)
    out = [f"## {arm} against normal", ""]
    if not tasks:
        return [*out, "No task has runs in both arms, so there is nothing to compare."]
    alone = sorted({task for task, name in cells if name in ("normal", arm)} - set(tasks))
    if alone:
        out += [f"Not compared, because only one arm has runs: {', '.join(alone)}.", ""]
    pairs = [(cells[task, "normal"], cells[task, arm]) for task in tasks]
    found = compare(pairs)
    word, sentence = verdict(pairs, found)
    normal, other, low, high = found["solved"]
    out += [f"**{word.capitalize()}.** {sentence}", "",
            f"Solved: normal {share(normal)}, {arm} {share(other)}, difference {(other - normal) * 100:+.0f} points ({low * 100:+.0f} to {high * 100:+.0f}).", "",
            table(["per solved task", f"{arm} / normal", "95 % interval"],
                  [[name, share(now), f"{share(low)} to {share(high)}"] for name, (now, low, high) in found["ratios"].items()]), ""]
    rows, each = [], []
    for task, (a, b) in zip(tasks, pairs):
        both = solved(a) and solved(b)
        each += [median(map(METRICS["all tokens"], solved(b))) / median(map(METRICS["all tokens"], solved(a)))] if both else []
        kind, favors = about.get(task, ("?", ""))
        rows.append([task + (" *" if favors else ""), kind, f"{len(solved(a))}/{len(a)}", f"{len(solved(b))}/{len(b)}", spread(solved(a)), spread(solved(b)),
                     share(each[-1]) if both else "–"])
    out += [table(["task", "kind", "solved, normal", f"solved, {arm}", "tokens, normal", f"tokens, {arm}", "ratio"], rows), "",
            "Tokens are the median of the solved runs, with the smallest and the largest. In a task with * the normal tools should win."]
    if each:
        out += ["", f"In the middle task the ratio is {share(median(each))}, and {arm} used fewer tokens in {sum(value < 1 for value in each)} of {len(each)} tasks."]
    groups = {}
    for task, pair in zip(tasks, pairs):
        kind, favors = about.get(task, ("?", ""))
        for name in [kind, "normal should win" if favors else "the others"]:
            groups.setdefault(name, []).append(pair)
    rows = []
    for name, some in groups.items():
        now, low, high = compare(some, {"all tokens": METRICS["all tokens"]}, SAMPLES // 4)["ratios"]["all tokens"]
        rows.append([name, len(some), share(now), f"{share(low)} to {share(high)}"])
    return [*out, "", table(["group", "tasks", "all tokens", "95 % interval"], rows)]


def report(config, rows):
    about = kinds()
    good, broken = [row for row in rows if "broken" not in row], [row for row in rows if "broken" in row]
    cells = {}
    for row in good:
        cells.setdefault((row["task"], row["arm"]), []).append(row)
    language = config.get("tanda", {}).get("version", "none")
    arms = [arm for arm in ["normal", "tanda", "tanda-only"] if any(row["arm"] == arm for row in good)]
    out = ["# Tokens with and without the language", "",
           f"Model {config.get('model')}{', effort ' + config['effort'] if config.get('effort') else ''}, agent {config.get('agent')}, language {language}. "
           f"{len(good)} runs, {len({row['task'] for row in good})} tasks.", ""]
    if broken:
        reasons = Counter(row["broken"].split(":")[0] for row in broken)
        out += [f"{len(broken)} broken runs are left out ({', '.join(f'{reason}: {count}' for reason, count in reasons.most_common())}). "
                "Start run.py again to do them over.", ""]
    others = [arm for arm in arms if arm != "normal"]
    if not others or "normal" not in arms:
        out += ["Only one arm has runs, so there is nothing to compare.", ""]
    else:
        for arm in others:
            out += [*compare_arm(arm, cells, about), ""]
    if arms:
        rows = []
        for arm in arms:
            runs = [row for row in good if row["arm"] == arm]
            tokens = [short(median(row["tokens"][kind] for row in runs)) for kind in PRICE]
            cost = [row["cost"] for row in runs if row["cost"] is not None]
            errors = Counter(row["error"] for row in runs if row.get("error"))
            rows.append([arm, len(runs), *tokens, f"{median(cost):.3f}" if cost else "–", f"{sum(cost):.2f}",
                         ", ".join(f"{name} {count}" for name, count in errors.items()) or "–"])
        out += ["## Each arm", "",
                table(["arm", "runs", "input", "cache write", "cache read", "output", "USD per run", "USD in all", "stopped"], rows), "", "Medians per run.", ""]
        for arm in arms:
            runs = [row for row in good if row["arm"] == arm]
            calls = Counter()
            for row in runs:
                calls.update(row["tools"])
            text = ", ".join(f"{name} {count / len(runs):.1f}" for name, count in calls.most_common(8)) or "none"
            used = sum(any(name.startswith("mcp__tanda") for name in row["tools"]) for row in runs)
            out.append(f"- Calls per run, {arm}: {text}." + ("" if arm == "normal" else f" The language was used in {used} of {len(runs)} runs.")
                       + f" Calls with an error: {sum(row['tool_errors'] for row in runs) / len(runs):.1f}, refused: {sum(row['refused'] for row in runs) / len(runs):.1f}.")
        failed = [row for row in good if not row["success"]]
        if failed:
            out += ["", "## What went wrong", ""]
            out += [f"- {row['task']}, {row['arm']} {row['rep']}: {' '.join(str(row['reason']).split())[:160]}"
                    for row in sorted(failed, key=lambda row: (row["task"], row["arm"], row["rep"]))]
    return "\n".join(out).rstrip() + "\n"


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("names", nargs="+")
    parser.add_argument("--out", help="write it to this file")
    options = parser.parse_args(argv)
    files = [Path(name) if name.endswith(".jsonl") else HERE / "out" / f"{name}.jsonl" for name in options.names]
    text = report(*load(files))
    if options.out:
        Path(options.out).write_text(text, encoding="utf-8", newline="\n")
    else:
        sys.stdout.reconfigure(encoding="utf-8")
        print(text, end="")


if __name__ == "__main__":
    try:
        main()
    except (Refused, OSError) as reason:
        sys.exit(f"stopped: {reason}")
