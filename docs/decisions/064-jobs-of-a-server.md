# 064: Jobs of a server

**Status: accepted.** Builds on [036](036-services-and-state.md), [037](037-rules-openapi-and-tests.md) and [060](060-handlers-side-by-side.md).

**Question.** A server has work that no request asks for: forget old rows, send what is waiting. NestJS has `@nestjs/schedule` with `@Interval` and `@Cron`. What does Tanda need, when a handler cannot see the variables of the program and a test should not wait?

## Decisions

1. **An annotation,** `@every("30 s")`, with the units of `@limit("time", ...)` and also `h` and `d`. A job takes services, so it has the database that the handlers have, and a test can put another one there with `web_use`. A call such as `every(30, f)` would need a function that captures them, which cannot reach a service.
2. **On the thread of the server, one at a time and alone.** So it never overlaps itself, nothing about `Shared`, databases or files is new, and the rules of [060](060-handlers-side-by-side.md) hold. With workers, what runs beside finishes, and nothing new begins while a job is due: a job cannot starve.
3. **One beat, and no catching up.** Runs are at whole multiples of the interval after the start. Those that passed while a job ran or the server was busy are dropped, so a slow job does not run back to back and requests get their turn.
4. **A failure is one line and nothing more.** The code, the name of the job and the message, with line ends escaped, as for a request that fails. Pending files are taken back; what a database has written stays, as everywhere.
5. **`web_tick(seconds)` instead of a fake clock.** Only jobs follow it. It runs everything that falls due and then gives the first failure as an error: a test that forgets to look fails, and one that wants to look has `try`.
6. **`Result` or nothing.** A value would be lost, and an `Err` that nobody reads would hide the failure, so it counts as one.

## What it does not do

- **No times of day and no cron.** They need time zones and an answer for the hour that is twice or not there.
- **Not for several servers,** which each run their own, and nothing is remembered over a restart.
- **A long job stops the answers.** It has 30 s, as a request, and no `@limit` yet.
- **Without `web_serve` no job runs.** `service_run` has a loop of its own.
