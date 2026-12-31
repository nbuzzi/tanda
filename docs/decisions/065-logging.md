# 065: Logging

**Status: accepted.**

**Question.** A server says what happens with `print`, without a time or a level, and `log_info(f"signed in {name}")` written with `print` lets a visitor whose name has a line end write lines of their own.

## Decisions

1. **Four functions and a level,** `log_debug`, `log_info`, `log_warn`, `log_error` and `log_level`. No loggers, targets or formats to set up. A function of a program with one of these names stays the one that is called.
2. **To standard error,** so that what a program prints stays its result. Where one collects the output for a caller who cannot see standard error, as the MCP server does for an agent, the lines go with it.
3. **One call is one line.** Line ends, every control character, the two separators of Unicode and the marks that turn the direction of text are escaped, and `\` is doubled, so nothing can pretend to be an escape. A line is cut after 16384 characters.
4. **The text is all.** A line can still say something untrue inside of itself, such as a name that reads `eva role=admin`. No program can tell that apart without fields of their own, which can come later as a second argument.
5. **The level is in the program,** and `env` lets who runs it choose. An option of the command would be one more thing that a server is started with.
6. **No need to declare anything,** as with `print`.

The text of the lines of `print`, and of those of the server about failed requests and jobs, stays as it was, but for the marks that turn the direction of text, which these lines of the server no longer show.

## A server does not wait for who reads

A pipe that nobody reads is full after some kilobytes, and the next write waits for good. A server that writes from the thread that answers then answers nobody, and a stop waits for that thread.

7. **From `web_serve` on, a thread of its own writes,** one for standard output and one for standard error, so that one that hangs takes nothing from the other. Up to 1 MB waits for each. It stays so until the process ends.
8. **What does not fit is dropped and counted,** and not waited for: a lost line costs less than a server that answers nobody. `note: N lines for standard output were left out, ...` comes on standard error when there is room again. After the first such line, half of the room has to be free, so that not every other line is a note. A line that comes when nothing waits is taken however long it is.
9. **The order of the two is kept** as long as both are read, because they often end in the same place. One that hangs for 0.1 s is not waited for.
10. **At the end, and at a stop, what waits has 1 s.** A stop of any program gives its last message no longer than that.
11. **A command loses no line.** Without a server every line is written at once and the program waits for its reader, as programs in a pipe do.

What a program does before `web_serve` is written as by a command: there a full pipe still holds it up. `service_run` and servers that a program makes itself from `listen` are not covered. A file that is read slowly, such as a full disk that blocks, counts as nobody reading.
