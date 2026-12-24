"""Tries the app as somebody who uses it. Only for Linux.
usage: python3 trial/check.py PATH_TO_TANDA"""
import json
import os
import shutil
import signal
import subprocess
import sys
import tempfile
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
TANDA = str(Path(sys.argv[1]).resolve())
ALLOW = "--allow-lib=./libengine.so,libc.so.6"

with tempfile.TemporaryDirectory() as folder:
    root = Path(folder)
    for file in (HERE / "app").glob("*.tanda"):
        if file.is_file():
            shutil.copy(file, root)
    subprocess.run(["sh", HERE / "engine" / "build.sh", folder], check=True)
    closed = root / "closed.txt"

    def start(pieces, end=None):
        """Gives the pieces to the app, with a pause in seconds after each. `end` is a signal after the last one."""
        closed.unlink(missing_ok=True)
        command = [TANDA, "--seconds", "0", ALLOW, "main.tanda"]
        environment = {**os.environ, "ENGINE_CLOSED": str(closed)}
        pipe = subprocess.PIPE
        app = subprocess.Popen(command, cwd=root, env=environment, stdin=pipe, stdout=pipe, stderr=pipe, text=True)
        for text, pause in pieces:
            app.stdin.write(text)
            app.stdin.flush()
            time.sleep(pause)
        if end:
            app.send_signal(end)
        out, err = app.communicate(timeout=30)
        return app.returncode, out, err

    for file in sorted(root.glob("*.tanda")):
        if file.name != "main.tanda" and file.is_file():
            subprocess.run([TANDA, "test", ALLOW, file.name], cwd=root, check=True)

    code, out, err = start([("scene game\nstart\nwait 0.6\ngain 2 0.5\ngain 9 1\nstart\nstatus\nstop\ndance\nquit\n", 0)])
    assert code == 0 and closed.exists(), (out, err)
    for line in ["live", "not done: there is no source 9", "not done: the engine cannot do that now", "not done: unknown command dance", "off"]:
        assert line in out.splitlines(), (line, out)
    kept = json.loads((root / "settings.json").read_text())
    assert kept["scene"] == "game" and kept["sources"][1]["gain"] == 0.5, kept

    # A line in two pieces, an engine that has a trouble of its own, and the end of the input
    code, out, err = start([("address lost\nsta", 0.5), ("rt\n", 1.5), ("status\n", 0.2)])
    assert code == 0 and "the server closed the connection (-20)" in out and closed.exists(), (out, err)

    # Settings that cannot be used: said before the engine opens
    (root / "settings.json").write_text(json.dumps({**kept, "kbit": 5}))
    code, out, err = start([])
    assert code == 1 and "kbit is 5" in err and not closed.exists(), (out, err)

    # A stop ends the program at once, and nothing can close the engine then.
    (root / "settings.json").unlink()
    code, out, err = start([("start\n", 1)], signal.SIGINT)
    assert code == 130 and "live" in out and err.startswith("tanda: stopped"), (code, out, err)
    print("closed after a stop:", closed.exists())
print("all well")
