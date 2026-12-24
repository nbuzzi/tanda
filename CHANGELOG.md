# Changelog

What somebody who uses Tanda notices. The newest version is on top, and its text becomes the text of the release. **Breaking** marks what makes a program that worked stop working, with what to write now.
Until 1.0, a new middle number (0.3) may break programs, and a new last number (0.2.1) does not.

## Unreleased

- The language, the command `tanda`, the MCP server with the tools `tanda` and `tanda_undo`, the website, and a benchmark with 20 tasks. It comes from an experiment with the name AI Lang, and version 0.1 of that had
  another syntax: its programs do not run here.
- Reports with a fixed form, and `tools/feedback.py`, which runs the program of a report.
- `sin`, `cos` and `atan2` of Float, in radians. They give the same bits on every system: they do not use its C library.
- `pow` of Float has the same bits on every system too. The last digit of some results may change.
- `--steps N` limits the steps of a program: calls, turns of loops, and work on big data. Unlike `--seconds`, it ends a program at the same place on every computer. `Limits::steps` and `run_counted` are the same for programs that
  use the crates. Section 7 of `SPEC.md` says exactly what a step is.
- Json data nested more than 256 levels is always refused, at the place where it would be made. Before, a program could hide deeper data behind other parts, and it was found only at the end, or the program crashed. In YAML, anchors inside of anchors count too.
- The crate `tanda-embed`, for programs in Rust that load a Tanda program once and call its functions many times, with values, limits for each call, and no access to anything that they do not give. [docs/embedding.md](docs/embedding.md)
- `Bytes` can be looked into: `b.get(i)`, `b.list()`, `b.hex()`, and `b.int_be(at, size)` and `b.int_le(at, size)` for numbers of 1 to 8 bytes without a sign.
- Programs take arguments: `tanda FILE -- a b`, and `args()` is `["a", "b"]`. `stdin()` is the text that was piped in. Neither needs a `needs`.
- A program can have several files: `use "lib/vec.tanda";` brings the `fn`, `struct`, `enum`, `const` and `extern` of another file of the project. Messages about it begin with its name, and in `--json` such an error has the field `file`. The program declares
  the `needs` of all its files. New code P010. `use std::fs;` without quotes is still ignored. For programs in Rust: `Program::load_with`.
- Bits of Int, as methods: `bit_and`, `bit_or`, `bit_xor`, `bit_not`, `shl` and `shr`. A shift that does not fit is an error. `wrapping_add` and `wrapping_mul` are for hashes and checksums. The messages for `&`, `|`, `^`, `~`, `<<` and `>>` name the method.
- Bytes can be made: `n.bytes_be(size)` and `n.bytes_le(size)` of Int (1 to 8 bytes) and Float (4 or 8), `[1, 2].bytes()`, `"ff00".unhex()`, and `+` joins them. `b.float_be(at, size)` and `b.float_le(at, size)` read a Float.
- `tan`, `ln`, `log2`, `log10` and `exp` of Float, with the same bits on every system.
- `clock()` gives seconds on a clock that never goes back, to measure how long something takes. A host may give a time of its own.
- A text or list inside of a record, list or map cannot grow beyond the limits any more. Before, `r.a += r.a` was not looked at.
- `request(method, url, body, headers)` sends GET, HEAD, POST, PUT, PATCH, DELETE and OPTIONS, and any status is an answer, so a program can check that something is a 404. With `--plan` only GET, HEAD and OPTIONS are sent.
- **Breaking:** an address without two slashes and a host, such as `http:///healthz` or `http:/api.x.com`, is error R013 and says so. Before, `healthz` was taken as the host. Write `http://api.x.com`.
- When the user has not allowed a program, a host or a variable, the message names the option that does: `--allow-net=api.github.com`.
- Programs call functions of the libraries of the system: `extern "user32" { fn GetSystemMetrics(index: i32) -> i32; }` with `needs lib("user32")` and the option `--allow-lib=user32`, on Windows and Linux with x86-64. An
  allowed library can do everything that you can, and a wrong declaration can crash the program. Section 5 of `SPEC.md` has the types. **Breaking:** `Ptr` is a type now, so a `struct` or `enum` needs another name.
- `exec` always gives all that a program wrote before it ended. On a busy computer the output could be empty or cut, without an error. Of very long output the middle is still left out, and a line says so. A program that stays in the background still holds a run up for a second at most.
- `save()` writes all changes so far, together, for a program that goes on. A later error takes back only what came after it, and the output says what stays. `tanda undo` takes back one `save()` at a time.
- `--seconds 0` is no limit of time. Lines of `print` then come out at once. A program that is started still ends after 600 s, with R012, and a request after 30 s.
- `wait(seconds)` does nothing for so long, also under the name `sleep`.
- Ctrl+C and the other ways to stop a run also stop the programs that it started, and say what stays. A second Ctrl+C ends at once. On Windows this holds for closing the console too. A call of the MCP server that is cancelled ends, also when it is in a loop.
- For programs in Rust: `Limits::seconds` is an `Option`, where `None` is no limit, and `Host` has `going`, which a host can use to end a program. **Breaking:** write `seconds: Some(5)`.
- Of several runs in one project folder, only one writes at a time. Before, two that changed the same file at once could overwrite each other, and both said that it worked.
- `tanda undo` takes back the right run also after the clock was set back.
- `tanda undo` works when two runs overlapped: it goes by the last change of each, and says when it passed over a run. A file that someone else changed is still a reason to take nothing back.
- A program that has called `save()` is not stuck either when `exec` finds a file changed by another program: the changes since the last `save()` are dropped, and the error says so.
- A `save()` that finds a file changed by another program drops all changes since the last one, and says so. Before, every later `save()` could fail too.
- A file that was moved could be lost when the run was killed in that moment and others followed. Now it has its new name before the old one goes, and a run that was cut in the middle stays in `.tanda/undo` until `tanda undo` takes it back.
- Two files with the same length and the same time, as after unpacking an archive, are never taken for each other. After a killed run or an undo that was cut, one of them could be lost.
- `tanda undo` also takes back runs that moved or copied a file larger than 1 MB, and, after a crash, what a started program did to files of the run. A folder comes back with its rights.
- Programs that were started also end when `tanda` is stopped twice or killed, as far as the system can do it. SPEC section 6 says how far.
- After many `save()`, the output has one line for a file that was moved and changed in between.
- `x.y += z` and `m[k] = v` keep to the limits for one text and one list, like `x += z` and `m.insert(k, v)`. Before, `loop { r.a += r.a }` took all memory.
- A constant keeps to limits too: 256 levels, and a million values. Before, a chain of constants could hold Json data that ended the process, or keep the checker busy without end.
- `--seconds` also ends one operation that takes long, such as `==` of large lists inside of lists, a sort of long texts, or work on Json data whose parts are shared, and loops in which everything fails. It holds for writing the value of the program too.
- A host of `tanda-embed` can have libraries: `Host::foreign` gets the calls of `extern` functions, and what it answers is checked. A `Ptr` that a function gave back can go in again.
- `sort`, `min`, `max`, `sort_by`, `min_by` and `max_by` put NaN after every other Float, whatever its sign. Before, `0.0 / 0.0` came first on some processors and last on others, and `max(1.0, 0.0 / 0.0)` was `1.0` or
  NaN. `==`, `<` and `unique` are the same as before.
- `<` and its relatives on tuples and lists in a `const` give what they give in the rest of the program when there is a NaN or -0.0 inside.
- `assert !(x)` checks that `x` is false. Before, it was read as `assert!(x)` and checked the opposite. The same holds for `print !(x)` and all other names: only written together with its `!` a name is a macro.
- A library of the project has one name on every system: `extern "./engine"` is `engine.dll` on Windows and `engine.so` on Linux, also in `--allow-lib=./engine`. **Breaking:** a library whose file has no ending cannot be called any more. Rename it.
- `needs lib(...)` is not needed for an `extern` of the program itself. For one of a file that comes with `use` it still is.
- **Breaking:** a library that the same run has written, copied or moved to its place is R011, and so is one beside which the run has put another library. Put it there in a run of its own. Other runs of the MCP server
  cannot call it either until that run has ended, and no other name of the file helps.
- When the file of a library is gone or has other contents than when it was loaded, a call of a later run is R012 and says to start the server again. Before, the server went on with the old one.
- On Linux, Ctrl+C also ends `tanda` while a library is being loaded. On Windows, the message about a library that is loaded and cannot be changed says so.
- A program can remove a link to a folder and make a folder in its place, also when a link or a file with the same name is where the old one led. Before, that could be R011.
- **Breaking:** the path of a library has `..` only at its beginning. `a/../engine` is P001, and the message has the short name.
- A program can have an `extern` for `./engine.dll` and one for `./engine.so`, and each one that is called has to be allowed. A `needs lib` in a program with `use` has to name the file that the host loads, with the same upper and lower case: C060 says it
  before anything runs.
- `closing fn engine_close();` in an `extern` names the function that closes the library. `closing` is a word only there. `tanda-embed` refuses such a program with R011, because its callers share the library.
- For programs in Rust: `Host` has `end`, which `run` and `run_test` call on the thread of the program when it is over, with an `End` that says how it ended. A host that calls functions of libraries itself tells `Extern::enter` before each one. **Breaking:** each `Host` needs `end`, and `Extern` has the field `closing`.
- A library that takes long to load only holds up runs that write in its folder or load another library. Their limit of time counts while they wait, and they can be stopped. A limit that is over when the library is loaded is R009 before the first call.
- `already ran:` also names a library that was being loaded when the run was stopped, and one that an earlier run of the MCP server had loaded.
- A library with a `closing fn` is closed at every end of a run: a good one, an error, a limit, a stop, and after each test. After a stop it has 3 s to come back, and otherwise the output says `not closed: ./engine`. Until it is closed, a call of another run of the MCP server is R012.
