# A limit on all memory of a run

**Built in part.** `--memory` counts in the allocator and looks between instructions (4096 MB without the option, [SPEC.md](../../SPEC.md), section 7). That keeps a loop that keeps adding from taking the computer. It is not a tight limit: one operation can pass it, as below. A tight one is not built. This is why, and what it would take.

## What there is

Limits for one value: 10 million items in a list, 256 MB of text or data ([SPEC.md](../../SPEC.md), section 7). And the limit on all of them together that `--memory` gives, which is passed by what one operation makes.

## One operation can take very much

The machine looks at the clock and its limits between instructions. One builtin is one instruction. Peak memory of the whole process, release build for Linux x86-64:

| Program | Peak |
|---|---|
| makes a text of 8 MB | 30 MB |
| the same, then `json()` of it: a list of one million small maps | 366 MB |
| makes a text of 18 MB of short lines, then `lines()` | 505 MB |

Both builtins stay far inside the limits of one value. With ten times as many items, which they allow, one call can be expected to take some GB. That was not tried.

## What was considered

**Count in the allocator, look between instructions.** This is what `--memory` does. An allocator of our own adds up what is taken and given back, and sets the flag that already stops a run from outside (`Limits::stop`). It needs no new code in the machine. But it stops after the builtin that went over has finished, so a limit of 256 MB would let a run have some GB. A limit that is passed by ten times does not keep a computer alive, which is what it is for.

**Refuse the allocation.** The allocator says no. In Rust that ends the process at once, without taking back what was written for a started program. It breaks "a failed run changes no file".

**Stop from a second thread.** It watches the count and does what Ctrl+C does: stop the programs, take the files back, end the process. That is sound for the command, with some ten MB over the limit as it allocates while the stop runs (an estimate, not measured). It does not work in the MCP server, which is where agents run programs: one process runs several programs, what one takes cannot be told from what another takes, and ending the process ends the server.

**Ask before each large allocation.** Every builtin that makes many values counts them as it goes and can fail. Sound, the same error everywhere, and also inside of `tanda-embed` and the browser. But it is a change to most of `crates/std`, the machine, the host and the native code, one that each new builtin has to keep, and what it costs in speed is not known.

**Let the system do it.** `setrlimit`, control groups, a job object on Windows. It ends the process like a refused allocation, and for the server it limits all runs together. A person can do this today around `tanda`.

## What would make it possible

The MCP server runs each program in a process of its own. Then "stop from a second thread" is sound for both, a limit of the system can stand behind it, and a run that takes too much cannot take the server with it. That costs the start of a process for each call, and the journal has to cover a process that was ended, which it already does for a killed one. Whether that is wanted is a question about the server more than about memory.

`--steps` is not a limit on memory, but it bounds how often a loop can add to it.
