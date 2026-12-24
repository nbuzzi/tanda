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
- `x.y += z` and `m[k] = v` keep to the limits for one text and one list, like `x += z` and `m.insert(k, v)`. Before, `loop { r.a += r.a }` took all memory.
- A constant keeps to limits too: 256 levels, and a million values. Before, a chain of constants could hold Json data that ended the process, or keep the checker busy without end.
- `--seconds` also ends one operation that takes long, such as `==` of large lists inside of lists, a sort of long texts, or work on Json data whose parts are shared, and loops in which everything fails. It holds for writing the value of the program too.
- A host of `tanda-embed` can have libraries: `Host::foreign` gets the calls of `extern` functions, and what it answers is checked. A `Ptr` that a function gave back can go in again.
- `sort`, `min`, `max`, `sort_by`, `min_by` and `max_by` put NaN after every other Float, whatever its sign. Before, `0.0 / 0.0` came first on some processors and last on others, and `max(1.0, 0.0 / 0.0)` was `1.0` or
  NaN. `==`, `<` and `unique` are the same as before.
- `<` and its relatives on tuples and lists in a `const` give what they give in the rest of the program when there is a NaN or -0.0 inside.
- `assert !(x)` checks that `x` is false. Before, it was read as `assert!(x)` and checked the opposite. The same holds for `print !(x)` and all other names: only written together with its `!` a name is a macro.
- Structs and enums have functions of their own: `impl Player { fn new() -> Self { ... } fn alive(self) -> Bool { ... } }`, called as `Player::new()` and `p.alive()`. Two types can each have a `draw`. There are still no traits: `impl Display for Player` says what to write.
- Functions can change a variable, field or item of their caller: `fn hit(&mut self, n: Int) { self.life -= n; }` with `team[0].hit(3)`, and `fn heal(p: &mut Player)` with `heal(&mut p)`. After an error in the function the place has its old value. `mut self` and `mut n: Int`
  are a copy that the function can change. `tanda check --fix` puts the marks in.
- **Breaking:** a parameter with `&mut` needs a place that can change, and `&mut` in the call. Before, the mark meant nothing and the change was refused. Take the `&mut` away from a parameter that is only read. In the type `fn(&mut T)` it is refused: write `fn(T) -> T`.
- **Breaking:** after `let mut e = &mut xs[0];`, changing `e` is C030. It changed a copy, and `xs` stayed as it was. Write `xs[0].life -= 3`, or `let mut e = xs[0]` when you want the copy.
- Loops and patterns can change what they look at: `for e in &mut enemies { e.hit(3); }`, `for (k, v) in &mut m { v += 1; }`, `match self { Thing::Hero(p) => p.hit(n), ... }` in a method with `&mut self`, and `if let Some(t) = &mut target { ... }`. `.iter_mut()`,
  `.iter_mut().enumerate()` and `.values_mut()` in a `for` are the same. After an error that a `try` in the same function catches, the changes stay, as with `enemies[i].life -= 3`. `tanda check --fix` puts the `&mut` in.
- Functions can have type parameters: `fn largest<T>(xs: [T]) -> Option<T> { ... }`. The checker finds out what the body needs of a `T`, such as an order, and says it at a call that does not have it. Bounds such as `T: PartialOrd`, `where` and lifetimes are accepted and do nothing,
  and `F: Fn(T) -> U` is the type of a function. New code C025, for copies without end.
- Structs and enums can have operators: with `fn add(self, o: Vec2) -> Vec2` in its `impl`, `a + b` and `a += b` work, and `sub`, `mul`, `div` and `neg` stand for `-`, `*`, `/` and the minus sign. `impl Add for Vec2 { type Output = Vec2; ... }` is accepted.
- `"a" + { return x; }`, a sum of texts, lists or Bytes with a side that never gives a value, no longer ends `tanda` with a stack overflow.
- `tanda undo` never takes an edit by hand for the work of the run. When somebody changed a file of the run between two programs that it started, or before a `try` that failed, undo overwrote the edit, or removed a new file with it. Now it refuses and names the file. What a program that goes on in the background writes between two others is refused too. When the run changed such a file again, undo says where its copy of the edit is. The journal of a run of an older version does not say it, so there such an edit is still taken for the work of the run.
- TOML keeps to 256 levels, as JSON and YAML do. Before, a short text with long keys inside of tables in one line made thousands of levels, which could end a program that uses `tanda-embed`.
  YAML and TOML that are nested too deep are R009, and no longer R004.
- **Breaking:** a proxy of the environment (`ALL_PROXY`, `HTTPS_PROXY`, `HTTP_PROXY`, and these in small letters) is used only when `--allow-net` allows its host and port too. Otherwise nothing is sent, and R011 names the proxy and the option. Before, it got the names of the hosts, and what was sent over http, without having been allowed. `no_proxy` may have spaces after its commas. A SOCKS proxy or an address that cannot be read, also because of its port, is an error when there is no other proxy. Before, the request went out without a proxy. When a proxy does not answer, the message names it and not the site.
- `for i in [] { match i % 3 { 0 => { }, _ => { } } let v = if true { i } else { 3.5 }; }` is accepted, as with `[1]`: what a pattern or a type says about the result of `+ - * / %` is known for its operands too.
  **Breaking**, in rare programs: where nothing says yet whether a name is an Int or a Float, such a pattern can now make it an Int earlier, and with it what stands beside it in a list, `if` or `match`.
  A value that became a Float by a later `let x: Float = v;` can then stay an Int, whose `/` drops the rest, or the program is refused with C023 or C041. Write the type, as in `|a: Float, b: Float|`.
- `tanda test` runs the tests of a program that declares more than you allowed, such as `needs net("api.x.com")`. A use that is not allowed is still refused, when a test comes to it, and the message names the option. Such a test fails
  also when a `try` catches the error. Running a program, `--plan` and the MCP server refuse it before it begins, as before.
- On Windows, a path such as `//server/share/x` that the user has not allowed is refused before the other computer is asked. Before, the error was the same, but the question had already gone over the network.
- `tanda test` takes several files and folders: `tanda test .` runs the tests of every `.tanda` file of the project.
- `while let Some(x) = xs.pop() { }`, as in Rust.
- Loops can have a label: `'out: for x in xs { }`, with `break 'out` and `continue 'out`. Texts in single quotes stay what they were.
- `loop` has a value: `let port = loop { ... break 8080; };`.
- The last parameters of a function can have a value for calls that leave them out: `fn hi(name: Str, times: Int = 2)`. It is what a `const` may be.
- A message only offers a repair for a wrong name when one name is the closest. With two that are as near, or a name of one letter, `tanda fix` leaves the program as it is.
- `if Some(x) = f() { }` is repaired to `if let`. Before, the repair was `==`, which did not run.
- A change of a list or map stays fast after `continue`, `break`, `?` or an error in a `try` left the arguments of a call. Before, each later change copied the whole list.
