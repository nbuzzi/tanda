# Tanda for VS Code

For programs in [Tanda](https://tandalang.dev), files that end in `.tanda`. [En español](#en-español)

- Mistakes while you type, with their repair behind the light bulb.
- Completion, help under the mouse, signatures, definition, references, renaming, outline, folding.
- Colors by meaning, and the types that you did not write, in gray.
- Formatting, also on save when you turn on `editor.formatOnSave`.
- **Run**, **Show plan** and **Run test** above programs and tests, and the command **Tanda: Undo the Last Run**.
- All tests in the test view, with the failed line marked.
- Tasks of the type `tanda`, with their errors in the list of problems.
- Agents in VS Code can use `tanda mcp`, one server for each open folder.

## Begin

The extension needs the program `tanda`: [how to install it](https://tandalang.dev/install/). It looks in `PATH` and in the folder of `cargo install`. When it is
somewhere else, write the full path into `tanda.path` in your user settings.

The command **Tanda: Open the First Steps** goes from there to a program that you plan, run and undo.

## What a program may do

A run gets the folder of the project and nothing else, as in a terminal. It can write there, and **Undo the Last Run** takes that back. The terminal shows the whole
command with its permissions.

| Setting | Allows |
|---|---|
| `tanda.permissions.exec` | starting programs, such as `git` |
| `tanda.permissions.net` | asking hosts, such as `api.github.com` |
| `tanda.permissions.env` | reading environment variables |
| `tanda.permissions.read`, `tanda.permissions.write` | more folders |
| `tanda.permissions.readOnly` | writing nothing |

Tests, tasks and the server for agents get the same permissions. A folder can bring its own settings for them, and they count once you trust it. The path of the program can
only be set by you. In a folder that you do not trust nothing is started: there are only colors and snippets.

## Other settings

| Setting | Does |
|---|---|
| `tanda.inlayHints.types` | shows types that are not written; on at the start |
| `tanda.codeLens` | shows the buttons above programs and tests; on at the start |

## A task

In `.vscode/tasks.json`:

```json
{
  "version": "2.0.0",
  "tasks": [{ "label": "report", "type": "tanda", "command": "run", "file": "tools/report.tanda" }]
}
```

`command` is `run`, `plan`, `check` or `test`. With `test`, `only` takes a list of names.

## When something does not work

- With a `.tanda` file open, the braces `{}` in the bar at the bottom show the version of `tanda` and its path, or what is wrong, and start it again.
- On Windows a program that runs cannot be replaced. Use **Tanda: Stop the Language Server** before you install another `tanda`, and **Tanda: Restart the Language Server** after.
- Messages about a program are in English, in every language of the editor.

There is no debugger.

## En español

Con el editor en español, los comandos, los botones, la configuración, los snippets y los primeros pasos están en español. Los mensajes sobre un programa están en inglés.

La extensión necesita el programa `tanda`: [cómo instalarlo](https://tandalang.dev/es/install/). Si no lo encuentra, escribí su ruta completa en la opción `tanda.path`.
Después, el comando **Tanda: Abrir los primeros pasos** te lleva hasta un programa que podés mirar antes de ejecutarlo, y deshacer después.

Un programa solo puede usar la carpeta del proyecto, salvo que permitas más con las opciones `tanda.permissions`. En una carpeta en la que no confiás no se inicia nada.

## Build it

```sh
npm ci
npm test
npm run package
```

The last one writes `dist/tanda.vsix`; install it with `code --install-extension dist/tanda.vsix`. With `TANDA=/path/of/tanda`, `npm test` also runs the programs that the
extension brings. `npm run test:editor` starts a real VS Code with folders of its own: it needs a screen and `TANDA`. On Linux without a screen, `test/linux.sh` uses `xvfb-run`.

`build.mjs` copies the grammar and the logo from `site/`. They are not kept here, so change them there. `icon.png` was drawn once from the same logo.
