# The Tanda IDE: plan

The language server, the VS Code extension, the engine with its contract ([ide-host.md](ide-host.md)), the screen, and the program for Windows and Linux ([editors/ide/app](../editors/ide/app)) exist. The rest does not. This page says what is built, in which order, and when a part counts as done, so that anybody can take the next part.

Decision of the owner (2026-12-23): the IDE is a program of its own. The same IDE can also be embedded as a page inside another desktop application or workspace host.

It comes third: first the language is published, then it compiles to code for the processor, then the IDE. The language server and the VS Code extension do not wait for that.

## One IDE, two windows

It is written once. The standalone program and any host application only put a window around it.

| Part | Folder | What it is |
|---|---|---|
| Language server | `crates/lsp` | Errors, completion, types, rename. Every editor uses this one |
| Debugger | `crates/dap` | Debug Adapter Protocol over hooks in `crates/vm`. Design in `editors/DEBUGGER.md` |
| Engine | `crates/ide` | Files, runs, terminals, the two servers above, permissions. A Rust library that knows nothing of windows |
| Screen | `editors/ide/ui` | The interface, as plain web code: `mount(element, host)` returns `{ open, focus, leave, dispose }` |
| Program | `editors/ide/app` | A small Tauri 2 window: the engine, the screen and nothing else |
| Host app | in its own repository | One page that calls `mount`, and an adapter from its commands to the engine |

Rules that keep both windows possible:
- The screen reaches the computer only through `host`, an object with a handful of functions (files, run, server messages, terminal, settings). No Tauri call inside of the screen.
- It works under a strict content policy: no code from the network, no inline scripts, no `eval`, no web workers needed. This decides the text editor: CodeMirror 6, not Monaco, which wants workers.
- It takes colors, fonts and text size from CSS variables of the window around it, and brings its own light and dark values for the program.
- It touches nothing outside of its element: no global keys, no global styles, more than one at a time.
- A host application uses a fixed version of the library, never a path on somebody's disk.
- Keep the host integration isolated in its own panel module and native adapter, communicating solely through the `host` contract and CSS variables. An external editor that only needs diagnostics and completion can call `tanda lsp` directly.

## What the first version does

1. Opens a folder. Tree of files, tabs, search in all files, unsaved changes kept after a crash.
2. Edits `.tanda` with everything the language server gives, and other files with colors.
3. **Plan, run, undo.** Plan shows the changes of every file side by side and writes nothing. Run asks for exactly the permissions that the program declares, says them in words, and remembers them for that folder only. Undo takes back the last run.
4. Runs tests, with the result beside each one.
5. Terminal.
6. Works on Windows and Linux. macOS when somebody can test it.

Second version: the debugger (stop at a line, step, see variables), building a program into one file when the language can do that, and changes of Git.

## Agents

An agent uses the same IDE as the person, not a copy of it.

- `tanda mcp` is offered to the agents of the user with one click, and the settings that it writes are shown first. The engine does this for Claude Code, Codex, Cursor and VS Code.
- Not built yet: what an agent wants to change arrives as a plan: the person sees the differences and accepts all, some files, or none. An automatic mode is a choice for each folder, off at the start.
- The IDE itself offers a few tools to an agent: open file and selection, current errors, last run, last test result. Reading only, and only when the user turned it on: `tanda mcp --ide`.
- It brings no model, no account and no key. It works with the agent that the user already has. Before choosing how a chat is connected, read the current official documentation of each agent; a host app that already has a chat does not show it twice.

## Safety

- A folder is not trusted when it is opened for the first time: nothing runs, and no setting inside of it chooses a program.
- Permissions are decided in the engine, never in the screen, and an agent cannot give them to itself.
- No telemetry. No request to the network that the user did not start.

## Order

| Step | Needs | Done when |
|---|---|---|
| 1. Language server and VS Code | the parts of the language joined | its tests drive it with real messages, also with broken text |
| 2. Engine and `host` | step 1 | tests cover files, runs, permissions and a server that dies. They do, on Windows and Linux |
| 3. Screen | the shape of `host`, with a fake one | it can be used by keyboard alone, in English and Spanish, at 700 px and with text at 150 % |
| 4. Program | 2 and 3 | a person installs it on a clean Windows and a clean Linux, opens a folder and runs a program |
| 5. Embedded page | 2 and 3, and the host window layout | the same tests of the screen pass there, and closing the page leaves nothing running |
| 6. Debugger | hooks in the machine | a program that does not use it is not slower, and this is measured |

Steps 2 and 3 can go side by side once `host` is written down. Steps 4 and 5 too. The hooks of step 6 change `crates/vm`, so nobody else works there at that moment.

## Left out on purpose

A marketplace for extensions, editing by several people at once, remote computers, and support for other languages beyond colors. VS Code does these well, and Tanda works there too.
