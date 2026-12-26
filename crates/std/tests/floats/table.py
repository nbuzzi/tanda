"""The right results of the functions in crates/std/src/floats.rs, computed with whole numbers of any size, and how near its own are.

usage: python3 crates/std/tests/floats/table.py              writes table.txt beside this file
       python3 crates/std/tests/floats/table.py check [N]    compares N random arguments of each function (default 100000)

It needs only Python and Cargo. Each line of the table has the function, the bits of its arguments, the bits of the exact result rounded to
the nearest Float, and how many Floats above that our result is: 0 nearly always, 1 or -1 sometimes. Anything else is an error, here and
in tests/floats.rs. Our bits come from `cargo run --example floats -- bits`, so read the difference in Git when the last column changes.
"""
import math
import random
import struct
import subprocess
import sys
from decimal import Decimal, localcontext
from fractions import Fraction
from math import inf, isqrt, nan
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[3]
MORE = 200  # bits beyond the first one that counts
NAN = 0x7FF8000000000000


def bits(x: float) -> int:
    return NAN if x != x else struct.unpack(">Q", struct.pack(">d", x))[0]


def number(b: int) -> float:
    return struct.unpack(">d", struct.pack(">Q", b))[0]


# ---- Exact results. Each function gives a Fraction that is right to about 200 bits, or a float where C99 (annex F) says the result.


def arctan(n: int, d: int, places: int) -> int:
    """atan(n / d) * 2^places for a small n / d"""
    term = total = (n << places) // d
    k = 1
    while term:
        term = -term * n * n // (d * d)
        k += 2
        total += term // k
    return total


PLACES = 1024 + 1074 + 3 * MORE
PI = 4 * (4 * arctan(1, 5, PLACES + 20) - arctan(1, 239, PLACES + 20)) >> 20  # Machin


def turned(x: float) -> tuple[int, int, int]:
    """x = times * pi/2 + rest / 2^places"""
    n, d = abs(x).as_integer_ratio()
    places = MORE + 100 + max(0, -math.frexp(x)[1])
    n = (n << PLACES) // d
    times = (2 * n + PI // 2) // PI  # the nearest: x / (pi/2) + 1/2
    return times, (n - times * PI // 2) >> (PLACES - places), places


def series(r: int, places: int, k: int) -> int:
    """r^k/k! - r^(k+2)/(k+2)! + ...: the sine for k = 1, the cosine for k = 0"""
    term = total = r if k else 1 << places
    while term:
        term = -(term * r >> places) * r >> places
        term = -(-term // ((k + 1) * (k + 2))) if term < 0 else term // ((k + 1) * (k + 2))
        k += 2
        total += term
    return total


def sine(x: float, quarter: int) -> Fraction | float:
    if not math.isfinite(x):
        return nan
    if x == 0:
        return 1.0 if quarter else x
    times, r, places = turned(x)
    times += quarter
    value = Fraction(series(r, places, 1 - times % 2), 1 << places)
    value = -value if times % 4 >= 2 else value
    return -value if x < 0 and not quarter else value


def sin(x: float) -> Fraction | float:
    return sine(x, 0)


def cos(x: float) -> Fraction | float:
    return sine(x, 1)


def tan(x: float) -> Fraction | float:
    if not math.isfinite(x):
        return nan
    return x if x == 0 else sine(x, 0) / sine(x, 1)


def logarithm(x: float, base: int | None) -> Fraction | float:
    if x != x or x < 0:
        return nan
    if x in (0, 1, inf):
        return {0: -inf, 1: 0.0, inf: inf}[x]
    with localcontext() as c:
        c.prec, c.Emax, c.Emin = 70, 10**6, -(10**6)
        value = Decimal(x).ln()
        return Fraction(value / Decimal(base).ln() if base else value)


def exp(x: float) -> Fraction | float:
    if x != x:
        return nan
    return 1.0 if x == 0 else e_to(Decimal(x))


def e_to(x: Decimal) -> Fraction | float:
    with localcontext() as c:
        c.prec, c.Emax, c.Emin = 70, 10**6, -(10**6)
        return inf if x > 1000 else 0.0 if x < -1000 else Fraction(x.exp())


def atan2(y: float, x: float) -> Fraction | float:
    if x != x or y != y:
        return nan
    if y == 0 and not math.copysign(1, x) < 0 or x == inf and abs(y) != inf:
        return math.copysign(0.0, y)
    pi = Fraction(PI, 1 << PLACES)
    if abs(y) == inf or abs(x) == inf:
        angle = pi / 2 if abs(x) != inf else pi if abs(y) != inf else 3 * pi / 4 if x < 0 else pi / 4
    elif x == 0 and y != 0:
        angle = pi / 2
    elif y == 0:
        angle = pi
    else:
        a, b = Fraction(abs(y)), Fraction(abs(x))
        t = min(a, b) / max(a, b)
        # Beyond 2^-1300 only the side on which the angle lies counts.
        places = MORE + 100 + min(1300, max(0, t.denominator.bit_length() - t.numerator.bit_length()))
        v, one = (t.numerator << places) // t.denominator, 1 << places
        for _ in range(8):  # atan(t) = 2 * atan(t / (1 + sqrt(1 + t^2)))
            v = (v << places) // (one + isqrt(one * one + v * v))
        term, total, k = v, v, 1
        while term:
            term = -(term * v >> places) * v >> places
            k += 2
            total += term // k
        angle = Fraction(total << 8, one)
        if a > b:
            angle = pi / 2 - angle
        if x < 0:
            angle = pi - angle
    return -angle if math.copysign(1, y) < 0 else angle


def power(x: float, y: float) -> Fraction | float:
    if y == 0 or x == 1:
        return 1.0
    if x != x or y != y:
        return nan
    a = abs(x)
    whole = math.isfinite(y) and y == int(y)
    negative = math.copysign(1, x) < 0 and whole and int(y) % 2 == 1
    if a in (0, 1, inf) or abs(y) == inf:
        if x < 0 and a != inf and abs(y) != inf and not whole:
            return nan
        size = 1.0 if a == 1 else inf if (a > 1) == (y > 0) else 0.0
        return -size if negative else size
    if x < 0 and not whole:
        return nan
    with localcontext() as c:
        c.prec, c.Emax, c.Emin = 70, 10**6, -(10**6)
        exponent = Decimal(a).ln() * Decimal(y)
    size = e_to(exponent)
    return -size if negative else size


LOGARITHMS = {"ln": None, "log2": 2, "log10": 10}
FUNCTIONS = {"sin": sin, "cos": cos, "atan2": atan2, "pow": power, "tan": tan, "exp": exp}
FUNCTIONS |= {name: (lambda x, base=base: logarithm(x, base)) for name, base in LOGARITHMS.items()}


def nearest(value: Fraction | float) -> float:
    if isinstance(value, float):
        return value
    try:
        return value.numerator / value.denominator  # Python rounds this correctly
    except OverflowError:
        return inf if value > 0 else -inf


def steps(ours: int, right: int) -> int:
    """How many Floats lie from the right one to ours. Both zeros count as one each, so that a wrong sign is seen."""
    place = [-(b & ~(1 << 63)) - 1 if b >> 63 else b for b in (ours, right)]
    return place[0] - place[1]


def error(ours: float, value: Fraction | float) -> float:
    """The distance in units of the last place of the exact value"""
    if isinstance(value, float) or not math.isfinite(ours) or not math.isfinite(nearest(value)):
        return 0.0 if bits(ours) == bits(nearest(value)) else inf
    return float(abs(Fraction(ours) - value) / Fraction(math.ulp(nearest(value))))


def ask(rows: list[tuple]) -> list[int]:
    """The bits that Rust gives"""
    text = "".join(" ".join([name, *(f"{bits(x):016X}" for x in args)]) + "\n" for name, *args in rows)
    command = ["cargo", "run", "-q", "--release", "-p", "tanda-std", "--example", "floats", "--", "bits"]
    done = subprocess.run(command, cwd=ROOT, input=text, stdout=subprocess.PIPE, text=True, check=True)
    return [int(line, 16) for line in done.stdout.splitlines()]


# ---- The chosen arguments

SMALLEST, NORMAL, LARGEST = 5e-324, 2.2250738585072014e-308, 1.7976931348623157e308


def chosen_angles() -> list[float]:
    right = [nearest(Fraction(k * PI, 2 << PLACES)) for k in (1, 2, 3, 4, 5, 6, 7, 8, 100, 12345, 2**19 + 1, 2**20 - 1, 2**20, 2**20 + 1, 10**15, 10**30)]
    near = [f(x, d) for x in right[:4] for f, d in ((math.nextafter, 0), (math.nextafter, inf))]
    edges = [math.pi / 4, math.nextafter(math.pi / 4, 1), 3 * math.pi / 4, 2.0**-27, math.nextafter(2.0**-27, 0), 2.0**-26]
    large = [1647099.0, 1647099.5, 2.0**24, 1e8, 1e10, 2.0**53, 1e16, 1e22, 1e100, 2.0**1000, 1.5 * 2.0**1023, LARGEST]
    # The Float nearest to a multiple of pi/2, for its size, and others that are hard to reduce
    hard = [6381956970095103.0 * 2.0**797, 6411027962775774.0 / 2.0**47, 5702.40478515625, 37182.0, 1e5, 710.0, 355.0, 103993.0]
    plain = [0.1, 0.3, 0.5, 0.7, 1.0, 1.25, 2.0, 3.0, 10.0, 22.0, 100.0, 1000.0]
    small = [SMALLEST, NORMAL, math.nextafter(NORMAL, 0), 1e-300, 1e-20, 1e-8, 1e-4, 0.01]
    some = [0.0, inf, nan] + small + plain + edges + right + near + large + hard
    return some + [-x for x in (0.0, inf, SMALLEST, 0.5, 1.0, 2.0, 4.0, 5.5, 1e22, LARGEST)]


def chosen_sizes() -> list[float]:
    ends = [0.0, -0.0, inf, -inf, nan, -1.0, -SMALLEST, SMALLEST, 3 * SMALLEST, math.nextafter(NORMAL, 0), NORMAL, LARGEST]
    # Where the formula changes from one exponent, or from one constant, to the next
    edges = [f * 2.0**k for f in (math.sqrt(1.5), math.sqrt(3), math.sqrt(2)) for k in (-1, 0, 5)]
    near = [math.nextafter(1, 0), math.nextafter(1, 2), 1 - 1e-9, 1 + 1e-9, 0.999, 1.001, 0.9, 1.1]
    plain = [0.1, 0.3, 0.5, 0.7, 1.0, 1.5, 2.0, 3.0, 5.0, 7.0, 10.0, 100.0, 1000.0, 1024.0, 1e15, 1e22, 1e23, 1e100, 1e-5, 1e-300, math.e]
    return ends + plain + near + edges + [math.nextafter(x, inf) for x in edges]


def chosen_exponents() -> list[float]:
    # The last that is finite, the last that is not subnormal and the last that is not 0, each with the next one
    ends = [709.782712893384, 709.7827128933841, -708.3964185322641, -708.3964185322642, -745.1332191019411, -745.1332191019412]
    half = [math.log(2) / 2, math.nextafter(math.log(2) / 2, 1), 1.5 * math.log(2)]
    some = [0.1, 0.5, 1.0, 2.0, 3.0, 10.0, 22.5, 100.0, 700.0, 999.0, 1000.0, 1001.0, 1e10, LARGEST, SMALLEST, 1e-300, 1e-17, 2.0**-53, 1e-8, 0.01]
    return [0.0, -0.0, inf, -inf, nan] + ends + [s * x for x in some + half for s in (1, -1)]


def chosen_points() -> list[tuple[float, float]]:
    ends = [0.0, -0.0, 1.0, -1.0, inf, -inf, nan]
    out = [(y, x) for y in ends for x in ends]
    for y, x in [(1.0, 2.0), (7.0, 16.0), (11.0, 16.0), (0.1, 0.3), (3.0, 4.0), (1.0, 1e10), (1e-20, 1.0), (5.0, 5.000000000000001), (1.0, 2.0**60)]:
        out += [(a * s, b * t) for a, b in ((y, x), (x, y)) for s in (1, -1) for t in (1, -1)]
    out += [(SMALLEST, SMALLEST), (SMALLEST, NORMAL), (NORMAL, -SMALLEST), (LARGEST, LARGEST), (LARGEST, -1.0), (SMALLEST, LARGEST)]
    out += [(LARGEST, SMALLEST), (SMALLEST, -LARGEST), (1e-310, 3e-310), (1e-310, 1.0), (3e-310, 0.7), (1e308, -1.7e308), (SMALLEST, 2.0)]
    return out


def chosen_powers() -> list[tuple[float, float]]:
    ends = [0.0, -0.0, 1.0, -1.0, 0.5, -0.5, 3.0, -3.0, inf, -inf, nan]
    out = [(x, y) for x in ends for y in ends]
    out += [(2.0, 10.0), (2.0, 0.5), (9.0, 0.5), (10.0, 2.0), (10.0, -2.0), (10.0, 22.0), (10.0, 23.0), (10.0, 308.0), (10.0, 309.0), (10.0, -323.0)]
    out += [(2.0, 1023.0), (2.0, 1024.0), (-2.0, 1023.0), (2.0, -1022.0), (2.0, -1074.0), (2.0, -1075.0), (2.0, -1075.5), (-2.0, -1075.0), (4.0, 511.9999)]
    out += [(1.0000000000000002, 1e18), (0.9999999999999999, 1e18), (0.9999999999999999, -1e19), (1.0000001, 3e9), (1.000001, 5e9), (0.999, 1e10)]
    out += [(1.0000000000000002, 1e300), (-1.0000000000000002, 2.0**53 + 2), (-1.0000000000000002, 2.0**53 - 1), (-1.5, 2.0**52 + 1)]
    out += [(SMALLEST, 0.5), (SMALLEST, 1.0), (SMALLEST, -1.0), (SMALLEST, 2.0), (NORMAL, 0.3), (LARGEST, 0.5), (LARGEST, 1.0000001), (LARGEST, -1.04)]
    out += [(1.2247448713915890, 7.7), (1.7320508075688772, 7.7), (1.2247448713915892, 7.7), (1.7320508075688774, 7.7), (1.1, 1.1), (0.1, 0.1), (-8.0, 3.0)]
    out += [(-8.0, 1 / 3), (2.0, 1e-300), (2.0, SMALLEST), (3.0, 40.0), (7.0, 18.0), (1.5, 1000.0), (0.3, 600.0), (1e-5, 63.0), (123.456, -7.89)]
    return out


def write_table() -> None:
    rows = [(name, x) for name in ("sin", "cos") for x in chosen_angles()]
    rows += [("atan2", *a) for a in chosen_points()] + [("pow", *a) for a in chosen_powers()]
    rows += [("tan", x) for x in chosen_angles()] + [("exp", x) for x in chosen_exponents()]
    rows += [(name, x) for name in LOGARITHMS for x in chosen_sizes()]
    rows = list({(name, *map(bits, args)): (name, *args) for name, *args in rows}.values())
    lines = []
    for (name, *args), ours in zip(rows, ask(rows), strict=True):
        right = bits(nearest(FUNCTIONS[name](*args)))
        off = steps(ours, right)
        assert -1 <= off <= 1, (name, args, hex(ours), hex(right))
        lines.append(" ".join([name, *(f"{bits(x):016X}" for x in args), f"{right:016X}", str(off)]) + "\n")
    (HERE / "table.txt").write_text("".join(lines), encoding="utf-8", newline="\n")
    print(f"{len(lines)} lines")


# ---- Random arguments


def check(count: int) -> None:
    pick = random.Random(1)

    def any_float() -> float:
        return number(pick.getrandbits(64))

    def sized(low: int, high: int) -> float:
        return math.ldexp(pick.uniform(1, 2) * pick.choice((1, -1)), pick.randint(low, high))

    def angle() -> float:
        near = nearest(Fraction(pick.randrange(1 << pick.randint(1, 60)) * PI, 2 << PLACES))
        return pick.choice((any_float(), sized(-30, 30), pick.uniform(-10, 10), near, math.nextafter(near, inf)))

    def point() -> tuple[float, float]:
        x = pick.choice((any_float(), sized(-3, 3), sized(-1074, 1023)))
        return pick.choice((any_float(), sized(-3, 3), x * sized(-4, 4), x * sized(-62, 62))), x

    def base_and_power() -> tuple[float, float]:
        x = pick.choice((abs(any_float()), abs(sized(-20, 20)), abs(sized(-1074, 1023)), 1 + sized(-50, -2), float(pick.randint(-50, 50))))
        size = abs(math.log2(abs(x))) if x and math.isfinite(x) else 1.0
        fits = pick.uniform(-1080, 1080) / size if size else 1.0
        return x, pick.choice((sized(-5, 5), fits, float(round(min(1e300, max(-1e300, fits)))), float(pick.randint(-9, 9))))

    def size() -> tuple[float]:
        return (pick.choice((abs(any_float()), abs(sized(-3, 3)), abs(sized(-1074, 1023)), 1 + sized(-52, -1), float(pick.randint(1, 10**6)))),)

    def exponent() -> tuple[float]:
        return (pick.choice((pick.uniform(-746, 710), pick.uniform(-2, 2), sized(-60, 10), float(pick.randint(-745, 709)))),)

    arguments = {"sin": lambda: (angle(),), "cos": lambda: (angle(),), "atan2": point, "pow": base_and_power}
    arguments |= {"tan": lambda: (angle(),), "exp": exponent} | dict.fromkeys(LOGARITHMS, size)
    failed = False
    for name, make in arguments.items():
        rows = [(name, *make()) for _ in range(count)]
        worst, off = (0.0, ()), 0
        for (_, *args), ours in zip(rows, ask(rows), strict=True):
            value = FUNCTIONS[name](*args)
            off += ours != bits(nearest(value))
            worst = max(worst, (error(number(ours), value), tuple(args)))
        failed |= worst[0] >= 1
        print(f"{name:<6} {count} arguments: the largest error is {worst[0]:.4f} ulp, at {worst[1]}; {off / count:.3%} are not the nearest Float", flush=True)
    if failed:
        sys.exit("an error of 1 ulp or more")


if __name__ == "__main__":
    if sys.argv[1:2] == ["check"]:
        check(int(sys.argv[2]) if len(sys.argv) > 2 else 100_000)
    elif len(sys.argv) == 1:
        write_table()
    else:
        sys.exit(__doc__)
