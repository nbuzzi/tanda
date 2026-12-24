# What would make the language server simpler

It works without these. None of them was built.

| Where | Smallest addition | What it replaces |
|---|---|---|
| `tanda-check` | `pub fn types(program, source) -> (Vec<(Span, Type)>, Vec<Diag>)`: the types it knows, also when there are mistakes | `types.rs` takes each mistake out of the tree and checks again until the rest passes |
| `tanda-check` | the type of a place (`Place` in `hir`) and of the variables in a pattern | working out the types of patterns a second time in `names.rs` |
| `tanda-syntax` | the tree together with the errors, with an "unfinished" expression where something is missing | `mend.rs` puts in what the message says is missing and reads again |
| `tanda-syntax` | the number of messages as a parameter, now `MAX_ERRORS` | reading again to find the others |

`mend.rs` knows how some messages of the parser begin ("expected a value"). When those words change, the server still works, but leaves out the
whole line. The test `what_is_missing_is_put_in` finds it.
