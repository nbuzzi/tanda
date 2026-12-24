# The program: Tanda IDE

A window for Windows and Linux with the engine of [`crates/ide`](../../../crates/ide) as a library and the screen of [`../ui`](../ui), made with Tauri 2. [docs/ide-host.md](../../../docs/ide-host.md) says what a window has to take care of, and
[docs/releasing.md](../../../docs/releasing.md) how the packages are built.

| File | What |
|---|---|
| `src/main.rs` | the window, the calls of the page, the end |
| `src/place.rs` | what `tanda-ide FOLDER` and `tanda-ide FILE` mean |
| `src/places.rs` | where the window keeps its things, and where the command `tanda` is |
| `src/frame.rs` | size and place of the window, kept for the next time |
| `page/` | the page: it joins the screen and the engine, and takes away what a browser does by itself |
| `capabilities/`, `build.rs` | the page may call our own commands and nothing of Tauri |
| `installer/` | the question about `.tanda` files on Windows, the kind of file on Linux |
| `build.mjs`, `windows.ps1`, `linux.sh` | the packages, in `out/` |
| `test/` | drives the built program |

It is a workspace of its own, so that nobody needs the libraries of a window to build the language.

## How it behaves

- `tanda-ide FOLDER` opens a folder. `tanda-ide FILE` opens the file in the closest folder that was open before and has it, or else in the folder that it is in.
- There is one window. A second start shows its folder or file there. Unsaved text of the first folder is kept and comes back with it.
- Closing asks when something is not saved or a program runs. A page that does not answer within 3 seconds cannot keep the window open.
- Settings, trust and unsaved text are where `docs/ide-host.md` says. Size of the window and the data of the browser inside are in `%LOCALAPPDATA%\Tanda\window`, or in `~/.local/share/tanda/window`. **Portable:** when there
  is a folder `data` beside the program, all of it is there.
- The command `tanda` is beside the program. It is the language server, and what agents start. An AppImage is at another place each time, so it copies `tanda` to `~/.local/share/tanda/window/bin`.
- An AppImage has variables for its own libraries. The terminal, and programs that a Tanda program starts, get theirs without them (`crates/host/src/appimage.rs`).
- The page has a strict content policy, with Trusted Types. It cannot go to another address, open windows or download.

## Tests

```sh
cargo test                                               # after a build: Tauri wants dist/ and bin/ to be there
PROGRAM=path/of/tanda-ide PICTURES=folder node --test test/app.test.mjs   # Windows, needs Python: on a desktop that nobody sees
./linux.sh bash test/linux.sh                            # Linux: the AppImage, in the container of the build, with Xvfb
./linux.sh bash test/linux.sh deb                        # the program of the .deb
```

The second one starts the built program with a place of its own for settings, and does what a person does: open, edit, plan, run, undo, tests, terminal, a second start, the dialog for folders, closing, and being killed. It also measures the start and the
memory.

**What was tried (2026-12-24).** Windows: all of it, with the portable package. The installer was built and never run, so its question about `.tanda` files is not tried. Linux: the packages were built, and the AppImage opened a folder,
took and saved text, and showed another folder after a second start. Plan, run, undo, tests, terminal, the dialog and closing are not tried there yet, nor is the `.deb`. The two `linux.sh` lines above do that.
