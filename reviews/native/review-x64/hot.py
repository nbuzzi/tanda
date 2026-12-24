#!/usr/bin/env python3
"""hot.py CALLGRIND_OUT LOOK_PREFIX [N]: where the instructions went, by function of the host, and by block of the machine code.
callgrind has to run with --dump-instr=yes."""
import sys, re, collections, subprocess
out, prefix = sys.argv[1], sys.argv[2]
most = int(sys.argv[3]) if len(sys.argv) > 3 else 12
names = {}
def name(kind, text):
    m = re.match(r"\((\d+)\)(?: (.*))?$", text)
    if not m: return text
    if m[2] is not None: names[kind, m[1]] = m[2]
    return names.get((kind, m[1]), "?")
by_fn = collections.Counter(); addr = collections.Counter(); jit = set()
edges = collections.Counter(); whole = collections.Counter(); callee = ""; times = 0
ob = fn = ""; last = 0; skip = False; total = 0
for line in open(out, errors="replace"):
    line = line.rstrip("\n")
    if m := re.match(r"ob=(.*)", line): ob = name("ob", m[1]); continue
    if m := re.match(r"fn=(.*)", line): fn = name("fn", m[1]); continue
    if m := re.match(r"(cob|cfn|cfi|cfl|fl|fi|fe)=(.*)", line):
        what = name({"cob": "ob", "cfn": "fn"}.get(m[1], "fl"), m[2])
        if m[1] == "cfn": callee = what
        continue
    if line.startswith("calls="): skip = True; times = int(line[6:].split()[0]); continue
    if line.startswith(("summary:", "totals:")): continue
    m = re.match(r"(0x[0-9a-f]+|\+\d+|-\d+|\*) \S+(?: (\d+))?$", line)
    if not m: continue
    a = m[1]; last = int(a, 16) if a.startswith("0x") else last if a == "*" else last + int(a)
    if skip:
        skip = False; who = "MACHINE CODE" if ob in ("", "???") else fn
        edges[who, callee] += times; whole[who, callee] += int(m[2] or 0); continue
    n = int(m[2] or 0); total += n
    if ob in ("", "???"): addr[last] += n; by_fn["MACHINE CODE"] += n
    else: by_fn[fn] += n
print(f"total {total}")
for f, n in by_fn.most_common(most): print(f"{n:>14} {100*n/total:5.1f}%  {f[:110]}")
print("who asks for memory:")
for (who, what), n in sorted(edges.items(), key=lambda e: -e[1])[:400]:
    if what in ("malloc", "realloc", "calloc") and n > 5000: print(f"  {n:>10} {what} by {who[:100]}")
print("what machine code calls (calls, instructions with all inside):")
for (who, what), n in sorted(whole.items(), key=lambda e: -e[1])[:3000]:
    if who == "MACHINE CODE" and n > total // 200: print(f"  {edges[who, what]:>10} {n:>14} {what[:100]}")
print("dearest calls:")
for (who, what), n in sorted(whole.items(), key=lambda e: -e[1])[:70]: print(f"  {edges[who, what]:>10} {n:>14} {who[:70]} -> {what[:80]}")
if not addr: sys.exit()
code = open(prefix + ".bin", "rb").read()
marks = [(int(l.split(" ", 2)[0]), l.split(" ", 1)[1].strip()) for l in open(prefix + ".marks")]
marks.sort(key=lambda m: m[0])
dis = subprocess.run(["objdump", "-D", "-b", "binary", "-m", "i386:x86-64", "-M", "intel", "--no-show-raw-insn", prefix + ".bin"], capture_output=True, text=True).stdout
lines = []
for l in dis.splitlines():
    p = l.split(":\t")
    if len(p) == 2:
        try: lines.append((int(p[0].strip(), 16), p[1]))
        except ValueError: pass
# The program may have other memory without a name: the code begins at the page from which most of what ran is the start of an instruction.
begins = {a for a, _ in lines}
pages = {(a & ~4095) - 4096 * k for a in addr for k in range(len(code) // 4096 + 1)}
base = max(pages, key=lambda b: sum(n for a, n in addr.items() if a - b in begins))
print("found", 100 * sum(n for a, n in addr.items() if a - base in begins) // sum(addr.values()), "% of it in the code")
count = collections.Counter(); func = collections.Counter()
import bisect
starts = [m[0] for m in marks]
def block(a): return bisect.bisect_right(starts, a) - 1
for a, n in addr.items():
    if 0 <= a - base < len(code): count[block(a - base)] += n; func[marks[block(a - base)][1].split()[0]] += n
print("by function:", func.most_common(6))
shown = {b for b, _ in count.most_common(most)}
for b in sorted(shown):
    if b < 0: continue
    end = marks[b + 1][0] if b + 1 < len(marks) else len(code)
    print(f"\n{marks[b][1]}: {count[b]} ({100*count[b]/total:.1f}%)")
    for a, text in lines:
        if starts[b] <= a < end: print(f"  {addr.get(a + base, 0):>12}  {a:6x}  {text}")
