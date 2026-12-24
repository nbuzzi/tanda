#!/usr/bin/env python3
"""The independent side of the tests of tanda-image. Only the standard library of Python 3.

    vectors.py make         writes the files of tests/data/ beside this script
    vectors.py check DIR    reads what the Rust test `writes_files_for_the_reference` put into DIR, and compares

`zlib` of Python is the real zlib. `make` compresses with it and packs PNG and BMP files by hand, with code that shares nothing with
the crate. `check` inflates with it what the crate compressed, and reads the PNG and BMP files that the crate wrote with a small
reader of its own.

The files of `make` are committed, so `cargo test` needs no Python. Another version of zlib may compress to other bytes: then `make`
changes files, and they are as good as the old ones. A file that is not `.png` is written as text in hex, because the rules of this
repository for line ends would be free to change other files.
"""
import os, struct, sys, zlib

HERE = os.path.dirname(os.path.abspath(__file__))
DATA = os.path.join(HERE, "data")

# The same numbers as in src/lib.rs
MAX_SIDE = 16384
MAX_PIXELS = 36_000_000

SIGNATURE = b"\x89PNG\r\n\x1a\n"
GRAY, RGB, PALETTE, GRAY_ALPHA, RGBA = 0, 2, 3, 4, 6
CHANNELS = {GRAY: 1, RGB: 3, PALETTE: 1, GRAY_ALPHA: 2, RGBA: 4}
KINDS = [(GRAY, 1), (GRAY, 2), (GRAY, 4), (GRAY, 8), (GRAY, 16), (RGB, 8), (RGB, 16), (PALETTE, 1), (PALETTE, 2), (PALETTE, 4),
         (PALETTE, 8), (GRAY_ALPHA, 8), (GRAY_ALPHA, 16), (RGBA, 8), (RGBA, 16)]
NAMES = {GRAY: "gray", RGB: "rgb", PALETTE: "palette", GRAY_ALPHA: "graya", RGBA: "rgba"}
# Adam7: where each pass starts and how far its pixels are apart
PASSES = [(0, 0, 8, 8), (4, 0, 8, 8), (0, 4, 4, 8), (2, 0, 4, 4), (0, 2, 2, 4), (1, 0, 2, 2), (0, 1, 1, 2)]


class Random:
    """A small generator, so that every run makes the same files."""

    def __init__(self, seed):
        self.state = seed

    def next(self):
        self.state = (self.state * 6364136223846793005 + 1442695040888963407) % 2**64
        return self.state >> 33

    def below(self, n):
        return self.next() % n

    def bytes(self, n):
        return bytes(self.below(256) for _ in range(n))


# ---------------------------------------------------------------- pictures to pack

def samples(width, height, color, depth, seed, colors=None):
    """Rows of pixels, each pixel a tuple of samples: slopes with some noise, so that every filter has work."""
    rnd = Random(seed)
    top = (1 << depth) - 1
    rows = []
    for y in range(height):
        row = []
        for x in range(width):
            if color == PALETTE:
                row.append((rnd.below(colors),) if rnd.below(3) == 0 else ((x + 2 * y) % colors,))
                continue
            pixel = []
            for c in range(CHANNELS[color]):
                slope = ((x * (c + 2) + y * (5 - c)) * top) // max(1, (width + height) * 5)
                noise = rnd.below(top // 8 + 1) if rnd.below(4) == 0 else 0
                value = (slope + noise + (top // 3) * c) % (top + 1)
                if rnd.below(11) == 0:
                    value = rnd.below(top + 1)
                pixel.append(value)
            row.append(tuple(pixel))
        rows.append(row)
    return rows


def to_8(value, depth):
    """One sample as a byte: small depths are spread over 0 to 255, and of 16 bits the upper byte is kept."""
    return {1: value * 255, 2: value * 85, 4: value * 17, 8: value, 16: value >> 8}[depth]


def expected(rows, color, depth, palette=None, trns=None):
    """What a reader has to give: RGBA of 8 bits, not premultiplied."""
    out = bytearray()
    for row in rows:
        for p in row:
            if color == GRAY:
                v = to_8(p[0], depth)
                out += bytes((v, v, v, 0 if trns == p else 255))
            elif color == RGB:
                out += bytes(to_8(v, depth) for v in p) + bytes((0 if trns == p else 255,))
            elif color == PALETTE:
                alpha = trns[p[0]] if trns is not None and p[0] < len(trns) else 255
                out += bytes(palette[p[0]]) + bytes((alpha,))
            elif color == GRAY_ALPHA:
                v = to_8(p[0], depth)
                out += bytes((v, v, v, to_8(p[1], depth)))
            else:
                out += bytes(to_8(v, depth) for v in p)
    return bytes(out)


def pack_row(row, depth):
    flat = [v for p in row for v in p]
    if depth == 16:
        return b"".join(struct.pack(">H", v) for v in flat)
    if depth == 8:
        return bytes(flat)
    out, byte, used = bytearray(), 0, 0
    for v in flat:
        byte = byte << depth | v
        used += depth
        if used == 8:
            out.append(byte)
            byte, used = 0, 0
    if used:
        out.append(byte << (8 - used))
    return bytes(out)


def paeth(a, b, c):
    p = a + b - c
    pa, pb, pc = abs(p - a), abs(p - b), abs(p - c)
    return a if pa <= pb and pa <= pc else b if pb <= pc else c


def filter_row(kind, row, prev, step):
    out = bytearray([kind])
    for i, value in enumerate(row):
        a = row[i - step] if i >= step else 0
        b = prev[i]
        c = prev[i - step] if i >= step else 0
        guess = (0, a, b, (a + b) // 2, paeth(a, b, c))[kind]
        out.append((value - guess) & 255)
    return bytes(out)


def unfilter_row(kind, row, prev, step):
    out = bytearray()
    for i, value in enumerate(row):
        a = out[i - step] if i >= step else 0
        b = prev[i]
        c = prev[i - step] if i >= step else 0
        guess = (0, a, b, (a + b) // 2, paeth(a, b, c))[kind]
        out.append((value + guess) & 255)
    return bytes(out)


def scanlines(rows, color, depth, filters, interlace):
    """The bytes before compression. `filters` is one filter for all rows, or "mixed": a different one for each row."""
    step = max(1, CHANNELS[color] * depth // 8)
    height, width = len(rows), len(rows[0])
    images = [rows]
    if interlace:
        images = [[row[x0::dx] for row in rows[y0::dy]] for x0, y0, dx, dy in PASSES]
        images = [image for image in images if image and image[0]]
    out = bytearray()
    for n, image in enumerate(images):
        prev = bytes(len(pack_row(image[0], depth)))
        for y, row in enumerate(image):
            packed = pack_row(row, depth)
            kind = (y + n + 1) % 5 if filters == "mixed" else filters
            out += filter_row(kind, packed, prev, step)
            prev = packed
    return bytes(out)


def chunk(name, data=b""):
    return struct.pack(">I", len(data)) + name + data + struct.pack(">I", zlib.crc32(name + data))


def ihdr(width, height, depth, color, interlace=0, compression=0, filter_method=0):
    return chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, depth, color, compression, filter_method, interlace))


def png(rows, color, depth, filters="mixed", interlace=0, palette=None, trns=None, level=9, split=None, before=(), between=(),
        after=()):
    """A whole file. `before` come ahead of PLTE, `between` ahead of IDAT, `after` ahead of IEND. `split` cuts IDAT into pieces."""
    data = zlib.compress(scanlines(rows, color, depth, filters, interlace), level)
    out = SIGNATURE + ihdr(len(rows[0]), len(rows), depth, color, interlace) + b"".join(before)
    if palette is not None:
        out += chunk(b"PLTE", b"".join(bytes(c) for c in palette))
    if trns is not None:
        if color == GRAY:
            out += chunk(b"tRNS", struct.pack(">H", trns[0]))
        elif color == RGB:
            out += chunk(b"tRNS", struct.pack(">HHH", *trns))
        else:
            out += chunk(b"tRNS", bytes(trns))
    out += b"".join(between)
    pieces = [data] if split is None else split(data)
    out += b"".join(chunk(b"IDAT", piece) for piece in pieces)
    return out + b"".join(after) + chunk(b"IEND")


def make_palette(colors, seed):
    rnd = Random(seed)
    return [(rnd.below(256), rnd.below(256), rnd.below(256)) for _ in range(colors)]


def hex_lines(data):
    return "".join(data[i:i + 64].hex() + "\n" for i in range(0, len(data), 64))


class Folder:
    def __init__(self, name):
        self.path = os.path.join(DATA, name)
        os.makedirs(self.path, exist_ok=True)
        for old in os.listdir(self.path):
            os.remove(os.path.join(self.path, old))
        self.lines = []

    def binary(self, name, data):
        with open(os.path.join(self.path, name), "wb") as f:
            f.write(data)

    def text(self, name, text):
        with open(os.path.join(self.path, name), "w", encoding="utf8", newline="\n") as f:
            f.write(text)

    def pixels(self, name, width, height, rgba):
        assert len(rgba) == width * height * 4
        self.text(name + ".txt", f"{width} {height}\n" + hex_lines(rgba))

    def close(self, head):
        self.text("manifest.txt", head + "".join(line + "\n" for line in self.lines))


# ---------------------------------------------------------------- PNG

def make_png():
    out = Folder("png")

    def good(name, data, pixels):
        out.binary(name + ".png", data)
        out.lines.append(f"ok {name}.png {pixels}")

    def bad(name, data, kind, words):
        out.binary(name + ".png", data)
        out.lines.append(f"bad {name}.png {kind} {words}")

    # Every kind of picture, with each filter alone and mixed, plain and interlaced. 11 by 9 has all seven passes.
    width, height = 11, 9
    for color, depth in KINDS:
        kind = f"{NAMES[color]}{depth}"
        colors = min(1 << depth, 23) if color == PALETTE else None
        palette = make_palette(colors, 100 + depth) if color == PALETTE else None
        rows = samples(width, height, color, depth, 7 * depth + color, colors)
        out.pixels(kind, width, height, expected(rows, color, depth, palette))
        for interlace in (0, 1):
            for filters in (0, 1, 2, 3, 4, "mixed"):
                name = f"{kind}-{'adam7' if interlace else 'plain'}-{'mixed' if filters == 'mixed' else 'filter%d' % filters}"
                good(name, png(rows, color, depth, filters, interlace, palette), kind)

    # tRNS. For gray and RGB one color is transparent, and at 16 bits a pixel that differs only in the lower byte is not.
    for color, depth in KINDS:
        if color in (GRAY_ALPHA, RGBA):
            continue
        kind = f"{NAMES[color]}{depth}-trns"
        colors = min(1 << depth, 23) if color == PALETTE else None
        palette = make_palette(colors, 200 + depth) if color == PALETTE else None
        rows = samples(width, height, color, depth, 9 * depth + color, colors)
        if color == PALETTE:
            # Shorter than the palette, as PNG allows: the rest is opaque
            trns = [Random(300 + depth).below(256) for _ in range(max(1, colors - 1 if depth < 8 else colors // 2))]
        else:
            trns = rows[3][4]
            rows[0][0] = trns
            rows[8][10] = trns
            if depth == 16:
                rows[0][1] = tuple(v ^ 1 for v in trns)
                rows[0][2] = (trns[0] ^ 0x100,) + trns[1:]
        out.pixels(kind, width, height, expected(rows, color, depth, palette, trns))
        for interlace in (0, 1):
            good(f"{kind}-{'adam7' if interlace else 'plain'}", png(rows, color, depth, "mixed", interlace, palette, trns), kind)

    # Small sizes, where passes of Adam7 are empty, and rows end inside of a byte
    for w, h in [(1, 1), (1, 2), (2, 1), (2, 2), (3, 3), (4, 4), (5, 5), (1, 9), (9, 1), (8, 8), (3, 7), (7, 3), (17, 2)]:
        for color, depth in [(RGBA, 8), (GRAY, 1), (PALETTE, 2)]:
            kind = f"size-{w}x{h}-{NAMES[color]}{depth}"
            palette = make_palette(4, w * 16 + h) if color == PALETTE else None
            rows = samples(w, h, color, depth, w * 31 + h, 4)
            out.pixels(kind, w, h, expected(rows, color, depth, palette))
            good(kind + "-adam7", png(rows, color, depth, "mixed", 1, palette), kind)
            good(kind + "-plain", png(rows, color, depth, "mixed", 0, palette), kind)

    # A bigger one, so that the data has several blocks, and each way of zlib to compress
    rows = samples(67, 41, RGBA, 8, 5)
    out.pixels("big", 67, 41, expected(rows, RGBA, 8))
    good("big-stored", png(rows, RGBA, 8, level=0), "big")
    good("big-level1", png(rows, RGBA, 8, level=1), "big")
    good("big-level9", png(rows, RGBA, 8, level=9), "big")
    good("big-adam7", png(rows, RGBA, 8, interlace=1), "big")
    fixed = zlib.compressobj(9, zlib.DEFLATED, 15, 9, zlib.Z_FIXED)
    raw = scanlines(rows, RGBA, 8, "mixed", 0)
    good("big-fixed", SIGNATURE + ihdr(67, 41, 8, RGBA) + chunk(b"IDAT", fixed.compress(raw) + fixed.flush()) + chunk(b"IEND"), "big")
    small = zlib.compressobj(9, zlib.DEFLATED, 9)
    good("big-window512", SIGNATURE + ihdr(67, 41, 8, RGBA) + chunk(b"IDAT", small.compress(raw) + small.flush()) + chunk(b"IEND"),
         "big")

    # IDAT in pieces
    good("big-idat-bytes", png(rows, RGBA, 8, split=lambda d: [d[i:i + 1] for i in range(len(d))]), "big")
    good("big-idat-three", png(rows, RGBA, 8, split=lambda d: [d[:1], d[1:len(d) - 3], d[len(d) - 3:]]), "big")
    good("big-idat-empty", png(rows, RGBA, 8, split=lambda d: [b"", d[:100], b"", b"", d[100:], b""]), "big")

    # Chunks that are skipped
    rows = samples(width, height, RGB, 8, 77)
    out.pixels("skipped", width, height, expected(rows, RGB, 8))
    text = [chunk(b"tEXt", b"Title\0A picture for a test"), chunk(b"zTXt", b"Comment\0\0" + zlib.compress(b"compressed words")),
            chunk(b"iTXt", b"Title\0\0\0es\0T\xc3\xadtulo\0Un t\xc3\xadtulo")]
    good("skipped-gama", png(rows, RGB, 8, before=[chunk(b"gAMA", struct.pack(">I", 45455))]), "skipped")
    good("skipped-srgb", png(rows, RGB, 8, before=[chunk(b"sRGB", b"\0")]), "skipped")
    good("skipped-iccp", png(rows, RGB, 8, before=[chunk(b"iCCP", b"name\0\0" + zlib.compress(b"not a real profile"))]), "skipped")
    good("skipped-text", png(rows, RGB, 8, before=text[:1], between=text[1:2], after=text[2:]), "skipped")
    good("skipped-phys-time-bkgd", png(rows, RGB, 8, before=[chunk(b"pHYs", struct.pack(">IIB", 2835, 2835, 1))],
                                       between=[chunk(b"bKGD", struct.pack(">HHH", 1, 2, 3))],
                                       after=[chunk(b"tIME", struct.pack(">HBBBBB", 2026, 12, 24, 1, 2, 3))]), "skipped")
    good("skipped-private", png(rows, RGB, 8, before=[chunk(b"prVt", b"anything")], after=[chunk(b"zzZz", bytes(300))]), "skipped")
    good("skipped-palette-in-rgb", png(rows, RGB, 8, palette=make_palette(7, 1)), "skipped")
    good("skipped-animation", png(rows, RGB, 8, before=[chunk(b"acTL", struct.pack(">II", 1, 0))]), "skipped")

    # ---- broken files. Each line of the manifest has the kind of the error and words that the message must have.
    rows = samples(4, 3, RGB, 8, 1)
    raw = scanlines(rows, RGB, 8, 0, 0)
    head, idat, end = ihdr(4, 3, 8, RGB), chunk(b"IDAT", zlib.compress(raw)), chunk(b"IEND")
    whole = SIGNATURE + head + idat + end
    out.pixels("tiny", 4, 3, expected(rows, RGB, 8))
    good("tiny", whole, "tiny")

    def damaged(data, at, xor=0x40):
        return data[:at] + bytes([data[at] ^ xor]) + data[at + 1:]

    bad("empty", b"", "broken", "not a PNG file")
    bad("signature-short", SIGNATURE[:5], "broken", "not a PNG file")
    bad("signature-wrong", b"\x89PNG\n\n\x1a\n" + whole[8:], "broken", "not a PNG file")
    bad("signature-only", SIGNATURE, "broken", "cut off")
    bad("is-a-jpeg", b"\xff\xd8\xff\xe0\0\x10JFIF\0" + bytes(40), "broken", "not a PNG file")
    bad("crc-ihdr", damaged(whole, 8 + 8 + 13), "broken", "IHDR|CRC")
    bad("crc-ihdr-data", damaged(whole, 8 + 8 + 3, 1), "broken", "IHDR|CRC")
    bad("crc-idat", damaged(whole, 8 + len(head) + 12), "broken", "IDAT|CRC")
    bad("crc-iend", damaged(whole, len(whole) - 1), "broken", "IEND|CRC")
    bad("crc-text", SIGNATURE + head + damaged(chunk(b"tEXt", b"a\0b"), 9) + idat + end, "broken", "tEXt|CRC")
    bad("cut-in-ihdr", whole[:8 + 14], "broken", "cut off|IHDR")
    bad("cut-in-length", whole[:8 + len(head) + 2], "broken", "cut off")
    bad("cut-in-idat", whole[:8 + len(head) + 15], "broken", "cut off|IDAT")
    bad("cut-in-crc", whole[:len(whole) - 14], "broken", "cut off|IDAT")
    bad("cut-before-iend", whole[:len(whole) - 12], "broken", "cut off|IEND")
    bad("cut-in-iend", whole[:len(whole) - 2], "broken", "cut off|IEND")
    bad("length-beyond-file", SIGNATURE + head + struct.pack(">I", 5000) + idat[4:] + end, "broken", "cut off|IDAT")
    bad("length-too-big", SIGNATURE + head + struct.pack(">I", 0x80000000) + idat[4:] + end, "broken", "IDAT|2147483647")
    bad("name-not-letters", SIGNATURE + head + chunk(b"te1t", b"x") + idat + end, "broken", "four letters")
    bad("order-idat-first", SIGNATURE + idat + head + end, "broken", "IDAT|not with IHDR")
    bad("order-two-ihdr", SIGNATURE + head + head + idat + end, "broken", "IHDR|twice")
    bad("order-ihdr-late", SIGNATURE + head + idat + head + end, "broken", "IHDR|twice")
    bad("order-no-idat", SIGNATURE + head + end, "broken", "no IDAT")
    bad("order-idat-apart", SIGNATURE + head + chunk(b"IDAT", idat[8:20]) + chunk(b"tEXt", b"a\0b") + chunk(b"IDAT", idat[20:-4]) + end,
        "broken", "IDAT|together")
    bad("order-after-iend", whole + chunk(b"tEXt", b"a\0b"), "broken", "after IEND|has to end")
    bad("order-bytes-after-iend", whole + b"\0", "broken", "after IEND|has to end")
    bad("iend-with-data", SIGNATURE + head + idat + chunk(b"IEND", b"x"), "broken", "IEND|not 0")
    bad("critical-unknown", SIGNATURE + head + chunk(b"ABCD", b"x") + idat + end, "unsupported", "ABCD")
    bad("critical-apple", SIGNATURE + chunk(b"CgBI", bytes(4)) + head + idat + end, "broken", "CgBI|not with IHDR")

    def with_head(new_head, data=idat):
        return SIGNATURE + new_head + data + end

    bad("ihdr-short", with_head(chunk(b"IHDR", bytes(12))), "broken", "IHDR|not 13")
    bad("ihdr-long", with_head(chunk(b"IHDR", struct.pack(">IIBBBBBB", 4, 3, 8, RGB, 0, 0, 0, 0))), "broken", "IHDR|not 13")
    bad("size-zero-width", with_head(ihdr(0, 3, 8, RGB)), "broken", "0 by 3|no pixels")
    bad("size-zero-height", with_head(ihdr(4, 0, 8, RGB)), "broken", "4 by 0|no pixels")
    bad("size-side-beyond", with_head(ihdr(MAX_SIDE + 1, 1, 8, RGB)), "limit", f"{MAX_SIDE + 1} by 1|too big|{MAX_SIDE}")
    bad("size-height-beyond", with_head(ihdr(1, MAX_SIDE + 1, 8, RGB)), "limit", f"1 by {MAX_SIDE + 1}|too big")
    bad("size-pixels-beyond", with_head(ihdr(6001, 6000, 8, RGB)), "limit", f"6001 by 6000|too big|{MAX_PIXELS}")
    bad("size-huge", with_head(ihdr(0xFFFFFFFF, 0xFFFFFFFF, 8, RGB)), "limit", "too big")
    bad("size-signed", with_head(ihdr(0x80000000, 1, 8, RGB)), "limit", "too big")
    for color in (1, 5, 7, 255):
        bad(f"ihdr-color{color}", with_head(ihdr(4, 3, 8, color)), "broken", f"IHDR|color type {color}")
    for color, depth in [(GRAY, 3), (GRAY, 0), (GRAY, 32), (RGB, 4), (RGB, 1), (PALETTE, 16), (GRAY_ALPHA, 4), (RGBA, 2), (RGBA, 12)]:
        bad(f"ihdr-{NAMES[color]}-depth{depth}", with_head(ihdr(4, 3, depth, color)), "broken", f"IHDR|bit depth of {depth}")
    bad("ihdr-compression", with_head(ihdr(4, 3, 8, RGB, compression=1)), "broken", "IHDR|compression method 1")
    bad("ihdr-filter", with_head(ihdr(4, 3, 8, RGB, filter_method=1)), "broken", "IHDR|filter method 1")
    bad("ihdr-interlace", with_head(ihdr(4, 3, 8, RGB, interlace=2)), "broken", "IHDR|interlace method 2")

    # Palettes
    prow = samples(4, 3, PALETTE, 2, 3, 4)
    pal = make_palette(4, 9)
    pdata = chunk(b"IDAT", zlib.compress(scanlines(prow, PALETTE, 2, 0, 0)))
    phead = ihdr(4, 3, 2, PALETTE)
    plte = chunk(b"PLTE", b"".join(bytes(c) for c in pal))
    out.pixels("tiny-palette", 4, 3, expected(prow, PALETTE, 2, pal))
    good("tiny-palette", SIGNATURE + phead + plte + pdata + end, "tiny-palette")
    bad("plte-missing", SIGNATURE + phead + pdata + end, "broken", "no PLTE")
    bad("plte-after-idat", SIGNATURE + phead + pdata + plte + end, "broken", "no PLTE")
    bad("plte-late-in-rgb", SIGNATURE + head + idat + plte + end, "broken", "PLTE|after IDAT")
    bad("plte-twice", SIGNATURE + phead + plte + plte + pdata + end, "broken", "PLTE|twice")
    bad("plte-not-colors", SIGNATURE + phead + chunk(b"PLTE", bytes(10)) + pdata + end, "broken", "PLTE|10 bytes")
    bad("plte-empty", SIGNATURE + phead + chunk(b"PLTE") + pdata + end, "broken", "PLTE|0 bytes")
    bad("plte-too-long", SIGNATURE + phead + chunk(b"PLTE", bytes(3 * 5)) + pdata + end, "broken", "PLTE|5 colors")
    bad("plte-257", SIGNATURE + ihdr(4, 3, 8, PALETTE) + chunk(b"PLTE", bytes(3 * 257)) + pdata + end, "broken", "PLTE|771 bytes")
    bad("plte-in-gray", SIGNATURE + ihdr(4, 3, 8, GRAY) + plte + idat + end, "broken", "PLTE|gray")
    short = chunk(b"PLTE", b"".join(bytes(c) for c in pal[:2]))
    worst = [[(3,)] * 4] * 3
    bad("plte-index-beyond", SIGNATURE + phead + short + chunk(b"IDAT", zlib.compress(scanlines(worst, PALETTE, 2, 0, 0))) + end,
        "broken", "color 3|2 colors")
    bad("trns-before-plte", SIGNATURE + phead + chunk(b"tRNS", b"\x01") + plte + pdata + end, "broken", "tRNS|before PLTE")
    bad("trns-after-idat", SIGNATURE + phead + plte + pdata + chunk(b"tRNS", b"\x01") + end, "broken", "tRNS|after IDAT")
    bad("trns-too-long", SIGNATURE + phead + plte + chunk(b"tRNS", bytes(5)) + pdata + end, "broken", "tRNS|5|4 colors")
    bad("trns-twice", SIGNATURE + phead + plte + chunk(b"tRNS", b"\x01") * 2 + pdata + end, "broken", "tRNS|twice")
    bad("trns-in-rgba", SIGNATURE + ihdr(4, 3, 8, RGBA) + chunk(b"tRNS", bytes(6)) + idat + end, "broken", "tRNS|alpha")
    bad("trns-in-graya", SIGNATURE + ihdr(4, 3, 8, GRAY_ALPHA) + chunk(b"tRNS", bytes(2)) + idat + end, "broken", "tRNS|alpha")
    bad("trns-gray-length", SIGNATURE + ihdr(4, 3, 8, GRAY) + chunk(b"tRNS", bytes(1)) + idat + end, "broken", "tRNS|1 byte|not 2")
    bad("trns-rgb-length", SIGNATURE + head + chunk(b"tRNS", bytes(2)) + idat + end, "broken", "tRNS|2 bytes|not 6")

    # The data
    def with_data(data):
        return SIGNATURE + head + chunk(b"IDAT", data) + end

    packed = zlib.compress(raw)
    bad("data-header-check", with_data(b"\x78\x9d" + packed[2:]), "broken", "IDAT|zlib|header")
    bad("data-method", with_data(b"\x77\x09" + packed[2:]), "broken", "IDAT|zlib|method 7")
    bad("data-window", with_data(b"\x88\x1c" + packed[2:]), "broken", "IDAT|zlib|window")
    bad("data-dictionary", with_data(b"\x78\x20" + packed[2:]), "broken", "IDAT|zlib|dictionary")
    bad("data-adler", with_data(damaged(packed, len(packed) - 1)), "broken", "IDAT|Adler-32")
    bad("data-cut", with_data(packed[:len(packed) // 2]), "broken", "IDAT|ends too early")
    bad("data-empty", with_data(b""), "broken", "IDAT")
    bad("data-too-short", with_data(zlib.compress(raw[:-1])), "broken", "IDAT|38 bytes|39")
    bad("data-too-long", with_data(zlib.compress(raw + b"\0")), "broken", "IDAT|more")
    bad("data-one-row-more", with_data(zlib.compress(raw + raw[:13])), "broken", "IDAT|more")
    bad("data-after-zlib", with_data(packed + b"\0"), "broken", "IDAT|after its end")
    bad("data-filter-5", with_data(zlib.compress(raw[:13] + b"\x05" + raw[14:])), "broken", "IDAT|row 1|filter 5")
    bad("data-block-type", with_data(b"\x78\x9c\x07\x00"), "broken", "IDAT|type 3")
    # A small file that asks for a great deal of memory: 10 million zeros for a picture of one pixel
    bomb = zlib.compress(bytes(10_000_000), 9)
    bad("bomb", SIGNATURE + ihdr(1, 1, 8, GRAY) + chunk(b"IDAT", bomb) + end, "broken", "IDAT|more")
    # And the same picture with a chunk that is far bigger than the rest of the file says
    bad("bomb-length", SIGNATURE + ihdr(1, 1, 8, GRAY) + struct.pack(">I", 0x7FFFFFFF) + b"IDAT" + bomb[:20], "broken", "cut off")

    out.close("# Made by tests/vectors.py: `ok FILE PIXELS` has its pixels in PIXELS.txt, `bad FILE KIND WORDS` has to be refused\n")
    return len(out.lines)


# ---------------------------------------------------------------- deflate and zlib

def make_flate():
    out = Folder("flate")
    sentence = ("The quick brown fox jumps over the lazy dog. El veloz murci\u00e9lago hind\u00fa com\u00eda feliz cardillo y kiwi. "
                "Sprites, icons and screenshots are pictures from files. ")
    rnd = Random(42)
    text = "".join(sentence[rnd.below(40):rnd.below(60) + 100] for _ in range(14)).encode("utf8")
    inputs = {"empty": b"", "one": b"a", "text": text, "zeros": bytes(3000), "random": Random(7).bytes(300),
              "runs": b"".join(bytes([i % 7 + 65]) * (i * 13 % 300 + 1) for i in range(40))}
    out.text("inputs.txt", "# Made by tests/vectors.py: a name and its bytes in hex\n"
             + "".join(f"{name} {data.hex() or '-'}\n" for name, data in inputs.items()))
    strategies = {"default": zlib.Z_DEFAULT_STRATEGY, "filtered": zlib.Z_FILTERED, "huffman": zlib.Z_HUFFMAN_ONLY, "rle": zlib.Z_RLE,
                  "fixed": zlib.Z_FIXED}

    def packed(data, level, wbits, strategy, zdict=None):
        c = zlib.compressobj(level, zlib.DEFLATED, wbits, 8, strategy) if zdict is None else zlib.compressobj(
            level, zlib.DEFLATED, wbits, 8, strategy, zdict)
        return c.compress(data) + c.flush()

    for name, data in inputs.items():
        for level in range(10):
            for word, strategy in strategies.items():
                stream = packed(data, level, 15, strategy)
                assert zlib.decompress(stream) == data
                out.lines.append(f"zlib {name}-level{level}-{word} {name} {stream.hex()}")
        for level in (0, 6):
            for word in ("default", "fixed"):
                out.lines.append(f"raw {name}-raw-level{level}-{word} {name} {packed(data, level, -15, strategies[word]).hex()}")
        for bits in range(9, 15):
            out.lines.append(f"zlib {name}-window{bits} {name} {packed(data, 9, bits, zlib.Z_DEFAULT_STRATEGY).hex()}")
        # Blocks that end at a byte, as a server makes them when it sends in pieces
        c = zlib.compressobj(6)
        stream = b"".join(c.compress(data[i:i + 97]) + c.flush(zlib.Z_SYNC_FLUSH) for i in range(0, len(data), 97)) + c.flush()
        out.lines.append(f"zlib {name}-flushed {name} {stream.hex()}")
    out.lines.append(f"dictionary text-dictionary text {packed(text, 9, 15, zlib.Z_DEFAULT_STRATEGY, sentence.encode('utf8')).hex()}")
    out.close("# Made by tests/vectors.py with zlib %s: `KIND NAME INPUT HEX`, and INPUT is a name of inputs.txt\n" % "of Python")
    return len(out.lines)


# ---------------------------------------------------------------- the other direction

def read_png(data):
    """A reader for what the crate writes: 8 bits, RGB or RGBA, not interlaced. Returns width, height and RGBA."""
    assert data[:8] == SIGNATURE, "signature"
    at, chunks = 8, []
    while at < len(data):
        length, name = struct.unpack(">I4s", data[at:at + 8])
        body = data[at + 8:at + 8 + length]
        assert len(body) == length, "a chunk is cut off"
        assert struct.unpack(">I", data[at + 8 + length:at + 12 + length])[0] == zlib.crc32(name + body), "CRC of %r" % name
        chunks.append((name, body))
        at += 12 + length
    names = [name for name, _ in chunks]
    assert names[0] == b"IHDR" and names[-1] == b"IEND" and set(names[1:-1]) == {b"IDAT"}, names
    width, height, depth, color, compression, filter_method, interlace = struct.unpack(">IIBBBBB", chunks[0][1])
    assert (depth, compression, filter_method, interlace) == (8, 0, 0, 0) and color in (RGB, RGBA)
    step = CHANNELS[color]
    raw = zlib.decompress(b"".join(body for name, body in chunks if name == b"IDAT"))
    assert len(raw) == height * (1 + width * step), "length of the data"
    prev, rgba, used = bytes(width * step), bytearray(), set()
    for y in range(height):
        line = raw[y * (1 + width * step):(y + 1) * (1 + width * step)]
        assert line[0] < 5, "filter"
        used.add(line[0])
        prev = unfilter_row(line[0], line[1:], prev, step)
        for x in range(width):
            rgba += prev[x * step:x * step + step] + (b"\xff" if step == 3 else b"")
    return width, height, bytes(rgba), color, used


def read_bmp(data):
    """A reader for what the crate writes: 24 bits, or 32 bits with masks. Returns width, height and RGBA."""
    magic, size, _, offset = struct.unpack("<2sIII", data[:14])
    assert magic == b"BM" and size == len(data)
    head, width, height, planes, bits, compression = struct.unpack("<IiiHHI", data[14:34])
    assert planes == 1 and width > 0 and height != 0
    rows = range(abs(height) - 1, -1, -1) if height > 0 else range(abs(height))
    stride = (width * bits // 8 + 3) & ~3
    assert len(data) >= offset + stride * abs(height)
    if bits == 32:
        assert compression == 3 and head >= 56
        assert struct.unpack("<IIII", data[54:70]) == (0x00FF0000, 0x0000FF00, 0x000000FF, 0xFF000000)
    else:
        assert bits == 24 and compression == 0
    rgba = bytearray()
    for y in rows:
        line = data[offset + y * stride:offset + (y + 1) * stride]
        for x in range(width):
            p = line[x * bits // 8:(x + 1) * bits // 8]
            rgba += bytes((p[2], p[1], p[0], p[3] if bits == 32 else 255))
    return width, abs(height), bytes(rgba), bits


def check(folder):
    names = sorted(os.listdir(folder))
    done = {"png": 0, "bmp": 0, "zlib": 0, "deflate": 0}
    bytes_in = bytes_out = 0
    filters, kinds = set(), set()
    for name in names:
        stem, _, kind = name.rpartition(".")
        if kind not in done:
            continue
        with open(os.path.join(folder, name), "rb") as f:
            data = f.read()
        if kind in ("png", "bmp"):
            with open(os.path.join(folder, stem + ".rgba"), "rb") as f:
                want = f.read()
            want_width, want_height = struct.unpack("<II", want[:8])
            if kind == "png":
                width, height, rgba, color, used = read_png(data)
                filters |= used
                kinds.add("RGB" if color == RGB else "RGBA")
                bytes_in += len(rgba) if color == RGBA else len(rgba) // 4 * 3
                bytes_out += len(data)
            else:
                width, height, rgba, bits = read_bmp(data)
                kinds.add("BMP of %d bits" % bits)
            assert (width, height) == (want_width, want_height), name
            assert rgba == want[8:], name + ": other pixels"
        else:
            with open(os.path.join(folder, stem + ".plain"), "rb") as f:
                want = f.read()
            got = zlib.decompress(data) if kind == "zlib" else zlib.decompress(data, -15)
            assert got == want, name + ": other bytes"
        done[kind] += 1
    assert done["png"] and done["zlib"] and done["deflate"], "the folder has no files of the Rust test: %r" % done
    print("zlib %s read everything that tanda-image wrote:" % zlib.ZLIB_RUNTIME_VERSION)
    print("  %(png)d PNG files, %(bmp)d BMP files, %(zlib)d zlib streams, %(deflate)d deflate streams" % done)
    print("  kinds: %s; filters used in PNG rows: %s" % (", ".join(sorted(kinds)), sorted(filters)))
    print("  the PNG files have %d bytes for %d bytes of pixels" % (bytes_out, bytes_in))


def main():
    if sys.argv[1:] == ["make"]:
        print("png: %d files" % make_png())
        print("flate: %d streams" % make_flate())
        if "make_bmp" in globals():
            print("bmp: %d files" % make_bmp())
    elif len(sys.argv) == 3 and sys.argv[1] == "check":
        check(sys.argv[2])
    else:
        sys.exit(__doc__)


if __name__ == "__main__":
    main()
