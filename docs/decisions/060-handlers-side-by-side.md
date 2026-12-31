# 060: Several handlers at once, for who asks for it

**Status: the first part is built, behind `--workers`.** Builds on [035](035-the-way-of-a-request.md), [036](036-services-and-state.md) and [055](055-protecting-a-web-app.md).

**Question.** `web_serve` reads and writes many connections at once and runs one handler at a time. A handler that is slow, because it computes or because it waits, keeps all others waiting until it ends or its time is over (30 s, or `@limit("time", ...)`). Can several handlers run at once without changing what a program means?

## Not for every handler

A program that is right today may rely on each of these:

| What holds today | What running at once breaks |
|---|---|
| `s.set(s.get() + 1)` counts each request ([036](036-services-and-state.md), 10) | Two requests read the same number, and one change is lost |
| The same requests in the same order give the same state ([036](036-services-and-state.md), 12) | The order of changes to a `Shared` depends on the system |
| An error takes back the files that its request changed | Changes that are not written yet are one list with marks in it. Taking back the changes since a mark would take back those of another request |
| A handler reads what it wrote | Another request sees half of it, because what is not written yet belongs to the run and not to a request |
| Nobody writes between a `select` and an `update` of one handler, also without a transaction | Somebody can |
| `html_cached` calls `make` once for a key and its time | Two requests make it |

So it cannot be on for all, and it does not help to run others only while a handler waits: between two statements around a `get`, another request would run, and `set(get() + 1)` across it loses a change as well.

## Decided

- **It is off.** `tanda --workers N app.tanda`, N from 1 to 64, is what asks for it. Who runs the server decides, as with `--memory`; the program is not changed.
- **A route runs beside others when nothing that can run for it changes anything:** its handler, what stands around it, its filters, its `@scoped` services, and all that they call. Allowed is what computes, and of the host `read`, `read_bytes`, `exists`, `stat`, `files`, `search`, `http_file`, `get`, `post`, `request`, `session`, `env`, `args`, `stdin`, `clock`, `wait`, `random_token`, `random_bytes`, `password_hash`, `password_check`, `hmac_sha256` and `same_secret`. All else is not, also what is added later until somebody puts it on the list: writing files, `save`, any use of a `Shared`, any database, `session_start` and `session_end`, the refresh tokens, `rate_limit`, `html_cached`, programs, libraries, sockets, windows, sound.
- **Every other request runs alone,** on the thread of the server. It waits until those before it are done, and none begins beside it. Requests begin in the order in which they were read. So each one finds what it would find one at a time, and one that changes something is never held back without end by those that only look.
- **A function that is only known when it runs**, such as `next` of a middleware or a parameter `f: fn() -> Int`, can be any function that the program holds as a value: every `|x| ...` and every name of a function that is used as a value. When one of those changes something, each route that calls a value runs alone. It is coarse, and on the safe side.
- **Each thread has the time of its own request,** also inside of a `par_map`, and a machine of its own. Singletons are made before the server listens, as before, and all threads get the same.
- **The thread that ran a handler writes its answer**, as far as the connection takes it without waiting; the thread of the server sends the rest, and reads all requests. Writing was most of what a small request cost, so with one thread that wrote all answers, more workers added next to nothing. A connection has one request under way at most, and the thread of the server leaves it alone until that one is done, so the answers of a connection keep their order.
- **All one at a time** for a program with `@ws` routes or with parts that come later, with `--steps` and with `--watch` (which the command refuses together). The server says so when it starts, and else how many routes can run beside others.

## What a program can still see

- The lines that it prints and the answers come in another order.
- Other servers that it asks get requests from several handlers at once. A `post` to them is not held back.
- A file that somebody outside changes meanwhile is as before.
- **Memory is one.** `--memory` is for the whole process. Several requests together can pass it where each alone would not, and then more than one of them gets R009. `password_hash` takes some MB for each one that runs.
- A request that runs alone waits for the slowest one that was begun before it, and all behind it wait too. That is what one at a time does anyway, and it is the most that is lost: a program whose busy routes change something gains nothing.

## Left out, and what each would take

- **Databases.** A real server is often slow because of its database, and this does not help it. Running reads beside each other needs to know that a statement only reads, and whether a handler may rely on nobody writing between two of them. Saying it in the program, such as `@parallel` on a route that the checker then accepts for a database, would be the way.
- **WebSockets and later parts** run program code on the thread of the server between two requests. They would need the same line as the requests.
- **A route that reads a `Shared` only** could run beside others that read it. It needs to tell `get` and `find` from the changes, and nothing else.
- **A finer answer for unknown functions:** by the types of the value that is called.

## Tried

`crates/cli/tests/binary/workers.rs` asks a server many things at once: a counter with a wait between `get` and `set`, readers of a file that others write and take back, a database without a transaction and one that fails inside of one, sessions, the time of each request, the limit of memory, the order of one connection, and a request that runs alone among readers that never stop. Each safety measure was taken out once, and a test failed. [bench/serve](../../bench/serve/README.md) has the numbers. It shows the gain for handlers that compute or wait, and also the price: a handler that does nothing goes to another thread and back, and costs more of the processor than it did. A program whose handlers are all that small is better without the option.
