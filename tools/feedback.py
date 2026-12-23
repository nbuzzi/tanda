"""Runs the program of a report and says whether the problem is still there.

usage: feedback.py --tanda PATH REPORT...      a file, a folder with reports, or - for standard input
       gh issue view 12 --json body --jq .body | python3 tools/feedback.py --tanda PATH -

A report has the headings of feedback/TEMPLATE.md. Its program runs in an empty folder with the files under Input, for 20 seconds at most,
and may start no programs and use no network: a report comes from outside, and nothing in it is trusted.
Exit code: 0 all are as expected, 1 some are not or need a person, 2 a report cannot be read."""
import argparse
import re
import subprocess
import sys
import tempfile
import time
from pathlib import Path, PurePosixPath

SECONDS = 20
# The most urgent first.
KINDS = ["wrong result", "crash", "confusing", "slow", "missing"]


class Unreadable(Exception):
    """The report lacks something. The text says what."""


def sections(text):
    """{heading in lower case: text below it}. Lines inside of a code block are never headings."""
    found, name, fence = {}, "", ""
    for line in text.replace("\r\n", "\n").split("\n"):
        mark = re.match(r"\s*(`{3,}|~{3,})", line)
        if fence:
            if mark and mark[1].startswith(fence) and not line.strip().strip(fence[0]):
                fence = ""
        elif mark:
            fence = mark[1]
        elif heading := re.match(r"#{1,6}\s+(.+?)\s*$", line):
            name = heading[1].lower()
            found.setdefault(name, "")
            continue
        found[name] = found.get(name, "") + line + "\n"
    # What GitHub writes for a field that was left empty.
    return {name: "" if body.strip() == "_No response_" else body.strip("\n") for name, body in found.items()}


def blocks(text):
    """The code blocks of a section: [(title or None, text)]."""
    pattern = r"^(?P<fence>`{3,}|~{3,})(?P<info>[^\n]*)\n(?P<body>.*?)^(?P=fence)[ \t]*$"
    out = []
    for block in re.finditer(pattern, text, re.M | re.S):
        title = re.search(r'title="([^"]+)"', block["info"])
        out.append((title and title[1], block["body"]))
    return out


def content(text):
    """A section that is one block, or plain text."""
    found = blocks(text)
    return found[0][1] if found else text


def read(text):
    parts = sections(text)
    report = {name: content(parts.get(name, "")).strip("\n") for name in ["program", "expected", "actual"]}
    if not report["program"].strip():
        raise Unreadable("there is no program under the heading Program")
    report["kind"] = parts.get("kind", "").strip().lower()
    if report["kind"] not in KINDS:
        raise Unreadable(f"the kind is one of: {', '.join(KINDS)}")
    report["files"] = {}
    for title, body in blocks(parts.get("input", "")):
        if not title:
            raise Unreadable('a file under Input needs its name: ```csv title="sales.csv"')
        path = PurePosixPath(title.replace("\\", "/"))
        if path.is_absolute() or ".." in path.parts or ":" in title:
            raise Unreadable(f"{title} is outside of the project folder")
        report["files"][str(path)] = body
    return report


def clean(text):
    return "\n".join(line.rstrip() for line in text.replace("\r\n", "\n").strip().split("\n"))


def run(tanda, report):
    """What the program shows, its exit code and its seconds. None in place of the code when it had to be stopped."""
    with tempfile.TemporaryDirectory(prefix="report-", ignore_cleanup_errors=True) as folder:
        for path, body in report["files"].items():
            target = Path(folder, path)
            target.parent.mkdir(parents=True, exist_ok=True)
            target.write_bytes(body.encode("utf-8"))
        start = time.monotonic()
        command = [tanda, "--all", "--seconds", str(SECONDS), "-"]
        try:
            done = subprocess.run(command, input=report["program"].encode(), cwd=folder, capture_output=True, timeout=SECONDS * 2)
        except subprocess.TimeoutExpired:
            return "", None, time.monotonic() - start
        out = "\n".join(filter(None, (clean(stream.decode("utf-8", "replace")) for stream in [done.stdout, done.stderr])))
        return out, done.returncode, time.monotonic() - start


def verdict(report, out, code):
    if code is None:
        return "HANGS"
    if code not in (0, 1, 2) or "error inside of tanda" in out:
        return "CRASHES"
    if report["expected"].strip() and out == clean(report["expected"]):
        return "as expected"
    if report["actual"].strip() and out == clean(report["actual"]):
        return "STILL THERE"
    return "look at it"


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--tanda", default="tanda", help="the command to test")
    parser.add_argument("reports", nargs="+")
    options = parser.parse_args()
    tanda = str(Path(options.tanda).resolve()) if Path(options.tanda).is_file() else options.tanda

    texts, worst = [], 0
    for name in options.reports:
        if name == "-":
            texts.append(("-", sys.stdin.buffer.read().decode("utf-8", "replace")))
            continue
        path = Path(name)
        files = sorted(p for p in path.glob("*.md") if p.name != "TEMPLATE.md") if path.is_dir() else [path]
        texts += [(str(file), file.read_text(encoding="utf-8")) for file in files]
    reports = []
    for name, text in texts:
        try:
            reports.append((name, read(text)))
        except Unreadable as problem:
            print(f"{name}: {problem}")
            worst = 2
    for name, report in sorted(reports, key=lambda item: KINDS.index(item[1]["kind"])):
        try:
            out, code, seconds = run(tanda, report)
        except OSError as problem:
            sys.exit(f"{options.tanda} cannot be started: {problem}")
        said = verdict(report, out, code)
        print(f"{said:12} {report['kind']:13} {seconds:5.1f} s  {name}")
        if said != "as expected":
            worst = max(worst, 1)
            print("\n".join(f"    {line}" for line in [f"exit {code}", *out.split("\n")[:20]]))
    sys.exit(worst)


if __name__ == "__main__":
    main()
