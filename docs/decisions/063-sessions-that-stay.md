# 063: Sessions that stay after a restart

**Status: accepted.** Adds to [055](055-protecting-a-web-app.md).

**Question.** Sessions are in the memory of the server, so every update signs everybody out. Other frameworks take a store: Redis, a table, a file. What is the smallest one that is safe?

## Decisions

1. **One call, and only for who makes it.** `session_file(path)` before `web_serve`. Without it nothing changes, and no program writes a file that it did not name.
2. **It is writing, so it needs `write`,** with the same checks as `sqlite(path)`. It is not held back until the run ends and `undo` does not take it back: a sign-out that comes back would be worse than none.
3. **A file of its own and no database.** A database would need a table with a name, a migration and a library that the program may not use otherwise. The file is a list of changes, one JSON line for each, so a sign-in adds a line. It is written anew, beside it and then renamed, when it is opened and when most of its lines are old.
4. **The hash of the token, never the token,** as in memory. The data of a session is in clear: encrypting it would need a key that has to stand somewhere beside it. New files have mode 600.
5. **Expiry can only become earlier.** When a session was last used is not written at each request but after a tenth of its idle time, an hour at most. After a restart it may end that much sooner, and never later. The 30 days count from the sign-in.
6. **What was promised is on the disk.** Sign-in and sign-out are flushed before the answer, and a failure is R010. Looking at a session never fails because of the file.
7. **Damage is said, not repaired.** A last line without its end is what a killed process leaves, and is dropped. Anything else that cannot be read ends the program with R004: going on with half of the sessions could bring one back that was signed out. A file without the header is never written over.
8. **One program at a time.** A lock on `path.lock` is held while the program runs. Two writers would have two memories, and a sign-out in one would not count in the other. Who starts while another ends waits 5 seconds.
9. **A test and a plan leave the file alone,** so a test begins with nobody signed in and writes nothing.

## What it does not do

- **Not for several servers,** and not for two that run side by side during an update. That needs a database, or a lock and a reading at each request.
- **`rate_limit`, `refresh_start`, `Shared` and the keys of `oidc_start` still begin empty.**
- **Who can write the file can make a session.** It is in the project, so the program has to keep visitors away from it, as from every file of the project. `http_file` does not give it out, nor its `.lock` and `.new`.
