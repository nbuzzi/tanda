# 002. How an error leaves a function

## Question

An error of the program, such as an overflow, ends the program or is caught by `try`. On the way out every function releases what it owns. How does the error get from where it happens to where it ends?

## Options

1. **Tables for unwinding**, as C++ and Rust do. Nothing to do as long as all goes well. The tables have another form on each system, need a reader that walks the stack, and somebody would have to write all of it in Tanda.
2. **One jump** to the last `try`, with the stack cut off (`longjmp`). Everything that the functions in between own is lost, so each run or each `try` needs an arena of its own, and a value that leaves it has to be copied.
3. **A status** that the caller looks at after each call that can fail.

## What was measured

A model in Rust, not Tanda, `fib(32)`, about 7 million calls, on a busy computer (see [001](001-layout.md)), best and median in milliseconds, two runs. "Checked" looks for overflow in both subtractions and the addition, and hands the number over in memory, which native code will not do.

| | First run | Second run |
|---|---|---|
| nothing checked | 7.17 / 8.38 | 5.17 / 6.45 |
| checked, with a status | 16.95 / 22.57 | 15.69 / 22.36 |

This does not show what the status alone costs: the first line also lets the compiler unfold the recursion. Measure again with our own code.

## Choice

Option 3, as the plan recommends.

- A function that can fail says so (`fails`), and a call of it has one more result, a Bool. A function that cannot fail has none, and nobody looks. How the Bool travels between functions of the program is up to the backend: a flag of the processor or a register.
- **The error itself is in the context**, not in the results: code and words in the part of the runtime, the place in the cell `PLACE`.
- **Making an error** is the work of a function of the runtime (`fail_int(op, a, b)` and the like), called in a block marked `cold`. So the good way has one comparison and one jump that is not taken, and no words are made before they are needed. For
  `try` and for the message the words are the same as those of the interpreter, byte for byte.
- **The place** is given by the instruction `place A..B` right after the error was made. The first one stays. So a function of the runtime does not need to know from where it is called, and the lowering writes the same place that `crates/vm` gives to its instruction. A pass
  that joins two tests that can fail has to keep two ways to two places.
- After a call that failed: release what this function owns, `fail`. No place: the error has one.
- **`try`** is not a function of its own. An error inside of it jumps to a block that releases what was made since the beginning of `try`, calls `try_caught` and goes on with `Err(words)`. That function takes back the changes to files, and it fails itself when the error is
  R009, or when the files cannot be taken back. `return` or `break` out of `try` is not an error.
- `enter` and `leave` stay balanced because `leave` stands before the status is looked at. Nothing has to be restored when an error is caught.
- What the runtime does wrong itself is R009 with "a mistake of tanda itself", as in the interpreter. A panic never goes through generated code.

## What would change it

If the test after each call costs more than 5 percent in a program with many small calls after inlining, tables could be made for that system alone. The IR would stay the same.
