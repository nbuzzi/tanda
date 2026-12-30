# Native Tanda: where it stands

For whoever goes on with [the plan](native.md). Only what was tried is called done. Times are UTC.

## Phases

| Phase | Stands | What proves it |
|---|---|---|
| 0. Ground | Done on Linux. Windows was run for the language as it came to `main` in pull request 1, not for all that followed | `tools/check.sh` three times in a row on a busy machine; `bench/speed/before-native.json` from a quiet one; decisions [001](decisions/001-layout.md), [002](decisions/002-errors.md), [003](decisions/003-steps.md) |
| 1. First native programs | `tanda --native FILE` runs on Linux x86-64 and answers every case of the command like the interpreter. Missing for the gate: one million random programs three ways, 24 hours of fuzzing, Windows, and a review by somebody who did not write it | `tools/check.sh`, `crates/native/tests/same.rs`, `crates/lower/tests`. All 14 programs of `bench/speed` give the right output. On a quiet machine fib, int_loop, mandelbrot and nbody are over 4 times faster than the interpreter, starting included |
| 2 to 6 | Not begun | |

## Who has what

Before you take a part: `git fetch`, look at the branches and `gh pr list`, write your line here in a pull request of its own or say it in the draft of your part. One part, one branch, one worktree.

| Part | State | Branch |
|---|---|---|
| IR: data, text form, verifier, interpreter of the IR | done, to be reviewed | in `native-first` |
| `lower`: hir to IR | done, to be reviewed. What the checker accepts of the cases, the documentation and the solutions of the benchmark gives the value, error, output and steps of the interpreter, through `ir::interp` and the real runtime, also when a limit ends it early. `par_map` runs on one thread | in `native-first` |
| `x64`: selection, registers, encoder | written, and run on Linux only. Waits for somebody else to review it, and for `cargo test -p tanda-x64` on Windows | in `native-first` |
| Runtime `rt`, memory, start of a program on Linux and Windows (`native`) | done, to be reviewed. `tanda --native FILE` answers every case of the command like the interpreter on Linux x86-64; on Windows it was only compiled and never run | in `native-first` |
| Comparing: random programs, making them smaller, all cases three ways, long runs | taken | `native-compare` |
| Repairs of what the review of steps and embedding found | done, pull request open | `steps-review` |
| Publication: release, website, editor, making the repository public | taken by the agent of the publication | `editor` and others |
| Files, libraries of the system, programs that go on running ([decision 010](decisions/010-libraries-and-the-system.md)) | taken by its author | `libraries-plan` |
| `llvm`: the IR as LLVM IR for `clang`, `tanda --llvm` ([decision 061](decisions/061-llvm.md)) | done, to be reviewed. Linux and Windows x86-64, also `tanda build --llvm` and `--release`. Compared with the interpreter like `x64` | `r2/llvm` |
| `object`: writers for ELF and PE with everything a loader needs, tested with `readelf` and `llvm-readobj` | **free**. Needs only `ir.md` | |
| `a64`: encoder for arm64, tested against a known assembler for every form and register | **free** | |
| Replacement for `regex` without backtracking, as plain functions over bytes, with a list of the syntax | **free** | |
| Shortest text of a Float and exact reading, as plain functions, compared with the ones of Rust | **free** | |
| SHA-256, Base64, JSON, CSV as plain functions that are easy to write in Tanda, with random tests against what `crates/std` does | **free** | |
| A run of `tools/check.ps1` on a real Windows for each open pull request | **free**, always | |

## Rules that are easy to miss

- Whoever writes a part does not review it.
- `crates/ir/src/abi.rs`, `crates/layout`, `crates/core` and `SPEC.md` belong to everybody: a small pull request of its own, merged first.
- Where native code and the interpreter differ, the interpreter is right, or it gets a repair of its own first.
- Numbers of speed only from the tools, on a machine that they accept as quiet.
