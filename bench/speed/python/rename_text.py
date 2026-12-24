from pathlib import Path

changed = 0
for path in Path("tree").rglob("*.js"):
    text = path.read_text(encoding="utf-8")
    if "fetchUser" in text:
        path.write_text(text.replace("fetchUser", "loadUser"), encoding="utf-8", newline="\n")
        changed += 1
print(changed)
