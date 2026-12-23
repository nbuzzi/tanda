from collections import Counter

with open("book.txt", encoding="utf-8") as file:
    count = Counter(file.read().lower().split())
for word, n in sorted(count.items(), key=lambda item: (-item[1], item[0]))[:20]:
    print(word, n)
