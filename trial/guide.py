"""Does what the guide "An app with a native engine" says, with its own text, in both languages.
usage: python3 trial/guide.py PATH_TO_TANDA
On Windows, from "x64 Native Tools Command Prompt", which has the compiler."""
import os
import re
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

DOCS = Path(__file__).resolve().parent.parent / "site/src/content/docs"
TANDA = Path(sys.argv[1]).resolve()
WINDOWS = os.name == "nt"

for page in [DOCS / "native-engine.mdx", DOCS / "es/native-engine.mdx"]:
    text = page.read_text(encoding="utf-8")
    with tempfile.TemporaryDirectory() as folder, tempfile.TemporaryDirectory() as programs:
        shutil.copy(TANDA, Path(programs) / ("tanda.exe" if WINDOWS else "tanda"))
        environment = {**os.environ, "PATH": f"{programs}{os.pathsep}{os.environ['PATH']}"}

        def run(command: str) -> str:
            # In a list Windows would quote the whole command.
            shell = f"cmd /c {command.strip()}" if WINDOWS else ["sh", "-c", command]
            done = subprocess.run(shell, cwd=folder, env=environment, capture_output=True, encoding="utf-8", timeout=60)
            assert done.returncode == 0, (command, done.stdout, done.stderr)
            return done.stdout

        out = ""
        for kind, rest, block in re.findall(r"^```(\w+)(.*?)\n(.*?)^```$", text, re.S | re.M):
            if title := re.search(r'title="([^"]+)"', rest):
                path = Path(folder) / title[1]
                path.parent.mkdir(exist_ok=True)
                path.write_text(block, encoding="utf-8")
            elif kind == ("sh" if WINDOWS else "bat") and block.startswith(("cc ", "cl ")):
                continue  # the compiler of the other system
            elif kind in ("sh", "bat"):
                out = run(block)
            elif kind == "text":
                assert out == block, (out, block)
        assert run("tanda test --allow-lib=./libengine.so lib/engine.tanda") == "1 passed, 0 failed\n"
        if page.parent == DOCS:
            again = run("tanda --seconds 0 --allow-lib=./libengine.so app.tanda -- 6")
            assert "6 turns" in again, again
    print(f"{page.relative_to(DOCS)}: all well")
