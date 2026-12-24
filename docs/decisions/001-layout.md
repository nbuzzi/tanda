# 001: How a value lies in memory

**Question.** The interpreter keeps every value as a tag of its kind and a pointer or a number. Native code knows each type. What does it make of that?

**Options.**

1. As now: one word for each value, everything larger behind a pointer.
2. Flat: a record is its fields, a list of records is one block. Only text, lists, maps, Json and functions are pointers.
3. Flat, and records of any size too.

**Measured** with `bench/decisions/run.sh`, results in `bench/decisions/results.txt`:

- Reading two fields of each record in a list: flat is over twice as fast as a pointer to each record, and over five times as fast as what the interpreter has.
- Making such a list: 19 times faster flat than with a pointer to each record.
- Four numbers handed to a function: 20 times faster in registers than in a new block.
- Sorting moves values. From 32 bytes on it is faster to sort positions and then move each value once, and at 256 bytes four times faster.
- An atomic count costs 22 times what a plain one does.

**Choice: 2.** A value is a fixed sequence of *components*, each of which is one word in a register. The rules, which `crates/lower` follows and `docs/ir.md` uses:

| Type | Components |
|---|---|
| `()`, `!` | none |
| Bool | `bool` |
| Int | `int` |
| Float | `float` |
| Str, Bytes, list, map, Json, function | `ptr`, never null |
| Range | `int`, `int`: from, and up to but not including |
| Tuple, record | those of the parts, in order |
| Option | when the value inside has a `ptr` that is never null: the same components, and None is all zero. Otherwise `tag`, then those of the value |
| Result, enum | `tag`, then room for the largest variant: each component of a variant takes the first free place of its own kind. The places are shared by the variants |

- **What is not used is zero.** None, and the places that a variant does not need, are 0, 0.0 and null. So each `ptr` in a value is null or one reference, whatever the tag says, and copying or freeing a value never looks at a tag.
- **At most 16 components.** A tuple, record, Option, Result or enum that would have more is one `ptr` to a block with its contents. This stops a type from growing without end when records contain records, and is the place where trees will fit in.
- In a block, components stand in order, each at the next multiple of its size: `int`, `float` and `ptr` 8 bytes, `tag` 4, `bool` 1. The size of the whole is a multiple of its largest part. Items of a list stand one after another.
- Every block begins with 16 bytes: a count of references (8), the number of its layout (4), marks (4). A count below 0 belongs to a constant of the program: it is never changed and never freed.
- Counts are plain numbers. What `par_map` needs gets a record of its own before threads come to native code. Until then native code runs `par_map` on one thread, with the same result.
- Sorting moves positions when an item has more than 16 bytes.

A map has its keys and values in this layout too: the entries stand one after another in the order in which the keys came, and a table beside them finds their positions. The hash begins with a number that is another one in each run.

Until Phase 4, Json is a block that holds a value of the interpreter, which the functions of the runtime work on. That is slow, and goes away.

**What would change this.** A real program where records with many fields are mostly copied: then the limit of 16 comes down. A measurement in Phase 2 of maps and of text that shares the bytes of a larger text.
