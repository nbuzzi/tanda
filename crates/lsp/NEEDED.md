# What the language server needs from the other parts

## 1. The command `tanda lsp`

Tried on a copy of the workspace: it builds, the tests of `tanda-cli` pass, and VS Code works with it.

`Cargo.toml`, next to the other crates (the workspace already has `crates/lsp` as a member):

```toml
tanda-lsp = { path = "crates/lsp" }
```

`crates/cli/Cargo.toml`, under `[dependencies]`:

```toml
tanda-lsp.workspace = true
```

```diff
--- a/crates/cli/src/args.rs
+++ b/crates/cli/src/args.rs
@@ enum Command
     Mcp,
+    Lsp,
@@
-const COMMANDS: &[&str] = &["check", "test", "plan", "undo", "guide", "builtins", "mcp", "help"];
+const COMMANDS: &[&str] = &["check", "test", "plan", "undo", "guide", "builtins", "mcp", "lsp", "help"];
@@ USAGE
 tanda mcp              serve the tools 'tanda' and 'tanda_undo' over stdio
+tanda lsp              serve an editor over stdio (Language Server Protocol)
@@ fn parse
         "mcp" => Command::Mcp,
+        "lsp" => Command::Lsp,
@@ fn finds_the_command
+        assert_eq!(read(&["lsp"]).unwrap().0, Command::Lsp);
--- a/crates/cli/src/main.rs
+++ b/crates/cli/src/main.rs
@@ fn start
         Command::Undo => return undo(&set),
+        Command::Lsp => return tanda_lsp::serve(std::io::stdin(), std::io::stdout()).map_err(|e| Stop(1, e.to_string())),
```

`serve` gives the exit code that the protocol asks for. It must not get a locked stdin: one thread of the server reads it.

## 2. What would make the server simpler

The server works without these. They are proposals: none was built.

| Where | Smallest addition | What it replaces |
|---|---|---|
| `tanda-check` | `pub fn types(program, source) -> (Vec<(Span, Type)>, Vec<Diag>)`: the types it knows, also when there are mistakes | `types.rs` takes each mistake out of the tree and checks again until the rest passes |
| `tanda-check` | the number of messages as a parameter, now `const MOST: usize = 10` | checking each function alone when there are 10 messages |
| `tanda-check` | the type of a place (`Place` in `hir`) and of the variables in a pattern | working out the types of patterns a second time in `names.rs` |
| `tanda-syntax` | the tree together with the errors, with an "unfinished" expression where something is missing | `mend.rs` puts in what the message says is missing and reads again |
| `tanda-syntax` | the number of messages as a parameter, now `MAX_ERRORS` | reading again to find the others |
| `tanda-cli` | the name of the file in a printed error, `a.tanda:2:17: C020 ...`, at least with an option | a problem matcher of VS Code has to have the file, so there is none now |
| `tanda-cli` | `tanda test FILE --only "NAME"` | the button above one test runs all tests of the file |

`mend.rs` knows how some messages of the parser begin ("expected a value"). When those words change, the server still works, but leaves out the
whole line. The test `what_is_missing_is_put_in` finds it.
