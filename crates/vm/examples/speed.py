"""The work of speed.rs in Python, written as one would write it there. Run: python3 crates/vm/examples/speed.py"""
import time


def fib(n):
    return n if n < 2 else fib(n - 1) + fib(n - 2)


def add_for():
    s = 0
    for i in range(10_000_000):
        s += i
    return s


def add_while():
    s = i = 0
    while i < 10_000_000:
        s += i
        i += 1
    return s


def numbers():
    return [i * 7919 % 1_000_003 for i in range(1_000_000)]


def keys():
    m = {}
    for i in range(1_000_000):
        m[f"key{i}"] = i
    return len(m)


def grow():
    s = ""
    for _ in range(1_000_000):
        s += "some text\n"
    return len(s)


def push():
    xs = []
    for i in range(1_000_000):
        xs.append(i)
    return len(xs)


def lines():
    for _ in range(10_000):
        assert eval(compile("6 * 7 + len('hello')", "p", "eval")) == 47


def measure(what, run, times=5):
    best = float("inf")
    for _ in range(times):
        start = time.perf_counter()
        run()
        best = min(best, time.perf_counter() - start)
    print(f"{what:<40}{best * 1e3:9.1f} ms")


measure("fib(30)", lambda: fib(30))
measure("10 million additions, for", add_for)
measure("10 million additions, while", add_while)
measure("make 1 million ints with map", numbers)
measure("the same, and sort them", lambda: sorted(numbers()))
measure("a map of 1 million text keys", keys)
measure("make 1 million texts and join them", lambda: len("\n".join([f"line {i}" for i in range(1_000_000)])))
measure('s += "some text" 1 million times', grow)
measure("push 1 million ints", push)
measure("a line, compiled and run 10000 times", lines, 1)
