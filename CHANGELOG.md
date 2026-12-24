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
- `request(method, url, body, headers)` sends GET, HEAD, POST, PUT, PATCH, DELETE and OPTIONS, and any status is an answer, so a program can check that something is a 404. With `--plan` only GET, HEAD and OPTIONS are sent.
- **Breaking:** an address without two slashes and a host, such as `http:///healthz` or `http:/api.x.com`, is error R013 and says so. Before, `healthz` was taken as the host. Write `http://api.x.com`.
- When the user has not allowed a program, a host or a variable, the message names the option that does: `--allow-net=api.github.com`.
- `x.y += z` and `m[k] = v` keep to the limits for one text and one list, like `x += z` and `m.insert(k, v)`. Before, `loop { r.a += r.a }` took all memory.
- A constant keeps to limits too: 256 levels, and a million values. Before, a chain of constants could hold Json data that ended the process, or keep the checker busy without end.
- `--seconds` also ends one operation that takes long, such as `==` of large lists inside of lists, a sort of long texts, or work on Json data whose parts are shared, and loops in which everything fails.
