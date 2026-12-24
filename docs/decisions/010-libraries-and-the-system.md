# 010: Libraries, the system, and programs that go on running

**Question.** The owner decided on 2026-12-23 that Tanda is not only for short programs. It has to be able to make games, web pages and web APIs, services, and programs for Windows and Linux, and use the libraries of the
system, without PowerShell or any other language underneath. What is the smallest base that all of it can stand on?

Numbers 001 to 009 are for the compiler to native code.

## What does not change

- A short program stays as short as it is, and pays nothing for what it does not use.
- What a program touches is seen before it runs, and the user allows it. Everything new has its word in `needs` and its option.
- Meaning comes from `SPEC.md`, and is the same in the interpreter and in native code.
- Still not planned: classes, traits, generics of one's own, macros, `async`, code from the network while a program runs.
- **Encryption is not written here.** TLS and ciphers come from the system or from a library that experts maintain.

## 1. Files that belong together

```rust
use "lib/vec.tanda";
```

- The path is relative to the file that has the `use`, with `/`, and stays inside of the project. It is a literal. `use std::fs;` without quotes goes on being ignored.
- It brings the `fn`, `struct`, `enum` and `const` of that file, under their names. The same name from two files is C011, and says both places. The same file twice is there once. A circle is an error.
- A file that is used has declarations only. Its tests run with `tanda test` of that file, and not of the ones that use it.
- Its `needs` does not count by itself: the program that is run has to declare the same or more, and C060 brings the line. So the first file shows everything that can happen.
- A message about another file begins with its name.
- **Places.** `Span` stays as it is. The files lie behind each other in one space of offsets, each with its base, and the sum stays under 2^31. Which file an offset belongs to is looked up only when a message is made.
- **Loading.** `syntax` and `check` never open a file. Whoever calls them gives a function that finds the text for a path: the command reads the disk, an editor has unsaved text, a page has files in memory.

## 2. Libraries of the system

```rust
needs lib("user32")

extern "user32" {
  fn GetSystemMetrics(index: i32) -> i32;
}
GetSystemMetrics(0)
```

- `extern` is a declaration. The types inside are those of C and only stand there: `i8 i16 i32 i64 u8 u16 u32 u64 f32 f64 bool ptr cstr wstr`. Outside they are Int, Float, Bool, Str. A number that does not fit is R001, never cut.
- `ptr` is `Ptr`, a new type of one word without arithmetic, which cannot be read, compared by order, or become JSON. Null is a value of it.
- Memory of the program is lent for the time of the call, and the declaration says for what: `in bytes` is only read. `out bytes` is written, so the argument is a variable declared with `let mut`, and the host makes its bytes the only copy before the call. No other variable ever changes.
- Results are extended by the declared type, because C leaves the upper bits of small ones undefined. A `u64` above 2^63 - 1 is R001.
- A call costs one step, as any call, and the weight of what it lends. The clock cannot stop it while it runs, and the documentation says so.
- No function of the program can be given to C, for now. So windows, input and sound, which call back, are builtins of the host and not `extern`.
- `extern` functions may not be called inside of `par_map`: the checker refuses it, because many libraries belong to one thread.
- **Allowing a library is allowing everything**, because its code can do anything the user can. `--allow-lib=user32` and the documentation say so in these words. There is no library without the option, also not in the MCP server.
- A name is looked for only in the folders of the system. A path has to be allowed as it is written, and is never searched for. It goes back with `..` only at its beginning.
- The call is our own code for x86-64, Windows and Linux. No libffi. On another processor, and on WebAssembly, everything builds and the call is a clear error.
- What a library did stays done after an error, as with `exec`, and pending files are written before the first call for the same reason.

## 3. Things that stay open

Sockets, windows, sounds and started programs are not values that can be copied. There is one type for each kind, made only by builtins, that refers to something the host keeps.

- A copy refers to the same thing. It is closed by `close()`, and by the host at the end of the run, also after an error. Using a closed one is R010.
- They cannot be JSON, keys of a map, or compared by order.

## 4. Programs that go on running

- Time comes from the host, never from the clock of the machine directly, so that a page or a test can give its own.
- Without a word, a run ends after 60 s, and files change together at its end. A service needs both to be different, and says it: `save()` writes the changes so far, together, and `--seconds 0` is no limit of time.
- An error after `save()` takes back only what came after it, and the output says so.
- A server handles each request with a function of the program. An error in one request is an answer 500 and a line in the output, takes back the files of that request, and the server goes on.

## Order

| Wave | Part | Needs |
|---|---|---|
| 1 | HTTP client: status, headers, PUT, PATCH, DELETE | nothing |
| 1 | Bits, logarithms, exponential, a clock for measuring | nothing |
| 1 | `use "file.tanda"` | nothing |
| 1 | `extern` and `Ptr` | nothing |
| 2 | TCP and UDP, HTTP server, WebSocket, `save()` | section 3, as `Ptr` makes it |
| 2 | Windows, input and sound, drawing in 2D, as builtins of the host | section 3 |
| 3 | 3D, services of the system, SSH | wave 2, and native code for speed |

## What would change this

A program of the first real users that cannot be written with it, or a measurement that shows that a service or a game spends its time in this base and not in its own work.
