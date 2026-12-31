# How fast is it?

The same 14 programs in Tanda, Python 3, Node.js, native Rust and native Go: how long they take, how much memory they need and how long their source is.
Rust and Go are there as the upper bound, to show what the machine can do: Rust without a garbage collector, Go with one. They are not rivals: Tanda is
an interpreter.

`results.json` has the last measurement, and `report.py` makes tables from it. When it says `"preliminary": true`, it was made with a build from before
the release. When it says `"quiet": false`, other programs were using the machine, and small differences mean nothing.

## Repeat it

64-bit Linux with Python 3.11 or newer and Cargo. Node.js and Go are measured when they are installed; `go/go.mod` says which Go is the oldest that builds
the programs. Nothing else is needed, and nothing is installed; Cargo downloads the crates `serde`, `serde_json` and `csv`, and Go downloads nothing.

```sh
cargo build --release
python3 bench/speed/run.py target/release/tanda --check              # everything once: are the outputs the same?
python3 bench/speed/run.py target/release/tanda                      # measures, and writes results.json
python3 bench/speed/report.py > table.md
```

| Option | |
| :-- | :-- |
| `--only fib,start`, `--languages tanda,python` | a part of it |
| `--languages python,tanda,tanda-native,tanda-llvm,tanda-llvm-release,node,rust` | also `tanda --native`, `tanda --llvm` and `tanda --llvm --release`. The last two need a `clang` (`TANDA_CLANG` or on `PATH`). Their times are with the code already kept; `first_ms` is a run with none. `compile_ms` is what of `wall_ms` went into getting the code, and `run_ms` the rest |
| `--runs 10` | counted runs of each program in each language |
| `--minutes 8` | for all counted runs together. When it is not enough, the slowest ones run less often, down to 3 times. Each result says how many runs it had |
| `--allow-busy` | measures on a busy machine too, and marks the results |
| `--from-source` | also measures how long each program in Rust and Go takes to build: see [From source to result](#from-source-to-result) |
| `--preliminary` | marks the results as not those of a release |
| `--work DIR` | where the inputs go. Without it, a temporary folder, which many systems keep in memory; give a folder on a disk to measure the disk too |
| `--out FILE` | instead of `results.json` |
| `--ending .tanda` | the ending that the binary wants, for older builds |

## The programs

| | Reads | |
| :-- | :-- | :-- |
| **Work** | | |
| `start` | | start and print one word |
| `log_count` | 3 MB | count the lines with ERROR in a log of 50,000 lines |
| `csv_group` | 5 MB | group a CSV of 200,000 rows by region |
| `json_csv_join` | 3 MB | join 100,000 orders in CSV with 20,000 customers in JSON |
| `rename_text` | 300 files | replace a name in the 200 files that have it |
| `word_freq` | 7 MB | the 20 most frequent of 800,000 words |
| `json_rewrite` | 20 MB | read a JSON file, change every record, write it |
| **Core** | | |
| `fib` | | `fib(30)`: 1.3 million calls |
| `int_loop` | | 5 million steps with whole numbers |
| `mandelbrot` | | 300 x 300 points with floats |
| `nbody` | | 20,000 steps of 5 bodies: fields of records in a list |
| `sort_ints` | | make and sort 1 million whole numbers |
| `map_keys` | | put 1 million text keys in a map and find each one |
| `join_text` | | make 1 million short texts and join them |

They are in `tanda/`, `python/`, `node/`, `rust/src/bin/` and `go/`, where each has a folder. Each one is meant to be what a good programmer of that
language writes without tuning it, with the standard library. If one is not, a better one is welcome, also when it makes Tanda look worse. What is not equal:

- Rust has no JSON and no CSV of its own, so it uses the crates that everybody uses. They make the code for each type when the program is compiled. Go has
  both in its standard library, and its `encoding/json` looks at the type while the program runs, which costs time.
- Node.js has no CSV reader. Its programs split at the commas, which is less work and only right because these files have no quoted fields.
- Tanda and Rust read CSV and, in the join, JSON into typed records, which checks the fields that the type has. Python and Node.js convert the fields that they use.
  Go does the first with JSON and the second with CSV: `encoding/csv` gives each row as texts.
- **Go names the fields in `json_rewrite`.** It has no JSON value that keeps the order of the keys: a map would be written with its keys sorted, and the file
  would be another one. So its program reads into a type that has all the fields, as Go programs do. A field that the type does not name would be lost; the
  others keep whatever a record has.
- Go does not look whether a text that it reads is UTF-8. Python, Rust and Tanda do.
- In `join_text`, Rust writes each text straight into the result. The others, Go too, make the 1 million texts first and join them then.
- **Tanda does more when it writes files.** It writes all of them or none, looks whether another program changed them meanwhile, counts the changed lines and
  keeps the old contents for `tanda undo`. The others only write. The programs of the others were not made to do the same, because nobody writes that in a
  small script.
- Node.js and Go use more threads than one by themselves, for example to free memory, so their processor time can be more than their time from start to
  end. No program asks for threads, so `par_map` and `search`, where Tanda uses several, are not measured.

## How it is measured

- The inputs come from a fixed seed. `results.json` has their size and SHA-256, so that two measurements can be compared.
- First one run of each that does not count. It fills the cache of the disk, and its output has to be the same as that of Python, and so have the files that it
  leaves. This is looked at after every later run too. A program that fails or gives something else has no time but an `error`, and the report shows it.
  Tanda also lists the files that it changed; these lines are taken off before comparing.
- Then 10 rounds, each in another random order, so that a slow minute of the machine hits all languages.
- The programs in Rust are built with `cargo build --release` and the settings in `rust/Cargo.toml`, those in Go with `go build` and no option. Building
  them is not part of any time, except with `--from-source`.
- One run is a whole process, from its start to its end: the start of the interpreter and the check of the program are part of it. `rust/src/bin/measure.rs`
  starts it and reads from the system what it used. Peak memory below about 2 MB cannot be seen, because that is what `measure` itself needs.
- `run.py` looks for 3 seconds how much the other programs use the processors. Above 10% it does not measure, unless `--allow-busy` is given. It looks again
  over the whole measurement, and the results are only `quiet` when both were below 10%.
- The report compares twice: by the time from start to end, which is what one waits, and by processor time, which other programs disturb less and which leaves out
  waiting for files. The two can disagree, above all on a busy machine and where files are written, so it shows both.
- A comparison is *unclear* when the middle halves of the runs overlap. The ratio of the medians is shown all the same.

## From source to result

Tanda is for programs that are written, run once and thrown away. With Rust and Go, one then waits for the compiler too, and the times above leave that
out. `--from-source` measures it, and the report gets one more section: build and run for Rust and Go, next to the run of Tanda, Python and Node.js, which
read and check the source in every run.

- **What is built:** one program, after its source changed. For Rust, `run.py` gives the file a new date and measures
  `cargo build --release --offline --locked --bin NAME`. Go does not go by dates but by contents, so `run.py` copies the program with one new comment at
  its end and measures `go build` there. 3 builds of each, after all the runs and not part of `--minutes`. The median counts.
- **Everything else is built before:** the crates for Rust, the standard library for Go. The first build on a machine builds those too and takes much
  longer. It is not measured.
- **The settings are those of the measured binary,** so that the build and the run belong to the same program. For Rust these are `lto` and one unit, in
  `rust/Cargo.toml`: they are there for the fastest program, and they make the slowest build. Cargo's plain `--release` builds several times faster,
  and so does a debug build, whose program is much slower. So these numbers say what one waits with these settings, and not the least that one can wait
  with Rust.
- **A program that runs many times is built once.** For it, the other tables count.
- **3 builds say little.** Only large differences mean something.

## `results.json`

`format` is 1, and grows when a field changes its meaning. New fields may come without that.

| Field | |
| :-- | :-- |
| `preliminary`, `quiet`, `date` | see above |
| `system` | processor, cores, memory, system. Never the name of the machine |
| `load` | `others_before`, `others_during`: share of all processors that other programs used, from 0 to 1. `load_average_before`, `load_average_after` |
| `versions`, `tanda_binary_mb` | of what was measured |
| `settings` | runs asked for, least runs, time, seed. With `--from-source` also `build_runs` and `build_settings` |
| `inputs` | `bytes` and `sha256` of each |
| `programs` | a list, in the order above: `name`, `group` (`work` or `core`), `about`, and `languages` with `tanda`, `python`, `node`, `rust`, `go` |

Each language has `source_lines` and `source_bytes`, without empty lines and comments, and either `error` or:

| Field | |
| :-- | :-- |
| `runs` | counted runs |
| `wall_ms` | time from start to end: `median`, `min`, `q1`, `q3`, `max` |
| `cpu_ms` | processor time of all threads, with the same five |
| `peak_mb` | median of the most memory in use at one moment, in units of 2^20 bytes |
| `first_ms` | only with `--llvm`: time of a run that had no kept code, so that `clang` made it, with the same five. 3 runs each. Or `first_error` |
| `build_ms` | only with `--from-source`, for Rust and Go: time to build this one program again, with the same five. Or `build_error` |

## What the numbers do not show

- **Long programs.** Everything here takes a few seconds at most. Node.js compiles while it runs, so it gains in longer calculations, and its start weighs less.
  Tanda is an interpreter and gains nothing.
- **Large files.** Tanda reads a file as a whole. Python, Rust and Go can go through it line by line, and need much less memory: see `csv_group`.
- **What is not measured.** Network, databases, many processes at once, and libraries. Python with NumPy or pandas is another matter: they do `sort_ints` and
  `csv_group` in native code.
- **Tuned programs.** A sort with `Int32Array` in Node.js, a faster hash in Rust or `par_map` in Tanda change some of these results a lot.
- **Your machine.** One machine and one system. Other processors, Windows and macOS give other relations, above all for starting processes and writing files.
- **The disk.** The inputs are in the cache of the system when the counted runs begin.
- **How good the language is for agents.** How fast a program runs does not say how well agents write it. That is another measurement: [bench/agents](../agents).
