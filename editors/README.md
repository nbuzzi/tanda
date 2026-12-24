# Tanda in editors

`tanda lsp` is a language server on stdin and stdout, for every editor that speaks LSP: mistakes with repairs, completion, hover, signatures,
definition, references, renaming, highlights, outline, folding, colors by meaning, types after names, formatting. It reads only the text that the
editor sends, writes no file, starts nothing and uses no network.

| Editor | State |
|---|---|
| VS Code | [`vscode/`](vscode): tested in 1.149.0 on Windows, and in 1.101.0 and 1.151.1 on Linux |
| Cursor and other editors made from VS Code | the same `.vsix`: tested in VSCodium 1.143 on Linux; **not tested** in Cursor |
| Neovim, Helix, Emacs, Sublime Text | settings below; **not tested** |

An editor that wants buttons to run programs sends `{"lenses": true}` as `initializationOptions` and has the commands `tanda.run`, `tanda.plan` and
`tanda.test`, each with the address of the file. `tanda.test` gets the name of a test as a second argument when it is about one. Without that option
the server offers no buttons. They and the names of repairs are in Spanish when the `locale` of the editor begins with `es`.

The request `tanda/tests` with `{"text": "..."}` is not part of LSP. It gives the tests of a text, `[{"name", "range"}]`, also of a file that is not
open. Then `tanda --json test FILE --only NAME` runs one. For a list of problems, `--file-names` puts `FILE:LINE:COLUMN:` before each error.

The colors come from one grammar for TextMate, [`site/grammar/tanda.tmLanguage.json`](../site/grammar/tanda.tmLanguage.json). The site uses it, and the
extension copies it when it is built. There is no grammar for Tree-sitter, so Neovim, Helix and Emacs show no colors yet.

## Neovim 0.11 or newer (not tested)

```lua
vim.filetype.add({ extension = { tanda = "tanda" } })
vim.lsp.config("tanda", { cmd = { "tanda", "lsp" }, filetypes = { "tanda" }, root_markers = { ".git" } })
vim.lsp.enable("tanda")
```

## Helix (not tested)

In `languages.toml`:

```toml
[language-server.tanda]
command = "tanda"
args = ["lsp"]

[[language]]
name = "tanda"
scope = "source.tanda"
file-types = ["tanda"]
comment-token = "//"
language-servers = ["tanda"]
```

## Emacs 29 or newer, with Eglot (not tested)

```elisp
(define-derived-mode tanda-mode prog-mode "Tanda" (setq-local comment-start "// "))
(add-to-list 'auto-mode-alist '("\\.tanda\\'" . tanda-mode))
(with-eval-after-load 'eglot (add-to-list 'eglot-server-programs '(tanda-mode . ("tanda" "lsp"))))
```

## Sublime Text with the package LSP (not tested)

Put the grammar into `Packages/User`, and this into the settings of LSP:

```json
{ "clients": { "tanda": { "enabled": true, "command": ["tanda", "lsp"], "selector": "source.tanda" } } }
```
