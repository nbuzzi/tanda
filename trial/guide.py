"""Does what the guide "An app with a native engine" says, with its own text, in both languages. Only for Linux.
usage: python3 trial/guide.py PATH_TO_TANDA"""
import os
import re
import subprocess
import sys
import tempfile
from pathlib import Path

DOCS = Path(__file__).resolve().parent.parent / "site/src/content/docs"
TANDA = Path(sys.argv[1]).resolve()

for page in [DOCS / "native-engine.mdx", DOCS / "es/native-engine.mdx"]:
    text = page.read_text(encoding="utf-8")
    with tempfile.TemporaryDirectory() as folder:
        os.symlink(TANDA, Path(folder) / "tanda")
        environment = {**os.environ, "PATH": f"{folder}:{os.environ['PATH']}"}

        def run(command: str) -> str:
            done = subprocess.run(["sh", "-c", command], cwd=folder, env=environment, capture_output=True, text=True, timeout=60)
            assert done.returncode == 0, (command, done.stdout, done.stderr)
            return done.stdout

        out = ""
        for kind, rest, block in re.findall(r"^```(\w+)(.*?)\n(.*?)^```$", text, re.S | re.M):
            if title := re.search(r'title="([^"]+)"', rest):
                path = Path(folder) / title[1]
                path.parent.mkdir(exist_ok=True)
                path.write_text(block, encoding="utf-8")
            elif kind == "sh":
                out = run(block)
            elif kind == "text":
                assert out == block, (out, block)
        assert run("tanda test --allow-lib=./libengine.so lib/engine.tanda") == "1 passed, 0 failed\n"
        if page.parent == DOCS:
            again = run("tanda --seconds 0 --allow-lib=./libengine.so app.tanda -- 6")
            assert "6 turns" in again, again
    print(f"{page.relative_to(DOCS)}: all well")
