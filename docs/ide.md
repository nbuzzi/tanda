# The Tanda IDE: plan

The language server, the VS Code extension, the engine with its contract ([ide-host.md](ide-host.md)), the screen, and the program for Windows and Linux ([editors/ide/app](../editors/ide/app)) exist. The rest does not. This page says what is built, in which order, and when a part counts as done, so that anybody can take the next part.

Decision of the owner (2026-12-23): the IDE is a program of its own. The same IDE is also a page inside of labctl, his desktop program for working with agents.

It comes third: first the language is published, then it compiles to code for the processor, then the IDE. The language server and the VS Code extension do not wait for that.

## One IDE, two windows

It is written once. The program and labctl only put a window around it.

| Part | Folder | What it is |
|---|---|---|
| Language server | `crates/lsp` | Errors, completion, types, rename. Every editor uses this one |
| Debugger | `crates/dap` | Debug Adapter Protocol over hooks in `crates/vm`. Design in `editors/DEBUGGER.md` |
| Engine | `crates/ide` | Files, runs, terminals, the two servers above, permissions. A Rust library that knows nothing of windows |
| Screen | `editors/ide/ui` | The interface, as plain web code: `mount(element, host)` returns `{ open, focus, leave, dispose }` |
| Program | `editors/ide/app` | A small Tauri 2 window: the engine, the screen and nothing else |
| labctl | in its own repository | One page that calls `mount`, and an adapter from its commands to the engine |

Rules that keep both windows possible:
- The screen reaches the computer only through `host`, an object with a handful of functions (files, run, server messages, terminal, settings). No Tauri call inside of the screen.
- It works under a strict content policy: no code from the network, no inline scripts, no `eval`, no web workers needed. This decides the text editor: CodeMirror 6, not Monaco, which wants workers.
- It takes colors, fonts and text size from CSS variables of the window around it, and brings its own light and dark values for the program.
- It touches nothing outside of its element: no global keys, no global styles, more than one at a time.
- labctl uses a fixed version of the library, never a path on somebody's disk.
- **The page in labctl belongs into the new window of labctl.** The frame is on the branch `feat/v0.13-window` of its repository since 2026-12-23. The branch `feat/tanda-page` starts there, not at an older branch and not at `main`. `git fetch` first and take in what is new.
  Inside of `register(app)`: `app.panels.push({ id: "tanda", title: t("Tanda"), label: t("Tanda"), icon: ICON, wide: true, render })`. The page opens in the center and appears in the list "More" by itself. A card at the right is possible: `app.contextCards.push({ id, title, order, draw(project) { return { print, nodes } } })`, or null for none.
  `desktop/SUITE.md`, "Regions of the window", explains both. The page has files of its own only, `features/tanda*` and `src-tauri/src/tanda.rs`, and the lines in `main.js` and `main.rs` that load them. `layout.js`, `sidebar.js` and `features/editor*` belong to another session.
- labctl is called Briareo for people since 2026-12-23. Text that somebody reads says Briareo; the command, folders, `LABCTL_*` variables, branches and marks such as `[labctl ...]` stay labctl. The folder `desktop/`, the CSS variables and `questions::ask` stay. The editor of labctl is not part of this: it uses `tanda lsp` on its own.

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
- It brings no model, no account and no key. It works with the agent that the user already has. Before choosing how a chat is connected, read the current official documentation of each agent; labctl already has a chat, so there it is not shown twice.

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
| 5. Page in labctl | 2 and 3, and the new window layout of labctl | the same tests of the screen pass there, and closing the page leaves nothing running |
| 6. Debugger | hooks in the machine | a program that does not use it is not slower, and this is measured |

Steps 2 and 3 can go side by side once `host` is written down. Steps 4 and 5 too. The hooks of step 6 change `crates/vm`, so nobody else works there at that moment.

## Left out on purpose

A marketplace for extensions, editing by several people at once, remote computers, and support for other languages beyond colors. VS Code does these well, and Tanda works there too.
