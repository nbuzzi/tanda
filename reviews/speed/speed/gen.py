import json, os, random, shutil, sys
out = sys.argv[1]; os.makedirs(out, exist_ok=True); os.chdir(out)
r = random.Random(5)
def text(name, s): open(name, "w", encoding="utf-8", newline="").write(s)
C = ["AR","BR","CL","DE","ES","FR","IT","JP"]
letters = "abcdefghijklmnopqrstuvwxyz"
vocabulary = sorted({"".join(r.choice(letters) for _ in range(r.randint(1, 11))) for _ in range(9000)}) + ["the"] * 400
def word(): return vocabulary[int(len(vocabulary) * r.random())]
rows = ["id,name,country,price,active,note"]
for i in range(100000): rows.append(f"{i},{word()} {word()} {i},{r.choice(C)},{r.randrange(100000)/100},{'true' if r.random()<.5 else 'false'},{'' if i%3 else word()}")
text("typed.csv", "\n".join(rows) + "\n")
rows = ["id,title,text"]
for i in range(50000): rows.append(f'{i},"{word()}, {word()}","he said ""{word()}"" and\nleft ñ{i}"')
text("quoted.csv", "\n".join(rows) + "\n")
users = [{"id": i, "name": f"{word()} {word()}", "score": r.randrange(100000)/100, "active": r.random()<.5, "tags": [word() for _ in range(3)],
  "address": {"street": f"{word()} {i}", "city": word(), "country": r.choice(C)}, "note": None if i%3 else word()} for i in range(40000)]
text("typed.json", json.dumps(users, separators=(",", ":")))
text("never.json", json.dumps([{f"k{i}_{k}": k for k in range(6)} for i in range(50000)]))
text("two.json", json.dumps([({"kind": "a", "x": i, "y": 2} if i % 2 else {"kind": "b", "name": word(), "size": i, "at": 3}) for i in range(80000)]))
names = ["id","name","size","at","x","y","kind","owner","state","color"]
def some():
    ks = r.sample(names, r.randint(3, 8)); return {k: r.randrange(1000) for k in ks}
text("mixed.json", json.dumps([some() for _ in range(80000)]))
text("big.json", json.dumps({f"key number {i}": i for i in range(400000)}))
text("matrix.json", json.dumps([[r.randrange(1000) for _ in range(30)] for _ in range(20000)]))
text("escapes.json", json.dumps([f'{word()} "{word()}"\n\t{word()} é 日本 😀 \\ {i}' for i in range(40000)], ensure_ascii=False).replace("é", "\\u00e9"))
def num():
    k = r.randrange(6)
    return [str(r.randrange(10**6)), repr(r.random()), f"{r.randrange(10**6)/1000}", f"{r.random():.3e}", f"-{r.randrange(100)}.5", repr(r.random()*1e18)][k]
text("numbers.json", "[" + ",".join(num() for _ in range(300000)) + "]")
text("ints.json", "[" + ",".join(str(r.randrange(10**r.randint(1, 18))) for _ in range(300000)) + "]")
text("lines.jsonl", "\n".join(json.dumps(u) for u in users[:20000]) + "\n")
book = [word() for _ in range(700000)]
lines = [" ".join(book[i:i+12]) for i in range(0, len(book), 12)]
lines[30000] += " UNIQUE"
text("ascii.txt", "\n".join(lines) + "\n")
text("utf8.txt", "\n".join(" ".join(w.replace("e", "é").replace("o", "日") for w in book[i:i+12]) for i in range(0, 300000, 12)) + "\n")
for i in range(1500):
    os.makedirs(f"many/d{i%25}/sub", exist_ok=True)
    body = [f"line {k} {word()}" for k in range(60)]; body[20] = "here is the old name of it"
    text(f"many/d{i%25}/{'sub/' if i%2 else ''}f{i}.txt", "\n".join(body) + "\n")
text("counter.txt", "\n".join(f"some line {k}" for k in range(200)) + "\ncount = 0\n" + "\n".join(f"more {k}" for k in range(200)) + "\n")
text("log.txt", "first\n")
