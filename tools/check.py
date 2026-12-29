"""Runs everything that has to pass before a commit, its independent parts side by side.

usage: tools/check.sh [PART...]        on Windows: tools/check.ps1 [PART...]

Without a part it runs all of them. `--list` names them. Each part writes to target/check/PART.log, and the end of the log is shown
when it fails. The exit code is 0 only when every part passed.
"""
import os
import shutil
import subprocess
import sys
import threading
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
TARGET = Path(os.environ.get("CARGO_TARGET_DIR") or ROOT / "target")
LOGS = TARGET / "check"
TANDA = TARGET / "debug" / ("tanda.exe" if os.name == "nt" else "tanda")
PYTHON = sys.executable
SHOWN = 60  # lines of a log that failed
MESSAGE = 6  # lines that a panic says, each cut to WIDTH
WIDTH = 300

# PostgreSQL is started for the tests and the pages when this computer has it. `readme` is `examples` with DOCS set to a folder that has only the README.
PARTS = {
    "fmt": [["cargo", "fmt", "--all", "--", "--check"]],
    "clippy": [["cargo", "clippy", "--workspace", "--all-targets", "--locked", "--", "-D", "warnings"]],
    "test": [[PYTHON, "tools/postgres.py", "cargo", "test", "--workspace", "--locked", "--no-fail-fast"]],
    "examples": [[PYTHON, "tools/postgres.py", "node", "site/tools/check-examples.mjs", str(TANDA)]],
    "readme": [["node", "site/tools/check-examples.mjs", str(TANDA)]],
    "builtins": [["node", "site/tools/builtins.mjs", "--check"]],
    "site-tools": [["node", "--test", "site/tools/tests/check-examples.test.mjs", "site/tools/tests/speed.test.mjs", "site/tools/tests/project.test.mjs", "site/tools/tests/deploy.test.mjs"], ["in site", "node", "--test", "tools/tests/switch.test.mjs"]],
    "wasm": [["node", "site/tools/wasm.mjs"], ["node", "--test", "site/tools/tests/wasm.test.mjs"]],
    "tasks": [[PYTHON, "bench/agents/selftest.py", "--tanda", str(TANDA)]],
    "bench": [[PYTHON, "-m", "unittest", "discover", "bench/agents/test"]],
}
BUILD = ["cargo", "test", "--workspace", "--locked", "--no-run"]


def as_a_user() -> list[str]:
    """Root may write to files that are read-only, and the tests about rights would find nothing. Without these rights root is like others."""
    if os.name == "nt" or os.geteuid() != 0 or not shutil.which("setpriv"):
        return []
    return ["setpriv", "--bounding-set=-dac_override,-dac_read_search,-fowner", "--inh-caps=-all"]


def run(name: str, commands: list[list[str]], environment: dict[str, str]) -> bool:
    prefix = as_a_user() if name == "test" else []
    with open(LOGS / f"{name}.log", "wb") as log:
        for command in commands:
            # The pages read their data from the folder of the site.
            folder, command = (ROOT / "site", command[1:]) if command[0] == "in site" else (ROOT, command)
            program = shutil.which(command[0]) or command[0]
            log.write(("$ " + " ".join(command) + "\n").encode())
            log.flush()
            try:
                done = subprocess.run([*prefix, program, *command[1:]], cwd=folder, env=environment, stdin=subprocess.DEVNULL, stdout=log, stderr=log)
            except OSError as error:
                log.write(f"{error}\n".encode())
                return False
            if done.returncode != 0:
                return False
    return True


def tail(name: str) -> str:
    lines = (LOGS / f"{name}.log").read_text(encoding="utf-8", errors="replace").splitlines()
    wrong = []
    for i, line in enumerate(lines):
        if "panicked at" in line:
            # The reason stands in the lines after it, up to an empty one or the note about backtraces.
            message = lines[i + 1 : i + 1 + MESSAGE]
            end = next((n for n, text in enumerate(message) if not text.strip() or text.startswith(("note: ", "stack backtrace:"))), MESSAGE)
            wrong.append("\n  ".join(text[:WIDTH] for text in [line, *message[:end]]))
        elif "FAILED" in line or line.startswith(("error", "not ok")):
            wrong.append(line)
    head = [f"  {text}" for text in wrong[:20]] + (["  ..."] if wrong else [])
    return "\n".join(head + [f"  {line}" for line in lines[-SHOWN:]])


def main() -> int:
    wanted = sys.argv[1:]
    if "--list" in wanted or "--help" in wanted or "-h" in wanted:
        print(__doc__ + "\nparts: " + " ".join(PARTS))
        return 0
    if unknown := [name for name in wanted if name not in PARTS]:
        print(f"no part {unknown[0]}; there are: {' '.join(PARTS)}", file=sys.stderr)
        return 2
    wanted = wanted or list(PARTS)
    LOGS.mkdir(parents=True, exist_ok=True)
    environment = {**os.environ, "CARGO_TERM_COLOR": "never", "NO_COLOR": "1", "PYTHONUTF8": "1"}
    failed = []
    say = threading.Lock()

    def part(name: str, commands: list[list[str]], environment: dict[str, str] = environment) -> None:
        start = time.monotonic()
        good = run(name, commands, environment)
        with say:
            print(f"{'ok    ' if good else 'FAILED'} {name:<12} {time.monotonic() - start:6.1f} s", flush=True)
            if not good:
                failed.append(name)
                print(tail(name), flush=True)

    if set(wanted) - {"fmt", "builtins", "site-tools", "bench", "clippy"}:
        part("build", [BUILD])
        if failed:
            return 1
    readme = LOGS / "readme"
    readme.mkdir(exist_ok=True)
    shutil.copy(ROOT / "README.md", readme)
    threads = [
        threading.Thread(target=part, args=(name, PARTS[name], {**environment, "DOCS": str(readme)} if name == "readme" else environment))
        for name in wanted
    ]
    for thread in threads:
        thread.start()
    for thread in threads:
        thread.join()
    print(f"FAILED: {' '.join(failed)}" if failed else f"all {len(wanted)} parts passed")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
