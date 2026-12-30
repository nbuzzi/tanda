# Roadmap

What comes next, without dates. Reports about damaged files, wrong results and crashes always come first ([docs/feedback.md](docs/feedback.md)). Below, the order inside of a part means little.

A line leaves this page when it is in [CHANGELOG.md](CHANGELOG.md). "Done when" is the test for it.

## Now: a language for whole applications

Decided by the owner on 2026-12-28. Each front has its own decisions and checkpoints, and they go on side by side. A checkpoint goes to `main` when its tests pass, with its pages for the website.

| Front | Checkpoints, in order | Decisions |
|---|---|---|
| **Language** | 1. Generics: `struct`, `enum` and `fn` with types of their own. 2. Methods and interfaces. 3. Classes and inheritance, after the owner has chosen how they look. Smaller things in the syntax on the way | 030 to 034 |
| **Backend** | 1. Middlewares, filters and interceptors. 2. Services, state that lives longer than a request, sessions. 3. Rules for values, a description in OpenAPI, and one whole API as an example | 035 to 039 |
| **Data** | 1. SQLite with rows as models. 2. PostgreSQL and stored procedures. 3. Migrations. All three are in `main`, and [measured beside Dapper](bench/db). Next: MySQL and SQL Server when somebody needs them | 040 to 044 |
| **Templates** | 1. Files with HTML, a model and layouts: in `main`. 2. Components and forms. 3. Pages that are sent while they are made, and a cache | 045 to 049 |
| **Deployment** | Docker, WSL, a small server of your own, and the large clouds, each tried before it is written down | 050 to 054 |
| **Security** | JWT, OAuth and the other standards, and what protects data and sessions without being asked | 055 to 059 |
| **Games** | The order is in [decision 028](docs/decisions/028-games-and-godot.md) | 028 |

How they depend on each other: services and stores become shorter with generics and interfaces, and no front waits for them. Sessions need state. OAuth needs sessions. A form checks its fields with the same rules as an API.

Pages from the server are measured beside React, Vue, Angular and others in [bench/ssr](bench/ssr). A checkpoint that touches them says what it changes there.

## Near

- **Get agents to use it.** The benchmark with agents says no: they rarely use the language when nothing tells them to. Done when `bench/agents` measures whether it saves tokens when it is the only tool, and what makes an agent choose it.
- **Large files.** A file is read whole, and over 100 MB it is refused, without an option. Measurements and logs are often larger. Done when the limit can be set, and a program can go through the lines of a file that does not fit in memory.

## Next

- **Dates:** reading a date from text. There is only `now` and `date`, from seconds to text.
- **CSV with another separator** than the comma.
- **Trees:** an enum or struct that contains itself, also through an interface: a `Group` of `Shape` that is a `Shape`.
- **Classes and inheritance,** planned in [decision 030](docs/decisions/030-generics-interfaces-and-classes.md). Models of a web backend share what they have in common. Done when a program with a list of a class and of those that extend it runs the same in the machine and in native code, and the site explains it.
- **A tighter limit on memory.** `--memory` is looked at between steps, so one operation can pass it: [decision 052](docs/decisions/052-a-limit-on-all-memory.md).
- **A run that was cut off** is noticed by the next one, which offers to take it back.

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
| Packages from the network | A program can use other files of its project. What many programs need becomes a builtin |
| `null`, and conversions that nobody wrote | The most expensive mistake is the one that nobody sees |
| A shell in `exec` | Quotes inside of quotes, and commands inside of data. Arguments are a list |
| `async`, threads and locks | `par_map` does several at once |
| Proofs | `requires` and `ensures` are checks while it runs |
| More tools in the MCP server | One program does it, and each tool is paid for in every conversation |

A good reason changes this list. Open an issue with a program that you had to write in another language.
