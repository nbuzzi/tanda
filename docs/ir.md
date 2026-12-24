# The IR, and what holds native code together

The contract between `lower`, `opt`, the code generators and the runtime. [001](decisions/001-layout.md), [002](decisions/002-errors.md) and [003](decisions/003-steps.md) have the reasons. `crates/ir/src/lib.rs` is the same as data, and is right where this page differs.

## A module

What `lower` makes of one program, and everything a code generator needs:

| Part | Has |
|---|---|
| `layouts` | How the contents of blocks and the items of lists lie in memory. A layout has a size and its parts: kind, place, and whether a `ptr` may be null |
| `blocks` | What a block on the heap is, by the number in its head: text, list with the layout of its items, box, function with what it captured, value of the interpreter |
| `statics` | Constant blocks, such as texts |
| `funcs` | The functions. `main` is one of them, and so is each lambda |
| `sites` | Places in the source, for errors |

What only the runtime needs to know (types of Tanda, names of fields, which builtin a call means) is not here. `lower` gives it beside the module.

## Values

SSA: every value is made once, and has one of these kinds. Each is one word in a register.

| Kind | Is |
|---|---|
| `int` | 64 bits. Also `tag`, statuses, and the bits of a Float on the way to the runtime |
| `bool` | 0 or 1, with all upper bits 0 |
| `float` | IEEE, 64 bits |
| `ptr` | null, or one reference to a block. Whoever has it has to give it on or release it |
| `addr` | A place in memory: inside of a block, or the context. It is never retained, and is not used after a change to its block |

A function is a list of blocks of code. The first one has the parameters of the function as its parameters. Blocks have parameters in place of phi: a jump gives a value for each.

## Text form

Printed by `ir::print` and read by `ir::parse`, which gives the same module again. Tests of every part use it.

```text
layout l0 16 { ptr @0 int @8 }
layout l1 24 { int @0 ptr? @8 bool @16 }
block k0 text
block k1 list l0
block k2 box l1
block k3 func l0
block k4 value
static s0 text k0 "a \"quoted\" text\n"
site 0 12 17

func f0 "sum" (int, int) -> (int, int) {
b0(v0: int, v1: int):
  v2 = int 0
  jump b1(v0, v2)
b1(v3: int, v4: int):
  v5 = lt v3, v1
  br v5, b2, b4(v4)
b2:
  v6, v7 = add.over v4, v3
  br v7, b3, b5(v6)
b3 cold:
  v8 = rt fail_int(0, 0, v4, v3)
  ...
```

- `lN`, `kN`, `sN`, `fN`, `bN`, `vN` are positions. In the text they come in order, and values are numbered as they appear.
- `ptr?` is a part that may be null. `cold` marks a block that runs rarely.
- `;` begins a comment up to the end of the line.
- Floats are written as their bits: `float 0x3ff0000000000000`, with the number in a comment.
- Arguments of `rt` that are small constants are values like all others; the example above is shortened.

## Operations

`a, b, c` are values, `n` a constant. "Wraps" means that bits above 64 are lost.

| Operation | Gives | Meaning |
|---|---|---|
| `int n`, `bool n`, `float 0x..`, `null` | one | constants |
| `static sN` | ptr | address of a constant block, count below 0 |
| `func fN` | addr | address of the code of a function |
| `context` | addr | the context of this run |
| `add sub mul and or xor` a, b | int | wraps |
| `shl shr sar` a, b | int | b is 0 to 63 |
| `add.over sub.over mul.over` a, b | int, bool | the second is 1 when the first does not fit |
| `div rem` a, b | int | toward zero. Never with b = 0 or with the smallest Int and -1: `lower` makes the branches before |
| `eq ne lt le gt ge` a, b | bool | int, with sign. `eq` and `ne` also for bool, ptr, addr |
| `ult` a, b | bool | int, without sign: one look for `0 <= a < b` |
| `feq fne flt fle fgt fge` a, b | bool | IEEE: with a NaN only `fne` is 1 |
| `fadd fsub fmul fdiv` a, b | float | never joined, never in another order |
| `fneg fabs fsqrt` a | float | `fneg` turns the sign bit, also of 0 and NaN |
| `tofloat` a | float | from int, to the nearest |
| `toint` a | int | cuts. Only for a Float that fits |
| `bits` a, `unbits` a | int, float | the same 64 bits |
| `not` a | bool | |
| `word` a | int | of a bool |
| `select` c, a, b | kind of a | a when c. Both are ready before |
| `load.K` p + n | K | K is `int float ptr` (8 bytes), `tag` (4, gives int), `bool` (1), `addr` (8, only the code in the block of a function). p is ptr or addr |
| `store.K` p + n, a | none | |
| `offset` p, a | addr | p + a, in bytes |
| `item` p, a, size + n | addr | p + a * size + n |
| `retain` p | none | one reference more. Nothing for null and constants |
| `release` p | none | one less, and frees at 0. Nothing for null and constants |
| `step n` | bool | takes n steps, 1 to 2^31 - 1. 1 when `rt look` has to be called |
| `stepby` a | bool | the same with a number that is only known now, and is not negative |
| `enter` | bool | before each call that counts for depth. 1 when it is too deep. Always takes one |
| `leave` | none | gives it back: right after the call, before the status is looked at, and on the way out when `enter` gave 1 |
| `call fN(...)` | its results | |
| `callptr p(...) -> (...)` | as written | p is an addr of code |
| `rt name(...)` | as in the table | a function of the runtime |

The end of a block: `jump bN(...)`, `br c, bN(...), bM(...)`, `switch a { 0: bN(...), 1: bM(...), else: bK(...) }`, `ret ...`, `trap` for what cannot be reached.

What the verifier asks, after every pass in tests: kinds fit; each value is made before it is used on every way; jumps give the right number and kinds; `rt` and `call` have the right arguments; an `addr` crosses no call that may move its block (it cannot prove this, so `lower` keeps to it: an `addr` lives inside one block of code, except for the context and code).

## Functions of the program

- The first result is the status, an `int`: 0, or 1 when there is an error, which then stands in the context. With status 1 all other results are 0.
- **Parameters are owned.** Who calls gives its reference away, and the function releases it or gives it on. Results are owned by who called. This holds with status 1 too: the function has released its parameters.
- Values of several components are several parameters, in order.
- The code of a function value gets the block of the function as its first parameter, which it does **not** own, and then the arguments, owned. What it captured lies in that block after the head and the address of the code, at 24, and it retains what it needs. A named function that is used as a value has a small function around it that ignores its block.

Between functions of the program, in registers of x86-64, the same on every system:

| | |
|---|---|
| Whole kinds | rdi rsi rdx rcx r8 r9, in the order of the parameters |
| Floats | xmm0 to xmm7 |
| Results | rax rdx rcx rsi rdi r8 r9, and xmm0 to xmm7 |
| What does not fit | `area` of the context, one word each, in order. Written right before the call or `ret`, read first thing after it |
| Kept over a call | rbx rbp r12 r13. r14 is what is left of the depth, r15 the context |
| Everything else | lost, all floats too |

rsp is a multiple of 16 at each call. A frame over one page touches each page in order, on every system.

## The runtime

One table of functions, `crates/ir/src/abi.rs` for names and signatures and `crates/rt` for the code. Compiled code finds them through the context, so it has nothing that must be repaired when it is loaded.

```rust
extern "sysv64-unwind" fn(context: *mut Context, a: u64, b: u64, c: u64, d: u64, e: u64) -> Pair   // two words, rax and rdx
```

- All are of this one form, on Windows too. Floats go as their bits, `bool` as 0 or 1. Arguments after the fifth and results after the second are in `area`.
- **Arguments are borrowed**, unless the table says `takes`: those are gone after the call, with status 1 too. Results are owned, and 0 with status 1.
- A function that can fail has the status as its first result, and has filled in the error. It knows the place from the argument `site`.
- Some take or give a number of values that differs from call to call, such as the components of any type. These are written after the fixed ones and all go through `area`, from its beginning. In the text form the kinds
  of the results are written: `v3, v4 = rt call(v1, v2, v9) -> (int, ptr)`.
- `change` takes the first values after its fixed arguments and borrows the others. How many it takes is its third argument, a constant, so that the IR alone says who owns what.
- What costs steps (`SPEC.md`, section 7) counts them itself, after its work. What `lower` counts instead, with `step`: calls, turns, and the value of `x.path += value`, before
  the place is looked for, so `change` with `Set` costs nothing. A text or list of several parts there is made with `text_join(2)` or `list_extend`, which count each part. A constant that
  becomes Json costs nothing, so it is a `constant` and not a call of `ToJson`.
- A function that may run code of the program, move a block or free one is marked in the table. The optimizer reads these marks.
- A panic never leaves such a function: it becomes R009.
- **When it cannot go on.** A function without a status that gets no memory, or finds a mistake of ours, does not come back. It puts R009 into the context and leaves all compiled code at once,
  to whoever called the stub, as if that had given status 1. `try` does not catch R009, so nobody waits for this error on the way. What the code on the way had is not released; the memory of the run
  goes away as a whole. When it is called by Rust code, such as an interpreter of the IR, it unwinds instead.

## The context

One for each run and thread. Its first words are at fixed places, which compiled code uses; the rest belongs to the runtime.

| At | |
|---|---|
| 0 | `left`: steps until the runtime has to be asked |
| 8 | `depth`: what is left when compiled code is entered. While it runs, r14 has it |
| 16 | `stack_end`: `enter` gives 1 when rsp is below it |
| 24 | `functions`: address of the table |
| 32 | `runtime`: where the runtime keeps everything of its own |
| 40 | `area`: as many words as the module needs, which `Module::area` says. It comes last, because its size differs |

## From outside to inside

For each function in `exports` the code generator makes a small one that the runtime can call, with the form `extern "sysv64" fn(context: *mut Context) -> u64`. It keeps the registers that its caller wants back, puts the
context into r15 and `depth` into r14, takes the arguments out of `area`, calls the function, writes the results after the status to `area`, `depth` back, and gives the status. `main` is always exported.
