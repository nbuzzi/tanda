# 023: Imports, annotations, live REST server, and Windows services

**Status: proposed (Slice D1).**

**Question.** Tanda programs written for servers, daemons, and system tools want explicit capability declarations (`import web;`), declarative metadata on functions and types (`@controller("/api/users")`, `@get("/:id")`, `@service("MyService")`), a built-in HTTP/1.1 REST server powered by `tanda-web`, and a real Windows Service runtime with a clean console fallback. How do these fit into Tanda without breaking existing programs or inflating the MCP tool prompt?

## Decisions

### 1. Module `import` declarations

- Syntax: `import web;` or `import web, socket, service;` at top level (optional trailing `;`, matching `needs`).
- Known capability modules: `web`, `socket`, `service`, `window`, `audio`, `gl`, `ffi`, `fs`, `http`, `json`, `csv`, `time`.
- Checked at compile time in `tanda-check`: an unknown module produces `C010` with the closest match suggestion and automatic `fix`.
- 100% backwards compatible: existing `use "file.tanda";` and global builtins continue to work without requiring `import`.

### 2. Annotations (`@name` and `@name("arg", ...)`)

- Lexed with `@` (`Tok::At`).
- Attached immediately before `fn`, `struct`, or `enum` declarations.
- Arguments are zero or more string literals (e.g. `@api`, `@controller("/api/users")`, `@get("/:id")`, `@service("MyService")`).
- Validated in `tanda-check`:
  - HTTP route annotations: `@get`, `@post`, `@put`, `@patch`, `@delete`, `@head`, `@options`, `@ws`. Must be on `fn`, take exactly 1 string argument starting with `/`.
  - `@controller("/prefix")`: valid on `struct` or `fn`; takes exactly 1 string argument starting with `/`. On `fn`, it prefixes that function's HTTP route path.
  - `@api`: marker annotation, 0 arguments, valid on `fn`, `struct`, `enum`.
  - `@service("Name")`: 1 non-empty string argument, valid on `fn` or `struct`.
  - HTTP route handlers (`@get`..`@options`) must have signature `fn(HttpRequest) -> HttpResponse` or `fn() -> HttpResponse`.
  - WebSocket route handlers (`@ws`) must have signature `fn(WebSocket) -> ()`.
  - Duplicate routes (same HTTP method or `WS`, and normalized path) are rejected with `C011`.
- Preserved in HIR (`hir::Func::attrs`, `hir::Program::routes`) and compiled into route metadata on `tanda_vm::Code`.

### 3. Live REST server (`web_serve`)

- Builtin records:
  - `HttpRequest { method: Str, path: Str, body: Str, query: {Str: Str}, headers: {Str: Str}, params: {Str: Str} }`
  - `HttpResponse { status: Int, body: Str, headers: {Str: Str} }`
- Pure helpers (in `tanda-std`):
  - `http_json(status, value) -> HttpResponse`
  - `http_text(status, text) -> HttpResponse`
  - `http_html(status, html) -> HttpResponse`
  - `http_response(status, body, headers) -> HttpResponse`
  - `http_cors(res, origin) -> HttpResponse`
  - `mime_type(path) -> Str`
- WebSocket handle & methods (`WebSocket` in `core::open::KINDS`, machine builtins in `tanda-vm`):
  - `ws.recv() -> Option<Str>` (handles Ping/Pong and Close frames automatically, validates UTF-8 and step/time limits)
  - `ws.send(msg)` (sends a text frame)
  - `ws.close()` (sends close frame 1000 and closes underlying TCP socket)
- Server builtin (`Run::Machine` in `tanda-vm`, reusing `tanda-web` protocol parsing/routing/serialization and the `Host` socket builtins):
  - `web_serve(addr)`: binds `addr` via `host.call("listen", ...)`, enforcing `needs listen(...)`, `--allow-listen`, and `--plan`.
  - Prints `listening http://<host>:<port>` upon binding so callers and tests know the actual bound address (including port `0`).
  - Converts `:param` segments in route annotations to `tanda-web`'s `{param}` syntax while also accepting `{param}` and `{rest...}`.
  - Extracts path params, decoded query params, request headers, and body into `HttpRequest`.
  - Answers `OPTIONS` preflight requests with `204 No Content`, `Allow`, and CORS headers when the path has other HTTP routes and no explicit `@options` handler.
  - Upgrades matching `@ws` routes using RFC 6455 (`tanda_web::handshake` + `conn` + `frame`), returning `426 Upgrade Required` to non-upgrade GET requests.
  - Isolates each handler call with `host.savepoint()` / `host.rollback()`: handler errors return HTTP 500 JSON `{"error": ...}` (or WebSocket close code 1011) and roll back pending file changes while keeping the server alive.
  - Polls with `listener.wait(0.05)` and checks `host.going()` so Ctrl+C, timeouts, and `host.stop()` shut down cleanly and close all open sockets.

### 4. Windows Service runtime (`service_run`)

- Builtin: `service_run(name, on_tick)` (`machine("(Str, fn() -> Bool)")`).
- Host trait extension: `Host::service_begin(&self, name: &str, stop: Arc<AtomicBool>) -> Result<Option<Box<dyn Send>>, Error>`.
- On Windows (`crates/host/src/service.rs`), calls `advapi32`:
  - `StartServiceCtrlDispatcherW` runs on a dedicated control thread.
  - When started by the Windows SCM: `ServiceMain` registers `RegisterServiceCtrlHandlerExW`, reports `SERVICE_RUNNING`, sets `stop = true` and reports `SERVICE_STOP_PENDING` on `SERVICE_CONTROL_STOP` / `SERVICE_CONTROL_SHUTDOWN`, and reports `SERVICE_STOPPED` when the guard drops.
  - When started from a console (`ERROR_FAILED_SERVICE_CONTROLLER_CONNECT == 1063`): falls back cleanly to foreground loop mode.
- On non-Windows targets: always runs in foreground loop mode.
- Loop invokes `on_tick()` on the VM thread (no cross-thread VM sharing) with per-tick savepoint/rollback safety, stopping cleanly when `on_tick()` returns `false`, `stop` is set, or `host.going()` ends the run.

### 5. MCP description limit

- Adding the 5 builtins and 2 records keeps the MCP tool description strictly below the 2,900-character limit by tightening prose in `crates/cli/src/tool.txt` instead of raising the limit.

## What is not in Slice D1

- Native 2D window, audio, and OpenGL 3D rendering runtimes (Slice D2).
- TLS/WSS termination.
- Installing/registering a real Windows service with `sc.exe` in CI (tested in console fallback mode and FFI symbol checks).
