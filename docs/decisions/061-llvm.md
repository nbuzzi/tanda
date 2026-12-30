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

**What running a second program may not do.**

- `clang` is the one of `TANDA_CLANG`, or the first of `PATH` outside of the folders that the program may write into, so that a program cannot plant one.
- It reads what `tanda` wrote into a new folder that only its owner can enter, and the folder is removed when the code was taken out of the library.
- It gets none of the variables of the process but what it cannot work without, no configuration file, and 120 seconds.
- The text holds no name or text of the program as it is.

**How the code gets into the process.** The library is never loaded by the system. `tanda` reads its code, its constants and the addresses that have to be written, and maps them as it maps the code of `--native`: never writable and executable at once. A library that needs anything else is refused. So one reader for ELF and one for PE replace `dlopen` and `LoadLibrary`, nothing of the library runs by loading it, and no library of the system, C or Visual Studio is asked for.

**Code that is kept.** In `tanda/code` of the folder for caches of the user, under the SHA-256 of the text, the `clang` and its flags. What lies there is run as it is: on Linux it is run only when nobody could write it (mode 0400 in a folder of mode 0700, both the user's), on Windows when it may only be read, and no program may read or write there, whatever it is allowed.

**`tanda build --llvm`** puts the code into the file, with the SHA-256 of the text that it was made of. The built program makes the text again, which needs no `clang`, and runs the code only when the two are the same; else it runs as with `--native`.

**`--llvm-auto`** (not listed in the help, the candidate for a default) runs kept code when there is some, and else runs as `--native` while `clang` makes it in another thread, which is stopped when the program ends.

**`--release`** is opt-in: no steps are counted, and a NaN keeps the bits that LLVM gives it. SPEC.md says what that takes away. A thread keeps `--seconds`. No other check is removed.

**Windows.** The functions that meet the runtime keep the convention of Linux (`x86_64_sysvcc`) without the room below the stack that it allows (`noredzone`), and `__chkstk` and `_fltused` are written into the text, since there is no library of C.

`clang` itself is trusted like the processor. It takes memory and processors that the limits of the program do not count.

**Compared** by `crates/native/tests/llvm.rs` (programs and random modules against the interpreter of the IR, floats bit by bit), `same.rs` and `calls.rs` (the same limits end at the same place), and the cases of the command with `TANDA_CASES=llvm`. All of them run without `--llvm` when `TANDA_CLANG` is not set, so a run that never set it has not tested this.

**Speed.** @@SPEED@@

**What stands in the way of making it the default.**

@@BLOCK@@

**What this does not do.** macOS and arm64. Building for another system than the one that builds. An option that removes a check of overflow, bounds, depth or memory.
