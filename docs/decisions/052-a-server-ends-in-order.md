# 052: A server answers what it has before it ends

**Status: accepted.** Builds on [051](051-containers-and-servers.md).

**Question.** Docker, systemd and the clouds stop a program with SIGTERM, for every update. `web_serve` ended at once, and whoever waited for an answer got none. What should it do first, and how long may that take?

## Decided

- **It answers what it has, and takes nobody new.** After the first stop it looks once more at who is waiting to connect, closes the listener and answers with `Connection: close`. So a proxy learns at once that it has to ask somebody else.
- **An open connection gets half a second more.** A proxy keeps connections and may send a request in the moment of the stop. A request that is half here is waited for like always.
- **At most 8 s, and 2 s on Windows.** Docker and Cloud Run kill after 10 s, and Windows ends a closed console after 5 s and a program with a window after 3 s. The files that were not saved have to be back before that. A second stop ends at once, as before.
- **It is no option and no function.** A program cannot forget it. What the stop says and its code (130) are the same, and nothing that stands after `web_serve` runs, so the rules for files hold as before.
- **WebSocket connections are closed.** They have no end of their own that one could wait for.
- **The host decides, not the machine.** `Host` has two functions: with `serves` the server says that it answers, and `closing` tells it to end. A host that knows no stop does nothing.

## Tried

12 s with a restart every 3 s, and 8 clients that ask without a pause through Caddy, `deploy/api.tanda` and `lb_try_duration`:

| Caddy | Before | Now |
|---|---|---|
| 2.11.9 | 14 of 4754 requests with 502, all of them cut | none of 4988 |
| 2.6.2, from Ubuntu 24.04 | 32 of 4827, 16 of them cut | 12 of 4899, none cut |

The 12 are requests with a body that this old Caddy cannot send a second time while nobody listens. So the guide for a VPS keeps the change of ports.

## Open

- A program could want to do something of its own at the end, such as telling others. Nobody asked for it yet.
