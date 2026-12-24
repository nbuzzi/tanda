import sys


def main():
    steps = int(sys.argv[1])
    x = 42
    even = 0
    for _ in range(steps):
        x = x * 16807 % 2147483647
        if x % 2 == 0:
            even += 1
    print(x, even)


main()
