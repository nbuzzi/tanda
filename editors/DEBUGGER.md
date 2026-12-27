# Design of a debugger

Nothing of this exists. It says what has to be built so that an editor can stop a Tanda program, over the Debug Adapter Protocol (DAP).

## Parts

`tanda dap FILE` speaks DAP on stdin and stdout and takes the same `--allow-...` options as a run. One thread talks to the editor, and one runs the
machine. The extension only says how to start it.

## What `crates/vm` must offer

1. **Places to stop.** `compile` gets an option `debug`. With it, an instruction `Op::Stop(n)` goes before each statement, before the value of a block
   and at the start of a lambda. A table gives the span and the visible variables of each `n`. `Code::spans` is not enough: it has a place for each
   instruction, not for each statement.
2. **A caller that decides.** `Op::Stop` calls `trait Watch { fn stop(&mut self, at: u32, state: &State) -> Next }`, where `Next` is `Go` or `End`. The
   watcher blocks while the program is stopped. A breakpoint is a set of `n`. Step in, step over and step out compare the depth of the calls.
3. **Variables by name.** `hir` has slots without names today. `tanda-check` has to keep, for each slot, its name, its type and the part of the text
   where it is seen. `State` gives the frames, which now live only in local variables of `Vm::run`, and reads a slot as `&Value`.
4. **Values that are still there.** The compiler empties a register when a value is used for the last time. With `debug` it must copy, or a variable
   disappears before its block ends. A program that changes long lists is then slower.
5. **One thread.** Work that `parallel.rs` would divide runs in order.
6. **A clock that waits.** The time limit does not count while the program is stopped.

The first version has no evaluation of expressions and no changing of variables. Conditions of breakpoints come later: they need the checker to accept
an expression inside of a scope.

## What it costs when it is off

No `Op::Stop` is written, so a normal run executes the same instructions as today. What remains is one more case in the slow part of the machine and
the names of the slots in `hir`. Neither should be measurable. The benchmarks before and after decide that, not this page.

## Changes to files while stopped

A program writes at its end, all at once. While it is stopped nothing is on the disk yet, and the editor would show old files. So the adapter offers
a view of the pending changes, the same diffs as `tanda plan`.

- **Ending the session** while stopped drops the changes, as an error does.
- **Before `exec`** the changes are written, so that the other program sees them. Stopped after that, the files are really changed. The journal takes
  them back when the session ends early. The adapter says so in its console.
- **Somebody edits a file meanwhile.** Stopping can last minutes, so this is likely, and it must not be overwritten in silence. What the host does with
  it today has to be checked first, with a test.
- **The adapter is killed.** The journal is on the disk, and it needs the same care as after a killed `tanda`.

## Order of work

Names of slots in `hir`; `Op::Stop` with a watcher and tests in `crates/vm`; `tanda dap` with breakpoints, steps, stack and variables; then the pending
changes; then the extension.
