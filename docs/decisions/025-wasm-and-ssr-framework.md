# 025: WebAssembly browser runtime and server-side component framework

**Status: proposed (Track 4).**

**Question.** Tanda already supports capability `import` declarations, route annotations (`@get`, `@post`, `@controller`), and a live HTTP/1.1 server (`web_serve`). To build interactive web applications in pure Tanda—both server-rendered with progressive enhancement and client-executed in the browser—we need:

1. A safe, typed, composable HTML component tree (`HtmlNode`) with built-in XSS escaping, progressive enhancement, and `@component` / `@page` / `@action` annotations.
2. A sandboxed `wasm32-unknown-unknown` browser runtime (`crates/wasm`, crate `tanda-wasm`) plus a `tanda wasm` CLI command that type-checks an app and emits a ready-to-serve browser bundle.

## Decisions

### 1. `HtmlNode` representation and pure SSR builtins

- `crates/core/src/types.rs` does not support recursive records (and the checker rejects self-referential structs with `C023`). Therefore `HtmlNode` is defined as a builtin named record backed by `Json`:
  - `struct HtmlNode { node: Json }`
  - This gives full compile-time type safety (components must return `HtmlNode`, `http_page` requires `HtmlNode`) with zero changes to `Type`, `Value`, native lowering, or the secondary checker/interpreter.
  - **Changed after 0.3.0:** the Json is the finished HTML of the node, as one text. It was a tree of maps before, which nothing ever read again, and making it took most of the time of a page. `el` now says what is wrong with a tag, at its own line, and `HtmlNode { node: "<b>x</b>" }` puts HTML in as it is, as a map with `escaped: true` did before. The numbers are in `bench/ssr`.
- Pure builtins in `crates/std/src/ssr.rs`:
  - `el(tag: Str, attrs: {Str: Str}, children: [HtmlNode]) -> HtmlNode`
  - `text(content: Str) -> HtmlNode` — escapes `<`, `>`, `&`, `"`, `'` immediately and marks the node as escaped.
  - `fragment(children: [HtmlNode]) -> HtmlNode`
  - `render_html(node: HtmlNode) -> Str`:
    - Validates safe tag names matching `^[a-zA-Z][a-zA-Z0-9-]*$`; invalid tags fail with `R001`.
    - Escapes attribute names and values (`&`, `<`, `>`, `"`, `'`), and escapes raw text nodes that were not created via `text()`.
    - Handles HTML5 void tags (`area`, `base`, `br`, `col`, `embed`, `hr`, `img`, `input`, `link`, `meta`, `param`, `source`, `track`, `wbr`) without closing tags or children.
    - Maps event shorthand attributes `"on:<event>"` (such as `"on:click"` and `"on:submit"`) to `data-tanda-action="<value>" data-tanda-event="<event>"`.
    - Enforces `MAX_LEVELS` nesting and `MAX_BYTES` output limits.
  - `http_html(status: Int, body: Str) -> HttpResponse` — returns `text/html; charset=utf-8` with validated HTTP status.
  - `http_page(title: Str, body: HtmlNode) -> HttpResponse` — wraps the rendered body in a full `<!DOCTYPE html>` document with clean minimal dark/light-aware CSS and a tiny inline progressive-enhancement `<script>`:
    - Intercepts `[data-tanda-action]` clicks and submits via `fetch()` `POST` (JSON payload from form inputs or `data-*` attributes).
    - Swaps the element matching `data-tanda-target`, else the nearest `[data-tanda-island]`, else `document.body` without full page reload.
    - Replaces the target element cleanly when the returned fragment shares the same `id` or `data-tanda-island`; otherwise updates `innerHTML`.
    - Degrades gracefully to standard HTML `<form>` submission when JavaScript is unavailable.

### 2. Component and page annotations

- `@component` on `fn`: takes no arguments; return type must be `HtmlNode` (`C023` otherwise).
- `@page("/path")` on `fn`: registers a `GET` route. Takes `()` or `(HttpRequest)` and returns `HttpResponse` or `HtmlNode` (automatically wrapped with `http_page`).
- `@action("/path")` on `fn`: registers a `POST` route. Takes `()` or `(HttpRequest)` and returns `HttpResponse` or `HtmlNode` (automatically wrapped with `http_html(200, render_html(node))`).
- Both `@page` and `@action` validate that the path starts with `/`, honor `@controller("/prefix")`, and reject duplicates with `C011`.
- `hir::Route` records `wrap: RouteWrap` (`None`, `Page`, `Action`) so `tanda-vm::web` performs auto-wrapping only for `@page` and `@action` without changing `@get` / `@post` semantics.

### 3. Browser WebAssembly runtime (`crates/wasm` / `tanda-wasm`)

- Note: the workspace already uses `crates/web` (`tanda-web`) for HTTP/1.1 and WebSocket protocol handling, so the browser runtime crate lives in `crates/wasm` (`tanda-wasm`, `crate-type = ["cdylib", "rlib"]`).
- Depends only on `tanda-core`, `tanda-syntax`, `tanda-check`, `tanda-vm`, `tanda-std`, and `serde_json` — zero OS, thread, or socket dependencies.
- Uses a sandboxed in-memory `WasmHost`: denies disk/network/exec/env/listen/lib effects with `R011`, captures `print` output, supports all pure builtins including SSR (`el`, `text`, `fragment`, `render_html`, `http_html`, `http_page`), and disables wall-clock timers (`seconds: None`) in favor of deterministic `steps` limits because `wasm32-unknown-unknown` has no `std::time::Instant`.
- `tanda-vm` runs deep programs inline on `wasm32` (no `std::thread::scope`), and `tanda-std`'s `now()` returns `0` on `wasm32`.
- C-ABI exports (packed `(ptr as u64) << 32 | len as u64` UTF-8 JSON responses):
  - `tanda_alloc(len) -> *mut u8`
  - `tanda_free(ptr, len)`
  - `tanda_check(src_ptr, src_len) -> u64`
  - `tanda_run(src_ptr, src_len) -> u64`
  - `tanda_call(src_ptr, src_len, fn_ptr, fn_len, args_ptr, args_len) -> u64`
- Responses are `{ ok, value, output, html?, error? }`. When a returned value is an `HtmlNode`, `html` contains the rendered HTML automatically.

### 4. `tanda wasm` CLI command

- `tanda wasm <file.tanda> -o <out_dir> [--runtime <path>]`
- Type-checks `<file.tanda>` first and exits with code 2 and diagnostics if invalid.
- Copies `tanda.wasm` from `--runtime`, `TANDA_WASM`, or next to the `tanda` binary (`tanda.wasm` / `tanda_wasm.wasm`).
- Writes `app.tanda`, `tanda.wasm`, `tanda-browser.js` (ESM SDK exporting `loadTanda(wasmUrl)` with `check`, `run`, `call`, `mount`), and `index.html`.
- `mount(el, src, fnName, initialState)` renders Tanda `HtmlNode` output into `el` and delegates `[data-tanda-click]` and `[data-tanda-input]` events back into Tanda functions inside WebAssembly.

### 5. MCP description limit

- Adding `HtmlNode` and the 6 SSR builtins keeps the MCP tool description strictly below the 2,900-character limit by tightening prose in `crates/cli/src/tool.txt` without raising the limit.

## Trade-offs and limitations

- `HtmlNode` holds text and no tree, so a program cannot change a node after it was made; deeply dynamic attribute maps are validated when the node is made rather than statically checked against an HTML schema.
- `tanda-wasm` compiles and executes the Tanda source at call time inside WASM (no separate precompiled bytecode bundle yet).
- On `wasm32-unknown-unknown`, `now()` returns `0` because the standard library has no system clock without WASI or JS imports; wall-clock limits are replaced by deterministic step limits.
- Client-side hydration re-renders the mounted container via `innerHTML` rather than performing a fine-grained DOM diff.
