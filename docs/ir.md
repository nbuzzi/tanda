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

Printed by `ir::print` and read by `ir::parse`, which gives the same module again. Tests of every part use it. What stands in a frame like the next one is read by a test and has to be right.

```ir
layout l0 16 { ptr @0 int @8 }
layout l1 24 { int @0 ptr? @8 bool @16 tag @20 }
layout l2 0 { }
block k0 text
block k1 list l0
block k2 box l1
block k3 func l2
block k4 value
block k5 map l0 l1
static s0 text k0 "a \"quoted\" text\n\xc3\xa9"
site 0 12 17 f0
export f0

func f0 "sum" (int, int) -> (int, int) {
b0(v0: int, v1: int):
  v2 = int 0
  jump b1(v0, v2)
b1(v3: int, v4: int):
  v5 = le v3, v1
  br v5, b2, b5(v2, v4)
b2:
  v6, v7 = add.over v4, v3
  br v7, b3, b4
b3 cold:
  v8 = int 0
  v9 = int 0
  v10 = rt fail_int(v8, v4, v3, v9)
  jump b5(v10, v8)
b4:
  v11 = int 1
  v12 = add v3, v11
  jump b1(v12, v6)
b5(v13: int, v14: int):
  ret v13, v14
}
```

- Each declaration, head of a function or block, operation and end stands on one line. `;` begins a comment up to the end of the line. Blank lines and spaces mean nothing.
- `lN`, `kN`, `sN`, `fN`, `bN` and sites are positions, and come in order in the text. The kinds of declarations may be mixed, and a function may call one that stands below.
- `vN` is a position in `kinds`. It stands where the value is made, once in the function, and values are usually numbered as they appear. After a pass they may not be, and some are left over: `gone v3: int, v8: ptr`
  as the first line of a function has the kinds of values that nobody makes.
- The kind of a value stands behind it when it is a parameter of a block. After an operation it follows from the operation. Only where it does not, which is a `select` between values that stand further down or
  a mistake, it is written there too: `v5: ptr = select v1, v6, v7`.
- A layout has its size, then its parts with their places. `ptr?` is a part that may be null.
- A static has the position of its block and its bytes. In quotes, `\"`, `\\`, `\n`, `\r`, `\t` and `\x00` with two digits are escapes. Everything that is not a sign of ASCII is printed as `\x..`; when it is
  read, it stands for its bytes in UTF-8. The name of a function is written in the same way.
- `site N FROM TO fN`: bytes in the source, and the function that this belongs to.
- `export f0, f3` has the functions that the runtime calls.
- `cold` marks a block that runs rarely: `b3 cold:` or `b3(v8: int) cold:`.
- Whole numbers are written in ten digits with their sign, and may be read as `0x..` too.
- Floats are written as their bits, `float 0x3ff0000000000000`, with the number in a comment.

## Operations

`a, b, c` are values, `n` a constant. "Wraps" means that bits above 64 are lost.

| Operation | Example | Gives | Meaning |
|---|---|---|---|
| `int n`, `bool n` | `v0 = int -5`, `v0 = bool 1` | int, bool | constants |
| `float 0x..`, `null` | `v0 = float 0xbff0000000000000`, `v0 = null` | float, ptr | constants |
| `static sN` | `v0 = static s0` | ptr | address of a constant block, count below 0 |
| `func fN` | `v0 = func f3` | addr | address of the code of a function. A function whose address is taken anywhere in the module is the code of a function value, see below |
| `context` | `v0 = context` | addr | the context of this run |
| `add sub mul and or xor` a, b | `v2 = add v0, v1` | int | wraps |
| `shl shr sar` a, b | `v2 = sar v0, v1` | int | b is 0 to 63 |
| `add.over sub.over mul.over` a, b | `v2, v3 = mul.over v0, v1` | int, bool | the first wraps, the second is 1 when it does not fit |
| `div rem` a, b | `v2 = rem v0, v1` | int | toward zero. Never with b = 0 or with the smallest Int and -1: `lower` makes the branches before |
| `eq ne lt le gt ge` a, b | `v2 = le v0, v1` | bool | int, with sign. `eq` and `ne` also for bool, ptr, addr |
| `ult` a, b | `v2 = ult v0, v1` | bool | int, without sign: one look for `0 <= a < b` |
| `feq fne flt fle fgt fge` a, b | `v2 = flt v0, v1` | bool | IEEE: with a NaN only `fne` is 1 |
| `fadd fsub fmul fdiv` a, b | `v2 = fdiv v0, v1` | float | never joined, never in another order |
| `fneg fabs fsqrt` a | `v1 = fneg v0` | float | `fneg` turns the sign bit, `fabs` clears it, also of 0 and NaN |
| `tofloat` a | `v1 = tofloat v0` | float | from int, to the nearest |
| `toint` a | `v1 = toint v0` | int | cuts. Only for a Float that fits |
| `bits` a, `unbits` a | `v1 = bits v0` | int, float | the same 64 bits |
| `not` a | `v1 = not v0` | bool | |
| `word` a | `v1 = word v0` | int | of a bool |
| `select` c, a, b | `v3 = select v0, v1, v2` | kind of a | a when c. Both are ready before |
| `load.K` p + n | `v1 = load.int v0 + 24` | K | K is `int float ptr` (8 bytes), `tag` (4, gives int), `bool` (1), `addr` (8, only the code in the block of a function, and the entries of a map). p is ptr or addr. n may be negative, and `v0 - 8` is how it is written |
| `store.K` p + n, a | `store.ptr v0 + 0, v1` | none | |
| `offset` p, a | `v2 = offset v0, v1` | addr | p + a, in bytes |
| `item` p, a, size + n | `v2 = item v0, v1, 24 + 32` | addr | p + a * size + n |
| `retain` p | `retain v0` | none | one reference more. Nothing for null and constants |
| `release` p | `release v0` | none | one less, and frees at 0. Nothing for null and constants |
| `step n` | `v0 = step 1` | bool | takes n steps, 1 to 2^31 - 1. 1 when `left` is below 0 then and `rt look` has to be called |
| `stepby` a | `v1 = stepby v0` | bool | the same with a number that is only known now, and is not negative |
| `enter` | `v0 = enter` | bool | before each call that counts for depth. Takes one of what is left, always. 1 when that is below 0 then, or the stack is nearly used up |
| `leave` | `leave` | none | gives it back: right after the call, before the status is looked at, and on the way out when `enter` gave 1 |
| `call fN(...)` | `v2, v3 = call f1(v0, v1)` | its results | |
| `callptr p(...) -> (...)` | `v2, v3 = callptr v0(v1) -> (int, float)` | as written | p is an addr of code, and the first argument the block of the function |
| `rt name(...)` | `v1 = rt too_deep(v0)` | as in the table | a function of the runtime |
| with more results | `v2, v3 = rt call(v0, v1) -> (int, ptr)` | as written | all of them are written, the fixed ones first. `-> ()` when there are none |

NaN: `fadd fsub fmul fdiv fsqrt` give the first operand that is a NaN, with its quiet bit set, and 0xfff8000000000000 for a NaN that is new. That is what x86-64 does when the operands stay in order. Another
processor may give another NaN, because no Tanda program can see which one it is.

The end of a block:

| End | Meaning |
|---|---|
| `jump b1(v0, v1)`, `jump b2` | with a value for each parameter |
| `br v0, b1(v1), b2` | to the first one when the bool is 1 |
| `switch v0 { 0: b1(v1), -1: b2, else: b3 }` | by an int. Each number once, `else` last and always there |
| `ret v0, v1`, `ret` | the results |
| `trap` | cannot be reached |

What `ir::verify` asks, after every pass in tests:

- All positions exist. Each value is made once, and before it is used on every way. In a block that cannot be reached, only the order inside of it counts.
- Kinds fit: of operands, of arguments and results of `call`, `callptr` and `rt`, of the values for the parameters of a block, and of what `ret` gives.
- The first block has the parameters of the function, and nothing jumps back to it. The first result of every function, and of every `callptr`, is an `int`.
- The parts of a layout lie in order, each at a multiple of its size, and inside of it. An export is there once, a case of a `switch` too.
- `enter` and `leave` come in pairs on every way from the beginning to a `ret`.
- An address that `offset` or `item` made is used only in the block of code that made it. `lower` keeps to the rest of the rule: such an address crosses no call that may move or free its block.
- `block_new`, `list_new` and `list_range` get the position of a fitting block, when it is a constant.

## Who owns what

`ir::verify_ownership` looks at the counts of references before a program runs. It is a check of its own, because a test may want a module without it. These are the rules, for `lower` and for every pass. A mistake is
said with the operation, where the value comes from, and who takes its reference.

At each place a `ptr` has a number of references **of its own**, or it is only **borrowed**.

| It begins with | |
|---|---|
| One reference | parameters of a function, results of `call`, `callptr` and `rt` |
| As many as anybody wants | `null` and `static`. `retain` and `release` do nothing with them, and are allowed |
| None: it is borrowed | what `load.ptr` gives, as long as the block lives that it was read from; what `select` gives, as long as both values do; the block of a function value, for the whole of its code |

| What happens to it | |
|---|---|
| `retain` | one more. The value must be alive |
| `release`, an argument of `call` or `callptr`, one that `rt` takes, `store.ptr`, `ret` | one less. It must have one |
| `rt` with an argument that it borrows, the first argument of `callptr`, `load`, `store` and reading through an address | nothing, but it must be alive, also after the other arguments of the same call are gone |

- **On every way out each reference is used up.** At `ret` nothing may be left, and neither when a jump goes to a block that cannot see the value. `trap` is no way out.
- **All ways to a block agree.** A value that is still used or known there has the same number of references, whichever way was taken. So there are no marks such as "is already released": the other way releases it.
- **A jump gives the reference of its value to the parameter.** When the value has none, the parameter borrows from the same place. All ways do the same, except that null fits to both.
- **A value stays alive where it was stored.** After `store.ptr v1 + 16, v0` nobody has to retain `v0` to read it, as long as `v1` lives.
- **What stood in a place belongs to whoever loaded it, once something else is stored there.** This is how a part is changed: `load` the old one, `store` the new one, `release` the old one, in this order. For
  `x.name += s` the old one is taken out for good: `load`, `store` a null, then `text_add` takes it. A function never takes a reference that its place still has. The
  exception is `block_own` and `list_own`, when what they give is stored in the same place before anything else is called: this is how a list inside of a list is changed where it stands. When nobody loaded the old one, nobody can release it either; this
  is only seen when the same function stored it.
- **An item behind the end belongs to whoever loaded it.** The last one is taken away with `load` of item `n` and then `store.int list + 16, n`, with the same value for both.
- **A change needs a block that nobody else has:** one from `block_new`, `block_own`, `list_new`, `list_own` or `list_room`, which was not retained since and not lent to a function of the runtime that may have kept it. Code that looks at the
  count itself, `load.int p + 0` and `eq` with 1, is understood, also when it is one side of an "and" made with `select`.
- **Null is known where the code asked.** Behind `br` on `eq p, null`, and behind a status that is not 0, for the other results of that operation: `br` on `eq` or `ne` with a constant, also with `not`, or `switch`. `change` gives its
  place back with status 1, too. Nothing is known from a tag: where a variant has no text its place is null, but the checker cannot see it, so release all places of the value whatever the tag says.
- With `ret` of a constant status that is not 0, all other results are null.
- A function whose address is taken with `func` is the code of a function value, and borrows its first parameter also when `call` names it. Functions that no export leads to are not looked at.

What it cannot see: a place of a list whose index is only known when the program runs is taken for a different one than each other index. An address that comes from a parameter belongs to nobody. The
one that a function for maps gives lies inside of the map, as does `load.addr map + 32`: what is read there lives as long as the map does. That the map did not change since is not seen: `lower` uses the address before anything else can
change the map.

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
- What costs steps (`SPEC.md`, section 7) counts them itself, after its work. These are counted by `lower` instead, with `step` and `stepby`: calls, turns, and what is added to a list or a text. All parts
  of `x += a + b` count before the first one is added, so `list_extend` and `text_add` cost nothing. The value of `x.path += value` counts before the place is looked for, so `change` with `Set` costs nothing. `text_grow` is `text_add` for parts that
  were not joined before, and counts them itself. A constant that becomes Json costs nothing, so it is a `constant` and not a call of `ToJson`.
- `text_build` and `text_grow` take Int, Bool and Float as parts of a text, each as one word, with two bits in `marks` that say which. No block is
  made for a number that only goes into a longer text.
- Compiled code adds an item to a list itself for as long as there is room, without looking at the limit. So no list ever gets more room than the limit allows.
- **Maps** have the number of their entries at 16, and the address of the entries at 32: one after another in the order in which the keys came, each with its key and then its value, where `ir::map_entry` says. Compiled code reads entries
  itself. The runtime finds keys, `map_int` and `map_text` for one component and `map_find` for any key, and gives the address of the value, so nothing is converted. `map_put` and its two relatives make the entry when the key is new, with a
  value of zeros, and compiled code writes the value there, as in a list.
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

How `enter` and `step` count is exact, because errors depend on it: `depth` of 1000 allows 1000 calls inside of each other, and `left` of 5 allows five steps.

## The interpreter of the IR

`ir::interp::Run` runs a verified module on real memory, with the same context and table as machine code: `Run::new(&module, table)`, then `call(context, func, args)` as often as wanted. It tells a mistake of `lower` from one of a code generator.

- An `Err` is a broken promise and never an error of the program: a division that cannot be done, a load through null or at a place that is no multiple of its size, a shift over 63, a Float that does not fit into `toint`,
  a bool that is neither 0 nor 1, `trap`, a status that is neither 0 nor 1, results that are not 0 beside status 1, a reference to a block whose count is 0. It names the operation and its values.
- Calls of the program take no stack of the interpreter, so 1000 of them inside of each other work on any thread.
- `func fN` gives a number that no processor can jump to. A block of a function that the interpreter made can be read, copied and freed by the runtime like any other, but its code can only be called by the interpreter, and that of
  machine code only by machine code.
- `trace` writes each operation and what it gave.

`ir::fake` is a small runtime for tests: blocks, lists, limits. It never uses freed memory again, fills it with 0xd5, and counts what is left. `fake::PROGRAMS` are the files `crates/ir/tests/*.ir` with what each call gives, in lines
such as `;= f0(5, 1.5) -> (0, 8) steps 15`. `ir::random` makes modules that keep every rule here, for comparing whoever runs them.

## A sum that a loop bounds

`even += 1` in `for i in 0..n` cannot go out of an `Int`, because it happens at most `n` times. `ir::counters` takes the check of overflow away where it proves this: the loop has a counter that goes up by one and is below a bound on every turn, the sum begins with a known number, and what one turn adds has known limits. Every value on the way of one turn has to fit for the largest number of turns. A sum that an outer loop carries on through an inner one is not followed. The rules are at the top of `crates/ir/src/counters.rs`, and `crates/native/tests/counters.rs` runs loops that begin right at the edge.

## Calling back

Nothing in the runtime does this yet: builtins that get a function are loops that `lower` makes. When one needs it, this is the smallest thing that works for the interpreter and for machine code:

- The runtime keeps one pointer among its own data, `invoke: extern "sysv64-unwind" fn(context, code: u64) -> u64`, which whoever starts a run puts there. `code` is the word at 16 in the block of the function. The arguments stand in `area`, the block first. It gives the status,
  and the other results are in `area` afterwards. This is the form of an exported function with one argument more.
- For the interpreter it is `interp::invoke`, which exists and is tested.
- A code generator makes an entry as for an export for each function whose address is taken, puts its distance into the 8 bytes before the code of that function, and `invoke` jumps there.
- `r14` has the depth while compiled code runs, and the functions of the runtime do not know it. So the call of a function that may call back writes it to `depth` before.

## From outside to inside

For each function in `exports` the code generator makes a small one that the runtime can call, with the form `extern "sysv64" fn(context: *mut Context) -> u64`. It keeps the registers that its caller wants back, puts the
context into r15 and `depth` into r14, takes the arguments out of `area`, calls the function, writes the results after the status to `area`, `depth` back, and gives the status. `main` is always exported.

## Finished code

What a code generator gives, such as `tanda_x64::compile(&module) -> Image`:

- `code` and `constants` are two pieces of bytes. The constants lie `constants_at` bytes after the beginning of the code, which is the next multiple of 4096. So the one can be in pages that are run, and the other
  in pages that are only read. Whoever loads them keeps this distance and changes no byte: every address in the code is a distance from the place where it is used.
- Constants begin at a multiple of 16. They have the block of each static, also at a multiple of 16, with its head as on the heap, room for exactly its bytes, and a count that is far below 0. `statics` has their places.
  After them come floats, and tables for `switch`.
- `funcs` has the place of each function in the code, and `exports` that of what the runtime calls. The code of a function whose address is taken has 8 bytes before it: the distance to its own entry from outside
  (see "Calling back"), as a number with sign.
- With `add` and `mul`, a constant that is no NaN may change places with the other operand. That gives the same bits.
