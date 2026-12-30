# Tanda for VS Code

For programs in [Tanda](https://tandalang.dev), files that end in `.tanda`, and their views, `.tanda.html`.

- Mistakes while you type, with their repair as a quick fix.
- Completion, help under the mouse, signatures, definition, references, renaming, outline.
- **Run**, **Show plan** and **Run test** above programs and tests, and the command **Tanda: Undo the Last Run**.
- Views: colors, snippets, a link to each used file, and their mistakes when they are opened and saved. For those it starts `tanda check`, because the
  language server reads no other files.
- **Tanda: Run This File Again After Each Change** starts `tanda --watch`.
- The settings `tanda.native` and `tanda.workers` run with `--native` and, for a server, `--workers N`. The terminal shows both.
- Agents in VS Code can use `tanda mcp`, one server for each open folder.

It needs the program `tanda`: [how to install it](https://tandalang.dev/install/). When it is not in `PATH`, set `tanda.path` in your user settings.

## What a program may do

A run gets the folder of the project and nothing else, as in a terminal. It can write there, and **Undo the Last Run** takes that back. To allow more,
use the settings `tanda.permissions.exec`, `.net`, `.env`, `.read` and `.write`. To allow less, use `tanda.permissions.readOnly`. The terminal shows the
whole command with its permissions. The server for agents gets the same permissions.

A folder can bring its own settings for permissions, and they count once you trust it. The path of the program can only be set by you.
In a folder that you do not trust nothing is started: there are only colors and snippets.

## Build it

```sh
npm ci
npm test
npm run package
```

`build.mjs` copies the grammars and the logo from `site/`. They are not kept here, so change them there. `icon.png` was drawn once from the same logo.
`npm run test:editor` starts a real VS Code: it needs a screen and `TANDA=/path/of/tanda`.
