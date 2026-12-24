# The screen of the IDE

Plain web code: `mount(element, host, options)` returns `{ open, focus, dispose }`. [docs/ide-host.md](../../../docs/ide-host.md) says what a host is, and `src/host.d.ts` has all of its types.

Today the screen opens one file, edits it and saves it. The tree of files, tabs, search, runs, permissions and the terminal are not built.

| File | What |
|---|---|
| `src/ide.ts`, `src/ide.css` | the screen |
| `src/wire.js` | a host from lines of JSON, for windows that start `tanda ide-server` |
| `src/fake-host.js` | a host without a computer, for tests |
| `src/calls.js` | what those two share |
| `dev/` | a page with the screen and a fake host |

```sh
npm ci
npm test                                  # types, build, tests. Node 22.14 or newer
CHROMIUM=/path/to/chrome npm test         # also in a browser without a window; PICTURES=folder keeps a picture
```

The only library is CodeMirror 6, with esbuild to put the files together. All versions are exact.
