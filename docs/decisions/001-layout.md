# 001. How values lie in registers and in memory

Decided for Phase 1 and 2 of [the plan](../native.md). `crates/rt/src/layout.rs` is this record as code, and the only place that knows an offset.

## Question

The interpreter keeps every value in 16 bytes with a tag, and everything larger than a number behind a pointer with a count. What does native code do with numbers, records, lists, variants, text and Json?

## Options

1. **Every value is one word**, and records, variants and tuples are objects on the heap. The simplest lowering: one value of the tree is one value of the IR. Each record costs an allocation, and a list of records a jump for each item.
2. **Every type has its own form, in memory and in registers.** Records are flat; variants share the room of the largest one, as in C or Rust. The smallest memory. The place of a part depends on the variant, so pointers have to be looked up through the tag before anything
   can be released, and a value in registers is another arrangement than the same value in memory.
3. **A value is a row of parts**, one register each, in the same order in memory. Records are flat, and each variant has parts of its own.

## What was measured

A model in Rust, not Tanda, on Windows 11, x86-64, 16 threads, while other programs were running; 15 repetitions, best and median, in milliseconds, of two runs. A sum over a million records of a Float, an Int and a Bool:

| | First run | Second run |
|---|---|---|
| flat in the list | 2.19 / 2.64 | 2.03 / 2.58 |
| each behind a pointer, in the order in which they were made | 5.84 / 7.53 | 4.79 / 7.40 |
| each behind a pointer, in another order | 12.50 / 14.87 | 10.88 / 11.83 |

Option 2 against 3 was not measured.

## Choice

Option 3.

| Type | Parts | In memory |
|---|---|---|
| `Int`, `Float` | 1 | 8 bytes |
| `Bool` | 1 | 1 byte, 0 or 1 |
| `()` | none | none |
| `Range` | 2 numbers | 16 bytes |
| record, `struct`, tuple | those of its fields, in order | each field at the next multiple of its alignment; the whole is a multiple of the largest one |
| `Str`, `Bytes`, `[T]`, `{K: V}`, `Json`, functions | 1 pointer to an object, never null | 8 bytes |
| `Option<T>`, where T has a pointer that is never null | those of T | None is null in the first such pointer |
| other `Option<T>` | the variant (0 None, 1 Some), then those of T | 4 bytes for the variant |
| `enum`, `Result<T, E>` | the variant, then the parts of every variant, one after the other | 4 bytes for the variant |
| anything with more than 16 parts | 1 pointer to an object that holds it | 8 bytes |

- **Parts that belong to another variant are 0 or null.** So releasing a value does not look at the variant: it releases every pointer that is not null. Two values of an enum are equal when all their parts are.
- **A list is one block of items**, in the form of the table: `[Int]` is an array of numbers, `[Bool]` one of bytes, a list of records an array of records.
- **An object** begins with four numbers of 8 bytes: owners, length, room, information. The contents begin at 32. What the last two mean for each kind is in `layout.rs`. There is one kind of head so that the IR and the
  backend know one offset for the count, and `len` is one load for everything that has a length.
- **A Str** keeps the number of its characters in the information, or -1 when nobody counted. The same as its bytes means only ASCII, and then `s[1..3]` and `len` need no search.
- **The room of a list is never more than the limit of items.** So the quick way of `push` compares the length with the room, and the limit is looked at only where the list grows.
- **A map** has its entries one after another in the order of insertion, without holes (removing moves the later ones, as today), so a loop over it reads memory in order. How keys are found is known to the runtime alone.
- **Json** is one pointer to something that only the runtime looks into. At first that is a `Value` of the interpreter; it can change without the lowering.
- **A function value** is an object with the address of the code, and behind it what was captured, laid out like a tuple. The code gets the object as its first argument.
- **Constants** that are objects lie in the data of the image with 2^62 owners: never freed, and copied before they are changed, without a test of their own. The empty list and the empty text are such constants, not null.

**Owners** are counted in the object, without atomic operations. A copy of a value is a `retain` of each pointer in it; what is used for the last time is moved. A change is made in place when there is one owner, and in a copy otherwise. No cycle can exist.

**Threads.** `par_map` runs its items one after the other in native code for now. SPEC.md allows it: result, errors and steps are the same. Threads need another record with measurements: atomic counts in programs that use `par_map`, or copies for each thread.

## What would change it

- Enums with many large variants in real programs: they take the sum of all variants, and above 16 parts an allocation. Then variants share room, at the cost of a lookup when releasing.
- The number 16 is a guess. Too small makes records of tables behind pointers, too large makes calls with many values slow. Measure `csv_group` with 8, 16 and 32 when it runs.
- The head of 32 bytes for texts of a few bytes: if `word_freq` spends its time in memory, short texts could lie in the pointer or have a smaller head.
- Enums that contain themselves need a pointer inside of the type. `layout.rs` would not end for them today.
