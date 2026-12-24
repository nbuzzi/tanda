# How fast is it?

The same 18 programs in Tanda, Python, Node.js, Rust, C, Go, C#, Java, Lua and LuaJIT: how long they take, how much memory they need and how long their
source is. C and Rust are there as the upper bound, to show what the machine can do. They are not rivals: Tanda is an interpreter.

`results.json` has the last measurement, and `report.py` makes tables from it. When it says `"preliminary": true`, it was made with a build from before
the release. When it says `"quiet": false`, other programs were using the machine, and small differences mean nothing.

## Repeat it

64-bit Linux, or Windows 10 or 11 with an x86-64 processor, with Python 3.10 or newer and Cargo. All other languages are measured when they are installed, and
left out with a word about it when they are not. `run.py` installs nothing.

```sh
cargo build --release
python3 bench/speed/run.py target/release/tanda --check              # everything once: are the outputs the same?
python3 bench/speed/run.py target/release/tanda                      # measures, and writes results.json
python3 bench/speed/report.py > table.md
```

In PowerShell on Windows:

```powershell
cargo build --release
python bench/speed/run.py target/release/tanda.exe --check
python bench/speed/run.py target/release/tanda.exe
python bench/speed/report.py > table.md
```

Everything at once on Linux with Docker, without installing a language. The versions are those of one Ubuntu, and `run.py` still sees how busy the whole machine is. Leave out
`--user` when Docker runs without root:

```sh
docker build -t tanda-speed bench/speed
docker run --rm --user "$(id -u):$(id -g)" -e HOME=/tmp/home -v "$PWD:/tanda" tanda-speed bash -c '
  mkdir /tmp/home && cargo build --release && python3 bench/speed/run.py target/release/tanda'
```

| Option | |
| :-- | :-- |
| `--only fib,start`, `--languages tanda,python` | a part of it. The languages are `tanda`, `tanda_native`, `python`, `node`, `rust`, `c`, `go`, `csharp`, `java`, `lua`, `luajit` |
| `--native` | also measures `tanda --native`, which makes machine code, as `tanda_native`. It is experimental, and a binary without it is left out |
| `--runs 10` | counted runs of each program in each language |
| `--minutes 30` | for all counted runs together. When it is not enough, the slowest ones run less often, down to 3 times. Each result says how many runs it had |
| `--allow-busy` | measures on a busy machine too, and marks the results |
| `--preliminary` | marks the results as not those of a release |
| `--work DIR` | where the inputs go. Without it, a temporary folder, which many systems keep in memory; give a folder on a disk to measure the disk too |
| `--out FILE` | instead of `results.json` |

**What was tried so far.** On Windows 11, all 18 programs gave the same output in Python, Tanda, Node.js, Rust, C# (.NET 9) and Java 21.
The programs in C, Go, Lua and LuaJIT, `tanda --native`, the Dockerfile, and this version of `run.py` on Linux have not yet run to the end: start with `--check` there, and correct this
paragraph when it passes.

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
| `fib` | | `fib(30)`: 2.7 million calls |
| `int_loop` | | 5 million steps with whole numbers |
| `mandelbrot` | | 300 x 300 points with floats |
| `nbody` | | 20,000 steps of 5 bodies: fields of records in a list |
| `sort_ints` | | make and sort 1 million whole numbers |
| `map_keys` | | put 1 million text keys in a map and find each one |
| `join_text` | | make 1 million short texts and join them |
| **Core with more work** | | the same programs, long enough that the start of the process does not hide the difference |
| `fib_long` | | `fib(38)`: 126 million calls |
| `int_loop_long` | | 100 million steps |
| `mandelbrot_long` | | 1,500 x 1,500 points |
| `nbody_long` | | 1 million steps |

They are in the folder of each language; `languages.py` knows how each one is found, built and started. The long ones have no source of their own: `fib`, `int_loop`, `mandelbrot` and `nbody` get
their size as an argument, so no compiler can work out the result before.

| | Built and started | Libraries |
| :-- | :-- | :-- |
| Tanda | `tanda FILE`, and with `--native` as an entry of its own | |
| Python, Node.js | `python FILE`, `node FILE` | |
| Rust | `cargo build --release` with `lto = true` and `codegen-units = 1` | `serde`, `serde_json`, `csv` |
| C | GCC or Clang, `-std=c11 -O3 -DNDEBUG`, as a release of CMake. On Windows those of MinGW-w64; `CC` chooses another one | cJSON, found with `pkg-config` |
| Go | `go build` | |
| C# | `dotnet build -c Release`, .NET 8 or newer, started with `dotnet FILE.dll` | CsvHelper, which `dotnet` fetches |
| Java | `javac` and `java` without options, JDK 17 or newer | Jackson for JSON and CSV, which `run.py` fetches from Maven Central and compares with its SHA-256 |
| Lua, LuaJIT | `lua FILE`, 5.3 or newer, and `luajit FILE` with the same files | lua-cjson, LuaFileSystem |

Nothing is tuned for the processor of the machine, no profile is used, and C# is not compiled ahead of time. A program whose library is not there is left out, and the report says which one is missing.

Each one is meant to be what a good programmer of that language writes without tuning it, with the standard library. If one is not, a better one is welcome,
also when it makes Tanda look worse. What is not equal:

- Rust has no JSON and no CSV of its own, so it uses the crates that everybody uses.
- Node.js, C and Lua have no usual CSV reader. Their programs split at the commas, which is less work and only right because these files have no quoted fields.
- C has no map. `c/table.h` is the usual small one, and counts as source of the programs that use it. In the join, C sorts the customers and searches by halves.
- C has one program that knows more than the others: `word_freq` makes only the letters of ASCII small. In `rename_text` it changes the text in its place, because the new name is shorter.
- **`json_rewrite` is left out for Lua.** A table of Lua does not keep the order of its keys, so its file cannot be the same. In Go it uses a type with all
  fields, because a map would sort them.
- LuaJIT has only floats of 64 bits for its numbers. They are exact for every whole number in these programs.
- Tanda, Rust, C# and Java read CSV and, in the join, JSON into typed records, which checks the fields that the type has. Go does it for JSON. The others convert the fields that they use.
- **Tanda does more when it writes files.** It writes all of them or none, looks whether another program changed them meanwhile, counts the changed lines and
  keeps the old contents for `tanda undo`. The others only write. The programs of the others were not made to do the same, because nobody writes that in a
  small script.
- Node.js, Go, C# and Java use more threads than one by themselves, to free memory and to compile. The processor time shows it. No program asks for threads, so `par_map` and `search`, where Tanda uses several,
  are not measured.

## How it is measured

- The inputs come from a fixed seed. `results.json` has their size and SHA-256, so that two measurements can be compared.
- First one run of each that does not count. It fills the cache of the disk, and its output has to be the same as that of Python, and so have the files that it
  leaves. This is looked at after every later run too. A program that fails or gives something else has no time but an `error`, and the report shows it.
  Tanda also lists the files that it changed; these lines are taken off before comparing.
- Then 10 rounds, each in another random order, so that a slow minute of the machine hits all languages.
- One run is a whole process, from its start to its end: the start of the interpreter and the check of the program are part of it. Building is not. `rust/src/bin/measure.rs`
  starts it and reads from the system what it used. On Linux, peak memory below about 2 MB cannot be seen, because that is what `measure` itself needs.
- On Windows the processor time comes from the cycles that Windows counts for the process, because its times grow in steps of 1/64 second. Memory is the peak of the
  working set. A program that starts another process, as some launchers do, is refused and not measured wrong.
- `run.py` looks for 3 seconds how much the other programs use the processors. Above 10% it does not measure, unless `--allow-busy` is given. It looks again
  over the whole measurement, and the results are only `quiet` when both were below 10%.
- The report compares twice: by the time from start to end, which is what one waits, and by processor time, which other programs disturb less and which leaves out
  waiting for files. The two can disagree, above all on a busy machine and where files are written, so it shows both.
- A comparison is *unclear* when the middle halves of the runs overlap. The ratio of the medians is shown all the same.

## `results.json`

`format` is 1, and grows when a field changes its meaning. New fields may come without that.

| Field | |
| :-- | :-- |
| `preliminary`, `quiet`, `date` | see above |
| `system` | processor, cores, memory, system. Never the name of the machine |
| `load` | `others_before`, `others_during`: share of all processors that other programs used, from 0 to 1. `load_average_before`, `load_average_after`, which are `null` on Windows |
| `versions`, `tanda_binary_mb` | of what was measured |
| `settings` | runs asked for, least runs, time, seed |
| `inputs` | `bytes` and `sha256` of each |
| `options` | how each language was built and started, and its libraries |
| `left_out` | languages that were asked for and are not there, each with the reason |
| `programs` | a list, in the order above: `name`, `group` (`work`, `core` or `long`), `about`, `source` and `arguments` of the program that ran, and `languages` with one entry for each language in `versions` |

A language that cannot run a program has only `left_out`, the reason. Each other one has `source_lines` and `source_bytes`, without empty lines and comments, and either `error` or:

| Field | |
| :-- | :-- |
| `runs` | counted runs |
| `wall_ms` | time from start to end: `median`, `min`, `q1`, `q3`, `max` |
| `cpu_ms` | processor time of all threads, with the same five |
| `peak_mb` | median of the most memory in use at one moment, in units of 2^20 bytes |

## What the numbers do not show

- **Programs that stay open.** Everything here ends after seconds. Node.js, C#, Java and LuaJIT compile while they run, so they gain in longer calculations, and their start
  weighs less: compare `fib` with `fib_long`. A server that runs for hours gains more than that. Tanda without `--native` is an interpreter and gains nothing.
- **Large files.** Tanda reads a file as a whole. The others can go through it line by line, and need much less memory: see `csv_group`.
- **What is not measured.** Network, databases, many processes at once, and libraries. Python with NumPy or pandas is another matter: they do `sort_ints` and
  `csv_group` in native code.
- **Tuned programs.** A sort with `Int32Array` in Node.js, a faster hash in Rust or `par_map` in Tanda change some of these results a lot. So do `-march=native` in C, compiling C# ahead of time, and a larger heap in Java.
- **Your machine.** One machine and one system. Other processors and systems give other relations, above all for starting processes and writing files. On Windows the virus scanner
  looks at new programs and at every file that is written, and that time is in the results.
- **The disk.** The inputs are in the cache of the system when the counted runs begin.
- **How good the language is for agents.** How fast a program runs does not say how well agents write it. That is another measurement: [bench/agents](../agents).
