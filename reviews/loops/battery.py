import subprocess, sys, os, tempfile, json
exe, name, fix = sys.argv[1], sys.argv[2], len(sys.argv) > 3
sys.stdout.reconfigure(encoding="utf8")
for part in open(name, encoding="utf8").read().split("### ")[1:]:
    title, body = part.split("\n", 1); body = body.rstrip("\n")
    if title.startswith("text no-break") : body = body.replace("x' ==", "x'\u00a0==")
    if title.startswith("text in a list nbsp"): body = body.replace("loop' ,", "loop'\u00a0,")
    with tempfile.TemporaryDirectory() as d:
        f = os.path.join(d, "p.tanda"); open(f, "w", encoding="utf8", newline="\n").write(body)
        def run(*a):
            r = subprocess.run([exe, *a], cwd=d, capture_output=True, stdin=subprocess.DEVNULL, timeout=60)
            return f"[{r.returncode}] " + (r.stdout + r.stderr).decode("utf8", "replace").strip().replace("\n", " | ")[:420]
        print(f"## {title}\n   {body!r}\n   {run('p.tanda', '--seconds', '3')}")
        if fix:
            run("check", "--fix", "p.tanda"); after = open(f, encoding="utf8").read()
            if after != body: print(f"   FIXED {after!r}\n   {run('p.tanda', '--seconds', '3')}")
