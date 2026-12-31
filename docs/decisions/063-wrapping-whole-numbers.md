# 063: An option that lets whole numbers wrap

**Status: built, with `--llvm --release --wrap-overflow`. Off unless all three are written.** Changes one sentence of [061](061-llvm.md), "What this does not do": there is now an option that removes the check of overflow. Builds on [002](002-errors.md).

**Question.** The owner allows speed options that give up a guarantee, when they are off unless asked for. Code of `--llvm --release` is still behind Rust in places. What could an option give up, what does each thing buy, and which is worth having?

**Never up for choice.** Bounds, the use of a value that was freed, permissions, and that a recursion without an end stops with an error or cleanly.

**What `--release` gave up before this.** The count of steps and the bits of a NaN ([SPEC.md](../../SPEC.md), section 7).

**Measured** one at a time, as instructions of the generated code per unit of work and as time on a shared Linux machine that was never quiet. The numbers are not kept here: they are of one machine and one `clang`, and times moved widely from run to run.

| Given up | What it buys | Kept |
|---|---|---|
| The check of overflow of `+ - *` | Much in a loop that adds up the items of a list, which then comes close to Rust, because `clang` can take several at once. Clearly less, but real, in a sum of products. Slightly in recursive integer code. Nothing in the other programs of `bench/speed`, where a proof had removed the check already, or floats and division take the time | **Yes** |
| The count of calls (the limit of 1000), the look at the stack staying | About nothing alone, a little in recursive code together with wrapping | No |
| The error of a stack that is used up, as a trap, so that a function without other errors returns no status | Much in such recursive code together with the two above, a little in `nbody`, nothing else | No |
| Contraction of floats, fast math | Not measured: it changes what a program gives | No |

**Why not the count of calls.** Alone it buys nothing that can be told from noise. It would also leave the look at the stack as the only protection, which until now is behind the limit: its room is computed for the frames of the own code generator, and the frames of `clang` are not measured.

**Why not the status.** The gain needs a way to end the run from inside of the code: with the message, without a change of a file, also for who embeds Tanda and in the IDE. And it holds only for functions that cannot fail otherwise, so not for one that divides or reads a list. It can be built later if recursion turns out to matter.

**How it is built.** Not in `crates/llvm`, by leaving the flag of overflow out of the text: the passes on the IR take "it did not overflow" as a fact and remove checks of bounds with it, so code would read outside of a list. Instead `lower` writes, for `+ - *` and `-` that stand in the program, the operations of the IR that wrap already (`Op::Bin`), before any pass, and there is no check to lean on. The builtins, what divides and the end of `a..=b` are lowered as before.

**What holds.** Without the option, `lower` gives the module that it gave. With it, a program that has no overflow gives the same. The option is a part of the name of kept code, and `tanda build` writes it into the program only when it was asked for. It is refused with `--llvm-auto`, which runs a program one way the first time and another later. Nothing that a program says, and no file that it uses, can turn it on. A run that ends up in the interpreter or on a system without this mode checks as before.

**What can go wrong** is in SPEC.md, section 7: a program with a mistake in its numbers gives wrong results, writes them and ends with success.
