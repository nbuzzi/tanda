# The IR

What stands between the checked tree and the processor. `crates/ir` has it: `lib.rs` the data, `text.rs` the text, `verify.rs` the rules, `interp.rs` a slow interpreter, `toy.rs` and
`programs/` the examples. Where this text and `interp.rs` disagree, one of them has a mistake: write a test, then repair it.

The IR knows nothing about Tanda. It has no strings, lists or records, no messages and no layouts. The two exceptions are the first cells of the context, where steps, open calls and
places are counted, and the first cell of an object, where its owners are.

## A module

```text
; to the end of the line is a comment
door @main                                   ; can be called from outside
rt @more(i64) fails limits                   ; a function of the runtime
data @hello { i64 1, bytes "abc\x00\"" }     ; i64, f64, bytes, code @f, data @d
func @add(%a: i64, %b: i64) -> (i64) fails {
  slot $room: 16                             ; bytes of memory for each call
^start:                                      ; the first block. Its parameters are those of the function.
  %sum, %wrong = iadd.o %a, %b
  br %wrong, ^bad, ^good(%sum)
^good(%x: i64):
  ret %x
^bad cold:
  place 10..15
  fail
}
```

Names are made of letters, digits, `_` and `.`. Functions, data and the runtime have names of their own each; a function and data can be used before they are written, a function of the
runtime is declared first. `print` gives values, blocks and slots numbers, and `parse` numbers them in the order of the text. A module that came from `parse` is printed and read again as exactly the same
module; any other one becomes that after the first time.

**Types** are what a register holds: `i64`, `f64`, `bool` (0 or 1, never anything else), `ptr`. Nothing is converted silently, and there is no way from `ptr` to `i64`.

**Values** are made once, by a parameter of a block or by an instruction, and exist from there on in every block that cannot be reached without passing that place.

**Blocks have parameters, and there are no phi instructions.** Both say the same. With parameters, what a jump hands over stands at the jump, and there is no kind of instruction that has to come first, is
evaluated all at once and has one operand for each way in, which every pass and the register allocator would have to know. All arguments of a jump are read before any parameter is written: `^head(%y, %x)`
swaps. The two ways of a branch may lead to one block, with different arguments. Nothing jumps to the first block. `cold` says that a block seldom runs; it has no other meaning.

**Memory** is addressed with bytes. An address is a multiple of the size of what is read or written there. Slots begin at a multiple of 16, have undefined contents at the start of each call, and are gone when
it returns. Data begins at a multiple of 16, exists once for each loaded module, and can be written. Nothing in memory can be run.

**What must not happen.** Where this text says that something is not allowed, the program that does it has no meaning, and it is the lowering or a pass that is wrong, never the program of the user. The
interpreter stops with a message where it can see it.

## Instructions

`x`, `y`: i64. `f`, `g`: f64. `b`, `c`: bool. `p`, `q`: ptr. `N`: a number in the text.

| Text | Result | Meaning |
|---|---|---|
| `iconst N`, `fconst N`, `bconst true`, `null` | i64, f64, bool, ptr | A constant. `fconst 0x7ff8000000000000` gives the bits, which is the only way to write infinity and what is not a number |
| `data @d + N` | ptr | The address of data and N bytes behind it, inside of it or at its end |
| `code @f` | ptr | The address of a function, for `calli` only. See "Calls" |
| `slot $s` | ptr | The address of a slot of this call |
| `iadd` `isub` `imul` `x, y` | i64 | The lowest 64 bits |
| `imulh x, y` | i64 | The highest 64 bits of the product with 128 bits, with sign |
| `idiv` `irem` `x, y` | i64 | Toward zero; the rest has the sign of x. **y is neither 0 nor -1** |
| `iand` `ior` `ixor` `x, y` | i64 | Bit by bit |
| `ishl` `ishr` `ushr` `x, y` | i64 | Shifts by the lowest 6 bits of y. `ishr` fills with the sign, `ushr` with zeros |
| `iadd.o` `isub.o` `imul.o` `x, y` | i64, bool | The number, and true when it does not fit in 64 bits with sign |
| `idiv.o x, y` | i64, bool | True when y is 0, and for -2^63 / -1 |
| `irem.o x, y` | i64, bool | True when y is 0. When y is -1 the rest is 0 and nothing is wrong |
| `band` `bor` `bxor` `b, c` | bool | |
| `cmp.eq` `cmp.ne` | bool | Two of the same type: i64, bool or ptr |
| `cmp.lt` `le` `gt` `ge` `x, y` | bool | With sign |
| `cmp.ult` `ule` `ugt` `uge` `x, y` | bool | Without sign |
| `fadd` `fsub` `fmul` `fdiv` `f, g` | f64 | IEEE 754, 64 bits, to the nearest, ties to even. Each one rounds by itself: never joined, never in another order |
| `fneg f`, `fabs f` | f64 | Changes only the bit of the sign, also of what is not a number |
| `fsqrt f` | f64 | IEEE, rounded correctly |
| `fcmp.eq` `ne` `lt` `le` `gt` `ge` `f, g` | bool | IEEE: when one side is not a number, `ne` is true and all others are false. -0.0 equals 0.0 |
| `select.T b, v, w` | T | v when b is true, else w. Both exist already |
| `i2f x` | f64 | To the nearest, ties to even |
| `f2i.o f` | i64, bool | Without the fraction. True when it is not a number or does not fit |
| `b2i b` | i64 | 0 or 1 |
| `f2bits f`, `bits2f x` | i64, f64 | The same 64 bits |
| `addr p + N`, `addr p + x * S + N` | ptr | An address. S is at least 1; everything wraps at 64 bits |
| `load.M p + N` | see below | |
| `store.M p + N, v` | | |
| `call @f(v, ...)` | those of f, and a bool when f `fails` | See "Calls" |
| `calli p(v, ...): (T, ...) -> (T, ...) fails` | the same | Calls the code at p, which is a function with exactly this signature |
| `callrt @r(v, ...)` | at most 1, and a bool when r `fails` | Calls the runtime |
| `retain p` | | One more owner: adds 1 to the i64 at p |
| `release p, N` | | One owner less: takes 1 from the i64 at p. When that gives 0, calls `rt @drop(p, N)`. N is the number of a type, for the runtime alone |
| `retain? p`, `release? p, N` | | The same, and nothing when p is null |
| `unique p` | bool | Whether the i64 at p is 1 |
| `step x` | bool | See "Counting" |
| `enter` | bool | See "Counting" |
| `leave` | | See "Counting" |
| `place A..B` | | See "Errors" |

**The number that is wrong.** When the second result of `iadd.o`, `idiv.o`, `f2i.o` and the like is true, the first one means nothing. It exists and can be handed on, but nothing that is seen may depend on it. The same holds
for the results of a call that failed.

**M** in `load` and `store`: `i64`, `f64`, `ptr` are 8 bytes and the type of the same name. `bool` is one byte that is 0 or 1. `u8` and `u32` are 1 and 4 bytes and an i64 in a register: reading fills with
zeros, writing drops the rest.

**What the processor makes of "not a number"** when it comes from a calculation: whatever `addsd`, `divsd` and so on of x86-64 give, sign included, because sorting sees the sign. So a pass does not calculate
beforehand what gives such a result.

## Ends of a block

| Text | Meaning |
|---|---|
| `jump ^b(v, ...)` | |
| `br b, ^yes(v, ...), ^no(v, ...)` | |
| `switch x [N: ^a(v), N: ^b, else: ^c]` | Each N at most once |
| `ret v, ...` | The results, in order |
| `fail` | Leaves a function that `fails`. The error is in the context |
| `unreachable` | Nobody gets here |

## Calls

**Between functions of the module** the convention belongs to the backend: how arguments and results travel, which registers stay, where the context and the fuel are. Nothing outside may rely on it. Any
number of arguments and results is allowed. Whether a call failed is the last result.

**To the runtime** (`callrt`, and the `drop` of `release`), on every system the C convention of that system: `extern "C"`. `crates/rt/src/abi.rs` has it in detail.

- The first argument is the address of the context. It is not in the declaration. Then come at most 7 arguments, each a whole register or 8 bytes on the stack. A `bool` is 0 or 1 in all 64 bits. A Float does not go to the runtime:
  `f2bits` and `bits2f` are there for that, and so only whole registers have to be handed over.
- The register for the result has: without `fails`, the result, or something without meaning when there is none. With `fails`, 0 for good and 1 for failed, and the result is in the cell `OUT` of the context, only when it was good.
- `limits` says that the function looks at `FUEL` or changes it. A backend that keeps the fuel in a register writes it back before and reads it after. No function of the runtime touches `ROOM`.
- `pure` says that it cannot fail and has no effect that a program can see. It can read memory.
- Every other function may read and write all objects and data, and slots whose address it got, itself or through memory.

**From outside** a program calls a door: `extern "C" fn(context, args: *const u64, results: *mut u64) -> u64`. One word for each argument and each result, a Float as its bits, a Bool as 0 or 1. It gives 1 when the function
failed, and then the results are not written. The backend makes this entrance for each function in `Module::doors`: it saves what the C convention says, loads the arguments, calls, writes the results.
Several threads may be in doors of one image at the same time, each with a context of its own.

`code @f` is the address of the function with the inner convention, and is of no use outside.

## Counting

[Decision 003](decisions/003-steps.md) says what this is for. The context begins with these cells, 8 bytes each:

| Cell | At | |
|---|---|---|
| `OUT` | 0 | The result of a function of the runtime that can fail |
| `FUEL` | 8 | Steps that may be taken before somebody has to look |
| `ROOM` | 16 | Calls that may still be opened |
| `PLACE` | 24 | Where the error on its way out happened. 0: not known yet |

- `step x`: when x is more than `FUEL`, both without sign, it gives true and changes nothing. Else it takes x from `FUEL` and gives false. After true the program calls `rt @more(x)`, which counts these steps in
  another way, and goes on where it would have gone when that does not fail.
- `enter`: when `ROOM` is 0 it gives true and changes nothing. Else it takes 1 and gives false.
- `leave`: adds 1 to `ROOM`. It stands right behind the call, before anybody looks whether it failed, so `ROOM` is always right, also when an error is caught.

A backend may do `sub [FUEL], x` and look at the borrow, when the way of true puts it back.

## Errors

[Decision 002](decisions/002-errors.md). An error is made by a function of the runtime, which writes code and words into the context and clears `PLACE`. Then `place A..B` says where in the source it happened. It
changes nothing when there is a place already, so a place may be given again further out. The cell has `1 << 63 | A << 32 | B`. Then the function frees what it owns and ends with `fail`, or goes on when the error is caught.

## What a pass may do

- `Module::pure` says what can be left out when nobody uses it, and what can be calculated once instead of twice. What reads memory (`Module::reads`): only when nothing in between writes there.
- Nothing that is not allowed may move in front of the test that made it allowed: `idiv` and `irem` in front of the test of the divisor, `load` in front of the test of the position.
- `step`, `enter`, `leave`, `place`, calls and stores keep their order among each other. What may still be done with steps is in decision 003.
- `retain` and `release` of the same object cancel when nothing between them can release it, change it or ask with `unique`.
- `verify` after every pass, in tests.
