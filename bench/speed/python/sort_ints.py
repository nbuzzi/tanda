numbers = sorted(i * i % 1_000_003 * 617 % 999_983 for i in range(1_000_000))
print(numbers[0], numbers[500_000], numbers[-1])
