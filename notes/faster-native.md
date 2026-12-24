# Closer to Rust: five parts at once (2026-12-24)
Base of all: 8cd14c3 (native-first). Each part has its own worktree ~/tanda-lang/tanda-nf-NAME, branch nf-NAME. nf-join puts them together.
Evidence with instruction counts and exact places: the result of the review of lower and rt (a7d848ab10eded3b4 in the journal of workflow wf_e0f972b4-c17), copied into the prompts.
Rules for all:
- The interpreter defines what is right: same value, output, error, place, steps and files. Where both are wrong, say so, do not change it.
- No new dependency. New unsafe only where rt already works with blocks, with a comment that says why it holds.
- Compile on Windows with: python ~/tanda-lang/win.py tanda-nf-NAME 'cargo ...' (at most two builds of all in a shared queue; turns of 10 minutes; run it in the background and wait). Native code runs on Windows x86-64 and on Linux.
- Linux: bash ~/tanda-lang/lab.sh tanda-nf-NAME 'COMMAND' (exit 75 = no turn, try again every 60 s; one job at a time, 40 minutes at most; often busy for a long time). No Docker on this PC. Anything over 1.5 GB of memory only there.
- Measure by COUNTS, not by the clock: both computers are busy. On Linux valgrind --tool=callgrind (a5 of the review unpacked it there; see tanda-native-review/review-lower-rt). On Windows the cycles of the process (QueryProcessCycleTime), old and new binary in turns, at least 15 runs, the least one; programs of 50 ms or more, at normal size of bench/speed.
- cargo clean of your folder when you are done: the disk has 30 GB left. CARGO_PROFILE_DEV_DEBUG=0 and CARGO_INCREMENTAL=0.
- Commits are local, end with the line Co-Authored-By: Claude Opus 5.6 <noreply@anthropic.com>, and nothing is pushed. No private names, paths, accounts or addresses in any file of the repository.
- lab.sh uploads every new file that git does not ignore. Builds belong into target/ or a folder named target-*: these are ignored. Look at the size before the first job: git ls-files -o --exclude-standard.
