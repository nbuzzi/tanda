# The contract of the IDE

[ide.md](ide.md) says what the IDE is. This page says how its parts talk: the screen, the window around it, and the engine. Whoever builds one of them needs only this page and the types.

| What | Where | Decides |
|---|---|---|
| Names, limits, which calls need trust | [`crates/ide/protocol.json`](../crates/ide/protocol.json) | for Rust and JavaScript; both read this file |
| Input, answer, events and errors of each call | [`editors/ide/ui/src/host.d.ts`](../editors/ide/ui/src/host.d.ts) | the form of the data, on the wire too |
| Everything that a type cannot say | this page | the rules |

A test compares the three.

**State.** Built and tested on Windows and Linux: all that this page says about the engine (`crates/ide`, `tanda ide-server`), the JavaScript side of the wire, the fake host, which keeps the same rules for tests without a computer
behind it, and the screen, which uses all calls of the screen except `agents.*`. The code for macOS exists and was never run. An engine that lacks a call says so in `methods` of `hello`, and the call ends with `E_NOT_BUILT`.

## The parts

```text
screen ──host──> adapter ──lines of JSON──> tanda ide-server      an embedding host, or any program
screen ──host──> adapter ──crates/ide─────> engine                our own window, in Rust
screen ──host──> fake host                                        tests
```

```js
import { mount } from "@tandalang/ide-ui";
import { connect } from "@tandalang/ide-ui/wire";

const host = connect({ send, receive, about, choose }); // src/wire.d.ts says what these are
const screen = mount(element, host, { language: "es" });
await screen.open({ path: "src/prices.tanda", line: 3 });
screen.focus();
await screen.dispose();
```

- `mount(element, host, options)` returns `{ open, focus, leave, dispose }`. The screen lives in a shadow root inside of `element`. No style goes in or out except the CSS variables, and the page needs neither
  `'unsafe-inline'` nor `'unsafe-eval'`.
- `leave` is for a window that wants to close. When a file is not saved or a program runs, the screen asks, in its own language, and answers false when the person stays. Without a question it answers true at once.
- `dispose` keeps unsaved text as drafts, closes what this screen started, and leaves the element empty. It does not end the host: who made the host ends it.
- **One host is one window with at most one open folder.** Two screens at the same time need two hosts, and two processes of the server. One that dies does not take the other with it.
- The adapter is the program around the page: native code, not JavaScript. It has four duties, and [Safety](#safety) depends on them: it starts the engine and says `hello`; it shows the dialog of the system for `folder.choose`
  and sends `folder.open` itself; it takes only calls of the table from the page; it ends the engine.

## The calls

Every call takes one object and gives a promise. It ends exactly once, with a result or with a `HostError`: a `code`, a `message` in English for a log, and sometimes `data`. The text for people is
`texts["error." + code]` from `texts.get`, in English and Spanish.

| Group | Calls | Events |
|---|---|---|
| Folder | `folder.choose` (only in JavaScript), `folder.open` (only for the adapter), `folder.current`, `folder.recent`, `folder.reopen`, `folder.close` | `folder.changed` |
| Files | `files.list`, `files.read`, `files.write`, `files.create`, `files.rename`, `files.remove`, `files.restore` | `files.changed` |
| Unsaved text | `drafts.save`, `drafts.list`, `drafts.drop` | |
| Search | `search.run` | `search.found` |
| Programs | `program.plan`, `program.run`, `program.test`, `program.undo` | `program.printed`, `program.tested` |
| Debugger | `debug.start`, `debug.breakpoints`, `debug.continue`, `debug.stepOver`, `debug.stepIn`, `debug.stepOut`, `debug.stop` | `debug.stopped`, `debug.ended` |
| Permissions | `permissions.answer`, `permissions.list`, `permissions.forget` | `permissions.asked`, `permissions.closed` |
| Trust | `trust.ask`, `trust.answer`, `trust.forget` | `folder.changed` |
| Language server and mistakes | `language.start`, `language.send`, `language.stop`, `language.check` | `language.message`, `language.ended` |
| Terminal | `terminal.open`, `terminal.write`, `terminal.resize`, `terminal.taken`, `terminal.close` | `terminal.data`, `terminal.ended` |
| Agents | `agents.list`, `agents.show`, `agents.write`, `agents.look` | |
| Settings | `settings.get`, `settings.set` | `settings.changed` |
| AI | `ai.complete`, `ai.status`, `ai.setKey`, `ai.test` | |
| Texts | `texts.get` | |

What is not obvious from the types:

- **Opening.** The input of `folder.open` is `{"path": "C:/work/shop"}`: a whole path, from the dialog of the system or from the command line. A folder that was open is closed first, when the new one can be opened.
- **Writing.** `files.write` takes the version that the text was made from. When the file has another one now, nothing is written: `E_CHANGED`. The screen shows both and lets the person decide; it never writes again by itself with the new version. A new text appears as a whole or not at all: it goes to a file beside the old one,
  which then takes its place. The rights of the old file stay, and so do its line ends and its mark, because `text` and `mark` carry them.
- **Drafts.** The screen saves one after a short pause in the typing, and drops it after saving the file. So a crash of the window or of the engine costs a few seconds of typing at most. They are outside of the folder, where only this user can read. The engine writes a draft to the disk before it answers.
- **What runs is what the person sees.** `program.*` gets the text of the editor, saved or not. The engine checks, asks about and runs that same text. It does not read the file again in between.
- **Several files.** `use` works as with the command: the other files are read from the open folder, as they are on disk, and from nowhere else. `program.*` and `debug.start` take the text of the editor for the program
  alone. A `Problem` in another file has it in `file`, with its line there. The debugger stops only in the program itself and steps over the files that it uses.
- **Native code** is the setting `native`, off until the person turns it on. See [Native code](#native-code).
- **Mistakes without the language server.** It reads no files. So for a view, `*.tanda.html`, and for a program with `use`, the screen asks `language.check`, which checks the given text together with the files that
  it uses, and runs nothing. A mistake in one of those is shown on the line with its `use`.
- **A program that fails is an answer**, with `ok: false` and its problems. An error means that the call itself did not happen.
- **A plan is not a promise.** `program.run` runs the program again. When files or answers from the network changed in between, its changes can be others. The screen shows what the run really changed, with undo beside it.
- **A plan starts nothing and sends no POST**, so a program that does ends there with R011. It does read files, variables and pages, so it needs trust and asks for permissions, though not for `exec`.
- **Undo** takes back the last run in this folder, also one of the command `tanda`, and only when no file changed after it. It does not take back what a started program did. `ran` names those, and the screen says it.
- **Several calls.** They run side by side, and answers come in any order. Programs are one exception: one plan, run, test or undo at a time, `E_BUSY` for the next one. The other one is what loses its sense in another order: writes to one
  terminal, messages to the language server, changes of files, drafts and settings each keep the order in which they were sent.
- **Removing.** `files.remove` moves things to a place of the engine, and `files.restore` brings them back until the folder is closed. After a crash they stay there for up to 7 days, but no call reaches them any more.
- **What others change** is in `files.changed`, together for a short time; `paths: null` means "look at everything again". What the window itself did is not told again. The inside of `.git` and of `.tanda/undo` is never told. On Linux, folders
  that Git ignores are watched once `files.list` asked for them. Where the system cannot watch, the engine looks every 2 seconds at the folders that were asked for.
- **Search** leaves out what Git ignores, unless `ignored` is true, and always `.git`, `.tanda/undo`, links, and files that are not text or too large.
- **The language server** is a process of its own, without files, network and programs. When it dies, `language.ended` says so, and `language.start` starts another one. The screen then sends its open texts again.
- **More than one window** can have the same folder. They share trust, permissions, settings and drafts, and hear about changes of the others within a second. Undo takes back the last run of any of them, and answers `E_BUSY` while another one is still running.
- **Tags.** The screen invents a `tag` for each search and each program, and the events bring it back. All events of a call come before its answer.

### Errors

| Code | When |
|---|---|
| `E_INPUT` | The input has a wrong form. A mistake of the screen, except for a wrong expression in a search |
| `E_METHOD` | There is no such call |
| `E_NOT_BUILT` | The call exists, and this version of the engine does not have it. The screen shows no button for it: `host.about.methods` |
| `E_PROTOCOL` | No common version |
| `E_TOO_LARGE` | Over a limit |
| `E_CANCELLED` | It was stopped, and changed no file. For a program, `data.ran` names what it had started |
| `E_BUSY` | A program is running already, or there are too many calls or terminals |
| `E_NO_FOLDER` | No folder is open |
| `E_TRUST` | The folder is not trusted |
| `E_DENIED` | The person said no |
| `E_TOKEN` | This is not the answer to an open question |
| `E_PATH` | This text cannot be a path |
| `E_OUTSIDE` | It leads out of the folder |
| `E_NOT_FOUND`, `E_EXISTS` | Not there, or already there |
| `E_CHANGED` | Not the version that was named |
| `E_NOT_TEXT` | Not UTF-8, or not an ordinary file: a folder, a pipe |
| `E_IO` | The system refused. Its words are in `message` |
| `E_ENDED` | The engine is gone. In JavaScript every open and later call gets it |
| `E_INTERNAL` | A mistake inside of the engine. It goes on working |

The checks always come in this order: known, built, folder open, folder trusted, input.

## Native code

With the setting `native`, `program.run` and `program.test` run as `tanda --native` does, and the answer says `native: true`. Native code has no flag that stops it, and a fault in it ends the process that it runs in, so it does
not run in the engine: the engine starts `tanda --ide-run`, one process for each run or test (`crates/ide/src/apart.rs`).

- **Before it starts, all is as always:** trust, the check of the program, the question about permissions and the token. A plan and the debugger never use native code.
- **What runs is what was checked.** The other process gets the text of the editor, the text of the files that it uses as the engine read them, and what the person allowed. It reads no program from the disk.
- **It runs it as the engine would:** the same host with the same permissions and limit of time, the same limit on what is printed, the same journal for undo.
- **Stop,** cancelling, closing the folder and taking trust away tell it to stop. It takes back what the run changed and did not save, ends the programs that it started, and ends. When that takes over 90 s, the engine ends it.
  The same happens when its input ends, so it does not outlive a killed server.
- **A crash of it** is an answer with `ok: false` and R009, and the window goes on. What the run wrote before it started a program or with `save()` stays then, as after a killed `tanda`, and undo takes it back. The list `ran` is empty then.
- **`tanda --ide-run` asks nothing.** It runs the program that comes on its input, with the permissions that come with it. It does not try to tell the engine from another caller: whoever can start it can also start
  `tanda --allow-exec`, and a word or a variable that the engine gives is one that another caller can give. Do not list it among the commands that an agent may start without asking.
- **The interpreter runs the program** when native code cannot: routes and `Shared`, or another processor than x86-64. The answer has no `native` then. When the `tanda` that came with the window does not start, the interpreter runs it too, and a printed line says so.

## The wire

A program that is not written in Rust starts `tanda ide-server`, without other arguments. `tanda --help` does not list it, because people have no use for it, and neither `--ide-run`, which only the engine starts.

- Standard input and output carry one JSON object per line, in UTF-8, ended by `\n`. Empty lines are ignored. Nothing else ever goes to standard output. Standard error has text for a log.
- A call: `{"id": 7, "method": "files.read", "params": {"path": "src/a.tanda"}}`. `id` is a whole number from 0 to 2^53 - 1 that no open call has.
- Its answer: `{"id": 7, "result": {...}}` or `{"id": 7, "error": {"code": "E_NOT_FOUND", "message": "...", "data": {...}}}`.
- An event: `{"event": "files.changed", "data": {"paths": ["a.json"]}}`.
- `params`, `result` and `data` are what `host.d.ts` says. A line that the server cannot read gets an error with `"id": null`, and the next line works.

Three messages exist only here:

| Message | Meaning |
|---|---|
| `{"id": 1, "method": "hello", "params": {"protocols": [1]}}` | Has to be the first one. The answer is `host.about`: `protocol`, `tanda`, `system`, `methods`, `limits` |
| `{"method": "cancel", "params": {"id": 7}}` | Has no id and no answer of its own. An id that is not open is ignored |
| `{"id": 9, "method": "shutdown"}` | Stops everything, answers `{}` and ends |

```text
> {"id":1,"method":"hello","params":{"protocols":[1]}}
< {"id":1,"result":{"protocol":1,"tanda":"0.2.0","system":"linux","methods":["folder.open",...],"limits":{...}}}
> {"id":2,"method":"folder.open","params":{"path":"/home/ana/shop"}}
< {"event":"folder.changed","data":{"folder":{"id":"...","name":"shop","place":"/home/ana/shop","trusted":false}}}
< {"id":2,"result":{"folder":{"id":"...","name":"shop","place":"/home/ana/shop","trusted":false}}}
> {"id":3,"method":"program.run","params":{"tag":"r1","path":"a.tanda","text":"1"}}
< {"id":3,"error":{"code":"E_TRUST","message":"..."}}
```

### Versions

The version is one number. The window says which ones it speaks, and the server takes one of them, or answers `E_PROTOCOL` with its own in `data.protocols` and ends. A new call, event, error code, field of an answer or input that may be left out does **not** change
the number. So both sides ignore fields and events that they do not know, and the screen treats an unknown code as `E_INTERNAL`. Anything that would break an old window gets a new number.

### Cancelling

A cancelled call still has exactly one answer: `E_CANCELLED`, or its result when it was already done. A run that is writing its files at that moment finishes writing and answers with its result. Before that, everything is taken back.
In JavaScript it is `signal`, as with `fetch`. Closing a folder and taking its trust away cancel all that runs in it.

### The end

- **The server lives as long as its input.** When the window dies, however it dies, the system closes the pipe. The end of the input is like `shutdown` without an answer. When nobody reads the output any more, that ends it too, at the next message.
- It then cancels all calls, takes back an unfinished run, stops terminals and started programs with everything they started, and ends with exit code 0. After 5 seconds it stops waiting for calls, and a second later it ends by force, with exit code 1.
- **This only works when nobody else holds the pipe.** The adapter must not let other programs that it starts inherit its end of it. Node and the standard library of Rust take care of that by themselves.
- **When the server itself is killed,** the engine has made sure that its programs go with it: a job object on Windows, and on Linux a small process that waits for the end of the server and then ends the rest. A run that was writing is in the journal on the disk, as after a killed `tanda`.
- When the server dies, the adapter says so to the page, and all open calls end with `E_ENDED`. It may start a new one, opens the folder again, and the drafts are there. It does not run a program again by itself.

### Limits

Over a limit nothing is cut in silence: it is `E_TOO_LARGE`, or the answer says `more`, or `diff` is null.

| Limit | Value | For |
|---|---|---|
| `lineBytes` | 67,108,864 | One message in either direction. A file of the largest size fits, also when JSON has to write each byte as six |
| `fileBytes` | 10,485,760 | Reading, writing or keeping one text |
| `pathBytes` | 4,096 | A path |
| `listEntries` | 10,000 | One folder, then `more` |
| `searchHits` | 10,000 | One search, then `more` |
| `searchHitCharacters` | 500 | The line of a hit |
| `patternBytes` | 1,000 | What is searched. The time for an expression grows only with the length of the text |
| `printedBytes` | 1,048,576 | What a program prints. The rest is dropped, with a last line that says so |
| `diffBytes` | 4,194,304 | All diffs of one answer. Then `diff` is null, and the counts stay |
| `draftBytes` | 104,857,600 | All drafts of a folder |
| `removedBytes` | 209,715,200 | What `files.remove` keeps, for one call |
| `terminals` | 8 | Open at the same time |
| `terminalInputBytes` | 1,048,576 | One `terminal.write` |
| `terminalUnreadBytes` | 1,048,576 | Sent and not reported with `terminal.taken`. Then the engine stops reading, and the program waits |
| `pendingCalls` | 64 | Calls without an answer, then `E_BUSY` |
| `tagCharacters` | 64 | A tag |
| `endSeconds` | 5 | The wait at the end |

When the window does not read, the output fills up and the engine waits. It does not collect messages in memory.

## Paths

- A path is relative to the folder and written with `/`. `""` is the folder. Not accepted (`E_PATH`): `..`, `.`, an empty part, a beginning or end with `/`, a zero character. On Windows also `\`, `:`, names of devices such as `nul`, an end with a dot
  or a space, and signs that Windows does not allow. This is `crates/ide/src/paths.rs`.
- **The text is only the first wall.** At the disk the engine opens first and then asks the system what it has opened, and that has to be inside of the folder. It does not look first and open later, because a link can be exchanged in between. On Linux:
  a handle that only names the place (`O_PATH`), and what `/proc/self/fd` says about it; changes go through that same handle. On Windows: the final path of the open handle, and a folder that nobody can rename while something in it is changed.
  Junctions count as links. A link to another computer or to a device is refused without looking there. This is `crates/ide/src/disk.rs`. On macOS a change goes by the checked name, so there a moment remains in which somebody could exchange a folder.
- A link that ends inside of the folder works. One that ends outside is shown in the list with `to: "outside"`, and opening it gives `E_OUTSIDE`. Renaming and removing mean the link and never what is at its end.
- Only normal files are opened. Pipes, sockets and devices are `kind: "other"`, and opening them must not wait.
- `.tanda/undo` belongs to undo. `files.*` can read there and not write, rename or remove it, nor `.tanda` around it.
- A name that is not valid Unicode is listed as `other` and cannot be opened.
- No call of the page takes a path outside of the folder, and `folder.place` is only for showing.

## Safety

### Trust

A folder is not trusted when it is opened for the first time. Without trust there are files, search, drafts, and the language server, which only reads the text that it is sent. These calls end with `E_TRUST` before the engine even sees them:

<!-- trust -->
`program.plan`, `program.run`, `program.test`, `program.undo`, `debug.start`, `debug.breakpoints`, `debug.continue`, `debug.stepOver`, `debug.stepIn`, `debug.stepOut`, `debug.stop`, `permissions.answer`, `terminal.open`, `terminal.write`, `terminal.resize`, `terminal.taken`, `agents.show`, `agents.write`
<!-- /trust -->

- Trust is for exactly this folder, by its real path. The folder above, one inside of it, and a copy are others.
- It is kept outside of the folder, with the settings of the user: in `Tanda/ide` of `%APPDATA%`, in `~/.config/tanda/ide`, or in `~/Library/Application Support/Tanda/ide`. When that file cannot be read, nothing is trusted. **Nothing in a folder is ever read as a setting, a permission or the name of a program to start.**
- `trust.forget` stops everything that runs and forgets the permissions.

### Permissions

- The engine reads what the text declares with `needs`, compares it with what is remembered for this folder, and asks only for the rest, in `permissions.asked`. The run gets exactly the declared permissions and never more. `crates/host` checks each use again.
- Writing inside of the folder is asked too, once. Reading inside of it is not.
- `words` is one sentence in English and Spanish, made by the engine from the declaration. Names in it are quoted, and signs that turn or hide text are written as codes, so that a name cannot pretend to be a part of the sentence.
- `reach: "all"` is on every permission to start a program, because Tanda does not limit what that one does. The screen shows this as clearly as the name.
- "folder" is remembered for all programs of this folder, by kind and name. It is not bound to one file, because files change with every edit.

### Agents

What an agent gets from the IDE is small, and all of it is for reading.

- `agents.show` makes the change of the settings of one agent and shows it as a diff: `tanda mcp --ide` as a server, in the file of the project that this agent reads. `agents.write` takes the token of what was shown and writes exactly that, and only
  when the file is still the same. It also turns on the setting `agents`. A file that cannot be read stays as it is. All else in the file stays, but a file in JSON is laid out again.
- `tanda mcp --ide` has one tool more, `ide`. It says what is open and selected, the errors, the last run or plan, or the last tests. The screen says with `agents.look` what is open.
- **No agent talks to the engine.** While the setting `agents` is on, the engine writes these things to a file of the window, outside of the folder, which only this user can read. `tanda mcp --ide` reads it. Without the setting, and after the end, there
  is no such file. So there is no way back: an agent cannot save, run, allow or trust anything there. The text of a question and its token are never in it.
- What an agent runs with `tanda mcp` has the permissions of its own command line, not those of the IDE.

### The token

A yes counts only with the token of its question: 256 random bits, valid once, for exactly the text and the permissions that were asked about, until the call ends, the folder closes or trust is taken away.

- The engine gives it to the window, in `permissions.asked` and in the answer of `trust.ask`, and to nobody else. It is not in a log, a file, an argument, a variable or an answer to an agent.
- An agent has no connection to the engine. Whoever adds one makes a second table of calls, without `trust.*`, `permissions.*`, `terminal.*`, `agents.*` and `settings.set`, and does not share the pipe of the window. When an agent causes a question
  there, the question appears in the window, and the agent only learns the end.
- Programs that the engine starts do not inherit its pipes.

The screen does its part: the button that has the focus is always "no", a yes needs an action of its own that is not the key that started the run, and all text of the engine and of files is shown as text, never as HTML.

### What an attacker could try

**Somebody who gives you a folder**

| Tries | What stops it | What remains |
|---|---|---|
| To run something as soon as it is opened | Nothing runs without trust. No file in it is a setting, a task or a hook for the IDE | After you trust it, the shell of a terminal may do what your own shell settings do in a folder |
| To bring its own trust or permissions | Both are kept outside of it | If the folder that you open **is** the one with your settings, a file there is one of yours |
| A link or junction to your keys, exchanged at the right moment | The place that was really opened is checked, not the name | A hard link cannot be recognized: it is a file of the folder. Making one needs access to the same disk |
| A pipe or a device that never ends, a giant file, a million files | Only normal files, and the limits | A search of a very large folder takes time. It can be cancelled |
| A journal for undo that writes somewhere else | No undo without trust. Undo refuses places outside of the folder | In a trusted folder, a prepared journal can bring back any contents **inside** of it |
| A text that crashes the language server | It has no files, no network and no programs, and it can be started again | The help stops until then |
| Names that look like others, or that turn the direction of the text | `words` quotes and escapes them | A person can still believe a well-chosen name |
| To be trusted, because you trusted a folder at the same path | Nothing | Trust belongs to the path. Who can replace your folder can already change your files |

**A program that you run**

| Tries | What stops it | What remains |
|---|---|---|
| To do more than it declares | `crates/host` refuses it, and all files stay as they were | |
| To declare a lot and hope for a quick yes | Only what is missing is asked, one sentence for each, with the focus on "no" | A yes is a yes |
| To change after you were asked | The text that was asked about is the text that runs | |
| To use a permission that was remembered for another program | Nothing: "folder" means the folder | `git` allowed once for the folder is allowed for each later program there. "once" is the narrow answer |
| To do harm through a program that it may start | Nothing in Tanda. `reach: "all"` says so before | It can do all that your user can, also change the settings of the IDE and its permissions. The token does not protect from that |
| To write a program into the folder that you run later | It needs the permission to write | The next run asks for whatever else that one declares, unless it is remembered |
| To flood the window | Limits on what is printed and on unread output of a terminal | |
| To send signs to a terminal that change its title or the clipboard | The screen turns those off | |
| To stay alive after the end | Everything it started ends with it | A program that makes itself a service of the system. On Linux also one that leaves its session **and** clears its variables, because the engine finds them by a mark there |

**A page: code that got into an embedding window**

| Tries | What stops it | What remains |
|---|---|---|
| To come from the network | The content policy: no foreign scripts, no `eval`, no inline scripts. The screen makes no HTML from texts | |
| To open any folder of the disk | `folder.open` belongs to the adapter. The page can only cause the dialog, or open one of `recent` | It can read and change all files of the open folder and of the recent ones |
| To hide a forbidden call in an odd message | The adapter reads the JSON, compares `method` with the calls that the page may make, and writes the message **again** from what it read. It never searches in the text and never passes the line on as it came | |
| To give itself a program through the settings of an agent | `agents.write` writes only what the engine made: `tanda mcp --ide` | |
| To choose another program as the shell | `settings.set` takes only the id of a shell that the engine found | |
| To say yes by itself | **Nothing in this protocol.** A page that shows the questions also has their tokens | It can trust the folder, open a terminal, and so do all that your user can |
| To answer the calls of another page | One host, one process, one pipe for each window | |

So the page is as powerful as the person in front of it, and the token protects from agents and not from the page. A window that also shows foreign content answers the questions outside of the page: the adapter keeps `permissions.asked` and the answer of `trust.ask` for itself, shows a
dialog of the system with `words`, sends the answer, and refuses `trust.answer`, `permissions.answer` and `terminal.*` from the page. The screen needs no change for that: its call goes on, or ends with `E_DENIED`.

**An agent, or another program of the same user**

An agent that only has `tanda mcp --ide` cannot answer a question. An agent that has a shell of your user, also in a terminal of the IDE, can do everything that you can: start `tanda --allow-exec` itself, or write the file with the permissions. No token changes this.
Whoever needs that wall runs the agent as another user or in a container.

As for all limits of Tanda: nobody from outside has reviewed them. [SECURITY.md](../SECURITY.md)

## Where things are kept

One folder for each user, outside of all projects, that only this user can read: `%APPDATA%\Tanda\ide` on Windows, `$XDG_CONFIG_HOME/tanda/ide` or `~/.config/tanda/ide` on Linux, `~/Library/Application Support/Tanda/ide` on macOS. It has the settings, the recent
folders with their trust and permissions, the drafts, and what `files.remove` keeps. Files are replaced whole, so that a crash leaves the old or the new one. When one cannot be read, no folder is trusted and nothing is allowed.
Two windows at the same time read before they write and do not lose the changes of the other.

## Tests

```sh
cargo test -p tanda-ide                  # the wire, its checks, the end, the tokens, paths as text
cargo build -p tanda-cli                 # for the test that talks to the real server
cd editors/ide/ui && npm ci && npm test  # types, this page, the fake host, the wire, the server that loses its parent
```

`CHROMIUM=/path/to/chrome npm test` also opens the screen in that browser, without a window and with a strict content policy.

`fakeHost(options)` in `src/fake-host.js` returns `{ host, control }`. `host` keeps the rules of this page. With `control` a test changes files from outside, lets a call fail, kills the language server or the whole engine, and counts what still runs. What a program does is written down
in `options.programs`; nothing is really run. `dev/page.js` puts a screen with a fake host into a page.
