# Roadmap

What comes next, without dates. Reports about damaged files, wrong results and crashes always come first ([docs/feedback.md](docs/feedback.md)). Below, the order inside of a part means little.

A line leaves this page when it is in [CHANGELOG.md](CHANGELOG.md). "Done when" is the test for it.

## Near

- **Know if it is worth it.** The benchmark with agents was never run to its end. Done when `bench/agents` has a result with a verdict, also when it is a no, and the website shows it.
- **WebAssembly, for a playground on the website.** The machine asks for the time and starts threads, and a browser gives neither. It needs a host in memory too. Done when the examples of the website
  run in the page and give the same output.
- **Large files.** A file is read whole, and over 100 MB it is refused, without an option. Measurements and logs are often larger. Done when the limit can be set, and a program can go through the lines of a file that does not fit in memory.
- **Binaries to download.** `release.yml` makes them, and no version was published with it yet.

## Next

- **HTTP that is enough for daily work:** headers for `get`, and `PUT`, `PATCH` and `DELETE`.
- **Dates:** reading a date from text. There is only `now` and `date`, from seconds to text.
- **CSV with another separator** than the comma.
- **Bytes:** taking a part, and reading numbers out of them. Today there is only their length, their text, a hash and base64.
- **Trees:** an enum that contains itself.
- **`while let`,** if reports show that agents go on trying it.
- **A limit on all memory** of a run. Today it is for each value.
- **A run that was cut off** is noticed by the next one, which offers to take it back.
- **Colors and messages in editors:** the grammar for colors is in `site/grammar`; a package for editors and a language server are not there.

## Libraries and the system

Decided by the owner: games, web APIs, services and programs for Windows and Linux are goals, without another language underneath. The rules and the order are in [decision 010](docs/decisions/010-libraries-and-the-system.md).

## Later

- **1.0:** the syntax and the builtins stay as they are for years. Not before other projects have used it for real work, for a long time.
- **A review of the limits** on files, programs and network by somebody from outside.
- **Standing on its own.** The plan is [docs/native.md](docs/native.md). Today Tanda is a program written in Rust that interprets. The goal is a Tanda that needs no other language. Each step is useful by itself, and none begins before the one above it holds:
  1. Compile to code for the processor, checked against the interpreter: every test gives the same result in both.
  2. Grow what a compiler needs to be written in Tanda, such as modules and compact data, without making small programs harder to write.
  3. Write the compiler in Tanda. The Rust one compiles it once, then it compiles itself, and the result of doing it twice is the same file.
  4. Drop the Rust one. Encryption for the network keeps coming from a library that experts maintain.
- **A faster machine,** where `bench/speed` and reports show that it matters.
- **Signed packages,** and the usual places to install from.

## Not planned

| What | Why, and what to do instead |
|---|---|
| Packages from the network | Other files of the project are planned, see [decision 010](docs/decisions/010-libraries-and-the-system.md). What many programs need becomes a builtin |
| Traits, and classes that inherit | An `enum` holds the types that have something in common, and its `impl` the methods. Functions and types with type parameters are planned, see [decision 014](docs/decisions/014-types-of-ones-own.md) |
| `null`, and conversions that nobody wrote | The most expensive mistake is the one that nobody sees |
| A shell in `exec` | Quotes inside of quotes, and commands inside of data. Arguments are a list |
| `async`, threads and locks | `par_map` does several at once |
| Proofs | `requires` and `ensures` are checks while it runs |
| More tools in the MCP server | One program does it, and each tool is paid for in every conversation |

A good reason changes this list. Open an issue with a program that you had to write in another language.
