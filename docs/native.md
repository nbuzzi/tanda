# Native Tanda: the plan

Tanda is today a program written in Rust that interprets. This plan takes it to a Tanda that writes code for the processor itself, and then to a Tanda whose compiler and runtime are written in Tanda, with no other language needed to build it.

Read before anything else: `AGENTS.md`, `SPEC.md`, `crates/core/src` (all of it), `crates/vm/src/lib.rs`, `crates/vm/tests/compare.rs`, `crates/host/src/store.rs`.

## 1. Decided, and still open

Decided by the owner. Do not open these again:

- Tanda does not stay based on another language. Rust is a scaffold that is taken down at the end.
- **The code generator is our own.** No LLVM, no Cranelift, no C compiler, no system assembler or linker in the finished path. They may be used in tests, to compare against.
- The language stays what it is: small, typed, for agents, with the meaning written in `SPEC.md`. Native code changes how fast a program runs and never what it does.
- Order of the project: the current version is published, then this, then the IDE.

Open. Each one gets a short decision record in `docs/decisions/NNN-name.md` (the question, two or three options, what was measured, the choice, what would change it) **before** the code that depends on it. A recommendation is given where this plan has one.

| Question | Recommendation |
|---|---|
| How a value is laid out for each type | Section 4 |
| How an error leaves a function | A status checked after each call that can fail. No unwinding tables: they are hard to port and to write in Tanda |
| Reference counts and `par_map` | Plain counts. Values that cross threads get atomic counts only in programs that use `par_map`. Measure both |
| When a program is compiled instead of interpreted | At first by option only. By default when it wins from start to end, also for programs of ten lines |
| TLS | Section 7 |
| Modules in the language | Section 9. `use ...;` is accepted and ignored today, and that has to be settled first |
| Limits inside of a built executable | Section 6 |

## 2. What is there

`text → syntax → ast → check → hir → vm → value → cli`. The checked tree (`crates/core/src/hir.rs`) is the entrance for this work:

- Every expression has its final type. `Var` and `Param` never leave the checker, so generic builtins can be compiled once for each set of types that is used.
- Names are slots. Constants are in place. Record fields are in the order of the type; the checker writes the conversion between two orders.
- `Builtin { id, types, change, args }` is a position in `builtins::ALL`: about 160 of them, 116 `pure`, 22 `machine` (they call a function that they were given), 22 `host`.

There is already a second, simple interpreter in `crates/vm/tests/compare.rs`, with a generator of random programs. It becomes the judge of native code.

Facts about values that make a good compiler possible:

- Values are copied in meaning, nothing is shared that can change, and a lambda copies what it captures. **So no cycle of references can exist**, and counting references frees everything. Structs and enums may contain themselves, and their values are trees without cycles, because a value can only be built from values that already exist.
- A struct or enum is `Type::Own` in the tree: a number and a name. What is in it is in the table `Program.types`. `Types::on_circle` says whether a type can contain itself, for the whole program and not depending on where one begins. Each type on a circle is one pointer to a counted block; the others can lie flat.
- Values of such types can be a million levels deep. Dropping them and `==` are loops with a list of their own, never calls for each level. Data and text stop at 256 levels with R009, or with `...` where SPEC section 3 says so.
- The types are known, so an `Int` needs no tag and a list of records can lie flat in memory.

Speed so far, from one preliminary run on a busy machine. It is only a direction and is not to be published: the interpreter takes between 2 and 78 times the processor time of Rust, worst in `nbody` (78), `mandelbrot` (21), `fib` (17), `csv_group` (12) and `int_loop` (9). It is slower than Python in `json_rewrite`, `nbody`, `csv_group`, `word_freq` and `rename_text`.

## 3. The shape

```text
hir ──lower──> ir (SSA, typed) ──passes──> ir ──select──> machine code ──allocate registers──> bytes
                                                                                   ├──> memory, and run it   (tanda run)
runtime (first Rust functions, then Tanda) ─────────────────────────────────────────┴──> ELF / PE / Mach-O    (tanda build)
```

New crates. Nobody else works in them:

| Crate | Has |
|---|---|
| `crates/ir` | The IR, its text form (print **and** parse), a verifier that runs after every pass in tests, and a slow interpreter of the IR, which tells a bug of lowering from a bug of the machine code |
| `crates/lower` | hir to IR: layouts, reference counts, matches, contracts, errors, `try` |
| `crates/opt` | The passes, each one file, each can be switched off by name |
| `crates/x64`, `crates/a64` | Instruction selection, register allocation, encoder |
| `crates/object` | Writers for ELF, PE and Mach-O, each with everything a loader needs |
| `crates/rt` | The runtime behind **one** table of functions with a fixed calling convention (`abi.rs`) |
| `crates/native` | Puts it together: `compile(hir, options) -> Image`, `run(image, host, limits)`, `write(image, target)` |

The table in `crates/rt/abi.rs` is the hinge of the whole plan. At first each entry points to a Rust function that uses `crates/std` and `crates/host` as they are. Later each entry is replaced by one written in Tanda, one at a time, with the same tests. Nothing else notices.

Write all of it as if somebody had to translate it to Tanda soon, because somebody will: plain data, indexes instead of references, functions instead of traits, no macros, no clever lifetimes, few dependencies and none in `ir`, `lower`, `opt`, `x64`, `a64` and `object`.

## 4. Values in memory

A proposal to measure and then fix in a decision record:

- `Int` and `Float` are 8 bytes in a register. `Bool` is 1. `()` is nothing.
- Records and tuples are flat, and small ones live in registers. A list keeps its items flat, one after another: `[Int]` is an array of 64 bit numbers, `[Row]` is an array of rows. This is what `nbody` and `csv_group` need.
- `Str` and `Bytes` point to a count, a length, a capacity and the bytes. A text that is a part of a line in a big file may share the bytes of its owner, if a measurement shows that this pays; it must not keep a file of 100 MB alive for one word.
- `SPEC.md` counts characters and not bytes in `s[1..3]` and `len`. Keep a mark for "only ASCII", which makes both immediate in the common case.
- A map keeps the order of insertion: entries one after another and a table of positions beside them, with a hash that is seeded per run or safe by its construction, because keys come from files and the network.
- `Option` of something with an impossible value (a pointer) takes no extra room. Others have a tag.
- `Json` is the one dynamic value, with a tag.
- A function value is a pointer to code and a pointer to what it captured.

Reference counts:

- The compiler puts in `retain` and `release`, then removes them where it can prove that they cancel. A value that is used for the last time is moved.
- A change to a value with one owner is made in place, otherwise it is copied first. When a value is freed and one of the same size is made right after, its memory is used again. The papers on Koka (Perceus) and Lean 4 describe this for exactly this kind of language; read them first.
- Freeing a very long or deep value does not use the stack.
- The allocator is ours: sizes in classes, one arena for each thread, big blocks from the system. It counts what is in use, because a limit on all memory is wanted.

## 5. What must stay the same

Every line is a place where native code usually gets it wrong. Each needs tests of its own.

1. Overflow, division by zero, and `-9223372036854775808 / -1` and `% -1` are `R001`, with the same words and place. Never undefined, never wrapped, never removed because "it cannot happen".
2. Float is IEEE with 64 bits, with the same bits as the interpreter: no joined multiply and add, no other order of operations, no 80 bit registers. NaN, -0.0 and the order used by sorting too.
3. The text of a Float is the shortest one that reads back, in the form that `crates/std` gives. Reading a Float rounds correctly.
4. Both sides of an operator, arguments, fields and keys are evaluated in the order of the interpreter, and an error in the first one hides the second one.
5. `requires` on entry, `ensures` before every way out, also `return` and `?`.
6. `try` gives the `Result`, takes back the changes to files since its start, and frees what was made inside. `R009` goes through it.
7. An error has the code, the words, the line and the column of the interpreter, also after inlining and joining of code.
8. Limits: time, items of a list, depth of calls, bytes in one value. See section 6.
9. `par_map` keeps the order and gives the same error as today when several fail.
10. Nothing changes on disk when a program fails. The journal keeps its format, so that `tanda undo` of any version takes back a run of any other.
11. The result, the table form, the cuts at 200 lines or 16 KB and `--json` are the same bytes.
12. The order of a map, a sort that keeps equal items in place, and what `unique` and `group_by` keep.

The rule for all doubts: the interpreter is right. When the interpreter is wrong, that is a report and a small pull request of its own, first there, then here.

## 6. Limits, and programs inside of other programs

- **Steps.** `SPEC.md` gets an exact definition of a step: one for each call and for each turn of a loop, and for builtins a cost that depends only on the size of the data. Interpreter and native code count the same, so a program ends at the same place on every computer. Passing it is `R009`. An optimization may not change the count that is seen; it can add up several at once.
- The clock is looked at when the count reaches a mark, never at each turn. What goes through values, such as `==` of two trees, counts them apart from the steps and looks every 65,536 (SPEC, section 7).
- **Embedding.** Load a program once, take a function by name, check its signature, call it many times with values, with a limit on steps and memory for each call, without access to anything unless the host gives it. After an error the program can be called again. As a Rust function at first, and as a C interface (`tanda.h` and a library), so that it goes on working when Rust is gone. The case to measure: 40 Floats in, 8 out, a small state, a goal of 20 microseconds or less for each call, 2,400 calls each second beside other work.
- **A built executable** carries its `needs`. At the start it can do what was allowed when it was built (`--allow-exec`, `--allow-net` and so on), and `app --tanda-needs` shows it. The documentation says plainly that who has the file can change it: this limits mistakes of the program, and is no protection against its author.

## 7. The outside world

- **Linux:** system calls, a static file, position independent, no libc.
- **Windows:** only documented functions of `kernel32`, `ws2_32`, `bcrypt` and `winhttp`. Never the numbers of system calls, which change. Stack probes for frames over a page.
- **macOS:** through `libSystem`, with an ad hoc signature written by us. It is called supported only when somebody ran it there.
- All: no memory that can be written and run at the same time, addresses at random, and a stack that is not executable.
- **TLS is not written here.** On Windows and macOS the system offers it. On Linux there is no such interface, so this needs a decision record: for example a library that experts maintain, linked as a finished object, and only into programs that use `net`. Certificates are always checked.
- **Antivirus programs** often distrust executables from an unknown writer. Make ordinary files: usual sections, a correct header and checksum, version information, nothing packed or hidden. When one complains, report it as a false alarm to its maker. Nothing is ever done to avoid detection.
- **`regex`** today never takes exponential time. The replacement must not either: automata, no backtracking. The same syntax, or a list of what is left out.

## 8. Phases

Each phase is useful alone, ends with everything green on Linux and Windows, and has a gate. **Do not begin the next one before the gate is passed.** When a gate cannot be passed, stop and say why with numbers.

### Phase 0. Ground

- The language is in this repository under its final name. `cargo test --workspace` is green on Linux and Windows.
- `tools/check.sh` and `tools/check.ps1`: one command that runs everything from "Before a commit" in `AGENTS.md`, its independent parts side by side. GitHub Actions cannot be used at the moment, so this is what keeps the project honest.
- A quiet run of `bench/speed`, kept as the starting point.
- Texts that agents read first use a TypeScript project as their example and not a Rust one, as the website already does: `crates/cli/src/tool.txt`, `GUIDE.md`, `SPEC.md` and the text of `files` in `crates/core/src/builtins.rs` still have `.rs` files and `cargo`. Readers took `.rs` for the ending of Tanda.
- `docs/decisions/` with the first records: layout, errors, steps.
- **Calling a function many times, on the interpreter.** The first project that embeds Tanda, a game server, cannot wait for native code. Load once, take a function by name, call it with values and a limit on steps, as in section 6.
  Measured by that project on Windows with today's `run`, which compiles again for each call and gets its data as JSON: 99 microseconds for one decision, 27 when 16 are decided together, against less than 0.1 in Rust. The goal is
  20 for one. A program marked `deep` also starts a thread with 256 MB of reserved stack in each `run`; calls that repeat must not. Then `sin`, `cos` and `atan2`, with the same bits on every system.

**Gate:** three runs in a row are green, on a busy machine as well. Tests that depend on the clock are repaired and not skipped.

### Phase 1. The first native programs (Linux and Windows, x86-64, in memory)

- IR with its text form, verifier and interpreter. Lowering for everything in the hir. No passes yet, a simple register allocator.
- An encoder for the instructions that are used, tested against the bytes of a known assembler for every form and every register.
- The runtime table over the existing Rust functions. Values are converted at the border where they must be; that is slow and will go away.
- `tanda run --native`, hidden from the help.
- Differential tests: every case in `crates/cli/tests`, every example of the website, every solution in `bench/agents`, and random programs run in the interpreter, the IR interpreter and native code. Result, output, errors and files are compared byte by byte.

**Gate:** no difference in all of these and in one million random programs, and none in 24 hours of fuzzing. Every difference that was found on the way has become a test. The four programs `fib`, `int_loop`, `mandelbrot` and `nbody` are at least 3 times faster than the interpreter.

### Phase 2. Fast

In this order, measuring after each: inlining; records in registers; references that cancel; reuse in place; tests of bounds and overflow that a loop makes unnecessary; numbers that do not change moved out of loops; common expressions; a better register allocator; builtins with a function (`map`, `filter`, `fold`, `sort_by`, ...) made into loops; then reading and writing of CSV and JSON straight into the typed layout, without a tree between.

Files, too: `rename_text` waits for the disk and not for the processor. Look at the number of operations for each file, write the material for `undo` together, write files side by side. The promise "all or none" and the tests that cut the power at every step stay as they are.

**Goals** (processor time, quiet machine, against the Rust programs in `bench/speed`): at most 2 times for `fib`, `int_loop`, `mandelbrot`, `nbody` and `sort_ints`. Faster than Python in all 14 programs, and than Node.js in most. The start of a ten line program is not slower than today. These are goals and not results: what is missed is reported as missed.

**Gate:** all of Phase 1 again with each pass on, off, and all of them in a random order where that is legal.

### Phase 3. Executables

- `tanda build app.tanda -o app`, with `--target linux-x64`, `windows-x64`, `linux-arm64`, from any of the systems to any other. First the runtime comes along as a finished block; Phase 4 makes that smaller.
- The same input gives the same file, byte by byte, on every computer.
- `run` uses native code by default if it wins from start to end. Otherwise it stays with the interpreter for short programs, and the documentation says so.
- A page for the website, in English and Spanish: size of the file, time to build, time to start, a Dockerfile from an empty image, Windows and Linux. All numbers measured.

**Gate:** files built on Linux run on a clean Windows and the other way round, checked on real systems. The loaders and `readelf`, `dumpbin` or `llvm-readobj` find nothing wrong.

### Phase 4. The runtime in Tanda

- A small dialect for `rt/` only: reading and writing memory, calls to the system, atomic operations. The checker refuses it everywhere else. Each use says why it is safe, and somebody other than its author reads it.
- Replace the entries of the table from the easiest to the hardest: numbers and text; lists and maps; sorting; formats; Base64 and SHA-256 (with the official test vectors); JSON; CSV; TOML and YAML; `regex`; paths and patterns; processes; files with the journal, last; HTTP.
- Each new one runs beside the Rust one on the existing tests and on random input before it takes its place. For the files, run also the tests that fail at every single step.
- Only the parts that a program uses get into its executable.

**Gate:** an executable without any Rust code in it passes everything on both systems. No entry is slower than before by more than a tenth, or the reason is written down.

### Phase 5. The compiler in Tanda

- The language grows by what the compiler needs, and by nothing else (section 9).
- Translate `core`, `syntax`, `check`, `ir`, `lower`, `opt`, `x64`, `a64`, `object`, the command, the MCP server and the language server, in this order. After each one the Rust part and the Tanda part give the same tree, the same messages and the same bytes for every program that exists here, and for broken text.
- **The loop closes:** the Rust compiler builds the Tanda compiler (A). A builds it again (B). B builds it again (C). B and C are the same file, byte by byte, on Linux and on Windows. The interpreter, running the Tanda compiler, builds B too: this second way makes sure that nothing hides in the first.

**Gate:** that test is part of `tools/check`. The Tanda compiler compiles itself in under 10 seconds and 1 GB on an ordinary computer (goal). All tests are green with it.

### Phase 6. Rust goes

- Two releases with the new compiler as the default come first, used by real projects, with the Rust one there to compare.
- Then the Rust code leaves `main`. A tag keeps it. Each release has its executables with SHA-256 sums, from which the next one is built, and `docs/bootstrap.md` says how to get from the tag to today without trusting any of them.
- The tests of the crates live on as Tanda programs. The second interpreter stays, written in Tanda, as the judge.

**Gate:** a clean machine with only a release of Tanda and Git builds the same bytes as the release.

## 9. How the language grows

A program of an agent stays as short as it is, and `GUIDE.md` does not get longer than its limit. Everything here is for programs that live longer, and is invisible to who does not need it. `ROADMAP.md` lists modules and executables as "not planned": change that text in the same pull request, with the reason.

Needed for a compiler, as far as seen today:

- **Files that belong together.** The smallest thing that works: names from another file of the project, explicit, no packages, no search paths, no code from the network. `use` is accepted and ignored today because agents write it by habit; whatever is chosen, a program that works today goes on working or gets a clear message.
- **Bits and bytes:** and, or, xor, shifts, sums that wrap, reading and writing of numbers inside of `Bytes`. As builtins, not as operators, unless reports show otherwise.
- **Arguments and standard input,** and limits that can be set for a program that runs for long.
- Texts that are compared often become numbers in a table. That is a way to write the compiler, and needs nothing new.

Not needed, and not to be added on the way: classes, traits, generics of one's own, macros, exceptions, `async`, a package manager.

## 10. How to know that it is right

- **Three judges:** interpreter, IR interpreter, native code. They never share the code that is being tested.
- **Random programs** from the generator that exists, extended for each new feature. A tool that makes a failing program smaller comes in Phase 1, it pays for itself in a day.
- **Memory:** a mode where each freed block is filled with a pattern and never used again, a count of all blocks at the end that has to be zero, and a mode that runs out of memory at the n-th request.
- **Files:** the tests that stop at every step, with native code.
- **Long runs:** the embedding, called ten million times, ends with the memory it had at the beginning.
- **Speed:** only `bench/speed`, on a machine that it accepts as quiet. `results.json` is written by the tool. A change that makes one program slower by over 5 percent says so in its pull request.
- **Real programs:** other projects use Tanda and send reports, as `docs/feedback.md` describes. A wrong result or a damaged file comes before everything in this plan.

## 11. Several at once

After Phase 0, with one branch and one worktree each:

| Who | Has | Waits for |
|---|---|---|
| A | `ir`, `lower` | |
| B | `x64`: encoder, selection, registers | the text form of the IR, written down on the first day |
| C | `object`, `rt/abi.rs`, memory, start of the process on both systems | the layout record |
| D | tests: comparing, random programs, making them smaller, memory modes | the IR interpreter for a part |
| E, later | `opt` | the gate of Phase 1 |
| F, later | `a64` | the gate of Phase 2 |

`crates/core` and `SPEC.md` belong to everybody: a small pull request of its own, merged first. Nobody reviews their own work: an agent that did not write a part tries to break it, with the list of section 5 in hand.

## 12. What can go wrong

| Risk | What to do |
|---|---|
| A wrong result that nobody sees | The three judges, before any speed |
| The compiler takes longer than the program runs | Measure from start to end since Phase 1. Two levels: quick, and thorough for `build` |
| Two years of work with nothing to show | Each phase gives something that can be used and published |
| The language grows into another Rust | Section 9. Each addition names the file of the compiler that needs it |
| The files of users | `host` is ported last, with every test that exists, and the journal keeps its format |
| Our own regex, JSON or HTTP has a hole | Limits on size and depth, fuzzing, no backtracking, TLS from experts |
| A phase is called finished and is not | The gate is a command with an output, copied into the pull request |
