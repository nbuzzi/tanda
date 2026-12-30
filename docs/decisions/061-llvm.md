# 061: An optimizing mode with LLVM

**Status: built, for Linux on x86-64. Off unless asked for.** Changes one line of [native.md](../native.md): "No LLVM, no Cranelift". Builds on [002](002-errors.md) and [003](003-steps.md).

**Question.** The owner wants Tanda as close to the speed of Rust as it can get, and later to try to pass it. The code generator of our own is made to compile fast and to be small. Should there be a second way, with LLVM, and how does Tanda get it?

**Options.**

1. Link LLVM into `tanda`, through `llvm-sys` or `inkwell`. No start of a second program, but building Tanda needs LLVM of one version, and the binary grows by tens of megabytes for a mode that is off.
2. Link Cranelift. Small and fast to compile, but its aim is not the speed of the code that it makes.
3. Translate to C or Rust, and call their compiler. C leaves overflow, shifts and NaN to rules of its own, which would have to be worked around one by one.
4. Write the IR as text of LLVM, and call an installed `clang`, which makes a shared library that calls the runtime through its table.

**Choice.** 4: `tanda --llvm`. Building Tanda needs no LLVM, and `tanda` without the option is what it was. The generator of our own stays the default.

**What holds, as for `--native`.** The same values, output, errors, limits of steps, memory, time and depth, and permissions. No check is removed: `crates/llvm` says nothing that would let LLVM remove one that is needed (no `nsw`, no flag for fast math, `-ffp-contract=off`). Where the mode cannot go (another system, routes, `Shared`), `tanda` says so and runs as without it. Without a `clang` it is an error, R009.

**What running a second program may not do.**

- `clang` is the one of `TANDA_CLANG`, or the first of `PATH` outside of the folders that the program may write into, so that a program cannot plant one.
- It reads what `tanda` wrote into a new folder that only its owner can enter, and the folder is removed after loading. Nothing is kept or used again.
- It gets none of the variables of the process, no configuration file, and 120 seconds.
- The text holds no name or text of the program as it is.

`clang` itself is trusted like the processor. It takes memory and processors that the limits of the program do not count.

**Compared** by `crates/native/tests/llvm.rs` (programs and random modules against the interpreter of the IR, floats bit by bit), `same.rs` and `calls.rs` (the same limits end at the same place), and the cases of the command with `TANDA_CASES=llvm`. All of them run without `--llvm` when `TANDA_CLANG` is not set, so a run that never set it has not tested this.

**Speed.** `python3 bench/speed/run.py target/release/tanda --languages python,tanda-native,tanda-llvm,rust` shows `tanda-llvm` with the time of compiling apart. With the sizes of four programs raised in a copy (`fib(36)`, 200 million turns, size 1500, a million steps), so that compiling is a smaller part, `run.py` gave these medians of 7 runs on a quiet machine of x86-64 Linux with clang 23.1.8, in ms:

| Program | `--native` | `--llvm` | of it compiling | Rust |
|---|---:|---:|---:|---:|
| `fib` | 64 | 152 | 69 | 49 |
| `int_loop` | 800 | 1457 | 41 | 745 |
| `mandelbrot` | 195 | 240 | 57 | 165 |
| `nbody` | 87 | 324 | 184 | 42 |

So the goal is **not reached**: without compiling, `--llvm` is about as fast as `--native` on `mandelbrot`, and slower on the other three. What keeps it behind, as far as it was looked into, by leaving one sort of check out of a build that was thrown away (without all of them it took the time of Rust on `int_loop` and `mandelbrot`, and about one and a half times it on `nbody`):

- **Compiling.** Tens of milliseconds, over 100 for `nbody`, each run. For programs that end sooner than that, `--native` is faster. Keeping the library for the next run would need a place that nobody else can write into, and was not built.
- **Steps and depth** are read and written in memory and compared at every call and turn. In `fib` they are what costs most. Counting steps in a register would help, and has to stop at the same place with the same message.
- **Overflow checks** keep branches that LLVM would otherwise remove, as for a counter that goes up inside of an `if`. A pass over the IR could prove that such a counter cannot overflow, which would help both generators without removing a check that is needed.
- **NaN.** To give the bits of [ir.md](../ir.md), a result of arithmetic is looked at where it is stored or handed on. It is still about a third of the time of `nbody`. The first build did it after every operation, which was far slower.
- **Division by a constant.** In `int_loop`, LLVM turns `%` into a longer chain of instructions than it needs to.

**What this does not do.** Windows, macOS and arm64. A library that is kept between runs. An option that removes checks: if there ever is one, it is asked for by name and said in the output.
