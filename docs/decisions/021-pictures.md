# 021: Pictures from files

**Status: proposed. The owner has not approved it yet.**

**Question.** Games and programs for the desktop need pictures from files: sprites, icons, screenshots. Decision 011 plans `image(width, height, rgba)` from Bytes and says "PNG may come later". How does a Tanda program get a picture from a file, and why with code of our own?

## The way: our own code, in the crate `tanda-image`

- The crate needs no other crate and has no `unsafe` code. It knows nothing of the language, of a window or of the disk: the bytes of a file come in, and a picture comes out as a width, a height and RGBA (8 bits each, not premultiplied, rows from the top), which is what `image` of decision 011 takes. The other way round too.
- **PNG, reading:** gray, gray with alpha, RGB, RGBA and a palette, with 1, 2, 4, 8 and 16 bits, `tRNS` for a palette, for gray and for RGB, all five filters, Adam7, and `IDAT` in any number of pieces. The CRC of every chunk is checked, and the order and presence of `IHDR`, `PLTE`, `tRNS`, `IDAT` and `IEND`. A chunk that is not known is skipped when its name says that a reader may, and refused with its name when not. A sample of 16 bits keeps its upper byte, as `libpng` does when it is asked to strip. A sample of 1, 2 or 4 bits is spread so that its highest value is 255.
- **PNG, writing:** 8 bits, RGB when every pixel is opaque and RGBA otherwise, one `IDAT`. Each row gets the one of the five filters whose result has the smallest sum, each byte counted by its distance from zero: the rule that the PNG specification suggests.
- **Inflate and deflate** (RFC 1951) with the wrapper of zlib (RFC 1950) are a public module, `flate`, that knows nothing of pictures, with Adler-32 and CRC-32. gzip, zip and compressed HTTP can stand on it later; none of them is written. Deflate finds copies with a hash of three bytes and chains of 96 earlier places, looks one byte ahead before it takes a copy, and writes each block of at most 32768 symbols in the cheapest of three ways: stored, fixed codes, or Huffman codes of its own, limited to 15 bits. It has one level.
- **A picture** can be cut (a sprite from a sheet), flipped, and scaled by a whole number without smoothing.
- **Limits**, as named constants, with the numbers of a canvas of decision 011 so that whatever is read can be shown: 16,384 pixels on a side, 36,000,000 pixels together, and 2^28 bytes for a file. A caller can lower each one and cannot raise it. Inflate takes the most bytes of its output from the caller, and the reader of PNG gives it exactly what the picture needs, so a small file cannot ask for more memory than its `IHDR` says.
- **Errors** are one line that says what is wrong and where: `the chunk IDAT of the PNG file has a wrong CRC: the file is damaged`, `IDAT: row 1 has the filter 5, and only 0 to 4 exist`, `a picture of 16385 by 1 is too big: at most 16384 on a side and 36000000 pixels together`. They have three kinds: broken, beyond a limit, and a kind of file that is not read here.

**Why our own code.** The rule of this repository for a new part is no new dependency (decision 011 shows it for windows), and PNG with deflate is small enough to own: about 1,600 lines of source, with their comments. **The comparison with the well-known crates for PNG and deflate was not made**: they could not be built where this was written, because nothing may be fetched there. So there is no number here for their size, their time to build or their speed against ours, and that comparison is still owed before this is approved.

## What it does not do

- **No BMP yet.** It was planned for this crate (24 and 32 bits without compression) and is not built. No JPEG, GIF, WebP, ICO or TIFF.
- **No color management.** `gAMA`, `sRGB`, `iCCP` and `cHRM` are skipped, and so are all chunks of text. The numbers of the file come out as they are. A file that is not in sRGB then looks too dark or too bright, and a wide profile looks pale.
- **No animation:** of an APNG the first picture is read, because its other chunks may be skipped.
- **No 16 bits** in a picture: the lower byte is lost when a file is read.
- **Writing knows two kinds of file.** No palette, no gray, no 16 bits, no interlacing. A picture with few colors becomes a bigger file than a program with a palette would write.
- **Scaling** only by whole numbers and only up, with no smoothing. No turning, no change of colors.
- **It is strict.** Bytes after `IEND`, a wrong CRC in a chunk that would be skipped anyway, and a pixel that names a color that its palette does not have are errors. Other programs show such files.
- **Memory:** a file is read as a whole. While a PNG is read, its unpacked data (up to 8 bytes for a pixel) and its RGBA are both in memory.
- **Speed was not measured**, in either direction. Deflate has one level and no way to trade time for size.

## What was tried, and what not

- **Reading, against an independent side.** `crates/image/tests/vectors.py` packs PNG files by hand and compresses them with the zlib of Python, which is the real zlib, and writes beside them the pixels that a reader has to give, from its own numbers and not by reading the file: every color type and bit depth, each filter alone and mixed, with and without Adam7, `tRNS`, sizes from 1 by 1 where passes are empty, `IDAT` cut into single bytes, and 87 files that have to be refused (wrong CRC, cut off, wrong order, sizes of zero and beyond the limits, and 10 million zeros for a picture of one pixel). The files are committed, so `cargo test` needs no Python.
- **Inflate** reads 366 streams that zlib 1.3 made at every level and with every strategy, for text, zeros, runs and random bytes, each also cut off at every byte, and refuses one that needs a dictionary. Streams that no compressor makes are built by hand in the test.
- **The other direction.** With the variable `TANDA_IMAGE_REFERENCE` set to a folder, the test `reference` writes there, and `vectors.py check` reads with zlib and a small reader of PNG of its own. In the last run zlib read 349 PNG files, 212 zlib streams and 212 deflate streams, and every pixel and byte was the same. **This is not a part of `cargo test`**: somebody has to run it.
- **Size of deflate**, on the same bytes, as `vectors.py check` printed it in that run with zlib 1.3. The inputs are made by the tests and are not real pictures:

  | Bytes | Ours | zlib, level 6 | zlib, level 9 |
  |---|---|---|---|
  | 300,000 like the rows of a picture, with noise | 94,438 | 94,509 | 94,456 |
  | 200,000 of repeated text | 1,270 | 1,341 | 1,271 |
  | 121,392 with counts like Fibonacci numbers | 47,419 | 47,184 | 46,387 |
  | 5,380 in runs | 133 | 133 | 98 |
  | 70,000 random | 70,021 | 70,031 | 70,031 |

- **Real files, once, by hand.** The machine where this was written had 764 files named `.png` from other programs: test files of a PNG library with a part of PngSuite, icons and documentation. 758 were read. Of the 6 that were refused, 5 are test files that their authors call invalid, and one is not PNG. For 757 the pixels were the same as Pillow 13.0.0 gives. The last one is gray of 4 bits with `tRNS`, where Pillow shows no pixel as transparent, and ImageMagick 6.9.12 gives the same pixels as we do. Written again by us, the 758 files have 5,191,707 bytes, where the originals have 4,596,266, for 147,217,096 bytes of RGBA: ours are bigger, mostly because many originals have a palette. This check is not in the repository, because the files are not ours and Pillow is not in the standard library.
- **Robust:** random bytes, and good files and streams with random damage, also with the CRC and the checksum of zlib made right again so that the damage reaches the pixels: 120,000 rounds with a fixed seed, in a build that checks arithmetic. None may panic or give more than the limits.
- **Not tried:** Windows and macOS, a processor of 32 bits or with the other byte order, a picture or a file at the limits (the biggest picture that the tests read has 64,000 pixels, and the biggest that they scale has nearly 36 million), and any speed.

## The builtins, as a proposal

For the session that joins windows to the language. All are `pure`: they need only their arguments, so they belong to `crates/std`, need no word in `needs`, and work in a test, in `par_map` and with `--plan`. A file is read with `read_bytes`, which has the permissions already.

| | |
|---|---|
| `png(bytes) -> Picture` | A new record: `Picture { width: Int, height: Int, rgba: Bytes }`. An error while running when the bytes are not a PNG that can be read, with the line of the crate as its text |
| `to_png(p) -> Bytes` | For `write_bytes`. An error when `rgba` has not four bytes for each pixel, or the size is beyond the limits |
| `p.crop(x, y, width, height) -> Picture` | One sprite of a sheet. An error when the rectangle is not inside |
| `p.flip_x() -> Picture`, `p.flip_y() -> Picture` | Left and right exchanged, top and bottom exchanged |
| `p.scale(times) -> Picture` | By a whole number from 1, without smoothing |

```tanda
needs window

let sheet = png(read_bytes("art/hero.png"));
let hero = sheet.crop(0, 0, 16, 16).scale(3);
let img = image(hero.width, hero.height, hero.rgba);
```

- **Why a record and not an `Image`.** `Image` of decision 011 is a thing that stays open: it lives in the host, needs `needs window`, and cannot be compared or saved. A record is a value. A program without a window can read a picture, look at its bytes, cut it and write it again, and a test can compare two pictures. `image(p.width, p.height, p.rgba)` is the one step to the window, and decision 011 does not change.
- **The price:** the pixels are in memory twice for a moment, as Bytes and as an `Image`. Whether the machine of Tanda lets a program hold Bytes of 144 million bytes, the biggest picture, was not looked at. If not, the builtin lowers the limits of the reader to what one value may be, which `Limits` is made for.
- **Names:** `png` and `to_png` say the format, so `bmp` and `to_bmp` can stand beside them later without a new idea.

## What would change this

A measurement that one of the well-known crates is much faster or smaller where it counts, a program of a real user that needs JPEG or colors that are managed, or pictures so big that reading them as a whole is in the way.
