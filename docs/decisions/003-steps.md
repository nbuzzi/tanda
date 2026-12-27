# 003: Counting steps, depth and time

**Question.** `SPEC.md`, section 7, says exactly what a step is, and the interpreter counts them. Native code has to count the same, look at the clock now and then, and refuse calls that are too deep. What does it cost?

**Options for steps.** Not at all, a number in memory, a number in a register, or memory once every 64 turns.
**Options for depth.** A number in memory, or in a register that belongs to it.

**Measured** with `bench/decisions/run.sh`, results in `bench/decisions/results.txt`:

- In a loop of whole numbers, with and without a division, none of the four ways to count steps can be told from the others.
- In `fib(32)`, steps in memory cost less than a tenth of a nanosecond for each call.
- Depth in memory costs more than one nanosecond for each call, as much as all the rest of the call. In a register it costs a third of that.

**Choice.** Steps are counted in memory: `sub qword [context], n`, and a jump when the number goes below zero. Depth has a register of its own.

- One number counts down to the next look at the clock *or* the end of the budget, whichever is nearer. What happens below zero is decided by a function of the runtime, which is rarely called.
- Work of the runtime that takes long but costs no steps, such as copying a list because it is shared, brings the next look nearer. It never changes the count: the part of the budget that was taken away is given back.
- A function that is entered too deep fails at the place of the call, with the message of the interpreter. The same check looks at how much stack is left, with room for the largest frame.
- A pass may add up steps when nothing that can be seen happens between them: no output, no call of the host, no error, and no other place that would be reported. It may never change the sum.

**What would change this.** A loop of Phase 2 that is vectorized or unrolled, where the count is the only thing left in memory.
