# 050: Tanda on the server as WebAssembly

**Status: measured. Not a supported way, and not the default.**

**Question.** In the browser Tanda runs as WebAssembly (decision 025). On the server the machine is a program for the system. Should it run there as WebAssembly too, with WASI, or even by default because it would be faster?

## What was measured

[bench/wasi](../../bench/wasi) has the machine with the smallest host that can run `web_serve`: sockets and text files from the standard library, and no permissions. The same source is built for the system and for `wasm32-wasip2`, so the
difference between these two lines is the price of WebAssembly. The first line is the real command, for comparison.

| | Prints a line | First answer | Memory at rest | after the load | `/health` | `/rows` | `/work` |
|---|---|---|---|---|---|---|---|
| `tanda`, the command | 3.2 ms | 3.4 ms | 9.2 MB | 9.8 MB | 51,550/s | 16,533/s | 2,079/s |
| The small host, on the system | 2.5 ms | 3.2 ms | 5.8 MB | 6.0 MB | 58,650/s | 17,095/s | 2,126/s |
| The same host as WASI, compiled before | 8.0 ms | 8.0 ms | 25.0 MB | 25.3 MB | 38,274/s | 15,767/s | 1,309/s |
| The same host as WASI, compiled at the start | 1080.3 ms | 1131.4 ms | 141.2 MB | 141.4 MB | 38,547/s | 15,727/s | 1,538/s |

2026-12-28, four virtual processors, Linux x86-64, Wasmtime 52.0.1, Rust 1.100.1. The server and wrk (32 connections, 3 s, the middle of three) shared the computer. `/health` answers a small JSON, `/rows` makes a list of 100 records
and writes it as JSON, `/work` calls `fib(20)`. "Compiled before" is `wasmtime compile`; "at the start" is without the cache that Wasmtime has by default, so it is what a new container pays for once.

## What it says

- **WebAssembly is not what makes Tanda fast.** The same server gives fewer answers with it, in every row, and takes about four times the memory. This is no surprise: the machine is compiled for the processor in both cases, and WebAssembly adds checks of
  memory and a layer for each call to the system.
- It is good enough to work. The difference is small where the work is in making text, and large where a program calculates or answers very small requests.
- The start is quick only when the module was compiled before for this processor, and then the file is as bound to a system as the command is.

## Decided

- On the server the command runs directly on the system. That is what the pages say.
- The message for people is what is true and still rare: **one language and one program text for the server, for one file to give away (`tanda build`), and for the browser (`tanda wasm`).**
- WASI stays an experiment. `bench/wasi` is outside of the workspace, and nothing else depends on it.

## What would change this

- Somebody wants to run Tanda where only WebAssembly runs: at the edge of a CDN, or inside of another program. Then the way is `wasi:http`, with an instance for each request, and not `web_serve`.
- A second wall around programs that nobody trusts. WASI gives a program only the folders and addresses that it was started with, and that code is watched by many. It would have to be compared with a container.

What such a host would still need: the permissions, `undo` and the journal of `crates/host`, HTTPS to others, and `exec`, which WASI does not have. WASI cannot look into a socket without taking what is there (`peek`), so `tcp.wait` has to keep it.
