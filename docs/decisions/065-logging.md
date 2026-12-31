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

The lines of `print`, and those of the server about failed requests and jobs, stay as they were.
