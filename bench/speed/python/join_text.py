text = "\n".join(f"item {i}: {i * 3}" for i in range(1_000_000))
print(len(text), text[-12:])
