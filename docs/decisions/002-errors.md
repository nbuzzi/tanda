# 002: How an error leaves a function

**Question.** Nearly everything can fail: an addition, an index, a call. An error ends the program or goes to the nearest `try`, and on the way every value that was made has to be freed. How does it travel?

**Options.**

1. A status that each function gives back in a register, looked at after the call.
2. A mark in memory, looked at after the call.
3. The carry flag of the processor.
4. Tables that say how to unwind the stack, and no look at all when nothing fails.

**Measured** with `bench/decisions/run.sh`, `fib(32)` by hand, results in `bench/decisions/results.txt`. Nothing checked, overflow checked, and options 1, 2 and 3 all lie within half a nanosecond for each call. Some runs show the version with checks as the faster one, so the differences are mostly where the code happens to lie.

**Choice: 1.** The first result of every function of the program is a status: 0 when all is well and 1 when there is an error. What the error is stands in the context of the run (`docs/ir.md`). After a call, code branches to a block that frees what is alive there and goes on to the nearest `try`, or gives the status 1 back.

- The carry flag is not faster, and every instruction between has to leave it alone. Memory is not faster either.
- Tables would save nothing that can be measured, differ on each system, and are hard to write in Tanda.
- An operation that can fail is an ordinary operation with a second result that says so, and an ordinary branch. Passes need to know nothing about errors.
- The blocks for errors are cold. They stand after all other code of the function, and those that free the same values are shared.

**What would change this.** A program of Phase 2 where these branches cost over 5 percent.
