# 015: The end of a library, and its name

**Question.** The first real program with an engine in a library found two gaps. When it ends early, by an error, by R009 or by Ctrl+C, nothing tells the engine, which dies with the process in the middle of its work. And the path of the
library stands in three places, with an ending that fits only one system. What is the smallest answer to both?

The end of a run is the one of `save()` and the clean stop (SPEC.md, sections 5 and 6).

## 1. A library says how it is closed

```rust
extern "./engine" {
  fn engine_start(port: u16) -> bool;
  closing fn engine_close();
}
```

`closing` before one `fn` of an `extern` means: the host calls this function at the end of the run, however the run ends. It is a word only there, like `in bytes`. The mark stands at the function, so its name is written once and cannot be a wrong one.

| Other way | Why not |
|---|---|
| `extern "x" closes f { }` | The same, with the name written twice |
| `defer f();` in the language | It would be code of the program, which may do nothing after R009 or a stop. So it misses the cases that matter here. Section 3 |
| Both | `defer` adds nothing for a library |
| A `Ptr` that knows how it is given back | Fits libraries with many handles, not an engine that is there once. It can come later with the same word: `fn open() -> ptr closing free;`, where the host keeps a list |

**Its form.** No parameters: there is no program left to give them. It may have a result, which is not looked at, because C has no common sign for a failure. A second `closing fn` for the same library is C011, on every system also when one is for `./engine` and the other for `./engine.dll`, and one with a parameter is P001.

**When it is owed.** From the moment that a function of the library is entered, until the closing one is entered.

- **It is a mark of each library**, set before each call and cleared before a call of the closing function, with the moment of the first call since then, for the order. Whoever makes the calls sets it: the host, or native code that calls
  the library without going through the host. It is no list that only the host knows.
- A library that is only declared, allowed, or that failed to load is not closed. With `--plan` no library is called, so none is closed.
- The program may call it itself. Then nothing is owed until it calls another function of that library. That holds also when this call ends with an error of ours, such as R001 for a result that does not fit: the function was entered.
- It is looked for before the first call. When the library does not have it, that call is R012, and nobody finds out at the end.
- It has to bear being called when nothing was started, for example after a call that only asked for the version.

**When it is called.** After the last code of the program and before the host closes its own things, such as a window that the engine draws into.

- **On the thread that made the calls**, because many libraries belong to one thread. So never while another function of the library is running.
- `par_map` cannot be inside of a library: calls there are C062 or R011, and its threads have ended before the run does. Threads that the library started are its own, and closing has to end them.
- Several libraries: the one that was called first is closed last.
- It costs no steps, and works also when those of the run are used up.

**Files.** After a good end, pending changes are written before it, as before every call of a library, and become final after it. After an error or a stop nothing more is written: first the library is closed, then the changes are taken back,
because it may still have those files open. What `save()` wrote stays. What the closing function does itself is not taken back.

**Before anybody waits for the user.** An app without a console shows its error in a window and waits for a click. By then the libraries are closed and the files taken back: `Host::end()` and the taking back are over before an error is shown, in whatever way.

**Time.**

| End | Time |
|---|---|
| Good, error, R009 | No limit, as for every call of a library. The user can stop the run |
| Ctrl+C, a signal, a closed console | 3 s from the stop on, for all libraries together. Then the files are taken back and the process ends. Windows ends it about 5 s after its console was closed |
| The end of the session, for an app with a window and no console | The same 3 s |
| The X of a window | No limit: the program learns of it and comes to a good end |
| A second Ctrl+C | None: the process ends at once |

The 3 s include the wait for a function that is still running. When it does not come back, the closing one is **not** called from another thread: that could break the memory of both. The output then says `not closed: ./engine`.
So an engine should not have one function that runs until the end, but one that does a little and returns.

Windows sends no events of a console to an app that has none. The end of the session comes to its window, as `WM_QUERYENDSESSION` and `WM_ENDSESSION`. So the clean stop is one function that anybody can start, and the window calls the same one as Ctrl+C.
An app with neither window nor console is simply ended by the system, as if it were killed.

**What it cannot do.** After a crash of a library, also in the closing function, no library is closed: the memory of the process cannot be trusted. The same goes for a process that is killed and a power cut. Files are whole, and `tanda undo` takes back what was not finished,
as today. An engine that must never leave something half done outside needs its own protection against that.

**Where the process goes on.**

- **MCP server.** Each program is a run, so its libraries are closed when it ends, and not when the server does. The library stays loaded, as today: closing has to leave it so that it can be started again. That is a duty of the library, and the documentation says it.
- Two programs at once would share one engine, and one would close it for the other. So from its first call to its closing such a library belongs to one run, and a call by another run is R012, `another program is using ./engine`. Without `closing fn` nothing changes.
- When a client cancels a run and the library does not come back in 3 s, the answer does not wait any longer. The library is closed when it does come back, and belongs to that run until then.
- **`tanda test`.** Each test is a run: closed after each test that called it, before the files of the test are taken back.
- **`tanda-embed`.** It has no libraries of its own. A host that offers them serves all callers with one library, and the first one that ends would close it for the others. So `Program::load` refuses a program that has a `closing fn`, also in a file that it uses, with R011:
  the function is written without `closing`, and the program around it calls it when nobody uses the library any more. `Caller` never says that it is the end.
- **One checked program that runs twice at once** in a process shares the marks too, not only the library. The rule for two programs holds for it as well: a library belongs to a run, not to a checked program, so the second run is refused or waits, and never closes it for the first.

## 2. One name on every system

**A path whose last part has no dot gets the ending of the system**: `./engine` is the file `engine.dll` on Windows, `engine.so` on Linux and `engine.dylib` on macOS, where libraries are not called yet. With a dot it is the file as it is written.
A name without `/` is a library of the system and stays as it is: `user32`, `libc.so.6`.

- It is one file and never a search. Only the ending is added, no `lib` in front: a user who reads `./engine` should not have to know about `libengine.so`. Tools that build libraries on Linux do write that name, so when `engine.so` is missing and `libengine.so` is there, the message says to rename it.
- **Breaking:** a library whose file has no ending cannot be called any more. It has to be renamed.

**Written twice instead of three times.** A call of a library from an `extern` in the file that is run counts as its `needs lib`: both stand at the top level with the same literal. `needs lib("./engine")` stays allowed, and is still required for the `extern` of a file that comes with `use`,
so that the first file shows everything. The option of the user is never left out.

**What is asked and what is allowed, exactly.**

1. Both sides, the program and `--allow-lib`, get the ending by the rule above. Then they are compared letter by letter, also on Windows. `lib/engine` and `lib//engine` are not the same, and `lib/../engine` is refused before anything runs, with the short name in the message.
2. So `--allow-lib=./engine` allows one file, `engine.dll` or `engine.so` in the project folder. On Windows it is the same permission as `--allow-lib=./engine.dll`, and on Linux that one does not allow `engine.so`.
3. A path never allows a library of the system, and a name never allows a file of the project: `engine` is not `./engine`. `--allow-lib` without a name still allows all.
4. A message about the permission names the whole file: `cannot load ./engine.dll: the user has not allowed it, and allowing a library is allowing everything; the option --allow-lib=./engine allows it`.
5. **A library that this run has written, moved or copied into place is R011.** The user allowed the file that was there. Today a program that may write in the project could make its own `engine.dll` and then call it, with long names too.
   All runs of the process share one table of these files, because a server would keep a library in memory that its run takes back. Files are compared by the number that the disk gives them, and by path. Another process cannot see the table.
   The same goes for another library that the run has put beside it, because the first one may load that. It counts what reached the disk, with links followed and however the path is written, also when the library is loaded already, and not
   what `try` took back. It is no wall: an earlier run, or a program started with `exec`, can still replace the file.

**An app of `tanda build` (decision 013).** The same source, and what differs is only this:

- The ending is that of the target, and is added when the app is built. The app holds whole names, `./engine.dll`, and `tanda build` shows each one with the other permissions. Nothing can widen them later.
- The path of a library always begins at the folder of the app, never at the current one, wherever the app is started from. One that is absolute or leads out with `..` is refused by `tanda build`, because it cannot stand beside the app.
- Whoever can replace the library can replace the app too, so there is no check of its content.

## 3. `defer`, not now

For things written in Tanda there is little to clean up: files are taken back, and the host closes what stays open and stops programs. What is left is something elsewhere, such as a server that was rented with `post`. For errors this works today:

```rust
let done = try { work() };
give_back();
done?
```

It does not run after R009 or a stop, and neither could `defer`, because then the program may do nothing more. Its price: a word of the language, and every way out of a block (`return`, `break`, `continue`, `?`, errors) in the checker, the compiler, the second interpreter of the tests and native code, and rules for an error inside of it.
Look at it again when real programs write the three lines above often, or forget them.

## To build it

1. `core`: the name of the closing function in `Extern`, the ending of a path in `foreign.rs`, and `Host::end()` with how the run ended. It has no default, because a host around another one that forgets it would close nothing, without a word.
2. `syntax` and `check`: `closing fn`, C011, P001, and an `extern` of the own file that counts as `needs`. The words also in the editor and the colors of the website.
3. `vm`: `run` and `run_test` call `Host::end()` on the thread of the program, also after a panic. `Machine` and `Caller` do not.
4. `host`: the mark of each library, where native code can reach it too, the run that a library belongs to, the 3 s in `stop`, and point 5 above. `ffi` has to say when a function is entered, not only when its library is loaded.
5. `cli`: the line `not closed:`, also with `--json`, where a stop writes to stderr as well. `Jobs::exit` stops the runs one after the other today: it has to tell all of them first and then wait once. One function that starts the clean stop, for the window to call later.
6. Tests with a library made for them, which notes each call, its thread and what was in a file: every end of the table, two libraries, two runs at once (of two programs, and of the same checked one, where neither closes the library of the other), a function that does not come back, a crash. Closing a console has to be tried on Windows by hand.

Sections 1 and 2 do not need each other. Section 2 is the smaller one, and should be there before `tanda build` fixes the names.

## What would change this

An engine that cannot be made to return from its main function, or needs more than 3 s for its goodbye. A library with many handles that programs forget to give back: then `closing` on a result. A user who allowed `./engine` and was surprised by the file that was loaded.
