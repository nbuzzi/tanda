# 003. How native code counts steps

## Question

SPEC.md, section 7, says what a step is: one for each call and each turn of a loop, and the weight of data for operations with data. The count is the same in every implementation, and a program that passes the limit ends at the place of what passed it. How
does native code keep that exactly, and stay fast in a loop with three instructions?

## Options

1. **Count up and compare with the limit**, at each step. Needs the count and the limit, and the clock has to be looked at with another counter.
2. **Count down in one cell**, `FUEL`, that holds the steps until somebody has to look: at the clock, or because the limit is reached. The rest is kept elsewhere.
3. **No count without a limit**: two versions of the code, or steps only when `--steps` is given. The limit of time still needs something that stops an endless loop, such as a signal or a page that is taken away, and the number of steps would not exist in most runs.

## What was measured

A model in Rust, not Tanda, on a busy computer (see [001](001-layout.md)), best and median in milliseconds, two runs. The loop multiplies and adds with tests for overflow, 50 million turns.

| | First run | Second run |
|---|---|---|
| loop without steps | 36.93 / 42.13 | 43.85 / 47.09 |
| `FUEL` in memory | 60.75 / 63.00 | 62.34 / 65.19 |
| `FUEL` in a register | 35.18 / 45.59 | 39.42 / 46.65 |
| `fib(32)`, checked, with a status | 16.95 / 22.57 | 15.69 / 22.36 |
| the same with a step and the depth for each call | 19.35 / 23.75 | 29.29 / 29.91 |

In a register the difference is smaller than the noise of this computer. With the cell in memory such a small loop takes 1.4 to 1.6 times as long. For calls the two runs do not agree: the best time grew by 14 percent in one and by 87 percent in the other, so this has to be
measured again.

## Choice

Option 2, always on.

- `step n` takes n from `FUEL` when there is enough. That is one subtraction and one jump that is not taken. Else the program calls `more(n)`, which adds up what is left, fails with R009 when the limit is passed, looks at the clock, and fills `FUEL` again, with at most `MARK`
  steps (65,536 now) or with what the limit still allows. The steps so far are always `limit - FUEL - rest`.
- **The order is part of the contract.** A step stands where SPEC.md counts it: for a call after the arguments and before the room for it is tested; for a turn of `for` when the next item is there, before the body; for `while` and `loop` at the end of the turn and at each
  `continue`; for data after the operation went well. The place of the error is the call or the whole loop.
- **Who counts what.** Generated code counts calls, turns and weights, with `step`. The weight is a shift of the length: `LEN >> 10` for Str and Bytes, `>> 5` for a list, `>> 4` for a map; for Json the runtime says it (`json_weight`). Only `builtin`, `builtin_change` and `print` of the
  runtime count for themselves, the whole operation. `core::builtins::cost` says what is free.
- **Work that does not count**, such as copying a list because it is shared, takes steps from `FUEL` and adds them to the rest (`hurry`). The count stays, and the clock is looked at sooner.
- **The backend keeps `FUEL` in a register** through a function or a loop. Functions of the runtime that look at it are marked `limits`: write it back before, read it after. All others do not touch it.
- **Depth** is the same idea: `ROOM` is how many calls may still be opened, `enter` takes one, `leave` gives it back. It counts what is a call in SPEC.md, so a lambda that is the body of a loop does not enter, and an inlined function still does. The stack has to be
  large enough for the limit: the backend says how much the largest call needs, and `tanda_native::fits` refuses limits that need more than 1 GB, so that the interpreter runs those programs.

**What a pass may do with steps:**

- Join `step a` and `step b` into `step a + b` when nothing between them can be seen: no other way to fail, no call, nothing written that outlives an error, no loop. When there is not enough, the cold way counts them one after the other, each with its own place, and so finds the
  one that passed the limit.
- Take the steps of several turns at once when none of them can fail or end the loop early, in portions, with the ordinary loop for the rest and for the case that there is not enough.
- Not: leave a step out, move it over something that can fail or that is seen outside, or count a turn that did not begin.

## What would change it

- A processor or a program where the register is missed more than the memory costs. Then `FUEL` stays in memory around that loop only.
- `MARK` is a guess: large enough that looking at the clock costs nothing, small enough that the time limit is kept within milliseconds. Measure when machine code runs.
- Threads for `par_map`: each one gets portions of the rest, and with a limit the items run one after the other, as in the interpreter.
