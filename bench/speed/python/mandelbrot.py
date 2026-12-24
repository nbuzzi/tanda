import sys


def steps(cr, ci):
    r = i = 0.0
    for n in range(100):
        rr = r * r
        ii = i * i
        if rr + ii > 4.0:
            return n
        i = 2.0 * r * i + ci
        r = rr - ii + cr
    return 100


def main():
    size = int(sys.argv[1])
    total = 0
    for y in range(size):
        for x in range(size):
            total += steps(3.0 * x / size - 2.0, 2.0 * y / size - 1.0)
    print(total)


main()
