# Roadmap

What comes next, without dates. Reports about damaged files, wrong results and crashes always come first ([docs/feedback.md](docs/feedback.md)). Below, the order inside of a part means little.

A line leaves this page when it is in [CHANGELOG.md](CHANGELOG.md). "Done when" is the test for it.

## Near

- **Know if it is worth it.** The benchmark with agents was never run to its end. Done when `bench/agents` has a result with a verdict, also when it is a no, and the website shows it.
- **Use it from Rust, with a limit on steps.** `parse`, `check` and `run` can be called today, with a host of one's own, but the only limit on work is in seconds: a server that runs programs of others needs the same end on
  every computer. Done when `Limits` counts steps, passing it is R009, and an example embeds the language with a host in memory.
- **WebAssembly, for a playground on the website.** The machine asks for the time and starts threads, and a browser gives neither. It needs a host in memory too, so it comes after the line above. Done when the examples of the website
  run in the page and give the same output.
- **Large files.** A file is read whole, and over 100 MB it is refused, without an option. Measurements and logs are often larger. Done when the limit can be set, and a program can go through the lines of a file that does not fit in memory.
- **Binaries to download.** `release.yml` makes them, and no version was published with it yet.

## Next

- **HTTP that is enough for daily work:** headers for `get`, and `PUT`, `PATCH` and `DELETE`.
- **Values from outside for a program that is kept:** arguments after `--`, and standard input as data. Today they are written into the program.
- **Dates:** reading a date from text. There is only `now` and `date`, from seconds to text.
- **CSV with another separator** than the comma.
- **Bytes:** taking a part, and reading numbers out of them. Today there is only their length, their text, a hash and base64.
- **Trees:** an enum that contains itself.
- **`while let`,** if reports show that agents go on trying it.
- **A limit on all memory** of a run. Today it is for each value.
- **A run that was cut off** is noticed by the next one, which offers to take it back.
- **Colors and messages in editors:** the grammar for colors is in `site/grammar`; a package for editors and a language server are not there.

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
| Modules, imports, packages | A program is one text that is thrown away. What many programs need becomes a builtin |
| Generics, traits and `impl` of your own | More to know, more to write, and short programs do not need them. Functions of the program can be called as methods |
| `null`, and conversions that nobody wrote | The most expensive mistake is the one that nobody sees |
| A shell in `exec` | Quotes inside of quotes, and commands inside of data. Arguments are a list |
| `async`, threads and locks | `par_map` does several at once |
| Proofs | `requires` and `ensures` are checks while it runs |
| Executables, and programs that live for years | Use Rust, or another language with packages |
| More tools in the MCP server | One program does it, and each tool is paid for in every conversation |

A good reason changes this list. Open an issue with a program that you had to write in another language.
