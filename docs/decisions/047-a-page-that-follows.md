# 047: A page that changes only where it is different, and that follows its source

**Status: accepted.** Builds on [025](025-wasm-and-ssr-framework.md) and [046](046-forms-and-state.md).

**Question.** An action gave HTML, and the script put it in place of the old part. The focus was lost, the text in other fields too, and what somebody had opened was closed. And whoever changed a view had to stop the server, start it and load the page again. What do other frameworks do about both, and what is the least that does it here?

## What others do

| | A change in the page | While writing |
|---|---|---|
| React, Vue | A copy of the page in memory is compared with the new one. Lists have a `key` | A module is replaced in the browser, and its state stays |
| Svelte | The compiler knows which text depends on which value | A component is replaced in the browser |
| htmx, Turbo | The part is replaced. Both can also compare the old and the new HTML | |
| Blazor Server | The copy is on the server, and the differences go over a WebSocket | `dotnet watch` |
| Razor Pages | By hand | `dotnet watch` |

## Decisions

1. **The browser compares the page itself with the HTML that comes back.** No copy on the server, which would cost memory for each visitor and a connection that stays open. No copy in the browser either. The script grew from 2.8 to 6.6 KB then, and is sent with each page.
2. **`id` or `data-key` says which rows are the same.** Without one, the names of the fields inside decide where only one element has them, and otherwise the order and the tag, as in the others.
3. **What was sent belongs to the answer, and what was typed since belongs to the person.** Both simple rules are wrong: when the server always wins, a letter is lost in each field where somebody goes on typing, and when the page always wins, a form does not get empty after it was sent.
4. **An answer that comes too late is left out.** Two quick clicks have two answers, on two connections.
5. **`--watch` runs the program in the same process and starts it again,** and does not put new code into one that runs. A server in Tanda starts in some milliseconds, and its state is in files or a database, so there is little to keep. A stop is the one of Ctrl+C: what was not saved is taken back.
6. **The page asks every 0.4 seconds.** A connection that stays open would need a WebSocket route in the program. This is only for one person at one computer.
7. **The files are looked at every 0.15 seconds** instead of asking the system for news, because that also works in containers, in WSL and on network drives.
8. **What a visitor must not read, the writer has to.** With `--watch` an error of a handler is in the page.
9. **`on:input` and `on:change` use the same way as a click.** A view could write them from the start, and the script did not hear them. It does now, with the same POST, so there is nothing new to protect. Typing waits for 0.3 s without a letter, with no setting for it. A field that is typed in has not been given to the server as a form has, so an answer that says nothing about its text leaves it; a box or a choice shows what the server says, because the server may refuse the change. What waits is sent before anything else that the person does, and the next request waits for its answer, so that the server has them in order. A password is left out, because half a password has no use and a whole one should go when the person says so. An element has one `on:` attribute, because the page could not tell which address belongs to which event.

## What it costs

- An element that a script of the page fills is emptied by an action, unless it has `data-tanda-keep`.
- What the program keeps in memory is gone after a new start.

## Not decided here

The script could come from an address of its own, and be sent once. Then a page would no longer be one file, which some programs write to a disk.
