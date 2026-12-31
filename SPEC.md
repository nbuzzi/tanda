# Tanda 0.2: the language

A small, typed language in the style of Rust, for programs that an agent writes, runs once and throws away. One program replaces many
tool calls. Everything that can be wrong is reported before anything runs, and files change all together or not at all.

It is new, and shares no syntax with AI Lang 0.1, the experiment that it comes from. Files end in `.tanda`. The command is `tanda`.

Where this text and `crates/core` disagree, `crates/core` is right. Change neither one alone.

## 1. A program

```rust
needs write("reports"), exec("git")

struct Row { name: Str, size: Int }

fn big(rows: [Row], min: Int) -> [Row]
  requires min >= 0
  ensures result.all(|r| r.size >= min)
{
  rows.filter(|r| r.size >= min).sort_by(|r| -r.size)
}

let rows = read("sizes.csv").csv::<Row>();
write("reports/big.json", big(rows, 1000).to_json());
f"{rows.len()} rows"
```

`needs`, `import`, `extern`, `const`, `struct`, `class`, `enum`, `interface`, `fn` and `test` may stand anywhere at the top level, in any order. The rest are statements, which run
from top to bottom. The value of the last expression without `;` is the result of the program. Functions do not see the variables of
the top level, only constants. Functions may call themselves and each other. A `const` is a literal, or built from literals and other
constants. Two declarations with one name are an error; a later `let` with the same name hides the earlier one, as in Rust.

**Capability imports and annotations.** `import web;` or `import web, socket, service;` declares known capability modules (`web`, `socket`, `service`, `window`, `audio`, `gl`, `ffi`, `fs`, `http`, `json`, `csv`, `time`). An unknown module is C010 with the closest name. Existing `use "file.tanda";` and global builtins continue to work without requiring `import`.

Functions, structs and enums may carry leading annotations written `@name` or `@name("arg", ...)`:

- Route annotations on `fn`: `@get("/path")`, `@post("/path")`, `@put("/path")`, `@patch("/path")`, `@delete("/path")`, `@head("/path")`, `@options("/path")`, `@ws("/path")`. The path must start with `/`. Path parameters use `:id` (or `{id}`), and `{rest...}` takes all that follows. WebSocket route handlers (`@ws`) take `(WebSocket) -> ()`. Duplicate method+path routes are C011.
- What an HTTP route handler takes is found by the type and the name of each parameter, and checked before the program runs (C023):
  - an `HttpRequest` is the whole request;
  - a parameter with the name of a path parameter is that part of the path, as Str, Int, Float or Bool. A handler that takes parameters and no `HttpRequest` has to take all of them;
  - any other Str, Int, Float, Bool, or `Option` of one, is the value with its name in the query. Without it, it is None, its default, false for a Bool in a form, or an error;
  - one parameter of any other type that can be read from JSON is the body: JSON, read as strictly as by `json::<T>()`, or the fields of a form (`application/x-www-form-urlencoded`), whose texts are turned into the types of the fields. GET, HEAD and OPTIONS have none.
  - a parameter of type `Bytes` is the body too, as it was sent, of any `Content-Type`. It is the one way to a body that is no text: `body` of the `HttpRequest` of such a route is `""`, whatever was sent. So that no check of it passes without checking, it is C023 when a function that such a route gives its request to (the handler, a guard, middleware, interceptor or filter of the route or of a place above any of its paths, or a `@scoped` service that they need) reads `body`, or passes the request where that cannot be followed: stores, prints or returns it, or gives it to a function value other than `next`. Without it, a body that is not UTF-8 is answered with 400 before the program sees the request (no middleware and no filter runs for it), and one for which there is no handler with 404 or 405 as usual.
  - `Result<T, Form>` as the body, where `T` is a struct, takes also what does not fit. It is `Ok` with the struct, or `Err` with a `Form { values: {Str: Str}, errors: {Str: Str} }`: what was sent for the fields of `T`, and by the name of each field that does not fit why. In JSON, a field that is missing and no `Option` is an error too. A body that is no form and no JSON object is answered with 400 or 415 as otherwise.
  - **Rules** stand before the fields of a `struct`: `struct Order { @min(1) @max(100) units: Int, @email mail: Str }`. Several stand in a row, each once for a field, and the first one that a value breaks counts. A last text is what to say instead of the usual words: `@min(1, "order something")`.
    - `@min(n)` and `@max(n)` are for the value of an Int or Float, the characters of a Str and the items of a list or map. A length and an Int take a whole number, and no length is below 0. NaN fits none. `@pattern("[A-Z]+")` is a regex that all of the text fits, `@filled` something other than spaces, `@email` an address with one name before the `@` and a host with a dot behind it, and `@url` one with `http://` or `https://` and a host. For an `Option` they look at what is inside, and None fits. The value of a field that may be left out has to fit too (C022). Another type, and rules that no value fits, are C023 and C022.
    - `@check("name")` before a `struct` without type parameters, any number of times, names a `fn(T) -> {Str: Str}` that looks at the whole value and gives what is wrong by the name of the field; `""` is the value itself. It takes no services, its effects count for `needs`, and it is asked only when the types and the rules of all fields fit.
    - A body is looked at with everything inside of it, before the handler runs. One that does not fit is answered with 422 and `{"error": "...", "errors": {"items[2].units": "it is less than 1"}}`, with the place of each mistake, at most 50 of them. A `@filter` that takes a `Form` makes another answer; otherwise the one that takes an `HttpError` gets `status` 422 and `code` `"invalid"`. With `Result<T, Form>` they are in `errors` beside those of the types. The `HttpRequest` and records without a name have no rules.
    - Nothing else asks for them: a struct that the program makes may break its rules. `mistakes(value) -> {Str: Str}` gives what a body with this value would be told, for files, databases and tests. It cannot stand in a contract.
  - **Files of a form.** `Upload` is a record of the builtins, `{ name: Str, type: Str, data: Bytes }`. A body that is an `Upload`, an `Option<Upload>` or a `[Upload]` takes the files that a form sends under the name of the parameter. A body that is a struct with fields of these three types takes its files from those, and its other fields from the texts of the same form, turned into their types as in a form; also as `Result<T, Form>`, whose `values` have the texts and never a file. An `Upload` anywhere deeper in a body is C023. Such a route takes `multipart/form-data` (RFC 7578) and nothing else (415), and `body` of its `HttpRequest` is `""`, with the same C023 as for `Bytes` below.
    - `name` is what the client calls the file, made into one harmless name: what follows the last `/` or `\`, without control characters and the characters that turn the direction of a text, with `_` for `<>:"|?*` and for a `-` at the start, without dots and spaces at either end, with `_` before a name that Windows keeps for a device, at most 200 bytes with the ending kept, and `upload` when nothing is left. It is not unique, and it can be the name of a file that is already there. `type` is what the client says, as `type/subtype` in small letters, or `application/octet-stream`. Neither says what is in `data`.
    - A field in which no file was chosen sends an empty name and no bytes, and is no file. A missing `Upload` and two files for one are mistakes of that field, as is a text for an `Upload` and a file for a text.
    - Limits: the whole body is that of `@limit("body", ...)`, 1 MB without it; one file, `@limit("file", ...)`, else what the body may have; the parts, `@limit("parts", "20")`, else 100, at most 1000, a field without a file among them; the headers of one part, `@limit("part header", ...)`, else 8 KB, at most 64 KB. Passing one is 413. A body that is not as RFC 7578 writes it is 400: no preamble, no `name*`, no `filename*` without a `filename` beside it (beside one it is not read, and has no other signs than RFC 8187 writes it with), no `Content-Transfer-Encoding` other than `7bit`, `8bit` and `binary`. These answers come from reading the whole body, after the guards and before the handler, also with `Result<T, Form>`. `@limit` with `file`, `parts` or `part header` on a route that takes no `Upload` is C023; on a `@controller` it holds for the routes below that take one.
  - What does not fit is answered with 400 and `{"error": "page: \"x\" is not a whole number"}`, and a body of another kind with 415. The handler is not called.
- What it gives: an `HttpResponse` is sent as it is; `()` is 204; None of an `Option` is 404; any other value that JSON can hold is sent as JSON with 200. `@status(201)` gives another status to all but `HttpResponse`.
  A `Result<T, E>` is sent as T when it is `Ok`. `Err(HttpResponse)` is sent as it is, `Err(HttpError { status, code, message })` as `{"error": message, "code": code}` with that status, from 400 to 599, and for any other E a filter has to take it (C023).
- `@guard("name")` on a route handler, any number of times: the function `name` is a `fn(HttpRequest) -> Option<HttpResponse>` and is asked first, before the parameters are read. `@guard("name", "a", "b")` calls it with these texts behind the request, and it has as many parameters of type `Str`. None goes on, and an answer is sent instead. Its effects count for `needs`. With `@ws` it is asked before the WebSocket opens.
- **What stands around handlers.** Each of these names a function, is allowed 16 times at one place, and its effects count for `needs`:
  - `@middleware("name")`: `fn(HttpRequest, fn(HttpRequest) -> HttpResponse) -> HttpResponse`. The second parameter is all that is further inside; calling it gives its answer. It may be called never, once or several times, and only while the middleware runs (R010). It may get a request with other fields, but not with another `method` or `path` (R004).
  - `@interceptor("name")`: `fn(HttpRequest, fn() -> Json) -> Json` stands around what the handler gives, before it is an answer. On a handler whose value is no data it is C023, and one that holds for it by its path is passed over. With `HttpResponse` in the place of both `Json` it stands around the answer of any handler, and around those of data.
  - `@filter("name")`: `fn(E, HttpRequest) -> HttpResponse` makes the answer for an error. With `HttpError` it takes everything that went wrong and has no type of its own: a request that does not fit (400, 415), one from another site (403), 404, 405, an error of the program (500, with its code and message) and too much time (503). With any other E it takes `Err(e)` of handlers.
  - `@limit("body", "5 MB")` and `@limit("time", "2 s")` (and `"file"`, `"parts"`, `"part header"` for files of a form, above): the most bytes of a body (B, KB, MB, at most 64 MB; 1 MB without it), and how long the program may work on a request (ms, s, min; 30 s without it). Middleware has a time of its own of the same length. The time also runs while the program waits, as in `wait`, a request of HTTP, a connection, a started program, which is stopped then, or a statement of a database. When it is over, the answer is 503, which `try` does not catch, its transactions are rolled back and the next request is served. A function of a library of the system cannot be stopped.
- On a `struct` with `@controller("/prefix")` they hold for every request whose path is the prefix or below it, by whole parts of the path; `/` is all. A path has one such struct (C011). Those of the shortest prefix stand outermost, then longer ones, then those of the function, each from top to bottom. Of filters and limits the nearest one counts.
- The order of a request: middleware, then the route, guards, parameters, interceptors, handler. Middleware runs for requests that no route takes too. It does not run for what is no request of HTTP, for a body over its limit, and for a WebSocket.
- **Services.** `@singleton` or `@scoped` on a function, without arguments, says that whoever has a parameter of the type that it gives gets its value. The type is a `struct`, `enum` or interface of the program, a `Shared`, a kind of open thing other than `WebSocket`, or an `Option` of one (C023), and one function gives it (C011). The function takes other services, and with `@scoped` also the `HttpRequest`. A `@singleton` that needs a `@scoped` one, and a circle, are C023. There are at most 128.
  - Handlers take services as parameters in any place, and a type that a service gives is never read from the body. `@ws` handlers take them after the `WebSocket`, and the functions of `@middleware`, `@guard`, `@interceptor` and `@filter` after their own parameters.
  - A `@singleton` is made once: by `web_serve` before it listens, and by `web_ask` when the request may need it, but not inside of a `par_map` (R011). When it gives an `Err`, that is R007 and the program ends. A `@scoped` one is made at most once for each request, when the first one asks for it, and for a `@ws` when it opens. It can give `Result<T, HttpError>` or `Result<T, HttpResponse>`, whose `Err` is treated as one of the handler. A `@filter` cannot take one that can fail.
  - Services of a handler are made after the guards and before the parameters are read. The effects of all of them count for `needs`.
- What goes wrong inside is an answer when it reaches the next middleware or interceptor of answers, and changes to files since then are taken back. For None and `Err` nothing is taken back. Without a filter, a visitor sees `{"error": "internal error"}` for an error of the program, whose message is only printed.
- Server-side component annotations on `fn`: `@component` takes no arguments and returns `HtmlNode`. `@page("/path")` or `@page("/path", "Title")` registers a `GET` route returning `HttpResponse` or `HtmlNode` (auto-wrapped with `http_page`; the title is the path when there is none). `@action("/path")` registers a `POST` route returning `HttpResponse` or `HtmlNode` (auto-wrapped with `http_html(200, render_html(node))`). Both take parameters as above. In the JSON that a page sends to an `@action`, texts are turned into the types of the fields, as in a form.
- A request with a method other than GET, HEAD and OPTIONS, and the opening of a WebSocket, answers 403 when a browser sends it from another site: when `Sec-Fetch-Site` is there and neither `same-origin` nor `none`, or when it is not there and `Origin` has another host than the request. `web_allow_origin("https://app.example.com")` lets the pages of that site do it, read the answers and send cookies. `web_allow_origin("*")` lets all sites do it, but no request that has cookies. After a form that was sent without the script of the page, an `@action` that gives an `HtmlNode` answers 303 with the address of the page, when it is one of this server, or `/`.
- A page whose root is `el("html", ...)` is the whole document: `http_page` and `@page` add only `<!DOCTYPE html>` and the script. A `form` with `on:submit` also gets `action` and `method="post"`, when it has none.
- An `on:` attribute names the address of an action, and an element has one (a second is P011 in a view and R001 in `el`). The script of a page hears `on:click`, `on:submit`, `on:input` and `on:change`. The last two belong to a field (`input`, `textarea`, `select`, but no file) or to an element around it. A `form` with `enctype="multipart/form-data"` and `on:submit` is sent as a browser sends it, with its files; any other is sent as JSON, without them. On a `form` all of its fields are sent, and elsewhere the field that changed, by its `name`; the `data-` attributes of the element come with them. `on:change` is sent at once, and `on:input` when nothing was typed for 0.3 s. Typing that waits is sent before a click, a submit or a change does its own, which is sent when that is answered, and also when the page is left. A password is never sent while it is typed or changed: it goes with a click or a submit. Enter in a form with one of them, no `action` and no button sends what waits and does not load the page; a button sends the form as the browser does. Without JavaScript they do nothing. An action for them is a POST like every other, with the same refusal of other sites, guards and permissions.
- The script of a page sends an action and shows what comes back, with a status of success or 422. The place is the element of `data-tanda-target`, or the closest one around with `data-tanda-island`, or the body.
  - What comes back takes this place when its first element has the same `id` or `data-tanda-island`, and is its content otherwise. From a whole document the script takes the element with that `id` or island, or the whole body when it is not there. Without a place of its own, a part with an `id` goes to the element with this `id`.
  - The old and the new part are compared, and only what is different is changed. Elements with the same `id` or `data-key` among the children of one element are the same one, and others by their order and tag. A field that somebody changed keeps its value, unless it was sent with this action and not changed since. What changed after a request left stays, also when a newer request has taken it along. An answer to `on:input` or `on:change` that says nothing about a text (an `<input>` without `value`, an empty `<textarea>`) leaves what is in it, and does not move the focus to a wrong field. An answer that is older than what the part shows is left out, and an older answer for a whole part leaves a newer part inside of it. Without an `id` or `data-key`, an element that alone among its brothers holds fields with these names is the same one. A `<details>` that is open stays open. An element with `data-tanda-keep` in both is left alone.
  - After an answer that leads elsewhere (303) it goes to that address. The first element with `aria-invalid="true"` in the new part gets the focus. An answer that comes after the one to a later action for the same place is left out.
  - The element that sent the action has `aria-busy="true"` until the answer is there. The part gets the event `tanda:update` then, and the element that sent `tanda:error` when it failed.
- With `tanda --watch FILE`, a program is started again when a file that it uses is saved and passes the checker; otherwise the one from before goes on. Its server has the addresses below `/.tanda/`, adds a script to each whole page that asks there for news, and tells the errors of handlers to the visitor.
- `later(make: fn() -> HtmlNode, meanwhile: HtmlNode) -> HtmlNode`: in the answer to a GET, the page is sent with `meanwhile` in this place, up to its `</body>`. Then each function runs, in the order in which `later` was called, and what it gives is sent as a `<template>`, which the script of the page puts into the place. Other requests are answered between two of them. An error takes back the file changes of this part only, and `meanwhile` stays.
  - A client of HTTP/1.0, an address with `tanda-whole` in its query, and an answer that is no page with the script get all parts in the page. A page tells a browser without JavaScript to ask for `tanda-whole=1`. Everywhere else `later` calls `make` at once, and an error is one of the caller.
- `html_cached(key, seconds, make: fn() -> HtmlNode) -> HtmlNode` calls `make` when nothing is kept under this key, and keeps what it gives for so many seconds, until the program ends. Nothing is kept after an error, or for a time that is not above 0. At most 10000 parts and 64 MB are kept; when they are full, parts are dropped. `later` inside of `make` calls its function at once. In a `par_map` each thread keeps its own. `html_forget(key)` drops one.
- `form(record) -> Form` has every field of a struct as text in `values`, without those that are None, and no `errors`.
- `http_file(folder, path) -> HttpResponse` answers with the file `path` of a folder of the project (Read, as `read`), with a `Content-Type` by its ending, an `ETag`, `Cache-Control: no-cache` and `X-Content-Type-Options: nosniff`, or 304 when the browser has it. It is 404 when the file is not there, a part of `path` is empty, begins with `.`, ends with `.` or a space, or has `\`, `:` or a NUL, or a link leads out of the folder.
- `@controller("/prefix")` on `struct` or `fn`: the path must start with `/`; on `fn`, it prefixes that function's HTTP or WebSocket route path.
- `@api` on `fn`, `struct` or `enum`: takes no arguments.
- `@service("Name")` on `fn` or `struct`: takes one non-empty name.

**Jobs.** `@every(time)` on a `fn` makes it a job of the server. `time` is a whole number with `ms`, `s`, `min`, `h` or `d`, from 100 ms to 366 d (C022 otherwise). The function takes only services, none of which is made from the request, gives nothing or a `Result`, and is no route, service or component (C023; two `@every` are C011). `web_serve` runs it first one interval after it begins to listen, and then at each further multiple of the interval. It runs alone on the thread of the server: no request and no other job begins until it is done, so it never overlaps itself; with `--workers`, requests that run beside others finish first and new ones wait. What passed while it ran, or while the server was busy, is not made up for. One run has 30 s. A `@scoped` service is made once for each run. A run that fails, or that gives `Err`, takes back its pending changes to files as a failed request does, prints `CODE job name: message` on one line, and the server goes on. No job begins once the server is asked to stop. A server that a job starts runs no jobs. `needs` covers what jobs do, as it covers handlers.

`web_tick(seconds)` is for a `test` and for functions that only tests call (C023). It moves a clock of the test forward and runs, without waiting, every job that falls due on the way, in the order of their times, and at the same time in the order in which they are declared. The clock begins at 0 in each test and `clock()` and `now()` do not follow it. All due runs happen; then, if some failed, `web_tick` is the error of the first. `seconds` is 0 to 31622400 (R001), and one call runs jobs at most 10000 times (R009). It is R010 in a job and R011 in a `par_map`.

`web_serve(addr)` listens on `addr` (`needs listen(...)`) and dispatches annotated HTTP and WebSocket routes, using `HttpRequest` (including percent-decoded `query`, `params`, `headers`, and `body`), `HttpResponse`, `http_json`, `http_text`, `http_html`, `http_response`, `http_cors`, and `mime_type`. The SSR helpers are `http_page`, `http_file`, `form`, `later`, `html_cached`, `html_forget`, `el`, `text`, `fragment` and `render_html`. The renderer validates the names of tags and attributes (R001) and escapes text and values. `OPTIONS` requests without an explicit `@options` route answer 204 with `Allow` when the path has other HTTP routes, and with CORS headers for the sites of `web_allow_origin`. Upgraded `@ws` connections pass a `WebSocket` handle with `ws.recv() -> Option<Str>` (handling Ping/Pong and Close automatically), `ws.send(msg)`, `ws.join(room)`, `ws.leave(room)`, `ws.broadcast(room, msg)`, and `ws.close()`. `web_serve` multiplexes concurrent HTTP and WebSocket connections in a non-blocking polling loop; `ws.broadcast(room, msg)` sends a text message to every open WebSocket currently joined to `room`, and closed or disconnected clients are removed from all rooms automatically. The command option `--workers N` (1 to 64, 1 without it) lets `web_serve` run up to N handlers at once, and changes nothing else. A request runs beside others only when nothing that can run for it (handler, middleware, guards, interceptors, filters, `@scoped` services, and all that they call) changes a file, uses a `Shared`, a database, a WebSocket, `html_cached` or `later`, or calls a builtin of the host other than `read`, `read_bytes`, `exists`, `stat`, `files`, `search`, `http_file`, `get`, `post`, `request`, `session`, `env`, `args`, `stdin`, `clock`, `wait`, `random_token`, `random_bytes`, `password_hash`, `password_check`, `hmac_sha256` and `same_secret`. A call of a function value may be of any function that the program uses as a value. Every other request runs alone: after all that began before it are done, and with none beside it. Requests begin in the order in which they were read, so each one finds the files, the `Shared` values and the databases as it would one at a time. The order of printed lines and of answers can differ, and the limit of memory is for all of them together. A program with `@ws` routes or `later`, and a run with `--steps` or `--watch`, is served one at a time. After a stop (section 6) `web_serve` takes no new connection, answers the requests that it has with `Connection: close`, and gives an open connection half a second to send one more. The stop goes on when all are answered, and after 8 s (2 s on Windows) in any case. WebSocket connections are closed, and nothing after `web_serve` runs. Waiting for a client that reads slowly holds up nobody else, except a handler that pours more than 1 MB into its own `ws.send`: what a connection does not take yet waits for it, and it is closed when it takes nothing for 10 s, or when what waits passes a limit and it waited longest: 64 MB for the answers of all connections together, 256 MB for the messages of all WebSockets. The only one that waits is kept, however large it is. A WebSocket with more than 4 MB waiting is left out by `ws.broadcast`; `ws.send` waits while more than 1 MB waits, and fails with R013 after 5 s in which nothing was taken. A connection that is silent for 5 s is closed, and a request that is not whole 30 s after its first byte is answered with 408. At most 900 connections are open: when another one comes, the one without an answer under way that waited longest for a request is closed. At most 800 are WebSockets, and then an upgrade is answered with 503. Handler errors roll back pending file changes and answer HTTP 500 with `{"error":"internal error"}` (or close code 1011 for WebSocket) without stopping the server, and their message is printed. Several lines of a request with one name are one text in `headers`, joined with `, `, and `; ` for `cookie`. `service_run(name, on_tick)` integrates with the Windows Service Control Manager (`advapi32`) when launched as a service, and falls back to a foreground loop until `on_tick()` returns `false` or a stop arrives.

`web_ask(method, address, body, headers)`, where `body` is a Str or Bytes, sends a request to the routes of the same program, without a port and without `needs`, and gives the `HttpResponse` with the names of its headers in small letters. It is read by the same rules as one from outside. It cannot stand in a contract. At most 4 run inside of each other.

`web_use(value)` puts a value in the place of the service that has its type, for every `web_ask` that follows in the same `test`. Only a `test` can call it, or functions that nothing but tests call, and a service has to give the type (C023); where that is an interface, the value has to have this type too, as in `let other: Mail = ...;`. For a `@singleton` it stands before the first `web_ask` that needs it (R010 otherwise), and that function never runs. For a `@scoped` one the last value counts, for every request.

`openapi(title, version) -> Json` describes the `@get`, `@post`, `@put`, `@patch`, `@delete`, `@head`, `@options`, `@page` and `@action` routes of the program in OpenAPI 3.1: their paths, parameters with defaults, bodies, answers with their status, and the types in them with their rules. The name of the handler is the `operationId`; the first line of the `///` before it is the `summary`, and what follows is the `description`. It says nothing about guards, services and filters, and not what is inside of an `HttpResponse`.

Every answer gets `X-Content-Type-Options: nosniff`, `Referrer-Policy: strict-origin-when-cross-origin`, and for HTML a `Content-Security-Policy`, unless the program set that header. The one of `http_page` and `@page` allows the scripts of the nodes, by their hash or the host of their `src`, and of the own server.

**Logs.** `log_debug(text)`, `log_info`, `log_warn` and `log_error` write one line, `2026-12-31T12:00:00.000Z INFO text`, with the time in UTC, to standard error. Where the output of a run is collected for the caller (the MCP server, an editor, a program that embeds Tanda, a page), the line is among those of `print` instead; in a page it has no time, and `debug` is left out there. Lines below the level of `log_level(name)` are left out; `name` is `debug`, `info` (the usual one), `warn`, `error` or `off`, and anything else is R001. The level is one for the whole run. `\` in `text` is written `\\`, line feed, carriage return and tab as `\n`, `\r` and `\t`, and every other control character, U+2028, U+2029, U+FEFF and the marks that change the direction of text as `\u{...}`, so one call is one line. After 16384 characters of `text` the line ends with `... (cut)`. These builtins need no declaration, and are no part of a contract (C061).

**Who does not read.** A command waits for who reads its output, and loses no line. From `web_serve` on, until the process ends, nothing waits: the lines of `print`, of `log_*` and of the server are written by another thread, up to 1 MB waits for standard output and as much for standard error, a line that does not fit is dropped, and `note: N lines for standard output were left out, because nobody read it in time` (or `standard error`) comes on standard error when there is room again. What waits when the process ends has 1 s.

**Protecting visitors.** These builtins come from the host and need no declaration. In WebAssembly they are an error.

- `random_token()` is 32 random bytes as 43 characters of base64url, and `random_bytes(n)` gives up to 1048576.
- `password_hash(password)` is the text form of Argon2id with a new salt. An empty password, and one of more than 1024 bytes, is R001. `password_check(password, kept)` is false when it does not fit, false after the same work when `kept` is `""`, and R001 when `kept` is something else than such a text.
- `hmac_sha256(key, text)` is hex. `same_secret(a, b)` compares in a time that does not depend on where they differ.
- `session_start(req, res, data, seconds)` gives `res` with the cookie `__Host-session`, a new random value. The session of `req`, if there is one, ends. `data` has at most 4096 bytes. `session(req)` is the data, or None when there is no session, when nobody used it for `seconds`, or 30 days after its start. `session_end(req, res)` ends it and takes the cookie away. Sessions are in memory and end with the program, unless `session_file(path)` was called.
- `session_file(path)` needs `write` for `path` and keeps the sessions in that file too: it reads those that are there and not over, and adds every sign-in and sign-out. It is called before the first `session_start` (otherwise R010); again with the same file it does nothing, and with another one it is R010. The file has the SHA-256 of each token and never the token, and the data as it is. New files are for this account only (mode 600). `path.lock` beside it is held while the program runs: a second program waits 5 seconds and then fails with R010. `path.new` is there for a moment while the file is written anew. A sign-in or sign-out that cannot be written is R010; when a session was last used is written now and then, at most a tenth of its `seconds` (an hour at most) late, so that after a restart it ends that much sooner and never later. A last line that was cut is left out. A damaged file is R004, and a file that is not of sessions is not written over. With `--plan` and in a `test` the file is neither read nor written. `rate_limit` and `refresh_start` stay in memory.
- `jwt_sign(claims, key, seconds)` is a JWT with HS256. `claims` is a map or a struct with `iss` and `aud` as texts and without `exp` and `iat`, which it adds; a field that is None is left out. `key` has 32 characters or more, and `seconds` is 1 to 30 days. Anything else is R001. `jwt_check(token, keys, issuer, audience)` is `Ok(claims)` when
  one of `keys` signed it with HS256, `iss` is the issuer, `aud` is or has the audience, `exp` is there and not over, and `nbf` and `iat` are not to come. Clocks may differ by 30 seconds. Otherwise it is `Err` with a text. No key, a short one, or an empty issuer or audience is R001.
- `jwt_from(token, url, issuer, audience)` needs `net` and checks the same with the public keys (JWKS) at `url`, for RS, PS, ES256, ES384 and Ed25519. The algorithm has to go with the kind of the key and with its `alg`. `url` is `https` or this computer. The keys are kept for 600 seconds, are asked for again for a `kid` that is not among them, at
  most once in 60 seconds, and count for a day when they cannot be had.
- `refresh_start(data, seconds)` gives a random token. `refresh_next(token)` gives the next one and `data`, once, within `seconds`. A token that was used before is None, and more than 10 seconds after its use it ends the whole sign-in, as `refresh_end(token)` does. They are in memory, for 30 days at most.
- `oidc_start(issuer, client_id, back, scope)` needs `net`, reads `issuer/.well-known/openid-configuration` and answers 303 to its `authorization_endpoint`, with the code, PKCE (S256), `state`, `nonce` and `openid` in front of the words of `scope`. The cookie `__Host-signin` keeps what has to come back, signed, for 600 seconds.
  `oidc_finish(req, client_secret)` needs `net`. It compares `state` and `iss`, gives the code for a token (the secret goes as Basic, or in the form when the service takes only that; `""` is an app without a secret), and checks the token as `jwt_from` does, and `nonce`, `azp` and `sub`. It is `Ok(claims)`, or `Err` with a text for what a visitor can cause. R013 is
  for a service that does not answer, says another issuer, or refuses the app. All addresses are `https` or this computer.
- `http_bearer(req)` is the token of `Authorization: Bearer`, or None.
- `rate_limit(key, times, seconds)` is true at most `times` times at once for a key, and one more each `seconds / times`.
- `http_cookies(req)` is a map; of two cookies with the same name it has the first. `http_set_cookie(res, name, value, seconds)` sets one with `Path=/`, `Secure`, `HttpOnly` and `SameSite=Lax`. In `res.headers` its key is `Set-Cookie#` and its name, which the server writes as `Set-Cookie`.

**Files that belong together.** `use "lib/vec.tanda";` at the top level brings the `fn`, `struct`, `enum`, `const` and `extern` of another file, under their names.

- The path is a literal in quotes on the same line. It begins at the folder of the file that has the `use`, or at the project folder for a program without a file (`-e`, `-`, MCP). It is written with `/` and in the case of the
  letters on the disk, on every system. `..` is fine as long as it stays inside of the project; absolute paths, `:` and links that lead out are not. `--allow-read` does not widen this.
- All files of a program share one space of names: what one of them brings, all of them see. The same name from two files is C011 and says both places. A file is there once, whatever number of paths and links lead to it. Files that use
  each other in a circle are P010.
- A file that is used has declarations only: a statement or `fn main()` in it is P009. Its tests are left out. They run with `tanda test` of that file.
- Its `needs` gives nothing by itself. The program that is run has to declare the same or more, also when it calls nothing of it: C060 stands at its `use` and brings the line. Reading inside of the project is free here too.
- Everything is read and checked before anything runs. A message about another file begins with its name, and line and column are those in that file.

**Files of views.** `use "views/shop.tanda.html";` brings files whose name ends in `.tanda.html`: HTML with values and logic. Each view in it is a function that gives an `HtmlNode`, and is called, tested and served like any other.

- The file begins with what it uses, `@use "layout.tanda.html"`, and has one or more views. `@view name(a: A, b: B = value)` begins one, with parameters as those of `fn`, and it goes to the next `@view` or the end. Annotations such as `@page("/about", "About")` stand on lines of their own before it.
- `{expr}` is a value, and `{expr:.2}` one with a format, as in an f-string. Any expression may stand there. A brace of the text is `{"{"}`, a `<` is `&lt;`, and an `@` before a word is `@@`; the `@` of `ana@example.com` stays one.
- `@if c { } @else if c { } @else { }`, `@if let P = e { }`, `@for P in e { }`, `@match e { P => { } P if c => { } }` and `@let x = e;` mean what they mean elsewhere, and their blocks hold markup. A `match` has to cover every case.
- Tags are closed inside of the block or element in which they were opened, also `<p>` and `<li>`. Elements without content (`<br>`) need no end, and `<div/>` is `<div></div>`. An attribute may stand once. `@* *@` is a comment that nobody receives; `<!-- -->` is sent, and nothing in it is read.
- What a value becomes is decided by its place, when the program is checked:
  - between tags: a Str, Int or Float with `& < > " '` escaped, the markup of an `HtmlNode` or of a list of them, and nothing for None;
  - `name={expr}`: an attribute in quotes. Without it for None and false, only the name for true, `"true"` or `"false"` in `aria-`, `data-`, `contenteditable`, `draggable` and `spellcheck`. A list of Str is joined with spaces, without the empty ones;
  - `name="a {x} b"`: text in quotes, a Str, Int or Float;
  - at the beginning of an address (`href`, `src`, `action` and the others that lead somewhere): `about:invalid#blocked` when it has a scheme other than `http`, `https`, `mailto`, `tel` and `sms`. After other text of an address: one part of it, percent-encoded, so also `/`;
  - in `style` and, as `@{expr}`, in `<style>`: `blocked` when it has a character that a color, a size or a name does not have;
  - in a `<script>` whose type is JSON, `@{expr}` is the value as JSON, with `< > &` written so that no tag can end there.
- No value stands in attributes that begin with `on`, in `srcdoc`, in an address that begins with `javascript:`, in the `content` of a refresh, or in any other `<script>`: P011. Braces mean nothing in `<script>` and `<style>`.
- `<Card title="Hi {name}" item={x} big>...</Card>` calls the function `Card` or `card` with its parameters by their names, in any order. A name alone is true. What stands between the tags is the parameter `children`, and `@section foot { ... }` directly in it is the parameter `foot`: both are an `HtmlNode`. Text and markup become `Some` where the
  parameter is an `Option`. Values of parameters that are left out are used as in a call.
- `@later { ... } @else { ... }` is `later(|| ..., ...)`, and nothing stands there meanwhile without `@else`. `@cache key, seconds { ... }` is `html_cached(key, seconds, || ...)`.
- `@layout page(title: "Shop")` right after `@view` puts the whole view into the component `page`, and `@section` stands directly in the view then.
- Of spaces with a line break in them, one line break stays, except in `pre` and `textarea`. Spaces before the `}` of a block are left out.
- A view with `<!doctype html>` or `<html>` at its beginning is a whole document for `@page` and `http_page`.
- The text of `HtmlNode { node }` is sent as it is when `node` is a Str. A program that puts there what somebody wrote gives up the protection. An `HtmlNode` is never read from JSON or a form: C023.

**What agents write by habit is accepted when it can only mean one thing:** `fn main() { }` (called when there are no other
statements), `pub`, `use std::fs;` and every other `use` without quotes (ignored), `let x: i64`, `i32 u32 u64 usize isize` as Int, `f32 f64` as Float, `String &str str string` as
Str, `bool int float`, `Vec<T>`, `HashMap<K, V>` and `BTreeMap<K, V>`, `&x`, `&mut x`, `*x` (the marks are dropped), `println!(...)`,
`print!`, `format!`, `vec![]`, `assert!`, `assert_eq!(a, b)`, `panic!(...)` (is `fail`), `"x".to_string()`, `.into()`, `String::from("x")`, `mut` on a
parameter that is not changed, a comma or `;` too many, `and`, `or`, `not`, `True`, `False`, `null`-free code in single quotes
(`'text'` is a Str), and `#` as a comment. `println!("{} {x}", y)` and `format!` take the Rust form of holes. `x.unwrap()` is `x?`, `.expect("...")` works on
Result too. `f(size = 2)`, `[...xs, 1]`, `x => e`, `State.Open` and `Memory.open()` are `f(size: 2)`, `[..xs, 1]`, `|x| e`, `State::Open` and `Memory::open()`, and `iter()`, `clone()` and `collect()` do nothing, except that `collect` makes the Str or map that the place asks for. `{}` is an empty map where a value is
needed. Nothing accepted this way gives a message.

## 2. Text of a program

- Comments: `// to the end of the line`, `/* nested /* ok */ */`.
- Names: `[A-Za-z_][A-Za-z0-9_]*`. Words of the language: `needs const struct enum fn test let mut if else match while for in loop break
  continue return try assert requires ensures true false`. `needs`, `import`, `extern`, `test`, `requires`, `ensures` and `result` are only special where they are
  expected, and are names elsewhere.
- Int: `10`, `1_000`, `0xff`, `0b101`, 64 bits with sign. Float: `1.5`, `1e9`. `1.` is not a number, and `1.max(2)` is a method.
- Str: `"..."` with `\n \r \t \0 \\ \" \' \u{1F600}`; may span lines. `r"..."` and `r#"..."#` are raw. `"""..."""` is raw as well: a line break right after
  the opening is dropped, and so is the common indentation when the closing `"""` stands alone on its line, up to its column.
- `f"..."` has holes: `{expr}`, `{expr:>8}`, `{expr:.2}`, `{expr:05}`; `{{` and `}}` are braces. A format that does not exist or does not go with the type is C023. `f"""..."""` works too. A plain string with
  `{name}` is just text.
- `;` is needed between statements, except after a statement that ends in `}`. A line break where a `;` is missing between two statements that
  cannot be one is accepted. A `(` or `[` that begins a line begins a statement, unless a bracket around it is still open.

From weak to strong: `= += -= *= /= %=`, `..` `..=`, `??`, `||`, `&&`, `== != < <= > >=` (cannot be chained), `+ -`, `* / %`, `- !` in front, then `? . () []`.
`return`, `break` and lambdas reach as far right as they can. There is no `|>`; methods do that. So `a ?? b + 1` is `a ?? (b + 1)`. Two `?` with nothing between them are `??` when a value follows. Without a space before them,
`x??.len()`, `x??[0]`, `x??(1)` and `x?? - 1` take out two values, as in `(x?)?`.

A `{` where an expression is expected: `{ stmts }` and `{name}` are blocks, `{name: value, ...}` and `{name, size}` are records, `{"key": value}` or `{(expr): value}` or `{1: value}` is a
map, `{:}` is the empty map. `{}` is one too after `=`, `==`, `!=`, `(`, `[`, `,` and `:`, and an empty block elsewhere. In the head of `if`, `while`, `for` and `match`, `Name {` begins the block and not a record, as in Rust.

## 3. Types

`Bool Int Float Str Bytes Json Range Ptr ()`, lists `[T]`, maps `{K: V}`, records `{a: T, b: U}`, tuples `(A, B)`, `Option<T>`, `Result<T, E>`, `fn(A) -> B`, and named
`struct` and `enum`. A `struct` fits where a record with the same fields in any order is expected, and the other way round; two structs with different names do
not. Records written in a list have the same fields.

- The types of parameters and results of `fn` are written. Everything else is found out, also for lambdas. `_` asks for it.
- The last parameters of a `fn` may have a value, for calls that leave them out: `fn hi(name: Str, times: Int = 2)` is called as `hi("a")`, `hi("a", 3)` and `"a".hi()`. The value is only what a `const` may be: a literal, or built from
  literals and constants. The checker works it out once and puts it into the call. So it costs no steps, cannot fail while the program runs, does not see the other parameters, and there is no order to think about. As a value, a function has all
  of its parameters: `hi` is a `fn(Str, Int) -> Str`. A program in Rust that calls it gives all of them too. Lambdas and functions of `extern` have no such values.
- An argument of a function or method of the program can have the name of its parameter: `hi("a", times: 3)`. All after it need names too. They can stand in any order, are evaluated in the order in which they are written, and leave out any parameter with a value. A name that is not there, one that is given twice, and a parameter that is missing are C022. Builtins, lambdas and functions of `extern` have no names for their arguments.
- A field of a `struct` may have a value, which is what a `const` may be: `struct Job { name: Str, times: Int = 3, tags: [Str] = [] }`. `Job { name: "a" }` leaves it out, a record that fits the type may too, and so may data that is read as the type: a field that JSON, YAML, TOML or the body of a request does not have, and a column that a CSV does not have, gets its value. Rows of a
  database need every column. A form of a page leaves out a box without a tick and an empty list, so there a Bool and a list get false and `[]`, and not their value.
- `type Point = (Float, Float);` and `type Rows<T> = [T];` are other names for a type, and no types of their own: a `Point` is that tuple. `{Id: Str}` is a map when `Id` is such a name, and `Job::new()` works with the other name too. One that contains itself is C023.
- `Int?` is `Option<Int>`.
- **Nothing is converted silently**, except Int to Float where a Float is expected or the other side of an operator is Float, Range to `[Int]`, and any value
  that JSON can hold to Json where Json is expected. `1 == "1"` is an error of the checker.
- **There is no null.** What may be missing is an `Option`. Json data has null; `j.get("a")` gives None for it.
- Values are copied. Changing a list never changes another variable. (The machine copies only when it has to.)
- `let` cannot change, `let mut` can. Parameters and captured variables cannot. A lambda captures values when it is made, and cannot change what it
  captured: C031 says to use `fold` or `for`.
- Keys of maps are Bool, Int, Str or tuples of them. Maps keep the order of insertion.
- Enums and structs may not contain themselves.
- **Type parameters.** `fn f<T, U: Ordered>(x: T) -> U`, `struct Page<T> { items: [T] }` and `enum Found<T> { One(T), Nothing }` have types that whoever uses them decides. A struct or enum is written with them as a type, `Page<Int>`; in a `let` or a lambda
  they may be left out and are found out. A call finds them from its arguments, functions among them last, then from what its place expects, or gets them written: `f::<Int, Str>(x)`. A type that nothing tells is C024 when no parameter has it, or when it has to be a `Row`; otherwise it does not
  matter, as for the items of a list that is always empty, and is `()`, or Int with a bound.
  - A body is checked once, where it is written. There, `T` fits only itself: it is no other type, and nothing is converted to it but whole numbers that are written out, where it is a `Number`. So an error in the body never depends on a call. `{T: V}` is a map when T is a type parameter of the declaration around it.
  - Every `T` can be copied, kept, given on, compared with `==` and shown as text. Functions can be neither compared nor shown, so a use that makes a function of a `T` which is compared or shown is C023 at the call.
  - Bounds allow more: `Ordered` (Int, Float, Str, Bool, and tuples and lists of these: `<`, `sort`, `min`, `max`, a key of `sort_by`), `Number` (Int and Float: `+ - * / %`, `sum`, `.float()`, all of `Ordered`), `Key` (Bool, Int, Str, and tuples of these: keys of maps, all of `Ordered`), `Data` (what JSON can hold
    and give back) and `Row` (a record with simple fields, for CSV and databases; it is `Data` too). `Ordered`, `Number` and `Key` are all `Data`. Several are joined with `+`. A type without the bound is C023 at the call, and a body that needs one that is not there is C023 in the body, with the bound as the fix. A bound that does not exist is C010.
    Accepted for programs from other languages: `where T: Ordered` before the body, `T extends Ordered`, `Ord`, `PartialOrd`, `Hash`, `Serialize` and `Deserialize`, and `Clone`, `Copy`, `Debug`, `Display`, `Eq`, `PartialEq`, `Send` and `Sync`, which say nothing here.
  - The checker makes a function for each set of types that is used, with the name `f<Int, Str>`. It costs the same steps as one that was written with these types. More than 10,000, or a type with more than 500 parts, is C023: a function that calls itself with a larger type each time never ends.
  - `main`, handlers of routes and lambdas have no type parameters. A type parameter has no value of its own (`<T = Int>`), and a number cannot be one.
- **Methods.** `fn` inside of a `struct` (after its fields) or an `enum` (after its cases) belongs to that type. Its first parameter is `self`, `mut self` or neither. `x.f(y)` looks for a method of the type of `x`, then for a builtin, then for a function `f(x, y)`.
  A function without `self` is called as `Memory::open("data")`, and every other one can be too: `Memory::find(m, 1)`. Names have to be different only inside of one type. The type parameters of the type can be used in its methods, which may have more of their own.
  - `self` cannot change. With `mut self` the method is called on a place that can: a `let mut`, a field or an item of one. The indexes of the place are evaluated once, then the arguments, then the method gets the value and gives it back changed. When it fails, the place is as it was. As a value and in the form `Memory::add(m, 1)`, such a function gives `(result, self)`.
  - In `requires`, `self` is the value before. In `ensures` it is the one after, for `mut self`.
  - `Self` is the type itself, with its type parameters.
- **Interfaces.** `interface Store: Reader { fn find(self, id: Int) -> Str; fn has(self, id: Int) -> Bool { ... } }` is a list of methods. Some may have a body, for types that have none of their own. `struct Memory: Store, Named` and `enum E: Store` say that a type has them, and those that they name. A method that is missing or has another head is C023, with the head it needs.
  Names of parameters do not matter. Interfaces may have type parameters: `struct Users: Repo<User>`.
  - As a bound, `T: Store`, the interface allows its methods on `T`, and is asked of the type at the call: C023. It can be joined with the other bounds.
  - As a type, `Store` is a value of any type that names it, and a value of such a type fits where a `Store` is expected, or an interface that `Store` names. Only its methods can be called. `match x { Memory(m) => ..., Disk(d) => ... }` finds out which type it is, and has to cover all of the program. It is compared, shown and written as JSON as the value that it is, and is never read from JSON (C023).
  - A type, or the interface itself, that would keep such a value inside of itself is C023, as for any other type. It takes the inner one as a type parameter.
  - What a call through an interface touches (section 5) is what the methods of all types that have it touch.
  - Accepted for programs from other languages: `trait`, `impl Store for Memory { }`, `impl Memory { }`, `impl<T> Page<T> { }`, `&self`, `&mut self`, `implements` and `extends`, `dyn Store`, `impl Store` as a type, `Box<dyn Store>` and `Box::new(x)`.
- **Classes.** `class Discounted(name: Str, percent: Int): Product(name), Priced requires percent <= 100 { private visits: Int = 0 fn price(self) -> Int { ... } }`. The head is the constructor: its parameters are fields, the last ones may have values as those of a `fn`, and the call `Discounted("a", 10)` (or `new Discounted("a", 10)`) makes one. Fields in the body have a value. Methods are those of a type, above. A class with no body may leave out the braces.
  - `private` before a field or a method leaves it to the class and to those that extend it: elsewhere it is C020, also in patterns, and a private method satisfies no interface, also not one that a class below declares (C023). There is no `protected`: P007.
  - `requires` is checked whenever one is made, those of the classes above first; a failure is R006. After every method with `mut self`, also one of a class above, the `requires` of the object are checked again before the caller sees it; between two steps of the method they need not hold. A class with `requires`, its own or inherited, has fields that are changed only through `self`, in a method with `mut self`: not those of another object, not even of the same class (C030). No literal, `..base` or record makes a class (C023), and a class does not stand for a record.
  - `: Parent(args)` extends one class, with what its constructor takes: an expression of the parameters. A second one, a circle, a struct or more than 32 classes on top of each other is C023. A parameter passed to the parent's parameter of the same name is one field. Every other name has to be new (C011). A `struct` or `enum` cannot extend a class.
  - `override fn` replaces a method of a class above. Without it, a method that is there already is C023, and with it, one that is not there. The head is the same: `self` or `mut self`, names, types, result and `private`. It gives no values to parameters and takes those of the parent. It adds no `requires` (C050) and keeps the `requires` and `ensures` of the one that it replaces. Methods of interfaces need no `override`. `super.f(x)` calls what is above.
  - `abstract class` may declare methods without a body and without contracts, which every class below that is not abstract has to write. It cannot be made.
  - A class that is extended, or abstract, is as a type the class and all below it. A value keeps its class: methods are those of its class, `match x { Discounted(d) => ..., Product(p) => ... }` finds it out and has to cover all of them, and `Product(p)` takes all that is a `Product`, also what extends it. An arm that the ones above already take is C041, and a name for a class that others extend can only stand at the top of a pattern. Only the fields and methods of the type itself can be reached, and fields of such a value are not assigned from outside (C030). In a class that extends or is extended, `self` is not replaced by an object made or read elsewhere (C023). A method with a text of the class can call on `self` only what that class has. A function without `self` belongs to the class that declares it and is not inherited. `Self` is the class where the text stands, so an interface that says `Self` cannot be had by a class that extends another or is extended (C023).
  - When values of classes come together (the items of a list, the branches of `if` and `match`, the values of `break`, `==`, the arguments of one type parameter) and one of these classes is above all the others, that is their type, in any order. Where none is, write the type. This holds for the values themselves: a `[Discounted]` is not a `[Product]`, and an `Option` or a tuple of one is not of the other, so write the type where the list is made.
  - A class as a bound, `T: Product`, gives the methods of a class that others extend; for fields, write the class as the type. A class that nothing extends is no bound (C023).
  - No rule stands before a field of a class and no `@check` before it (P009): `requires` is what a class checks, and rules belong to the `struct` that is read. A class can be a service and an answer of a route; in the description of `openapi` a class that others extend is `anyOf` of its family.
  - Objects are values: they are copied, compared with `==` and shown as their fields. One with private fields is not shown as text (`print`, `str`, f-strings), as it is not written as data (C023): write a method. A class is never read from data (`json::<T>`, CSV, rows, forms, bodies, a value from outside of an embedding program), and one with private fields is not written as data either, nor can it be what the program ends in or the body of `http_json` (C023). Only the message of a run that stops, such as that of a failed `assert` or `unwrap`, still shows them.
  - A class with type parameters neither extends nor is extended, and is not abstract. No `impl` adds to a class (C023). The checker copies each inherited method for each class; more than 10,000 is C023.
  - `class`, `abstract`, `private`, `override` and `super` are names everywhere else.
- `Ptr` is an address that a library gave, or `Ptr::NULL` (section 5). It can be kept, compared with `==`, and given back to a library. There is no arithmetic with it, no order, no JSON, and no way
  to read what is behind it. It is shown as `<ptr>` or `<null ptr>`, without the address.
- **Things that stay open** have a type for each kind: `Tcp`, `Listener`, `Udp`, `Db`, `Cursor`, `Window`, `GlWindow`, `Mesh`, `Image` and `Playing` (section 5). Only builtins make them. Such a value refers to something that the host keeps, so a copy refers to the same thing, also in another
  thread. `x.close()` closes it for all copies, and closing it again does nothing. What is still open is closed at the end of the run, also after an error or a stop, and the other end sees the connection closed. An error inside of `try` closes nothing. Using a closed one is error
  R010. `==` says whether two values refer to the same thing, open or closed. They have no order, are no JSON and no key of a map. They are shown as `<Tcp>`, without a number.
- `Shared<T>` is one value that all copies of it read and change together, made by `shared(value)`. T has no function and no other `Shared` in it (C023). `get` gives a copy, and `set`, `update(f)`, `change(f)`, and for lists and maps `push`, `put`, `find`, `remove`, `update_at(key, first, f)` work on the value itself. While the function of `update`, `change` or `update_at` runs, any other change of the same one is R010, and when it fails, nothing is changed. An error, `try` and a request that failed take back nothing in it. A `par_map` whose
  function uses one takes its items one after the other. `==` says whether two are the same one. It has no order, is no JSON and no key of a map, and is shown as `<Shared>`. Reading and changing one counts as reading for contracts, so it cannot stand in one (C061).
- A `Sound` (section 5) is data, as Bytes are, and is never closed: its memory is given back when no value has it any more. A program cannot look into it. `==` says whether two values are the same one, made by the same call. It has no order,
  is no JSON and no key of a map, and is shown as `<Sound>`.

`Json`: `j.a.b` and `j["a"]` and `j[0]` give Json, or error R003/R002 with the names that are there. Comparing Json with a Str, Int, Float or Bool converts that side to Json, where
`5` and `5.0` are the same number. A Json in an f-string or in `str()` shows text without quotes. To calculate, take it out: `j.a.int()`, `j.to::<Row>()`. `for` works over a Json list.

Typed reading, `text.json::<[Row]>()`: every field must be there unless its type is Option; fields that the type does not have are ignored; a wrong kind is error R004 with
the path, `[3].size: expected Int, found "12kb"`. CSV fields are read from text as the type of the field: `00123` is an error for Int only when it is not a number, and stays
`00123` as Str. An empty CSV field is None for an Option and "" for Str. Without a type, CSV gives `{Str: Str}` per row, and nothing is guessed. The
type may also come from the place: `let rows: [Row] = text.csv();`. `rows.csv()` writes records, and maps with Str keys, back.

`text.obj()` reads the shape of a model from an OBJ file: the record `Obj {points: [(Float, Float, Float)], materials: [Str], uvs: [(Float, Float)]}`, with 3 points and the name of 1 material (`""` for none) for each triangle. `uvs` has for each point its place in a picture, from the `vt` lines of the file (the second number is 0 when it is left out, a third one is passed over). It is empty when a corner of any face names no place. A face with more than 3 corners is cut into triangles around its first one. Directions for light, groups, lines and the file of materials are passed over. Any other word at the start of a line, a number that is not finite, a face with less than 3 corners, or a point or a place that is not among those before it is R004 with the line.

As JSON, an enum is `"Name"`, `{"Name": v}` or `{"Name": [v, w]}`, a Result `{"Ok": v}` or `{"Err": e}`, a tuple a list, and `()` and None are null. Bytes and
functions are refused.

## 4. Expressions

- `if`, `match`, blocks and `try` have a value. `if` without `else` is `()`. `if let P = e { }` runs its block when the pattern fits.
- `while let P = e { }` works e out before every turn and ends when the pattern does not fit. It is `loop { match e { P => { }, _ => break } }`, also in steps. 
- After `if` and `while`, `let P = e` can be joined with other conditions and other `let` by `&&`, never by `||` (P007): `if let Some(a) = x && a > 2 && let Some(b) = f(a) { }`. Each part sees the names of those before it, and what comes after a part that does not hold is not evaluated. A later name hides the same name of an earlier part.
- `a ?? b` is the value in `a`, or `b` when `a` is `None` or an `Err`. `b` is evaluated only then, so it can be `return`, `continue` or `fail(...)`. When `b` is an Option or Result too, so is the whole, and `a ?? b ?? 0` tries one after the other. An `a` that is no Option and no Result is C023. It costs no steps of its own.
- `loop` has a value: that of the `break e` that ends it, also with a label, `break 'out e`. The values of all its `break` become one type by the rules for `if` and `match`, and a `break` without a value gives `()`. A `loop` that no `break` leaves has the type of `return`. `break` with a value out of `for`, `while` or `while let` is C050, because they may also end without it. The value begins on the line of the `break`. It costs no steps of its own.
- `for`, `while`, `while let` and `loop` may have a label, `'out: for x in xs { }`, which `break 'out` and `continue 'out` inside of it name. Without a label they mean the nearest loop, and of two loops with the same label the nearest is meant. A label that is not around is C010. A lambda is a function of its own, so nothing in it leaves a loop around the lambda (C050). The condition of a `while`, the value of a `while let` and what a `for` goes over are outside of their loop. Only the turn of a loop that goes on is counted, as if each loop inside of it were left with `break`.
- A label is not a text: `'name:` before `for`, `while` or `loop`, and `'name` after `break` or `continue`, are labels only where the rest of the line cannot be read with a text in single quotes that begins there. So every text in single quotes stays one.
- `match` must cover every case: C040 lists what is missing. Patterns: `_`, names, literals, `1..=9`, `(a, b)`, `Some(x)`, `None`, `Ok(x)`, `Err(e)`, `Shape::Circle(r)`,
  `Row { name, size: 0, .. }`, `a | b`, and `if` guards.
- A case can stand without its enum, `Open` or `Waiting("ana")`, as in a pattern: it is the one of the enum that the place expects, or of the only enum that has a case of this name. When several have it, C010 names them. A variable, constant or function of this name goes first.
- `fn double(x: Int) -> Int => x * 2;` is a function whose body is one expression. The `;` after it may be left out inside of a `struct`.
- `[..xs, 1, ..ys]` is `xs + [1] + ys`.
- `print(a, b)` prints its values with a space between them, each as `print` alone does, and `print()` an empty line. It is one call.
- `for x in e` over a list, range, map (`for (k, v) in m`), Json list or Str (its characters).
- `/` and `%` on Int cut toward zero. Overflow and division by zero are error R001. Float follows IEEE. `sin`, `cos`, `tan`, `atan2`, `pow`, `exp`, `ln`, `log2` and
  `log10` of Float give the same bits on every system, wrong by less than 1 unit in the last place, and what C99 (annex F) says for NaN, infinity and zero.
  There is no builtin constant: a program that needs pi writes `const PI = 3.141592653589793;`.
- Bits are methods of Int and not operators, on its 64 bits in two's complement: `bit_and bit_or bit_xor bit_not shl shr`. `x.shl(n)` is `x * 2^n`, and R001 when that does not fit, as for a product.
  `x.shr(n)` keeps the sign, so it is `x / 2^n` rounded down: `(-1).shr(1)` is `-1`. An n below 0 or above 63 is R001. Only `wrapping_add` and `wrapping_mul` (and `--wrap-overflow`, section 7) drop what does not fit in 64 bits, so
  `x.wrapping_mul(1.shl(n))` is a shift that loses the upper bits.
- `+` joins two Str, two Bytes and two lists.
- `n.bytes_be(size)` and `bytes_le` write an Int in 1 to 8 bytes. What fits there without a sign, or as two's complement when it is negative, is written, and everything else is R001. `b.int_be(at, size)` and `int_le` read
  without a sign. A Float has 8 bytes, or 4, which hold the nearest number of 32 bits; one that is too large for them is R001. NaN is always written and read with the same bits.
- `xs[i]`: error R002 when it is not there; `xs[-1]` is the last. `s[1..3]` and `xs[1..3]` cut out a part; `xs[2..]` and `xs[..2]` too. The ends of a part
  do not count from the end: that is R002.
- `==` compares contents. `<` works on Int, Float, Str, Bool, and tuples and lists of these.
- `sort`, `min`, `max`, `sort_by`, `min_by` and `max_by` have to give every Float a place: NaN comes after all others, whatever its sign, all NaN are equal
  there, and -0.0 comes before 0.0. So `max` of NaN and a number is NaN, and `min` is the number. `==`, `<` and `unique` follow IEEE: NaN equals nothing, and -0.0 equals 0.0.
- A method that is not builtin is a function of the program: `x.f(y)` is `f(x, y)`. Fields that hold functions are called `(r.f)(x)`.

**Errors.** A builtin that fails stops the program, with its message and place, and no file changes. There is nothing to write for that. A `?` after such a call is accepted and
does nothing. To go on after an error: `try { read("a.txt") }` gives `Result<Str, Str>`, and takes back what the block changed in files. On an Option or Result, `x?` gives
the value, or returns the empty one when the function gives back the same kind, and otherwise stops the program with R008.

**Contracts.** `requires` is checked when a function is entered and `ensures` when it returns, where `result` is the returned value. They are checks while the program runs, not
proofs. They may only call functions without effects: C061.

**Tests.** `test "name" { assert big([], 0).is_empty() }` runs with `tanda test`. A failed `assert a == b` shows both sides.
`tanda test` takes several files, and folders: of a folder, every `.tanda` file in it and below it, without links and names that begin with a dot. All files are read before the first test runs. With several files a test
and its errors have the name of the file, and a file that is refused does not keep the others from being tested. The same error in a file that several of them use is shown once.

## 5. Effects

What a program touches is seen before it runs.

| Word | Covers | Scope |
|---|---|---|
| `read` | files | paths or folders. Inside the project no `needs` is needed |
| `write` | files | paths or folders |
| `exec` | programs | names, such as "git" |
| `net` | HTTP, TCP and UDP to others | hosts, such as "api.github.com", with a port or without |
| `listen` | waiting for others | ports, such as "8080", with an address or without |
| `env` | variables | names |
| `lib` | libraries of the system | names, such as "user32", or paths |
| `window` | windows on the screen | nothing: it is C022 |
| `sound` | playing sound | nothing: it is C022 |

A program that writes and has no `needs write` is refused with C060, and the message carries the line that repairs it, with the scope taken from literal arguments when every one is
literal. Without arguments a word covers everything of that kind that the host allows. What the user allowed is a second, outer limit that a program cannot
widen: `tanda` starts with the project folder for files, and no network, programs, libraries, windows or sound unless its options say so.

One folder is no program's, whatever it is allowed: `tanda/code` in the user's folder for caches, where `tanda` keeps code that it made and runs as it finds it. Reading or writing there is refused, and so is moving or removing a folder that it lies in.

A program whose `needs` names something that the user has not allowed is R011 before it runs, also with `--plan` and in the MCP server. **`tanda test` is different in one thing:** the program may declare more than is allowed, and each
use is refused with R011 when a test comes to it, with the option that allows it. So functions that touch nothing are tested without any option. Nothing more is allowed by it. When what was refused is something that `needs` names, the
test fails also where a `try` catches the error: a run would not have started, so what the test finds out after that means nothing. Where `needs` names nothing, as in `needs exec`, a run starts too, and `try` works as there. `needs window` has no
names and is always as something that is named.

On Windows a path can lead to another computer: `//server/share/file`. Outside of the shares where the project and the allowed folders are, it is refused with R011 before anything is asked over the network.

`clock()` is the time in seconds on a clock that never goes back. Where it begins is not said: only the difference between two times means something. It comes from the host, which may give a time of its own, and needs no `needs`. `wait(seconds)` does nothing for so long, and is in everything else like `clock()`. A time below 0, one of more than 1e19 seconds, infinity and NaN are R001, here and in `x.wait(seconds)` of section 5.

`args()` and `stdin()` are what the user gives to the program with the command, so they need no `needs`. Like reading and `clock()`, they cannot stand in a contract. The standard input is read once, whole, within the limit
of time and of the size of a file. It is error R010 where there is none: for a program that came from there itself, in tests and in the MCP server.

**HTTP.** For `get` and `post` a status of 400 or more is error R013. For `request(method, url, body, headers)` every status is an answer, and only no connection, no encryption, too much time, too large an answer or one that is
broken or not text are errors. The methods are GET, HEAD, POST, PUT, PATCH, DELETE and OPTIONS, in capitals. An empty body is no body, and HEAD takes none. At most 10 redirections are followed, and each host has to be declared and
allowed. A proxy of the environment (`http_proxy` and its relatives) has to be allowed too, with its host and port: otherwise nothing is sent, neither through it nor without it, and R011 names it. The first one that is set and can be used counts for http and https alike, in this order: `ALL_PROXY`, `HTTPS_PROXY`, `HTTP_PROXY`, each before its name in small letters. Hosts in `no_proxy` are reached without it: names, `.example.com`, `*.example.com`, `10.0.*` and `*`. A name there with a port, a range such as `10.0.0.0/8`, and `::1` without brackets fit no host, so such a request still needs the proxy. After 303 the method becomes GET, or stays HEAD, and after 301 and 302 a POST becomes GET, all without the body and its headers; everything else is sent again as it was. Another host or port gets no headers but the
`content-type` of a body, and https never goes on as http. With `--plan`, all but GET, HEAD and OPTIONS is R011. An address has a host after its two slashes: `http:///x` is R013.

**Databases.** `sqlite(path)` opens a database in a file and makes the file when it is not there. It counts as `write(path)`. `sqlite(":memory:")` has no file and needs nothing. While it is open, opening the same file again gives the same `Db`. SQL cannot open other files: `attach` and `vacuum into` are R011.

- **Parameters** are written `@name` in the SQL, and are always bound, never put into its text. Their values are the last argument, which may be left out when there are none: a record or map with a field for each name, or one value of another type when the SQL has one name. An Option without a value is null, a Bool is 0 or 1 in SQLite, an enum without values is its name, and what has parts, such as a list, a record or Json, is JSON. After `in` and `not in`, without brackets, `@name` is a list. When the SQL is a constant, the checker compares: a name without a field is C020, so is a field that the SQL does not use of a record that is written there, and parameters that are missing are C022. An f-string with holes or a `+` as the SQL is C023; a text in a variable is accepted.
- **Rows**: `query::<T>` gives all, `one::<T>` an Option with the only one, where more than one is R015. A record or struct takes the columns with the names of its fields, exactly or else without looking at upper and lower case; a field without a column is R003, also an Option and also without rows, and columns that no field takes are left out. A tuple takes the columns by their places and has as many. Any other type takes the only column. Without a type a row is Json. Null is None, and R004 for a type that is no Option. Nothing is converted but Int to Float, 0 and 1 to Bool, and a name to an enum without values. A field of any other type, and one of Json, is read from the JSON in the column.
- `run` gives how many rows were inserted, updated or deleted, without what triggers did. Without parameters it takes several statements. A list of records runs the statement for each one, all or none. `many::<(A, B)>` runs several statements, and each one with rows has a place in the tuple: a list, or an Option as with `one`. `cursor` gives rows one by one, `next::<T>()`, until None.
- **`db.transaction(f)`** calls `f` with a `Db` for the transaction. It is written when `f` gives a value. After an error, and when the value is an `Err`, nothing of it stays, and the error or value goes on. A transaction of a transaction is a part that can be taken back alone. After its end its `Db` is closed. Its own `db` cannot be used in it by the same thread: R015. It is one call, of `f`, in steps.
- What a database has written **stays after an error of the program**, as with what a started program did, and the output says so. With `--plan` and in `tanda test` SQLite works on a copy in memory: nothing is written, and a plan says how many rows would have changed.
- **`postgres(url)`** connects to a PostgreSQL, `postgres://user:password@host:port/database`, and counts as `net("host:port")`. The same text gives the same `Db` while it is open. Behind it are at most 16 connections, made when they are needed. For another host than this computer it is encrypted, and the certificate has to be valid for the name; `sslmode=verify-full`, `require` or `disable` say something else, and `sslrootcert=FILE` replaces who is trusted. Not connecting, and losing the connection, is R013. No message has the password.
- With PostgreSQL a list is an array when the parameter is one, and else JSON. `numeric` is a Str, or an Int when it is whole, and never a Float: R004. Dates and times are Str in the form of `date`, `timestamptz` in UTC. What has no type of its own here is the text that PostgreSQL writes. An error has the message of the server and not its details.
- **`call::<T>(name, params)`** gives the rows of a procedure or function of PostgreSQL, `name` or `schema.name`, whose arguments are the fields by their names. With SQLite it is R015.
- **`insert(table, value)` and `update(table, value, key)`** write the SQL for a record, struct or map, or a list of them, whose fields are the columns, and give the number of rows. The names of the table and of the fields have to be names and are quoted, or it is R015. `insert` leaves out the fields that are None in all values, and `update` takes the row where `key` has the value of its field and sets all others.
- **`migrate(folder)`** reads the files `*.sql` of the folder, which counts as `read(folder)`, and runs those that the table `tanda_migrations` does not have, by the numbers their names begin with. The part after the line `-- up` runs in a transaction with its row in that table, or on its own after `-- up without transaction`; `-- down` begins the way back, which only `tanda db down` takes. A file that has changed since it ran, two with one number, and a statement that fails are R015. Several that begin at once wait for each other. It gives the names of those that ran.
- With `--plan` a database on a server can only be read, and a change is R011. In `tanda test` everything is written in one transaction that is never ended, so nothing of it stays.
- `limit(seconds)` is the most time for one statement, R015 after it. Whoever waits for a database that somebody else is writing gives up after 30 s.

**Files change together.** Changes are kept in memory, the program sees them as done, and they are written when it ends well, each file through a temporary one that takes its place. After an
error nothing has changed. Before `exec` runs, or a function of a library, pending changes are written so that the program sees them, with a journal that takes them back if the program fails later. What the
started program did itself stays done, and the output says so. A file that another program changed in the meantime is not overwritten: R010. The next change of that file
begins with what is there then. `tanda undo` takes back the last run that wrote, when the files are still as it left them.
What a started program changes in files of the run belongs to the run. While the program runs, an edit by somebody else cannot be told apart from that; between two programs it can, and `tanda undo` refuses such a
A run that writes at least one file looks once more at those that it read, also those that only `search` showed lines of, and says which of them somebody else changed or deleted meanwhile, with their old contents in what the run may have computed: `note: changed by someone else during the run, after it was read: a, b; ...`. It is a line beside what the program prints, not an error, and nothing is taken back. At most 10 names, then the number of the others. Not noticed: what `files`, `stat` and `exists` told, what a started program or a library changes, a change made while one of them runs, more than 100 000 files, and a change of the same length within one tick of the clock of the files.
file. That also holds for a program that goes on in the background after it has ended for Tanda, when it writes between two others.
When the run itself changes such a file again, after it has read it, `tanda undo` refuses too, and says where the text of the other one is. When that message could be written, the next `tanda undo` goes past this run to older ones, and of those only runs that did not change the same file can be taken back, whatever is in it now. The copy stays until 20 more runs have written or the runs measure more than 200 MB together, also when the run was killed and nothing else of it is left to take back. A run that is too large for undo keeps such copies as long as they alone fit into the 200 MB, and says where they are, or which file has none. A run that is kept only for them does not count among the 20. A run that has read only what was there before that change does not
overwrite it: R010.
The last run is the one with the last change. When another run changed one of its files after it, that run goes first, and the output says how many were passed over and what stays. So it works towards the last run. When it can never reach it, because runs on the way changed files after each other in a circle, or anybody else changed
one, nothing is taken back, and the message names the files. One case cannot be told: a run B changes a file while a program that run A has started is still running. When B is one of the runs that are not kept any more, `tanda undo` takes
that change for one of the program, and takes it back with A. Where a file of the last run was changed by you after it, `tanda undo` says so and takes back no older run instead.
Whether a file is still the same is decided by its contents, never by length and time alone. So files that a run replaces, moves or deletes are read once when it writes. Only on FAT under Linux, a change that keeps length and time, in a file that the program never read, is not noticed before that. Its contents are in the backup. A file that nobody may read can be deleted, but `tanda undo` then
says where its copy is and takes nothing back.

Of all runs with the same project folder, one writes at a time, also in `save()` and `tanda undo`: the others wait, as long as their own time lasts and at most 60 s. Whoever has just written stands behind those who wait. For that, the system locks `.tanda/undo/lock`, and frees it when
the process ends. On a network folder this is as good as the locks of that folder, and where it has none, writing is R010. Taking back after an error or a stop waits 10 s and then
goes on without the lock: the message says so, and that another run may still write. Programs that do not know this lock are noticed too, up to the moment right before a file is replaced; a
change in the instant between the two is lost. Runs are ordered by their first change, and not by the clock.

**`save()`** writes all changes so far, together and with the same safety, for a program that goes on. When it fails, nothing was written, and a later `save()` can try again. Only when another program changed
one of the files, or their folders, all changes since the last `save()` are dropped: `state was changed by another program; the changes of 3 files since the last save() are dropped`. `save()` is a border, so that holds
also for changes from before a `try` around it. The program sees the disk as it is now, and can do the turn again. For a program that has called `save()` before, `exec` and functions of a
library do the same when they find such a change. For one that never did, nothing is dropped, and the end of the program is R010 too.

- What is saved stays. A later error, the end of the time and a stop take back only what came after the last `save()`, and the output lists what was saved. That holds for `try { }` too: when a `save()` ran inside of it, an error takes back what came
  after the `save()`, and also what the program had changed before the `try` stays saved.
- It does not touch what is open: connections go on as before, also when `save()` fails, and what was sent before or after it is never taken back.
  When `save()` comes back, the files are there for whoever gets a message that is sent after it. A message that was sent before can arrive before the files are there, and its files may never come, so send "saved" after `save()`.
- On Windows, `a0` and `A0` are one file, and `rename("a0", "A0")` is R010. To change only the case, rename it to another name, call `save()`, and rename that.
- `save()` waits until the disk has everything, so a game saves at a quiet moment and not in each frame. When the disk says that it could not
  write a file, `save()` is R010, `cannot write state to the disk: ...`, and all changes since the last `save()` are taken back. The end of a program that called `save()` does the same.
- `tanda undo` takes back one `save()` at a time, the last one first, and what was written after it at the end of the run counts as one more. As with runs, the last 20 are kept, 200 MB together, and always the one that ended last.
- When the program ends, the output has one line for each file, for the whole run. More than 10 000 files are not all listed, and a note says so.
- It needs no `needs` of its own: what it writes was declared already. Where nothing may be written there is nothing to save, and it does nothing. It cannot stand in a contract (C061). Inside of `par_map` it is R011, because
  other items may have done half of their changes.
- With `--plan` it writes nothing, and the diffs show all changes at the end. In a `test` nothing becomes final, and everything is taken back when the test ends. In both, an error in a `try` still goes back only to the last `save()`.
- In the MCP server it is the same as in the command. A program inside of another one (`tanda-embed`) asks its host, which may refuse it.
- After a crash or a power cut, also in the middle of a `save()`, every file is whole: as before that `save()`, as after it, or as it was written for a program that was started in between. Some files may be the one and some the other. A file that moves to a free name is
  there before the old name goes. Only a path that changes its kind in one `save()`, such as a folder or a link that becomes a file, can be missing for a moment. `tanda undo` takes all of that `save()` back. While `.tanda/undo` has the
  only copy of something from such a run, the run stays there, beside the last 20 and the 200 MB, and the next run that writes says so in a note. So does a run that could not be taken back after an error, and there a good `save()` of the same
  program is a run of its own. Nothing else limits their number. A temporary file, `.tanda-tmp-` and numbers, may stay beside them. From the first `save()` on, a
  run waits for the disk at each step, so that this holds for a power cut too. A run that never calls it does not wait, and there it holds for a crash of the program.
- After a `save()` the program keeps nothing of what it wrote, so it can be called without end. Without it, every change stays in memory until the end.

Text files keep their BOM (UTF-8 or UTF-16) and their line ends. A file that is not valid text is refused by `read`, with the name of `read_bytes`, and never rewritten through a guess.

`edit(path, old, new)`: `old` must be there exactly once. Line ends do not matter. When it is not there, R014 shows the most similar lines with their numbers; when it is there several
times, the numbers of each.

### TCP and UDP

```rust
needs net("localhost"), listen("0")

let server = listen("0");
let client = connect(f"localhost:{server.port()}");
let other = server.accept();
client.write("hello\n");
other.read_line()
```

`connect` takes a host and a port from 1 to 65535; an IPv6 address stands in brackets, `"[::1]:80"`. It is allowed and declared as for HTTP, by the name as it is written, and the messages name the host with its port. The user allows
the name, and with it every address that the system gives for it at that moment. The next address is tried when one fails, or after 250 ms while the first ones may still answer, for 30 seconds together, and `localhost` begins with `127.0.0.1`. The first that
answers is taken and the others are closed. `connect` and `send_to` always go there directly: a proxy of the environment is only for HTTP, and is neither used nor asked for here. Two ways to write the same host are the same host, also in `needs`: `127.1` is `127.0.0.1`, and `ñ.com` is `xn--ida.com`. A whole address in `needs` or `--allow-net`, `"http://localhost:9"`, stands for its host and port.

`listen` and `listen_udp` take a place: a port, or an address with a port. **Without an address only programs on this computer can connect**: `"8080"` is `"127.0.0.1:8080"`, and so is `"localhost:8080"`. All who reach the computer can with
`"0.0.0.0:8080"`, or `"[::]:8080"` for IPv6 (on Windows normally only IPv6, and on Linux mostly both), and that has to be written out in the program, in `needs` and in `--allow-listen`. Such a place covers the narrower ones of its port, and never the other way round. Port 0 is any that is free, which `port()`
tells, and covers only itself. Listening does not allow reaching, nor the other way round.

- `s.read(max)` waits for something and gives at most `max` bytes, and never more than 64 KB at once; empty is the end. `max` below 1 is R001. `s.read_line()` gives a line without `\n` or `\r\n`, also a last one without an end, and None when there is no more.
  A line of more than 1 MB (1 048 576 bytes without its end) is R013, once. The rest of it is dropped as it comes, and then the next line follows; `read` gives that rest instead. What is dropped takes from the time of `wait_line` like any other bytes. A program that speaks a protocol
  closes the connection after such an error: what follows may be meant as something else than a line, such as the body of a request. A line that is not UTF-8 is R004, and the next one is fine.
  When the other side breaks the connection, that is R013 once, and then the end. Half a line before it is dropped. What came before may be lost: Linux still gives it, and on Windows R013 comes at once.
- `l.accept()` needs room for one more open thing (section 7). When there is none and somebody comes, it waits a second for room and is then R013, which `try` catches; who came stays in the queue of the system. In `connect`, `listen` and the others a full table
  is R009, because there the program itself opened too much. So a server closes who is silent, and goes on when `accept` fails:

  ```rust
  if let Ok(s) = try { l.accept() } {
    let talk = try { if s.wait_line(5) { s.write(s.read_line().or("") + "\n"); } };
    s.close();
  }
  ```
- `s.close()` lets the other side have what was written. Only the sending ends at once. What still comes is dropped, until the other side closes too or is quiet for 200 ms, for 2 seconds and 16 MB at most. The program does not wait for that; the end of the run does,
  for all its connections together, and a stop does not.
  At the end the files are written, or taken back after an error, before the connections are closed; a stop closes them first. When `close()` comes back, no thread uses the thing any more, so its port is free again. That holds for each of several that close it at once.
- `s.write(x)` sends all of a Str or Bytes, and two threads that write at once do not mix. That it was sent does not say that the other side has read it. What was sent stays sent when the program fails, and `try` does not close anything.
- **Every wait ends with the time of the run**, R009, and with a stop: Ctrl+C, a signal or a cancelled call, also without a limit of time. `x.wait(seconds)` is for a time of one's own: true when `read`, `accept` or `receive` has something to do, which can also be the end of a connection, and false when
  the time is over. It takes the same times as `wait(seconds)`. A whole line may still take longer, one byte after the other: `s.wait_line(seconds)` is
  true when `read_line` can go on, with a line, the end or an error, and false when the time is over; what came stays for the next read. `close()` in another thread ends a wait with R010.
- `udp()` sends to whom it wants, with `net`, and receives only from the addresses that it sent to; it has a port after the first packet. When that one goes to this computer, the port is open to nobody else, and
  a later packet to another computer is R013: take another `udp()` for that. The same holds for `listen_udp("8080")`. `listen_udp(place)` receives from everybody, and `u.reply(from, x)` answers only an address that `receive`
  gave: any other is R011. A Udp knows the 10 000 addresses that it heard from or sent to last. A packet has at most 65507 bytes. The addresses
  of a name are looked up again after 10 seconds, and the permission is looked at for each packet. Packets can be lost or come in another order, as always with UDP.
- With `--plan`, `connect`, `listen`, `udp` and `listen_udp` are R011: nobody can know what the others would say.
- In `par_map`, a function that uses files, programs or the network gets a thread for each item, 16 at most, also on a computer with fewer processors, so two ends of a connection can be in two items. When an item fails, the
  waits of the others end, for connections and in `wait(seconds)`, also inside of a `try`, and the error that is shown is the one of the item that failed by itself. A program or an HTTP request of another item is still waited for.
  **An item must not wait for a later one where that may not have begun**, or it waits until the time of the run is over, and with `--seconds 0` until somebody stops it:
  - with more than 16 items, or when the system has no more threads to give;
  - inside of another `par_map`, with `--steps`, and when the function, with all that it calls, has a `try` and also changes files or starts programs. These take one item after the other.

### Libraries of the system

```rust
needs lib("user32")

extern "user32" {
  fn GetSystemMetrics(index: i32) -> i32;
}

GetSystemMetrics(0)
```

**Allowing a library is allowing everything.** `--allow-lib=user32` lets the program call every function of it, with any arguments, and such code can do all that the user can: no limit of this section holds for it. Nothing can
check that a declaration is right either. A wrong one can crash `tanda`, change memory of it or give nonsense, as in C. No library is loaded without the option, also not in the MCP server, whose process ends when a library crashes.

`extern "LIBRARY" { fn NAME(name: type, ...) -> type; }` declares functions of a library. They are called by their name like functions of the program, share their names with them, and need `lib("LIBRARY")`. One that has no
`out bytes` can also be a value: `xs.map(abs)`. The types are those of C, and exist only here:

| Type | In the program | |
|---|---|---|
| `i8 i16 i32 i64 u8 u16 u32 u64` | Int | A number that does not fit is error R001 and never cut. So is a result of `u64` over 2^63 - 1 |
| `f32 f64` | Float | For `f32` the nearest one is taken, as always with fractions. A number too large for it is R001 |
| `bool` | Bool | One byte, as in C. `BOOL` of Windows is `i32` |
| `ptr` | Ptr | `Ptr::NULL` is null |
| `cstr` `wstr` | Str | Text in UTF-8, or in UTF-16 as the functions of Windows with a `W` take it, with a zero at the end. A text with a zero character inside is R004 |
| `cstr` `wstr` as a result | Option<Str> | Copied at once, and None for null. Not valid text is R004, and more than 64 MB is R012. It is not freed: where the library asks for that, declare `ptr` |
| `in bytes` | Bytes | Only a parameter: the address of the first byte, to read |
| `out bytes` | Bytes | Only a parameter: the same, to write. The argument is a place that can change, a `let mut` variable or a part of one. No other variable changes with it |

- The library cannot see how long lent bytes are: give the length in another parameter, and make the buffer large enough, as in `let mut to = "\0".repeat(256).bytes();`. What a call writes past the end, or
  later through an address that it kept, breaks the program.
- To read what is behind a Ptr, declare a function that copies it: `fn memcpy(to: out bytes, from: ptr, len: u64) -> ptr;`. To give null where a function takes text, declare that parameter as `ptr`.
- A name is only looked for in the folders of the system: System32 on Windows, where `user32` and `USER32.dll` are the same, and the usual ones of Linux, where the name is that of the file, such as `"libm.so.6"`. It is never
  looked for in the project, the current folder or `PATH`. A name with a `/` is a path from the project folder, also in a file that is used, has to be allowed as it is written, and is never searched for.
- Pending changes go to the disk before a call, as with `exec`. What a library did stays done after an error, and the output says which ones were called. After a crash every file
  is whole, and `tanda undo` takes back what was written.
- The limit of time is looked at before a call. It cannot stop a function that does not come back.
- Many libraries belong to one thread, so they are refused inside of `par_map`: C062, or R011 where the checker cannot see it. With `--plan` a call is R011. There are no functions that a library calls back, and at most 1000 arguments.
- `GetLastError` of kernel32, right after another call, gives the error of that call.
- It works on x86-64, on Windows and Linux. Everywhere else a program with `extern` is checked, and a call is R012. So is a library or a function that is not there.

### Windows

```rust
needs window

let w = window("Square", 320, 240);
let mut x = 0.0;
while w.is_open() {
  if w.held("right") { x += 2.0; }
  w.clear("#141828");
  w.rect(x, 100, 20, 20, "white");
  w.show();
}
```

`window(title, width, height)` opens a window with a canvas of this size, 1 to 16384 pixels on a side. The window shows the canvas as big as it can, and the user may change the size of the window. Places are Float, in pixels of the
canvas from its left upper corner, also those of the mouse. What lies outside is cut off, and a place that is infinite or NaN draws nothing. The canvas keeps what was drawn until it is drawn over.

- `w.show()` shows the canvas, waits for the next of 60 frames a second, and takes in what the user did. It gives the seconds since the last one, and 0 the first time. Nothing that the user does is seen before the next `show()`.
- `w.held(key)` and `w.dragging(button)` say what is down now, `w.pressed(key)` and `w.clicked(button)` what went down since the last frame, also when it is up again. `w.typed()` is the text of that time, `w.wheel()` the turns of the wheel, and
  `w.mouse()` the place of the mouse, which can lie outside of the canvas.
- **Keys** are named by their place on an English keyboard: `"a"`, `"1"`, `"left"`, `"space"`, `"enter"`, `"escape"`, `"f1"`, `"pad_1"`; `"shift"`, `"ctrl"`, `"alt"` and `"super"` are both keys of that name, and `"left_shift"` is one. **Buttons** are `"left"`,
  `"middle"` and `"right"`. **Colors** are `"#ff8800"`, `"#f80"`, `"#ff880080"` with alpha, or black, white, gray, red, green, blue, yellow, orange, purple, pink, cyan and brown. A text that is none of these is C010 when it is a literal, and otherwise R004.
- `w.clear(color)`, `w.rect(x, y, width, height, color)`, `w.round_rect(x, y, width, height, radius, color)`, `w.circle(x, y, radius, color)` with x and y in the middle, `w.line(x1, y1, x2, y2, width, color)`, `w.polygon([(x, y)], color)` with at most 4096 corners, and `w.text(x, y, size, text, color)`,
  where `size` is the height of a line. `w.text_width(size, text)` is how wide it will be; the digits are all as wide as each other.
- Edges are smooth: a pixel that a shape covers in part gets a part of the color, so whole numbers are sharp. The letters are in `tanda`: Latin with its accents, and any other is an empty box. Pixels are the same on every system.
- `picture(bytes)` makes an Image of a PNG file, as in `picture(read_bytes("hero.png"))`, and `image(width, height, rgba)` one from Bytes, 4 for each pixel, row by row from the top. Neither needs a `needs`. A file that is damaged or no PNG is R004. `img.size()` is `(width, height)` in pixels.
- `w.image(image, x, y)` draws all of it in its own size. `w.sprite(image, part, place, flip, angle)` draws a part of it, in any size: both are `(x, y, width, height)`, `part` in pixels of the image and `place` in those of the canvas, and `flip` mirrors it from left to right. `angle`, which may be left out, turns it around the middle of `place`, in radians and clockwise, after `flip`; an angle that is infinite or NaN draws nothing. Pixels stay
  sharp and are never mixed. What `part` has outside of the image stays empty, and a side of 0 or less draws nothing. Windows and images that are open have at most 128 million pixels together: R009.
- `w.camera(x, y, zoom)`: what is drawn after it is seen from there. The point `(x, y)` comes to the left upper corner and everything is `zoom` times as big, until the next call; `w.camera(0.0, 0.0, 1.0)` is the canvas itself. It moves shapes, pictures and text, and not `clear`, `clip` or the mouse. A number that is not finite, or a zoom that is not above 0, is R001.
- **The end of a window.** When its user closes it, `w.is_open()` is false from the next `show()` on. That is no error, and neither is what the program still draws, so it comes to a good end and its files are written. After 600 more calls of `show()` it is
  R010, because a program that does not look would never end. After `w.close()` everything but `is_open()` is R010. The host closes windows at the end of the run, after everything else that is open.
- **Permission.** `needs window` and the option `--allow-window`, also in the MCP server: a window takes the keyboard from what the user does, and gets what is typed into it. With `--plan` it is R011. Without a screen, `window` is R012.
- **In a `test`** a window has no screen, and needs `--allow-window` all the same. `show()` does not wait there and gives 0 and then always 1/60, so a test is the same on every computer. Nobody presses a key.
- **Time.** A window counts for the limit of 60 s as anything else, so a game is started with `--seconds 0`. The message of R009 says so.
- Inside of `par_map` windows are R011: what is drawn would come in any order. `image` and `picture` work there.
- `w.view()` is `(left, top, scale)` of the canvas in the window, in pixels of the window. All are 0 when nothing of it is seen. It changes when the user changes the size of the window.
- `w.handle()` is a Ptr for a library that puts something of its own into the window: the HWND on Windows, the number of the window on X11, and `Ptr::NULL` in a test. It needs `lib`, declared and allowed.
- Windows and Linux with X11 or Xwayland. Everywhere else `window` is R012.

### 3D OpenGL windows

`gl_open(title, width, height)` opens a depth-buffered 3D OpenGL window (`GlWindow`) under the same `needs window` / `--allow-window` permission and `MAX_WINDOWS` limit (16) as 2D windows. It is refused inside `par_map` with R011.

- `gl_is_open(w) -> Bool` stays true until the user or program closes it.
- `gl_clear(w, r, g, b)` sets the background RGB color (`0.0..=1.0`) and resets the frame's triangles.
- `gl_camera(w, px, py, pz, tx, ty, tz, fov)` sets camera position, look-at target, and vertical field of view in degrees (`0 < fov < 180`).
- `gl_cube(w, x, y, z, rx, ry, rz, size, r, g, b)` appends a rotated, scaled shaded cube (rotations in radians, `size > 0`).
- `gl_triangles(w, verts, colors)` appends raw triangles from matching lists of `(Float, Float, Float)` tuples (multiple of 3 vertices, at most 100,000 triangles per frame).
- `gl_mesh(points, colors) -> Mesh` makes a shape from the same lists as `gl_triangles`, once, so that a program does not have to give them in each frame. It needs no `needs`, has at most 100,000 triangles, and takes a part of the memory of windows and images: 7 pixels for each corner. `mesh.close()` gives it back.
- `gl_textured_mesh(points, uvs, image) -> Mesh` makes a shape with a picture on it, from an `Image` of `picture` or `image`. `uvs` has one place in the picture for each point, with `(0.0, 0.0)` left and below and `(1.0, 1.0)` right and above; outside of that the picture begins again. Both sides of the picture are powers of two from 1 to 1024, and nothing is resized (R001). The nearest pixel is taken, without smoothing, and transparency is not used. The mesh keeps the picture when the image is closed. It takes of the memory of windows and images 8 pixels for each corner and the pixels of the picture; a frame that has the mesh keeps the pixels of the picture until `gl_show` or `gl_clear`, also when the mesh is closed. `gl_draw`, the light and the fog work on it as on any mesh: what is seen is the pixel of the picture where `gl_mesh` has the color of the corner.
- `gl_draw(w, mesh, x, y, z, rx, ry, rz, size)` adds a mesh to the frame, turned as a cube is. Its triangles count for the 100,000 of the frame.
- `gl_light(w, x, y, z, rest)` sets where the sun stands, seen from the scene, and the part of each color that is seen without it (`0.0..=1.0`). `gl_fog(w, from, to)`: from one distance to the camera on, a mesh takes the color of `gl_clear`, and at the other nothing else is left (`0 <= from < to`). Both stay until they are changed, and are for meshes only: cubes and `gl_triangles` keep the
  colors that they were given. A triangle has light on the side where its corners go against the clock. Fog is worked out at the corners, with the camera and the background that were set last, so `gl_clear` and `gl_camera` come before `gl_draw`.
- `gl_text(w, x, y, size, text, color)` writes in front of the scene. Places are in pixels of the size that `gl_open` was given, from the left upper corner, and the text grows with the window. The letters and the colors are those of `w.text`, without transparency.
- `gl_show(w) -> Float` renders and swaps buffers, returning seconds since the previous frame, and 0 at the first one, as `w.show()` does.
- `gl_key_held(w, name) -> Bool` checks whether a key (same names as 2D windows) is held down.
- `gl_key_pressed(w, name) -> Bool` says whether it went down since the last frame, also when it is up again.
- `gl_mouse(w) -> (Float, Float)` is where the mouse is, in the places of `gl_text`; it can lie outside. `gl_clicked(w, button)` says whether a button of the mouse went down since the last frame, also when it is up again, and `gl_dragging(w, button)` whether it is down.
- `gl_look(w, on) -> (Float, Float)` with `true` holds the mouse inside of the window, where nobody sees it, and gives how far it went between the last two frames, in pixels of the screen, to the right and down. With `false` it lets the mouse go and gives `(0.0, 0.0)`. While another window has the keyboard, the mouse is free, and it is held again when this one has it. Closing the window lets it go.
- `gl_close(w)` closes the window and releases what drew in it.
- Windows, with `opengl32.dll` from System32, and Linux with X11 or Xwayland, with `libX11.so.6` and `libGL.so.1`. Everywhere else `gl_open` is R012. In `tanda test`, `gl_open` creates a headless window without touching a GPU or screen.
- **What draws.** The variable of the environment `TANDA_RENDERER` is read when `gl_open` opens a real window. Not set, empty or `gl`: OpenGL. On Windows also `dx12`: DirectX 12 on the graphics card that Windows lists first, and `dx12-software`: DirectX 12 without a card, which is slow. Both are experimental and draw the same as OpenGL. Any other value, or one that this computer cannot do, is R012; OpenGL is never taken instead. When the card is lost, `gl_show` is R012 with the reason of the system, then and in every later frame.

### Gamepads

`gamepad(n) -> Option<Gamepad>`, with n from 0 to 3, is what a gamepad says now: `Gamepad {left, right, triggers, held, pressed}`. It is None when there is none, and another n is R001.

- `left` and `right` are the sticks, each (Float, Float) from -1.0 to 1.0, to the right and **down**, as places on a canvas. The middle, where a stick rests, gives 0.0. `triggers` is (Float, Float) from 0.0 to 1.0.
- `held` are the names of the buttons that are down, and `pressed` of those that went down since this gamepad was asked the last time, so a program asks once in each frame. The names: `"a"`, `"b"`, `"x"`, `"y"`, `"up"`, `"down"`, `"left"`, `"right"`, `"left_bumper"`, `"right_bumper"`, `"left_trigger"`, `"right_trigger"`, `"left_stick"`, `"right_stick"`, `"back"`, `"start"`.
  They go by the place: `"a"` is the lower one of the four, whatever is written on it. A trigger counts as a button from the half on.
- A gamepad keeps its number while it is there. A new one is found within a second.
- It needs `needs window` and `--allow-window`, for 2D and 3D alike, and no window has to be open. With `--plan` it is R011, and so inside of `par_map`. In a `test` there is none.
- On Windows it is XInput, and on Linux the devices `/dev/input/js*`. Everywhere else there is none.

### Sound

```rust
needs sound

let shot = tone("square", 660.0, 0.15);
shot.play(0.5).side(-1.0);
tone("sine", 880.0, 0.3).play(0.5).finish();
```

- `sound(bytes)` makes a Sound of a WAV file, as in `sound(read_bytes("shot.wav"))`: 8, 16, 24 or 32 bits, or float, with one or two channels and 100 to 768000 samples a second. Anything else is R004.
- `tone(wave, hz, seconds)` makes one without a file, which gets softer until its end. The wave is `"sine"`, `"square"` or `"noise"`; another text is C010 when it is a literal, and otherwise R004. 1 to 24000 Hz, and at most 60 s: other numbers are R001.
- `s.play(volume)` starts it and does not wait. 1.0 is as it was recorded, and 0 to 10 are possible: other volumes, also NaN, are R001. `s.play_loop(volume)` plays it again and again. Both give a `Playing`, and the same sound can play many times at once.
- `p.volume(v)` and `p.side(x)`, from -1.0, left, to 1.0, right, change it while it plays. `p.stop()` ends it, and `p.close()` is the same. `p.is_playing()` is true until its end. `p.finish()` waits until then; for one that repeats it is R010, because it would never end.
- After its end, or after `stop`, all of these do nothing and are no error, because a program cannot know in which moment a sound ends. Numbers that are not possible are R001 also then.
- **Permission.** `needs sound` and the option `--allow-sound`, also in the MCP server: a sound disturbs people. Only playing needs it, not `sound` and `tone`. With `--plan` playing is R011.
- **Without a device** playing is no error, and neither is a device that goes away: time goes on as if everything were heard. When another device is there, what plays is heard on it. When there was none from the start, none is looked for again, and the output has one line at the end:
  `note: nothing was heard:` and why. No call waits for the device: when it does not answer, or takes nothing for half a second, time goes on without it, and what plays is heard when it does.
- **The end of a run**, also by an error or a stop, ends all sounds. They fade out, and that takes at most 1 s. A program that only wants to be heard ends with `finish()`. `finish()` counts for the limit of time, and a stop ends it at once.
- **In a `test`** nothing is heard, and nobody has to allow it. Time goes on for sounds only with `w.show()`, by 1/60 s after the first time, with `wait(seconds)`, by so much, and with `finish()`, which does not wait. So a test is the same on every computer.
- **Limits.** 128 sounds play at once. One more takes the place of the oldest that does not repeat, and when all repeat it is R009. At most 1000 sounds, 512 million bytes and 3600 s of them are in memory together, with those that play: R009, before one is made that would be too much. A sample takes 2 bytes, or 4 in a file with more than 16 bits.
- Inside of `par_map` playing is R011, and so is everything with a `Playing`, also `close()`: what is heard would come in any order. `sound` and `tone` work there.
- Windows, and Linux with PulseAudio or PipeWire. Everywhere else it is as without a device.

## 6. Output

Written for a reader that pays for every word.

- The result: Str as it is; numbers and Bool as such; `()` and None show nothing. When nothing at all would be shown, it is `ok`, or `None` or `""` when that was the result. A list of records is a table: a line with the names separated by tabs, and one line per
  record. A list of simple values is one per line. A map of simple values is `key<TAB>value`. Everything else is compact JSON. Tabs and line breaks inside a cell are written `\t` and `\n`.
- Then the changes, one line per file: `~ src/a.rs +3 -1`, `+ new.txt +10`, `- old.txt -4`, `> from.txt -> to.txt`. With `--plan`, the diffs, and nothing is written.
- More than 200 lines or 16 KB is cut, and the last line says how much is left and how to see it: `... 812 more lines (--all, or take/skip)`.
- An error is one line, `R003 7:12 no field "sise" in {name, size}`, then the line of the source, and nothing else. In a file that the program uses it begins with the name: `lib/vec.tanda: R003 7:12 ...`. Errors of the checker come all together, at most 10.
- On Windows a file can be in use by another program that does not share it, such as a virus scanner. Reading, changing and taking back wait up to half a second for it, and then it is R010, `another program is using it`. After that nothing waits again for 5 seconds.
- After an error, files are as before the run or as the last `save()` left them. When that was not possible, the message says `not taken back:` with their names, and whether `tanda undo` can try again.
  That run waits for `undo` then, also with the old contents of files that another run or program changed since. Such a run, and one that was killed, is never in the way for ever: when a file is not as the run left it and no later run
  explains that, when it or its copy cannot be read, when putting it back fails again for a reason other than that a program is using it, or when two runs changed it in turns, `undo` takes back the rest, goes on to older runs, and a note says where the old contents are. A file that is back does not count as changed by that run any more. When a run that ended well has a file that is forbidden to read, it takes two undos: the first refuses, and the next goes past the run while that is so. A file that another program is using is waited for each time. With nothing else to take back it is R010 with the same words.
- After an error, two more things when there are any: `already ran: git; what it did is not taken back`, and `already saved, and not taken back:` with a line for each file that `save()` wrote.
- Without a limit of time (`--seconds 0`) each line of `print` comes out at once, before the rest and never cut. With `--json`, in tests and in the MCP server lines wait for the end, and then the last 10 MB of them are kept, after a line that says how many are gone.
- `--json` gives `{"ok":true,"value":...,"printed":[...],"changes":[...]}` or `{"ok":false,"errors":[{"code","line","column","msg","fix"}]}`. An error in a file that the program uses has its name in `file`, and others have no such field.
  After an error, `ran` and `saved` are there when they have something: names, and changes as in `changes`.
- With `--trace`, and in the MCP server with `"trace": true`, the output says what the run did: `trace: read a, b`, then `wrote`, `ran`, `reached` and `env` when there is something, and `trace: 12 ms`, the time of the whole run. The command writes these lines to stderr, and at most 50 names on each, all with `--all`. With `--json` it is `"trace":{"read":[],"wrote":[],"ran":[],"reached":[],"env":[],"ms":12}`. `read`: files whose contents were loaded, also all that `search` went through, not what `files`, `stat` and `exists` told. `wrote`: the changes of the run, after an error only what `save()` wrote, and nothing with `--plan`. `ran`: programs and libraries, without their arguments; what they did themselves is not known. `reached`: hosts with their ports, and nothing else of an address. `env`: names, also those that were refused. Never contents, values, headers or bodies. At most 10 000 names of each kind. A program that is refused before it runs has no trace.
- Exit code: 0 well, 1 error while running, 2 refused by the parser or checker, 130 stopped.
- **A stop** is Ctrl+C or a signal to end (SIGINT, SIGTERM and SIGHUP, unless it was ignored from the start, as with `nohup` and with `&` in a script), and on Windows also Ctrl+Break, closing the console, logging off and shutting down. For a program with a window, the window learns of the last two, and the end takes at most 3 s. Programs that were started are stopped, with those that they started, except one that left for a session of its own (`setsid`) on Linux and macOS. A program in `web_serve` first answers
  the requests that it has, for up to 8 s (2 s on Windows). What was not saved is
  taken back, no temporary file stays, and a line on stderr says `tanda: stopped, no file was changed`, or `tanda: stopped` and what stays, as after an error. A second one, from 1 s later on, ends those programs and the process at once: then `tanda undo` takes back what was not finished.
  When `tanda` itself is killed, the programs that it waits for end too: on Windows with all that they started, on Linux only the program itself, and on macOS none.

## 7. Limits

Defaults, which options change: 60 s, 10 million values in one list, 1000 calls deep, 256 MB of text or data in one value, 1000 things and 16 windows open at once, 1000 sounds in memory. All files of a program together are smaller than 2 GB. Going over is R009, which `try` does not catch; only `accept` without room is R013. What comes from outside is a mistake like others of its kind, which `try` catches: a file or a standard input larger than 100 MB is R010, an answer of HTTP larger than that is R013, and a list or map of more than 10 million values that a builtin cuts or reads out of one text or one Bytes (`lines`, `split`, `list` of Bytes, `json`, `csv` and the like) is R004; what the program itself puts together stays R009.
Json data has at most 256 levels: lists and maps inside of each other, an empty one too. Data nested deeper than 256 levels is not made: it is error R004 like any other mistake in data, where a text is read, where a value becomes data, and in `str`, `to_json`, `to_json_pretty` and `to_yaml`. `try` catches it. `print` and `f"{x}"` cut it and write `...`. A constant has at most 256 levels of any kind and a million values: C023.
YAML has at most 255 levels in brackets, and TOML 80 brackets in one value and 80 names in one key: more is R004 too, and so are more than 10 million values in one YAML text, with those that its aliases stand for.
All that the command holds in memory is at most 4096 MB (`--memory MB`, 0 for no limit). It is looked at as often as the clock, so a program can pass it by some tens of MB, or by what one operation makes. Going over is R009, and a server answers that request with 500 and goes on. A program inside of another one has this limit only when that one counts its memory, and the code of `--native` does not look at it.
There is no limit on steps unless one is given (`--steps N`). Where one operation passes two limits at once, either may be told.

`--seconds 0` is no limit of time, for a program that stays. Only the user can give it, also for the MCP server. What the program waits for keeps a limit of its own: 30 s for a request, as always, and 600 s for a program that it starts. That
one is then stopped with everything that it started, and it is R012, which `try` catches, because the time of the run is not over.

**Steps.** The same program with the same data takes the same number of steps on every computer and in every implementation, however it works inside. A program that would take more than N ends with R009
`more than N steps`, at the place of what passed N. What an operation costs is counted when it has ended, so when it fails its own error comes first, and it costs nothing. The exceptions are said here.
[docs/steps.md](docs/steps.md) has the same rules for each node of the checked tree, and examples that a test counts.

- **A call** of a function of the program or of a function value: 1, at the place of the call. It is counted before the function begins, when the arguments have their values. So is the call of `fn main()` that nobody wrote, at the place
  of `main`. What starts the program, a test, or a function from outside is not a call.
- **A call of a function of a library**: 1, and the weight of its arguments, at the place of the call. It is counted before the function begins, when the arguments have their values and the variables that it writes into were found, so it
  counts also when the call fails. The result costs nothing. It is not a call inside of another.
- **A turn of a loop**: 1, at the place of the whole loop. `for` counts it when it has the next item, before the body. `while` and `loop` count it at its end, when they go back to the condition: after the last statement, or by
  `continue`. So a turn of `while` that is left with `break`, `return`, `?` or an error is not counted, and one of `for` is.
- **A builtin that is given a function** goes over its list like `for`: 1 for each item that it takes, at the place of the builtin. `any`, `all`, `find` and `position` take no more items than they need. A lambda that is written
  as the argument is the body of this loop and not a call. Everything else is called for each item, 1 more: a name of a function or of a variable, and an `if`, `match` or block with statements that gives a lambda. `par_map` always calls
  its function, also a lambda, so an item costs it 2, however many threads there are; when an item fails, the later ones do not count. `map` and `and_then` of Option and Result have no loop: only a call counts.
- **Data** costs its weight. The weight of a value is 1 for each full 1024 bytes of a Str (its UTF-8) or Bytes, 32 items of a list or 16 entries of a map, and 0 for everything else. Json data weighs what the text, list or map in it weighs.
  What is inside of the items is not weighed. A Sound weighs 1 for each full 1024 bytes of its samples (section 5), but only as the result of `sound` and `tone`: to play it costs nothing more.

| Operation | Costs the weight of |
|---|---|
| `a + b` of texts, Bytes or lists | each part but the first. `a + b + c` is one operation with three parts, whatever its brackets are, and `x += a + b` is `x + a + b`. Counted whole when all parts have their values, before they are joined and before the place `x` is looked for, so also when that fails |
| `f"..."`, `x[a..b]` | the result |
| A range that becomes a list | the result, where it becomes one: in a `let`, an argument, or one branch of an `if`. Nothing when the range itself is what a `for` or a builtin with a function goes over |
| A value that becomes Json | the result. Nothing when it is a constant |
| `==` `!=` `<` `<=` `>` `>=` | the lighter side |
| `flat_map` | each list that the function gives, besides the turns |
| `sort_by` `min_by` `max_by` `group_by` `partition` | the list, besides the turns, when all of them are done. Also when it is a range |
| `list.insert` `list.remove` `map.remove` `json.remove` | the place before the change, the other arguments and the result |
| What looks at or changes one place: `len is_empty first last get push pop` of lists, `len is_empty get has insert` of maps, `get has set list str int float bool is_null` of Json, `str.is_empty`, `len get int_be int_le float_be float_le` of Bytes, and everything of Option and Result | nothing |
| Every other builtin, also of the host | the arguments and the result, without the place that it changes |

Nothing else costs anything: literals, fields, `x[i]`, `x[i] = v`, patterns, arithmetic.

**A constant** is a literal, a number with `-` in front, the name of a `const`, the value of a parameter that a call left out, and a list, tuple, record, struct or variant with only constants in it. A map and what an operator gives are none. **A value becomes Json** once, as a whole, where Json
is expected. Only in a list or map that is written there with items of different types, each item becomes Json on its own, and the list or map does not.

**What is short for something else costs what the longer form costs:** `t[a..]` is `t[a..t.len()]`, and `t[..b]` is `t[0..b]`. `str` and `Some` as functions are `|x| str(x)` and `|x| Some(x)`. `x.to_string()` is `f"{x}"`, and an f-string without
holes is a literal. `m.iter()` of a map is `m.pairs()`. `[x; n]` is `(0..n).map(|_| x)`, with `x` found out once.

The limit of **calls inside of each other** counts what is a call here, and nothing else. So `xs.map(|x| f(x))` is one call deep, and `xs.map(f)` as well.

**Release mode** (`--llvm --release`, to run a program or with `tanda build`; off unless asked for) gives up two things for speed, and nothing else:

- **Steps are not counted.** `--steps` cannot be given with it, and the number of steps that a run reports says nothing. `--seconds` still holds: a run that takes longer ends as if it was stopped, with exit code 1 and `it took more than N s`
  on the error output, and not as an R009 with a place in the program.
- **Which bits a NaN has is not said.** A NaN is still a NaN to every operation and is shown and written as always, but `Bytes` made from the bits of a number may differ from those of the interpreter, and from one build to the next.

Overflow, division by zero, bounds, depth of calls, the limits of memory and of values, and permissions hold as without it.

**Whole numbers that wrap** (`--llvm --release --wrap-overflow`, to run a program or with `tanda build`; off unless asked for, and only with the three written out) gives up one more thing:

- **`+`, `-`, `*` and unary `-` of whole numbers that are written in the program, also as `+=`, `-=` and `*=`, do not report a result that does not fit.** The run goes on with the low 64 bits of it: `9223372036854775807 + 1` is `-9223372036854775808`. So a program that
  the other modes would have ended with an error, and that would have changed no file, can show and write wrong numbers, take the wrong branch, read another item of a list than it meant to, or run until `--seconds` ends it.
  An index is still checked: it never reads or writes outside of a value. Permissions are asked for every file, program and address as always, also for one whose name came out of such a number.
- What divides, also `%`, the builtins such as `sum` and `abs`, the end of `a..=b` and what the checker computes of constants are checked as before. A program that runs in the interpreter after all, because it has routes or `Shared`, is checked too.

## 8. Codes

`P0xx` parser: P001 something else was expected, P002 bracket not closed, P003 text or comment not closed, P004 unknown character or escape, P005 number too large, P006 nested too deep,
P007 something of another language, P008 cannot be assigned, P009 declaration or statement out of place, P010 a file of `use` that is not there or cannot be used, P011 markup of a view that is wrong, or a value in it where it would be code. `C0xx` checker: C010 unknown name, also of a key, a button, a color or a wave, C011 defined twice, also a key that a map is written with twice, C020 unknown field, C021 unknown method, C022 wrong number of arguments, C023 type does not fit, C024 type cannot be found out,
C030 cannot change, C031 change of a captured variable, C040 match not complete, C041 pattern does not fit, C050 `break` or `return` out of place, C060 missing `needs`, C061 effect in a contract, C062 a library inside of `par_map`. `R0xx` are in `core/src/host.rs`.
Unknown names, fields and methods say which one was probably meant.

## 9. A program as one file

`tanda build app.tanda -o app` makes a file for Windows (`app.exe`) or Linux (`app`) that runs without `tanda`. It has the program and the files that it uses in it, and does what `tanda app.tanda` does: results, output, errors and exit codes are the
same. How it runs the program is not said and may change. [Decision 026](docs/decisions/026-one-file-to-give-away.md) has the reasons.

- The program is checked when it is built. What is wrong is said as by `tanda check`, with exit code 2. No file is written then, and none when `needs` names more than the options allow: that is R011, with exit code 1.
- The same program, files, options, icon, name and runtime give the same file, byte by byte. Nothing in it is compressed or hidden, and who has the file can read the program.
- With `--llvm` the file also has the code that an installed `clang` made of the program, and who runs it needs no `clang`. It is for the system that builds it only, and it is larger. With another `clang` the bytes may differ.
- **What it may do** is fixed when it is built, with the options of the command: `--allow-read`, `--allow-write`, `--read-only`, `--allow-exec`, `--allow-net`, `--allow-env`, `--allow-lib`, `--seconds` (60 without it), `--steps` and `--memory`. `app --tanda-needs`, as the first argument,
  shows it and runs nothing. **This limits mistakes and is no protection:** who has the file can change it.
- Every other argument is for `args()`, also those that begin with `-`, and `--`.
- **The project folder** is the one in which it is started. With `--own-folder` it is the folder of the file, where a link to the file counts as the file. Relative paths, also those of `--allow-read`, `--allow-write` and `extern`, begin there.
- Its output is not cut. Its messages name no options and do not speak of `undo`, and a stop is `NAME: stopped`. What `tanda undo` needs is written as always, into `.tanda/undo` of the project folder.
- `--name` is what messages, windows and Windows call it, and without it the name of the file. `--app-version` is one to four numbers.
- For Windows: `--icon FILE.ico`, and `--no-console` for a program without a console window. Such a program writes to its standard output and error when it was started with them. Otherwise its output is lost, and an error is shown in a window.
- `--target windows-x64`, `linux-x64` or `linux-arm64` builds for another system, with `--runtime FILE`, the `tanda` of that system. It has to have the same version and to be whole. Nothing is downloaded. The folders that are
  allowed are written as that system reads them. From Windows to Linux, `\` in them becomes `/`, and one with a drive is an error.
