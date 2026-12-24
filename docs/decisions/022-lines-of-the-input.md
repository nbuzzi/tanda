# 022: Lines of the standard input while a program goes on

Status: accepted, in two steps. The first is `input()`, and it is built. The second is `wait_any`, which comes after it by itself and is not built. The form was held against a real program that takes lines and turns 60 times a second.

**Question.** `stdin()` gives the whole input, and only when it has ended. How does a program take a line as soon as it is there, and do something else as long as there is none?

**Answer.** `input()` gives an `Input`, which stays open as a connection does and has the names of a connection: `read_line`, `wait_line`, `close`. A program that waits for more than one thing asks `wait_any`.

```rust
let i = input();
let mut on = true;
while on {
  // One turn of the program, and then the lines that are there, for 5 milliseconds at most
  let start = clock();
  while on && clock() - start < 0.005 && i.wait_line(0) {
    match try { i.read_line() } {
      Ok(Some(line)) => print(line),
      Ok(None) => { on = false; }
      Err(e) => print(f"a bad line: {e}"),
    }
  }
  wait(0.016);
}
```

Lines are taken for a short time in each turn, because a writer that is faster than the program would never let it come to the next one. The `try` is for a bad line. A program that stays needs `--seconds 0`, and `save()` for what it writes.

## Names

| Call | Gives |
|---|---|
| `input() -> Input` | The lines of the standard input. Called again, also in another thread, it gives the same one |
| `i.read_line() -> Option<Str>` | Waits for a line and gives it without `\n` or `\r\n`. None is the end |
| `i.wait_line(seconds) -> Bool` | True when `read_line` does not have to wait: a line, the end or an error is there. False when the time is over. 0 asks and returns at once |
| `i.close()` | As for everything that stays open. The next use is R010 |
| `wait_any(things, seconds) -> Bool` | True when one of the things has something to do, false when the time is over |

- **"Nothing yet" and "the end" are two answers.** `wait_line` says false for the first. For the second it says true, and `read_line` gives None, each time again. Who asks in a loop ends it at None. So there is no `ended()`, and `read_line` takes no seconds: a connection has neither, and one None with two meanings is what has to be avoided.
- There is no `i.read` and no `i.wait`. They would be about bytes, and this is about lines.
- A variable or function of the program that is called `input` goes first, as with every builtin, and so does a `struct` or `enum` with the name `Input`. So no program of today changes.

## Rules for a line

They are those of `s.read_line()` of a connection, and use the same code. Only what follows a line that is too long is different.

- A line may come in any pieces, also cut inside of a letter: bytes become text only when the line is whole. A piece of a line is not a line, so `wait_line` goes on saying false, and what came stays.
- The last line counts without an end of line too. `"a\n"` is one line and `""` is none. An empty line is `Some("")`.
- `\r\n` ends a line as `\n` does. A `\r` in another place is part of the line. The three bytes that some programs of Windows write before UTF-8 are left out at the start of the input.
- Bytes that are not UTF-8 are R004, with the place: `line 3 of the input is not text in UTF-8, from its byte 7`. That line is gone, and the next one is fine. UTF-16 is such an error too, and the message names `stdin()`, which reads it.
- A line has at most 1 MB, without its end. A longer one is R004 with its number, `line 3 of the input has more than 1 MB`, as soon as the limit is passed. The rest of it, up to its end, is thrown away without being kept. Meanwhile `wait_line` says false, and then the next line
  comes with its right number, or the end.
- An input that cannot be read, such as a folder, is R010 once, and then it has ended. Whole lines that came before the error are given first. A piece of a line that is left then is dropped, because it may be the beginning of another command.
- **So every error comes once, and what follows is a line or the end.** A loop with `try` around `read_line` always comes to None and does not turn without rest on one error.
- A line that was taken stays taken. A `try` that fails gives back files, and no lines.

## Waiting for more than one thing: the second step

Today each wait of a connection, a listener or a `Udp` is for that one thing. `par_map` is no way out, because its items share nothing. So this is new:

```rust
let i = input();
let l = listen("127.0.0.1:0");
let mut clients: [Tcp] = [];
while wait_any((i, l, clients), 60) {
  if l.wait(0) { clients.push(l.accept()); }
  if i.wait_line(0) { /* i.read_line() */ }
  for c in clients { if c.wait_line(0) { /* c.read_line() */ } }
}
```

- `things` is a tuple or a list. Each part is an `Input`, a `Tcp`, a `Listener`, a `Udp` or a list of one of these. Anything else is an error of the checker.
- It says only that there is something. The program then asks each with 0 seconds, in the order that it wants. Nothing is taken.
- **What counts:** for an `Input` a whole line, for a `Listener` a connection, for a `Udp` a packet, for a `Tcp` something to read. An error counts, and so does an end.
- **Two things do not count, or a loop would turn without rest:** an end that the program was already given, by None or by empty bytes, and a piece of a line of a `Tcp` for which `wait_line` said false, until more of it comes. When nothing is left that can count, it waits for its time.
- A closed thing among them is R010, as it is to wait for it alone.
- Seconds, the end of the run, a stop and `close()` in another thread are as in `x.wait(seconds)`.

## Together with stdin()

- After `input()`, `stdin()` is R010, and after `stdin()`, `input()` is. Both messages name the other one, and it stays so after `i.close()`. The rest would be the shorter rule, but `stdin()` promises the whole input, and a program that gets less would not notice.
- `input()` works in the places where `stdin()` does. For a program that came from the standard input itself (`tanda -`), in tests, with the MCP server and embedded in another program it is the same R010 as today.
- One difference: `stdin()` refuses a console, because nobody ends one. `input()` reads it, line by line, as the console gives them after Enter.
- **No permission.** It is what the user gives to this program with the command, as with `args()` and `stdin()`. It cannot stand in a contract. It is the same with `--plan`.

## Below

- **One thread for the process** reads and puts the bytes into a buffer. It starts with the first `input()`, so other programs pay nothing. It stops when 64 KB wait that no `read_line` or `wait_line` has looked at, and goes on when they were taken: who writes faster has to wait, and the memory has a limit, which is about the longest line.
- The thread is there because a read of a console or of a pipe on Windows cannot be asked first if it would wait, and cannot be ended well from outside. So nobody waits for the thread. A wait of the program is for the buffer, ends as every other wait, and the end of the process ends the thread.
- What has to be asked about the input, such as if there is one, is asked before the thread starts. On Windows a question about a pipe can wait for the read that is going on.
- **What was read ahead is gone for others.** In `(tanda a.tanda; cat)` the second program gets only what the first had not read yet, which can be less than what `a.tanda` did not use.
- Programs that `exec` starts do not have this input. They have none, or the text of `exec_in`, so they take no lines away.
- `wait_any` asks the system for all sockets together. The buffer is no socket, so with an `Input` among them it looks at it again every 10 ms. A line is seen that much later at most, and without an `Input` nothing changes.

| Input | Linux | Windows |
|---|---|---|
| Console | Lines after Enter. Ctrl+D on an empty line is the end | Lines after Enter, any letter. Ctrl+Z at the start of a line is the end |
| Pipe | The end is when the last writer closes it | The same |
| File, `NUL`, `/dev/null` | Lines at once, then the end | The same |
| Closed or not there | The end, at once | The same |
| Ctrl+C while it reads | Stops the run as in every wait, and is never an end or a line | The same |

After an end nothing more is read, also from a console that could go on. On Linux a program that a shell started with `&` is stopped by the system when it begins to read the console, as every program is, and goes on with `fg`.

## What it costs

- Steps: `read_line` and `wait_line` cost what they cost for a connection, and `wait_any` one step more for each thing. A turn with `wait_line(0)` makes no call of the system.
- The first step is one more kind in `open.rs`, three builtins and one file of the host, without a new dependency and without `unsafe`. The second is one builtin, one rule of the checker for `things`, and a look at several sockets in place of one.

## What it does not do

- Single keys, a password without showing it, colors or the size of a console. In a window there is `w.typed()`.
- Bytes, or the lines of a program that `exec` started.
- It does not give back what was read ahead.
- `wait_any` does not say which thing it was, and does not wait until something can be written. For many clients there is `serve`, of 016.
- The first `wait_line(0)` right after `input()` may say false although a file has lines: the thread has only just begun. Who wants to be sure asks for the time that it can wait.

## What is tested

- **Without a process**, against a reader that a test feeds: a line in pieces, with a cut inside of ñ and between `\r` and `\n`; the last line without an end; an empty input, an empty line, only `\r`; exactly 1 MB and one byte more; 5 MB that never end while the program goes on, with one error and little memory; an input that cannot be read; broken bytes with their place and the good line after them; the three bytes at the start; a writer that is faster than the program, and that the buffer keeps its limit.
- **With the real command** on Linux and Windows: a pipe that stays open while the program turns, one that ends, a file, no input at all, `tanda -`, `stdin()` before and after, a line of 5 MB between two good ones and a folder as the input, both in a loop with `try` and a limit of steps, a line taken in a `try` that fails, a program that `exec` starts, two threads of `par_map` that each get other lines, the end of the time and a stop during a read, and that the process ends although its input stays open.
- **`wait_any`, with the second step:** each kind alone and all together, 0 seconds, a list that is empty, something closed, an end that was given, half a line that does not make it turn, and one thing that is closed during the wait.
- **A console:** on Linux in a test, with one that the system makes for it. On Windows only by hand.

## What would change this

A program that needs single keys, or one for which 10 ms are too late.
