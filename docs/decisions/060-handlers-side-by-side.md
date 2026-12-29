# 060: One handler at a time, and what running several would take

**Status: proposed. Nothing of it is built.** Builds on [035](035-the-way-of-a-request.md), [036](036-services-and-state.md) and [055](055-protecting-a-web-app.md).

**Question.** `web_serve` reads and writes many connections at once and runs one handler at a time. A handler that is slow, because it computes or because it waits, keeps all others waiting until it ends or its time is over (30 s, or `@limit("time", ...)`). Can several handlers run at once without changing what a program means?

## Not for every handler as it is

A program that is right today may rely on each of these:

| What holds today | What running at once breaks |
|---|---|
| `s.set(s.get() + 1)` counts each request ([036](036-services-and-state.md), 10) | Two requests read the same number, and one change is lost |
| The same requests in the same order give the same state ([036](036-services-and-state.md), 12) | The order of changes to a `Shared` depends on the system |
| An error takes back the files that its request changed | Changes that are not written yet are one list with marks in it. Taking back the changes since a mark would take back those of another request |
| A handler reads what it wrote | Another request sees half of it, because what is not written yet belongs to the run and not to a request |
| `html_cached` calls `make` once for a key and its time | Two requests make it |

So it cannot be switched on for all, and it does not help to do it only while a handler waits: between two statements around a `get`, another request would run, and `set(get() + 1)` across it loses a change as well.

## What could be safe

The checker knows what each function touches. A handler could run beside others when it, and all that stands around it, does none of the following: write, remove or rename a file, `save`, change a `Shared` or read one, use `html_cached` or `later`, start a program, call a library, open a window or a sound. What is left computes, reads files, asks other servers and reads a database. Its answer depends on its request and on what is outside, as it does today.

- The thread of the server hands such a request to another thread with a machine of its own, as `par_map` does, and goes on. The answer comes back to it, and it alone writes to the connection.
- A handler that does one of the things in the list waits until the others are done, and nothing begins beside it. So it sees what it sees today.
- Each request has its own time, which the host has to know for each thread and not once as now.
- There is a most of threads. Beyond it requests wait as they do today.

What a program could still see: the order of the lines that it prints, the order of the answers, and that two statements of a database from two requests can now meet. Who counts on "nobody else writes between my `select` and my `update`" without a transaction was right until now.

## To decide

1. Is that last point acceptable, or does a handler that uses a database run alone too? Then less is gained: the slow handler of a real server is often slow because of its database.
2. Is it on without asking, or does a program say it, as with `@parallel` on a route or a place, and the checker refuses it where the list above is not met? Saying it is the careful start.
3. Is a database that is read by two threads enough of a use to carry the cost in the server loop? A measurement with a real program should come first.

## Until then

The time of a request is what protects the others, and it now also ends what waits. For work that takes long, a program can answer at once and leave the work to another program that reads it from a database.
