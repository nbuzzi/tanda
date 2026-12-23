import json

with open("users.json", encoding="utf-8") as file:
    users = json.load(file)
for user in users:
    if user["score"] < 10:
        user["active"] = False
    user["checked"] = True
with open("out.json", "w", encoding="utf-8") as file:
    file.write(json.dumps(users, ensure_ascii=False, separators=(",", ":")))
print(len(users))
