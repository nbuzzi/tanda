# Tanda

A small typed language for programs that an AI agent writes, runs once and throws away.

An agent that searches, reads, edits and tests through tools makes many calls, and reads every answer before the next one. In Tanda it writes one program for all of it.
The program is checked before anything runs, files change all together or not at all, and it touches only what it declares and you allow.

**Status: 0.5, early.** It works on the examples and tests of this repository, and no long use has tested it yet. Syntax, names and output can change until 1.0. Whether
it saves tokens was [measured by a benchmark](bench/agents/README.md), and the answer so far is no: an agent that is not told to use it rarely does.

## A program

```csv title="sales.csv"
country,amount,refund
AR,1200.50,
UY,310,10
AR,99.5,99.5
CL,780,
```

```tanda
needs write("reports")

struct Sale { country: Str, amount: Float, refund: Option<Float> }
struct Total { country: Str, net: Float, sales: Int }

fn by_country(sales: [Sale]) -> [Total]
  ensures result.map(|t| t.sales).sum() == sales.len()
{
  sales.group_by(|s| s.country).pairs()
    .map(|(country, rows)| Total { country, net: rows.map(|s| s.amount - s.refund.or(0.0)).sum(), sales: rows.len() })
    .sort_by(|t| -t.net)
}

let totals = by_country(read("sales.csv").csv());
write("reports/totals.json", totals.to_json_pretty() + "\n");
totals
```

What comes back is the value of the last line, here a table, and the files that changed:

```text output
country	net	sales
AR	1200.5	2
CL	780.0	1
UY	300.0	1
+ reports/totals.json +17
```

A mistake is found before the first line runs, and the message has its repair:

```tanda error=C020
let sales = read("sales.csv").csv::<{country: Str, amount: Float}>();
sales.map(|s| s.amuont).sum()
```

```text output
C020 2:17 {country: Str, amount: Float} has no field "amuont", did you mean "amount"? fix: amount
sales.map(|s| s.amuont).sum()
```

## Install

[Release 0.6.0](https://github.com/nbuzzi/tanda/releases/tag/v0.6.0) has the desktop IDE for Windows x64 (installer and portable ZIP, with the command inside), the command alone for Windows x64 and Linux x64,
the browser runtime, and `SHA256SUMS`. The Windows files are not signed. There is nothing to download for macOS or for ARM. [How to install](https://tandalang.dev/install/).

From the sources, with [Rust](https://rustup.rs) and a C compiler:

```sh
git clone https://github.com/nbuzzi/tanda
cd tanda
cargo install --locked --path crates/cli
tanda -e '(1..=10).sum()'      # 55
```

```sh
tanda plan rename.tanda        # the diffs, and nothing is written
tanda rename.tanda             # run it
tanda undo                     # take back the last run that wrote files
tanda db up --url shop.db      # run the migrations that a database does not have
tanda build rename.tanda       # one file that runs without tanda, for Windows or Linux
```

## Faster code

`tanda --native` turns a program into machine code before it runs. With `clang` installed, `tanda --llvm` optimizes further, on Linux and Windows x86-64, and `tanda build --llvm` puts that code into the program. Both are off unless asked for. The first run has to make the code, and not every program gains: [what it needs and when it helps](https://tandalang.dev/llvm/).

## Web APIs and pages

`@get` and `@post` serve an API, `@page` and `@action` render pages on the server, and `@ws` keeps a WebSocket: [build a web API](https://tandalang.dev/web-api/), [pages from the server](https://tandalang.dev/ssr/)
and [short examples](https://tandalang.dev/web/).

## Give it to an agent

`tanda mcp` is a server for the Model Context Protocol over stdio, with the tools `tanda` and `tanda_undo`. In the folder of your project:

```sh
claude mcp add tanda -- tanda mcp --allow-exec=git      # Claude Code
codex mcp add tanda -- tanda mcp --allow-exec=git       # Codex
```

Any other client: the command is `tanda`, the arguments `mcp --root /path/to/project`. Without options a program reads and writes inside of the project folder and nothing
else. A program that you allow, such as `git` or `python3`, is not limited by Tanda: for code that you do not trust, use a container.

## When not to use it

- For one command or one small edit. The normal tools of the agent are shorter.
- For programs that have to live for years. There is no package registry, and the language still changes.
- For heavy computing, and for files over 100 MB, which it refuses to read. Without `--native` or `--llvm` it is an interpreter, and it keeps a file in memory.

## More

- [tandalang.dev](https://tandalang.dev): [first program](https://tandalang.dev/first-program/), [tour](https://tandalang.dev/tour/),
  [builtins](https://tandalang.dev/builtins/), [error codes](https://tandalang.dev/error-codes/), [why, and when not](https://tandalang.dev/why/)
- [GUIDE.md](GUIDE.md), the language on one page, for agents, and [SPEC.md](SPEC.md), all of its rules
- [Report a problem](docs/feedback.md), [ROADMAP.md](ROADMAP.md), [CHANGELOG.md](CHANGELOG.md), [SECURITY.md](SECURITY.md)
- To work on the language: [AGENTS.md](AGENTS.md) and [docs/architecture.md](docs/architecture.md)

MIT license. An independent project, not related to any company that makes models or agents.
