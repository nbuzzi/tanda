# 061: An optimizing mode with LLVM

**Status: built, for Linux and Windows on x86-64. Off unless asked for.** Changes one line of [native.md](../native.md): "No LLVM, no Cranelift". Builds on [002](002-errors.md) and [003](003-steps.md).

**Question.** The owner wants Tanda as close to the speed of Rust as it can get, and later to try to pass it. The code generator of our own is made to compile fast and to be small. Should there be a second way, with LLVM, and how does Tanda get it?

**Options.**

1. Link LLVM into `tanda`, through `llvm-sys` or `inkwell`. No start of a second program, but building Tanda needs LLVM of one version, and the binary grows by tens of megabytes for a mode that is off.
2. Link Cranelift. Small and fast to compile, but its aim is not the speed of the code that it makes.
3. Translate to C or Rust, and call their compiler. C leaves overflow, shifts and NaN to rules of its own, which would have to be worked around one by one.
4. Write the IR as text of LLVM, and call an installed `clang`, which links a small library that calls the runtime through its table.

**Choice.** 4: `tanda --llvm`. Building Tanda needs no LLVM, and `tanda` without the option is what it was. The generator of our own stays the default.

**What holds, as for `--native`.** The same values, output, errors, limits of steps, memory, time and depth, and permissions. Without `--release`, no check is removed: `crates/llvm` says nothing that would let LLVM remove one that is needed (no `nsw`, no flag for fast math, `-ffp-contract=off`). Where the mode cannot go (another system, routes, `Shared`), `tanda` says so and runs as without it. Without a `clang` it is an error, R009.

**The bits of a NaN.** LLVM does not promise which ones a result has and may swap the sides of `+` and `*`, while [ir.md](../ir.md) names the bits that x86-64 gives when the sides stay in order. At first, every result that could be seen was followed by code that made a NaN again from all that it was computed from. That kept all those values alive across a loop, so they did not stay in registers, and was most of what `clang` had to compile. Now `+ - * /` and the square root are written as the scalar instructions of the processor (inline assembly): the bits are right by themselves, and LLVM moves the instructions but cannot compute them at compile time, join them or vectorize them. It could not have vectorized a sum of floats anyway without a flag for fast math.

**What running a second program may not do.**

- `clang` is the one of `TANDA_CLANG`, or the first of `PATH` outside of the folders that the program may write into, so that a program cannot plant one.
- It reads what `tanda` wrote into a new folder that only its owner can enter, inside of the folder for kept code, so that no program that runs meanwhile can change it. The folder is removed when the code was taken out of the library, and one that a killed run left is removed a day later.
- It gets none of the variables of the process but what it cannot work without, no configuration file, and 120 seconds.
- The text holds no name or text of the program as it is.

**How the code gets into the process.** The library is never loaded by the system. `tanda` reads its code, its constants and the addresses that have to be written, and maps them as it maps the code of `--native`: never writable and executable at once. A library that needs anything else is refused. So one reader for ELF and one for PE replace `dlopen` and `LoadLibrary`, nothing of the library runs by loading it, and no library of the system, C or Visual Studio is asked for.

**Code that is kept.** In `tanda/code` of the folder for caches of the user, under the SHA-256 of all that it is made from: the module of the IR before any pass (without the places in the source, which only the run looks at), the limit of calls, the options, the `clang` and its flags, and the build of `tanda` (`crates/native/build.rs` takes the SHA-256 of its sources and of how they are compiled). So a run that finds its code passes over the module, writes no text and starts no `clang`; a new build of `tanda` makes all code again. What lies there is run as it is: on Linux it is run only when nobody could write it (mode 0400 in a folder of mode 0700, both the user's), on Windows when it may only be read, and no program may read or write there, whatever it is allowed. Nor may a program move or remove a folder that this one lies in: a file that is replaced keeps its mode, so a program that could move the folders to where it may write, change the code and move them back would run machine code of its own. This protects the folder that the run itself would use; a program that is run with another `XDG_CACHE_HOME` or `LOCALAPPDATA` does not know of this one.

**`tanda build --llvm`** puts the code into the file, with the SHA-256 of the text that it was made of. The built program makes the text again, which needs no `clang`, and runs the code only when the two are the same; else it runs as with `--native`.

**`--llvm-auto`** (not listed in the help, the candidate for a default) runs kept code when there is some, and else runs as `--native`. When the run has lasted 100 ms, `clang` makes the code in another thread, which is stopped when the program ends (on Windows the linker that `clang` started may finish on its own, and its folder is then cleared a day later).

**No process of its own** finishes what a shorter run would leave. It was considered, and measured first: in the programs of `bench/speed` that end before `clang` does, kept code of LLVM and `--native` were within a few milliseconds of each other, so there is next to nothing to win, also for a program that runs again, and most are written to run once. It would cost a process that outlives the run, which holds the pipes of who waits for the output unless each system is told not to, and on Windows the file of `tanda` while it is replaced. So a short run starts no `clang` at all.

**`--release`** is opt-in: no steps are counted, and a NaN keeps the bits that LLVM gives it. Floats are LLVM's own operations there, and `clang` gets `-O3` and may vectorize. SPEC.md says what that takes away. A thread keeps `--seconds`. No other check is removed.

**Windows.** The functions that meet the runtime keep the convention of Linux (`x86_64_sysvcc`) without the room below the stack that it allows (`noredzone`), and `__chkstk` and `_fltused` are written into the text, since there is no library of C.

`clang` itself is trusted like the processor. It takes memory and processors that the limits of the program do not count.

**Compared** by `crates/native/tests/llvm.rs` (programs and random modules against the interpreter of the IR, floats bit by bit), `same.rs` and `calls.rs` (the same limits end at the same place), and the cases of the command with `TANDA_CASES=llvm`. All of them run without `--llvm` when `TANDA_CLANG` is not set, so a run that never set it has not tested this.

**Speed.** The numbers below are from before floats were written as instructions, and before `--release` got `-O3`: `nbody` and compile times are better now. Measured on a shared x86-64 Linux machine with clang 23.1.8 that was **not quiet** (load 6 to 12 on 12 processors), so these say which is in front only where the difference is large. Each row is the median of rounds in which every way ran once, in turn, in ms, with the range proof of the branch `r2/faster-checks` in the same build. *Cold* is with an empty cache, so it has the time of making the code; *warm* finds it there; *built* is the program of `tanda build --llvm`. Four programs with more work (`fib(36)`, 200 million turns, size 1500, a million steps), 9 rounds:

| Program | `--native` | `--llvm` cold | `--llvm` warm | `--release` warm | built | built release | `--llvm-auto` warm | Rust |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| `fib` | 67 | 188 | 70 | 65 | 69 | 59 | 70 | 68 |
| `int_loop` | 949 | 1100 | 945 | 937 | 972 | 834 | 996 | 801 |
| `mandelbrot` | 201 | 302 | 233 | 180 | 222 | 221 | 254 | 185 |
| `nbody` | 119 | 338 | 136 | 83 | 151 | 104 | 146 | 47 |

As they are in `bench/speed`, 7 rounds:

| Program | `--native` | `--llvm` cold | `--llvm` warm | `--release` warm | built | built release | `--llvm-auto` |
|---|---:|---:|---:|---:|---:|---:|---:|
| `start` | 19 | 156 | 23 | 26 | 7 | 19 | 17 |
| `fib` | 12 | 71 | 13 | 14 | 12 | 10 | 12 |
| `int_loop` | 31 | 95 | 29 | 27 | 26 | 25 | 48 |
| `mandelbrot` | 26 | 168 | 40 | 27 | 25 | 25 | 37 |
| `nbody` | 26 | 314 | 29 | 17 | 24 | 30 | 40 |
| `sort_ints` | 66 | 201 | 64 | 59 | 77 | 59 | 43 |

The programs that need data, with `run.py` (5 runs, the code already kept), `--native` then `--llvm`: `log_count` 28 and 34, `csv_group` 144 and 116, `json_csv_join` 55 and 83, `rename_text` 81 and 57, `word_freq` 317 and 256, `json_rewrite` 937 and 938.

So with the code kept, `fib`, `int_loop` and `mandelbrot` are near Rust, and `nbody` is not: about three times its time, and about one and three quarters with `--release`. Before the range proof and with steps counted in memory, `int_loop` took about twice the time of Rust under `--llvm`, and `fib` three times.

**What stands in the way of making it the default.**

- **The first run.** Making the code costs from about 60 to 300 ms on Linux, and about 0.4 s on Windows. Until it is kept, `--llvm` is far slower for short programs.
- **`--llvm-auto` keeps nothing of a program that ends before `clang` does**, as the thread is stopped with it. A run of less than 100 ms starts none. One that is a little longer still starts one in vain.
- **The gain is not general.** With the code kept it is large in some programs and none or negative in others.
- **`clang` has to be there**, or `--llvm-auto` is `--native`. Tanda does not bring one.
- **Not measured on a quiet machine**, and not measured for speed on Windows beyond a few runs.
- The kept code is one more thing that is run as it is found. On Windows it is trusted by being read-only in the user's own folder, which is weaker than the check of owner and mode on Linux: who can write as the user can change both.

**What this does not do.** macOS and arm64. Building for another system than the one that builds. An option that removes a check of overflow, bounds, depth or memory.
