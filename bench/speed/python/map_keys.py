def main():
    keys = {}
    for i in range(1_000_000):
        keys[f"key{i}"] = i
    total = 0
    for i in range(1_000_000):
        total += keys[f"key{i}"]
    print(len(keys), total)


main()
