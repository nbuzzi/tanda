# How Tanda is built

For whoever changes it. [AGENTS.md](../AGENTS.md) has the commands and the steps; this page has the reasons behind the parts. What the language means is in [SPEC.md](../SPEC.md).

## The parts

```mermaid
flowchart TD
  cli["cli<br>options, one run, output, MCP"]
  embed["embed<br>load once, call many times"]
  syntax["syntax<br>text to ast"]
  check["check<br>ast to hir"]
  vm["vm<br>hir to value"]
  std["std<br>builtins without effects"]
  host["host<br>files, programs, HTTP"]
  ffi["ffi<br>functions of libraries"]
  core["core<br>ast, hir, types, values, builtins, codes, trait Host"]

  cli --> syntax & check & vm & std & host
  embed --> syntax & check & vm
  check --> std
  vm --> std
  syntax --> core
  check --> core
  std --> core
  host --> ffi
  ffi --> core
```

An arrow means "uses". `vm` does not know `host`: it gets something that has the trait `Host` of `core`. The tests of the machine give it one in memory, and a program that embeds Tanda can give it its own.
Everything in `crates/` uses `core`; the drawing leaves some of these arrows out.

## From text to output

```mermaid
sequenceDiagram
  participant C as cli (run.rs)
  participant S as syntax
  participant K as check
  participant V as vm
  participant H as host
  C->>S: parse(text)
  S-->>C: ast, or messages P...
  C->>K: check(ast)
  K-->>C: hir, or messages C...
  Note over C,K: Until here nothing has run. Exit code 2
  C->>H: declare(needs)
  C->>V: run(hir, host, limits)
  loop each builtin with an effect
    V->>H: call(name, args)
    H-->>V: value, or an error R...
  end
  V-->>C: value, or an error R... (exit code 1)
  C->>C: make the text of the value
  C->>H: commit()
  H-->>C: the changed files
  C->>C: print value and changes
```

The text of the value is made before `commit`, so that a value that cannot be shown changes no file either.

| Step | In | Out | Why it is a step of its own |
|---|---|---|---|
| `syntax::parse` | text | `core::ast` | Habits such as `println!` and `Vec<T>` become the plain form here, and nothing later knows them |
| `check::check` | `ast` | `core::hir` | Names are numbers of slots, every expression has its type, constants and conversions are in place. The machine does not have to ask any more |
| `vm::run` | `hir` | value | Makes a flat list of instructions with registers, and runs it. Short programs pay for this step each time, so it has one pass |
| `Host::commit` | waiting changes | list of changes | The only moment in which files change, apart from starting a program |

A program with `use "lib/a.tanda"` goes the same way. `syntax::load` asks for each file through the trait `Files` of `core`: `host/src/project.rs` answers for the command, and a program that embeds Tanda answers itself. `Sources` keeps the texts
behind each other, so a `Span` is still two numbers, and the program itself lies at 0 and has the places it always had. Only `Sources` knows where a file begins, and it is asked when a message is made. Below `check` nothing knows that there were several.

`check` and `vm` get a stack of their own, because programs nest deeper than a normal thread allows.

`embed` stops this chain in the middle: `Program::load` goes as far as the instructions, for all functions, and each call begins there with values of the host, on its own thread. [embedding.md](embedding.md) says what that guarantees.
Values that come in are checked against the types of the function, because the machine believes the types of the checker.

## One table for all builtins

`core/src/builtins.rs` has one line for each builtin: name, signature, who runs it, effect, a few words. The checker takes types and effects from it, the machine finds the code by the name, `tanda builtins`, the
description of the MCP tool and the page of the website are made from it. Tests fail when a line has no code or code has no line.

| Runs in | When | Code |
|---|---|---|
| `Pure` | Only its arguments count | `crates/std`, the `TABLE` of each file |
| `Machine` | It calls a function that it was given | Written out as instructions in `vm/src/compile.rs`, so that a `map` does not start a second machine |
| `Host` | It touches something outside | `call` in `host/src/lib.rs` |

## Values

A `Value` is small, and what is large is behind an `Arc`: handing it on copies a pointer. A change copies the contents only when somebody else still has them. So values behave as if they were always copied, and
a loop with `push` stays cheap. `vm/src/info.rs` finds the last use of a variable, where the value can be handed over instead of shared. When a program is slower than it should be, look there first: one owner too many turns a loop over `n` into `n²`.

## Things that stay open

A connection is not a value that can be copied. `Value::Open(kind, number)` only refers to one, and `open::Table` of `core` keeps it in the host: with a limit, closed once, all of them at the end. A number is never used twice in a process,
so a value from another run is a closed one and never somebody else's connection.

A new kind takes this:

1. One line in `KINDS` in `core/src/open.rs`: the name of the type, the word before the dot in its builtins, and a sentence for people. That gives the type, `close()`, `==`, how it is shown, what is refused, and what an
   editor says. No new `Value` or `Type`, and no `match` changes. The name can no longer be that of a struct: a **Breaking** line in `CHANGELOG.md`.
2. Its builtins, as in AGENTS.md: one that makes it, `host("window", "(Str, Int, Int) -> Window", Window, ...)`, and its methods, `host("window.held", "(Window, Str) -> Bool", Read, ...)`. The one that makes it has the effect that the user has to
   allow. The methods have `Read`, which needs no declaration: who has the value was allowed to make it.
3. In the host, a type with the trait `Thing`. `self.keep("Window", thing)` gives the value, `self.open.get::<MyThing>(value)` finds it again, or is R010 when it is closed. `Thing::close` is called once, from any thread, also while another
   one waits for the thing, and has to wake it. So nothing waits with a lock that `close` or another use needs. Whoever waits looks at the time that is left and stops when the thing is closed.
   A window is closed after all others, because a library may draw into it: `LocalHost::windows` is a table of its own for that.
4. The name of the type in `site/grammar/tanda.tmLanguage.json`, `types.mdx` in both languages, and SPEC.md, section 3.

A kind with `data: true` in `KINDS`, such as `Sound`, is not open but data that only the host can look into: `Value::Data(kind, blob)`. It has no `close()`, no `Table` keeps it, and its memory goes with the last copy. What it takes is given back in the `Drop` of what is inside.

What plays is a kind that stays open, but its host keeps no `Table` of it: a sound ends by itself, and then everything with it does nothing instead of being R010. So `host/src/sound.rs` keeps those that play, with numbers from `open::number()`.

A host that a program in Rust gives to `tanda-embed` may have a `Table` of its own, and decides when a run ends. Without one, the builtin that makes the thing is R011.

## Steps

[SPEC.md](../SPEC.md) says in section 7 what a step is, [steps.md](steps.md) says it for each node of the checked tree, and native code will have to count the same. So the count in `vm/src/exec.rs` depends on the program and its data, and on nothing that the machine decides. `pay` counts. `hurry` is for work
that only comes from how the machine does something, such as copying a shared list: it brings the next look at the clock closer. One instruction can take long by itself, such as comparing two lists of lists. So `==`, orders, hashes and
the loops of `std` over nested data say to `core/src/clock.rs` how much they do, and it looks at the clock from inside. An instruction that is a shortcut for several operations has to count what they would have counted, and
`vm/tests/compare.rs` finds out when it does not.

## Files

```mermaid
stateDiagram-v2
  [*] --> Waiting: write, edit, remove ...
  Waiting --> Waiting: the program reads its own changes
  Waiting --> Nothing: error, time over, Ctrl+C
  Waiting --> Journal: end of the program, save, or exec
  Journal --> Changed: each file by a rename
  Journal --> Restored: an error on the way
  Changed --> Restored: the program fails after exec
  Changed --> Kept: the program ended well, or save
  Kept --> Restored: tanda undo
  Nothing --> [*]
  Restored --> [*]
```

- `tree.rs` has the files as the program sees them: the disk, and on top of it what waits. A savepoint for `try` is a place in its history.
- `store.rs` makes the change. First the copies of the old files and the journal go into `.tanda/undo`, then each new file takes the place of the old one with a rename. When a step fails, the journal takes back the steps before.
- `disk.rs` remembers how a file looked when the program read it. When another program changed it since, nothing is written: R010.
- The process killed, or the power gone, in the middle of the changes: nothing repairs it by itself. The journal is there, and `tanda undo` takes back what was done.
- `trouble::step` makes a step fail on purpose in tests. A new step that touches the disk needs one, and a test that lets it fail.

Every access passes two lists in `grants.rs`: what the program declared and what the user allowed. `paths.rs` first turns what the program wrote into one real place, with links followed, and only that place is compared.

## Two checks of everything

The checker and the machine are the parts where a mistake does the most damage and is the hardest to see. Both have a second, slow and simple version in their tests, which shares no code with the first:

- `check/tests/common/mod.rs` goes through a finished `hir` and asks whether each type fits. `check/tests/mixed.rs` gives it whatever the checker accepted out of mixed pieces of programs.
- `vm/tests/compare.rs` makes random programs and compares value, error, place, output and files with an interpreter without any shortcut.

Whoever adds something to the language adds it there as well. That feels like writing it twice, and it is.

## MCP

`mcp.rs` is the protocol, one JSON message per line, and knows nothing about Tanda. `tools.rs` has the two tools. Each call is a run of its own with nothing left from the one before. A cancelled call stops, takes back its files and gets no
answer. The description of the tool is `tool.txt` with the names of all builtins and what the user allowed. It is the only thing that an agent has read when it writes its first program, and it is paid for in every conversation: change it with
care, and measure with `bench/agents`.

## What holds it back

- One value has a hard limit. All memory together (`--memory`) is looked at between two operations, so one operation can pass it.
- The limit of work is in seconds unless `--steps` is given, so the same program can end on one computer and not on another.
- Some operations do not look at the clock before they end. The longest that are known: one regular expression over one text, where a match with groups in 200 MB takes some
  seconds and more with a larger expression; reading JSON or YAML of hundreds of MB; and what frees the memory at the end. In a program built with `panic = "abort"`, comparing and sorting do not look at it either.
- What a host says with `going`, such as that a call of the MCP server was cancelled, is asked between two operations. Inside of a long one only the time is looked at, so with `--seconds 0` it goes on until it is done.
- The checker has no limit of time. Types inside of each other are the slowest that is known: `let a = [1]; let b = [a]; ...` with 1000 levels takes many seconds.
- A file is read whole. A file larger than 100 MB is refused, and no option changes that.
- The machine is an interpreter.
- No crate is published for others to use, and their functions change without notice. `embed` is the one that is made for others.

[ROADMAP.md](../ROADMAP.md) says what comes of that.
