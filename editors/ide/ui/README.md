# The screen of the IDE

Plain web code: `mount(element, host, options)` returns `{ open, focus, leave, dispose }`. [docs/ide-host.md](../../../docs/ide-host.md) says what a host is, and `src/host.d.ts` has all of its types.

It has the tree of files, tabs, quick open, a list of commands, search in all files, an editor with everything that `tanda lsp` offers, colors for other files, plan with the differences side by side and a choice of files, run,
undo, tests, terminal, problems, settings, a first screen with examples, and a tour. In English and Spanish, light and dark, by keyboard alone. What the engine does not list in `about.methods` is not shown.

`npm run build` writes to `dist/`:

| File | What |
|---|---|
| `ide.js` | the screen, one ES module with all of its styles |
| `ide.css` | the fonts of the brand. Optional: without it the screen takes the fonts of the system. The page needs `font-src data:` for it |
| `wire.js` | a host from lines of JSON, for windows that start `tanda ide-server` |
| `LICENSES.txt` | of all libraries and fonts inside of them. It goes where they go |

The page needs no `'unsafe-inline'` and no `'unsafe-eval'`. `element` needs a height. The window may set these CSS variables: `--ide-back`, `--ide-text`, `--ide-soft`, `--ide-line`, `--ide-accent`, `--ide-on-accent`, `--ide-font`,
`--ide-code`, `--ide-size`. Light or dark comes from its `color-scheme`, unless the person chose one in the settings.

## Where things are

| File in `src/` | What |
|---|---|
| `ide.ts`, `ide.css` | `mount`, the frame around the parts, the look |
| `app.ts` | what all parts share. A part draws itself from what is true now, after `app.draw()` |
| `commands.ts` | everything that can be done, with its name and key. Menus, the list and the keyboard read this one table |
| `docs.ts`, `editor.ts`, `languages.ts` | open files, drafts and conflicts; the editor; colors |
| `server.ts` | the client of the language server |
| `programs.ts`, `changes.ts`, `diff.ts` | plan, run, test, undo; their differences; writing only some files of a plan |
| `side.ts`, `panel.ts`, `terminals.ts`, `pages.ts`, `layers.ts` | the parts that one sees |
| `words.ts`, `examples.ts` | all texts and examples, in both languages |
| `dom.ts`, `rich.ts` | making elements. Text from outside only ever becomes text |
| `calls.js`, `wire.js`, `fake-host.js` | hosts, and what they share |
| `sheets.js` | lets xterm.js work under a strict content policy; `build.mjs` puts it in |

## Tests

```sh
npm ci
npm test                                  # types, build, tests. Node 22.14 or newer
CHROMIUM=/path/to/chrome npm test         # also in a browser without a window, with axe
TANDA=/path/to/tanda npm test             # another tanda than ../../../target/debug
CHROMIUM=... PICTURES=folder node --experimental-strip-types test/pictures.mjs
```

The tests in the browser are skipped without `CHROMIUM`, and the ones with a real `tanda` without that program. All versions of libraries are exact.
