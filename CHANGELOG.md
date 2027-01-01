# Changelog

What somebody who uses Tanda notices. The newest version is on top, and its text becomes the text of the release. **Breaking** marks what makes a program that worked stop working, with what to write now.
Until 1.0, a new middle number (0.3) may break programs, and a new last number (0.2.1) does not.

## Unreleased

- A server asks the system less for each request: two calls where it made four, seen with `strace` on Linux. No gain in requests per second has been measured: the computer that it was tried on was busy.

## 0.9.0 (2026-12-31)

- **Experimental**, on Windows: with the variable `TANDA_RENDERER=dx12`, 3D windows are drawn with DirectX 12 instead of OpenGL, and with `dx12-software` without a graphics card. They show the same, and are not meant to be faster yet. Without the variable nothing changes. It is the first step of [a renderer of our own](docs/decisions/067-own-renderer.md).
- A server no longer stops answering, and no longer ignores a stop, when nobody reads its standard output or standard error: from `web_serve` on, lines wait in a buffer of 1 MB for each of the two, and what does not fit is dropped and counted, with a note on standard error. A line may reach the output a moment after the answer of its request, and a process that is killed with no chance to stop can lose it. Before, `log_*`, `print` and the lines about failed requests and jobs waited for the reader.
- The lines about failed requests and jobs no longer show the marks that change the direction of text as they are: a job line and a request line write them as `\u{...}`, and a `500` line of a page part or a WebSocket puts a space.
- With `--workers`, the thread that ran a handler also writes the answer to the connection. Before, one thread wrote all answers, and that was most of the work of a small request. More workers still add little: how much this gains has not been measured on an idle computer, and each request now takes more processor time.

## 0.8.0 (2026-12-31)

- Logs with levels: `log_debug`, `log_info`, `log_warn` and `log_error` write a line with the time to standard error, and `log_level("warn")` leaves out the lower ones. Line ends and other control characters in the text are escaped, so what a visitor sends cannot forge a line.
- Jobs in a server: `@every("30 s") fn cleanup(db: Db) { ... }` runs while `web_serve` does, with the services that it asks for. It never overlaps itself, and when it fails the server says so and goes on. In a `test`, `web_tick(60)` runs what a minute would run, without waiting.
- Sessions can outlive the server: `session_file(".sessions")` before `web_serve`, with `needs write`, keeps those of `session_start` in a file, so a restart or an update signs nobody out. The file has the hash of each token, never the token. Without the call nothing changes.
- `--wrap-overflow`, with `--llvm --release`, to run a program or with `tanda build`: `+`, `-` and `*` of whole numbers no longer end the run when the result does not fit, and go on with its low 64 bits. A program with such a mistake then gives wrong results instead of an error, so it is off unless asked for. Bounds, depth of calls, memory, division by zero and permissions are checked as before. See [faster code with LLVM](https://tandalang.dev/llvm/#--wrap-overflow).
- Much faster with `--native` and `--llvm`, also with `--release`: the bit methods of Int, `wrapping_add` and `wrapping_mul`, `floor`, `ceil` and `round`, and `min` and `max` of two Floats are now a few instructions where they are used, instead of a call into the runtime, and calls of `pow`, `sin`, `cos`, `tan`, `atan2`, `ln`, `log2`, `log10` and `exp` into it cost much less. Results and errors are the same.

## 0.7.0 (2026-12-31)

- Short programs start sooner with `--llvm` and `--llvm-auto` when their code is kept: they pass over the program and write it for `clang` only when it has to be made. After a new build of `tanda`, all code is made again.
- A little faster with `--llvm`, with and without `--release`, where small functions call each other often: a function asks once whether the stack is nearly used up, not again for each call that was put into it. The limits are the same.
- File uploads: a route can take files of a form (`multipart/form-data`) as `Upload { name: Str, type: Str, data: Bytes }`, as a parameter (`photo: Upload`, `Option<Upload>`, `[Upload]`) or as fields of a struct beside its texts, also in `Result<T, Form>`. `name` is made into one harmless name of a file. Limits of the whole body, of each file, of the number of parts and of their headers are set with `@limit`. Give the form `enctype="multipart/form-data"`; `on:submit` then sends the files too.
- `web_ask` takes a body of `Bytes`, so a `test` can send what is no text.
- **Breaking:** the script of a page leaves the files of a form without `enctype="multipart/form-data"` out of what it sends. Before, it sent the text `[object File]` for each. To get the file, add the `enctype` and take an `Upload`.
- **Breaking:** the script of a page sends a form with `enctype="multipart/form-data"` as that, and no longer as JSON, so a route that takes no `Upload` answers 415, as it did without the script. Take the `enctype` away, or take an `Upload`.

## 0.6.0 (2026-12-30)

- Classes and inheritance: `class Product(name: Str, cents: Int)`, with the constructor in the head, `private`, `requires`, one parent class with `override` and `super`, `abstract class`, and `match` on which class it is. Objects are values that are copied. See [classes](https://tandalang.dev/classes/).
- Editors: names, hovers, completion, rename and the outline know classes, and they have colors.
- A change of a page matches fields by their names when an element comes or goes between them, such as a message of a mistake.
- `on:input` and `on:change` work in pages. Before, they were accepted and did nothing. Typing is sent when it stops for 0.3 s, and the answer leaves the focus, the cursor and what was typed since. Passwords are not sent while they are typed.
- A handler can take the body as bytes, with a parameter such as `data: Bytes`. In such a route `req.body` is empty, and the checker refuses a handler, guard, middleware or other function of the route that reads it.
- **Breaking:** a request whose body is not UTF-8 is answered with 400, unless the handler takes `Bytes`. Before, `req.body` had other bytes than those that were sent. No middleware or filter runs for such a request. To take such a body, add a parameter of `Bytes`.
- **Breaking:** an element with two `on:` attributes is refused (P011 in a view, R001 in `el`). The second one never did anything: take it away, or put it on an element inside.
- Fixed on Windows: while another program replaced or moved a file, reading or writing it could fail with `R011`, naming a place in `$Extend/$Deleted`, although the file is one that is allowed. The same kept a link to such a file out of `files`, and could give the editor a wrong name for the file or say that it leads out of the folder.

## 0.5.2 (2026-12-30)

- Fixed: a struct and an interface with one name, of which one has type parameters, ended the checker with an error inside of tanda.
- Fixed in editors: renaming a field left out the places where it is assigned to, as in `a.x = 1`, and refused to rename. Hover knows these places too.
- Rules beside the fields of a struct: `struct NewUser { @filled name: Str, @email mail: Str, @min(10) password: Str }`. A body that breaks one is answered with 422 and what is wrong with each field, before the handler runs. `@min`, `@max`, `@pattern`, `@filled`, `@email`, `@url`, a text of your own for each, and
  `@check("dates")` for rules about the whole value. `mistakes(value)` asks for them anywhere.
- `openapi("Shop", "1.0")` describes the routes of the program in OpenAPI 3.1, with their types and rules, for clients and tools: `@get("/openapi.json") fn docs() -> Json { openapi("Shop", "1.0") }`.
- `web_use(value)` in a `test` puts something else in the place of a service, such as a database in memory, for every `web_ask` after it.
- The example `examples/shop/` is a whole API: accounts, tokens, products and orders in SQLite, with rules, its description, and tests without a port.
- A service can be behind an interface: with `@singleton fn mail() -> Mail { ... }`, a handler asks for a `Mail`, and a test puts another one there.
- Fixed: `@guard`, `@middleware` and the others could take a method with the name in their text instead of the function.
- The IDE has a setting, off by default, that runs and tests programs as native code, as `--native` does. They run in a process of their own, with the same permissions, limit of time, Stop and undo. Plan and the debugger use the interpreter, as do programs that native code cannot run yet.
- Faster with `--llvm`, with and without `--release`: comparing a text with a short one that is written in the program, as in `c == "a"` or a `match` on texts, is done in place.

## 0.5.1 (2026-12-30)

- Faster with `--llvm`: programs that compute with floats take less time, without `--release` too, and `clang` needs less time for them. With `--release`, `clang` now tries harder (`-O3`, with vectors).
- `--llvm-auto` starts `clang` only when a run has lasted 100 ms. Before, every shorter run started one and stopped it.

## 0.5.0 (2026-12-30)

- Faster: with `--native`, a sum such as `total += 1` in a loop is no longer checked for overflow when the turns of the loop are too few for one.
- `tanda --llvm app.tanda` runs a program as machine code that `clang` 16 or newer optimizes, on Linux and Windows x86-64. It is off unless asked for, and does what `tanda --native` does, errors and limits included. The code is kept, so only the first run of a program pays for making it.
- `tanda build --llvm` puts that code into the program, which runs without `clang`.
- `--release`, with `--llvm`, does not count steps and does not say which bits a NaN has. Everything else is checked as before.
- **Breaking**: no program may read or write `tanda/code` in the folder for caches, where `tanda` keeps the code of `--llvm`, nor move or remove a folder that it lies in, such as `~/.cache` or `%LOCALAPPDATA%`. To clear a cache, remove what is in it, and leave `tanda`.
- Editors: completion and hover know the annotations, `@` then `get`, `guard`, `limit` and the others. Before, `@get` was described as the HTTP client `get`.
- Fixed in editors: renaming a function that `@guard("...")`, `@middleware`, `@interceptor` or `@filter` names was refused. The name in the text is changed with it now, and go to definition and hover work there.
- Editors: annotations, `use`, `trait` and `impl` have colors, and the IDE opens the list of annotations when `@` is typed.
- Editors: inside of `@guard("`, `@middleware`, `@interceptor` and `@filter` the names of functions are proposed, and inside of `@limit("` what it limits.
- Fixed in the IDE: a program that takes in other files with `use`, among them views, could not be planned, run, tested or debugged: "there are no other files here".
- The IDE shows the mistakes of views, `.tanda.html`, and of programs with several files, as they are typed. It no longer says that there are no files where the language server cannot see them.
- The IDE has a setting for how many requests a server answers at once, as `--workers`.
- The extension of VS Code has the settings `tanda.native` and `tanda.workers`, and snippets for routes, guards and a database.

## 0.4.0 (2026-12-30)

- `tanda --workers 4 app.tanda` lets a server work on up to 4 requests at once, for the routes whose handlers change nothing: they compute, read files, or wait for another server. A request that writes, uses a `Shared` or a database, or counts with `rate_limit` still runs alone, and requests begin in the order in which they came. It is off unless asked for. [Decision 060](docs/decisions/060-handlers-side-by-side.md)
- **Breaking** for programs in Rust that use `tanda-embed`: `Limits` has a new field, `workers`. A `Limits { ... }` that names all fields needs `..Limits::default()`.
- `w.sprite` takes an angle as a last argument that may be left out, and turns the picture around the middle of its place.
- `w.camera(x, y, zoom)` moves and zooms what a 2D window draws next.
- **Breaking:** a function of the program with the name and the arguments of a new method is no longer called as one: `w.camera(x, y, zoom)`, `w.sprite(image, part, place, flip, angle)` and `text.obj()` are the builtins now. Write `camera(w, x, y, zoom)` for your own, or give it another name.
- `text.obj()` reads the shape and the material names of a 3D model from an OBJ file, for `gl_mesh`.
- 3D shapes can have a picture: `gl_textured_mesh(points, uvs, image)` makes one for `gl_draw`, with sides of the picture that are powers of two up to 1024. `text.obj()` gives the places in the picture as `uvs`.
- Fixed: while a cursor was open, the next statement of a database in memory waited forever. Cursors that keep all connections are now an error.
- Fixed: a WebSocket handler that died inside of a transaction left the database taken.
- Fixed: `http_file` gave a hidden file when a link with another name led to it.
- Fixed: many `if` words one after the other ended the parser with a stack overflow instead of a message.
- A list that is over the limit of a host already can lose items in the interpreter, as with `--native`.
- Fixed: a misspelled method of the program was answered with its name, but without the repair.
- Fixed: `--native` gave R009 where the interpreter gives R004, for Json data nested deeper than 256 levels and for a list that is too long because of the text that was cut, so `try` did not catch it.
- `web_serve` answers the requests that it has before it ends, after Ctrl+C or a signal such as the one of `docker stop` and systemd. It takes nobody new, and waits for up to 8 s (2 s on Windows). A second Ctrl+C ends it at once.
- Fixed: SQL could open or write any file when the name was not a text in the SQL itself, as in `attach @path` or `vacuum into @path`, and `pragma temp_store_directory` chose a folder.
- Fixed: a view wrote a refused address or style as it was when it had the same length as what replaces it, such as `javascript:alert(123)` in `href` or `</style` in a style.
- `tanda --watch app.tanda` starts a program again when one of its files is saved, and the pages that are open in a browser follow. A mistake is shown over the page, and the program from before goes on.
- An action changes only what is different in the page. The focus, what is being typed in other fields and what is open stay. `data-key` names the rows of a list, and `data-tanda-keep` leaves an element to a script.
- `tanda check views/shop.tanda.html` checks a view by itself.
- `text.url_encode()` makes one part of an address, for example for `Location`. Views do this by themselves.
- The extension of VS Code colors views, shows their mistakes when they are opened and saved, and has snippets for them. **Tanda: Run This File Again After Each Change** starts `tanda --watch`.
- `@later { ... } @else { ... }` in a view sends a page before its slow part is ready, and the part follows. `@cache "menu", 60 { ... }` keeps a part for all visitors. As functions they are `later`, `html_cached` and `html_forget`.
- Functions, structs and enums of a program can have type parameters: `fn largest<T: Ordered>(items: [T]) -> Option<T>`, `struct Page<T> { items: [T], total: Int }`, `enum Found<T> { One(T), Nothing }`. The types are found from the arguments, or written, as in
  `load::<Row>(text)`. The body is checked once, and the bounds `Ordered`, `Number`, `Key`, `Data` and `Row` say what it may do with a `T`. Section 3 of `SPEC.md` has the rules.
- Methods and interfaces. `struct Memory: Store { rows: {Int: Str}, fn find(self, id: Int) -> Str { ... } }` has functions of its own, and `mut self` changes the variable that a method is called on. `interface Store { fn find(self, id: Int) -> Str; }` says what a type has to have. It is a bound, `<S: Store>`, and a type:
  `[Store]` holds values of several types. `trait`, `impl` and `&mut self` are read as the same. Section 3 of `SPEC.md` has the rules.
- Shorter ways to write. Section 3 and 4 of `SPEC.md` have the rules, and [decision 031](docs/decisions/031-shorter-ways-to-write.md) the reasons.
  - `prices.get("tea") ?? 0` is the value or another one, and `x ?? return` leaves the function. `Int?` is `Option<Int>`.
  - `box(3, unit: "cm")`: an argument can have the name of its parameter, in any order, and any parameter with a value can be left out.
  - `struct Job { name: Str, times: Int = 3 }`: a field can have a value for whoever leaves it out, also in JSON, YAML, TOML, CSV and the body of a request.
  - `type Point = (Float, Float);` and `type Rows<T> = [T];` are other names for types.
  - `if let Some(a) = x && a > 2 && let Some(b) = f(a) { }`, and the same after `while`.
  - `Open` for `State::Open` wherever only one enum can be meant, `[..xs, 1]`, `print(a, b)`, `x => x + 1` beside `|x| x + 1`, and `fn double(x: Int) -> Int => x * 2;`.
- Databases with SQL: `sqlite("shop.db")` opens one in a file, and `db.query::<User>("select * from users where age > @min", {min: 18})` gives the rows as structs. `db.one`, `db.run`, `db.many`, `db.cursor` for many rows, and `db.transaction(|tx| ...)`, which takes everything back after an error. The checker compares each `@name` in the SQL with the fields that are given. A plan and a test work on a copy. [Decision 040](docs/decisions/040-databases.md)
- PostgreSQL: `postgres(env("DATABASE_URL").expect("..."))` with the same functions, and `db.call::<Move>("transfer", {source: 1, target: 2})` for stored procedures and functions. Up to 16 connections are shared, statements stay prepared, and a connection to another computer is encrypted and checked by itself. A plan only reads, and a test takes everything back.
- Migrations: files with SQL in `migrations/`, with `-- up` and `-- down`. `tanda db new add_email` makes one, `state` says what has run, `plan` shows the SQL, `up` runs it and `down` takes it back. `db.migrate("migrations")` does it when a program starts.
- `db.insert("users", user)` and `db.update("users", user, "id")` write a struct or a list of them without the SQL.
- New error code R015: a database refused a statement.
- **Breaking:** `Db` and `Cursor` are types now, so a `struct` or `enum` needs another name.
- **Breaking:** all that a run holds in memory is at most 4096 MB, and more is R009. Before, a program that kept adding ended without a message, or took the server with it that it was a request of. A program that needs more says `--memory 8192`, or `--memory 0` for no limit. Built programs take the option of `tanda build`.
- **Breaking:** a map that is written with the same key twice, as `{"a": 1, "a": 2}`, is C011. Before, one of the values was left out without a word. Write the key once.
- Names from other languages are answered with what to write: `parse_int`, `substring`, `push_back`, `range(n)`, `console.log`, `Math.floor`, `exit` and many more. Repairs that were offered and then refused are gone, such as `.pairs()` for `m.contains(k)`, `"get"` for `.set`, `"edit"` for `exit` and `1.sleep()`. A method of another kind of value no longer finds a function that takes something else, so `xs.window(2)` does not speak of windows.
- A word of the language where a name belongs, as in `fn match`, is said to be one.
- A run that writes says when somebody else changed, during the run, a file that it had only read: `note: changed by someone else during the run, after it was read: config.json; ...`. It is a line of the output, also in `--json` and in the MCP server, and no error.
- `--trace`, and `"trace": true` for the MCP tool, say what a run did: the files that it read and wrote, the programs that it started, the hosts that it reached, the variables that it asked for, and how long it took. Names only, never contents, values or more of an address than its host. With `--json` it is a field `trace`.

- Views: files of HTML with values and logic, `use "views/shop.tanda.html";`. `@view shop(items: [Item])` makes a function that gives an `HtmlNode`, with `{values}`, `@if`, `@for`, `@match`, components as `<Card title="...">`, layouts and sections. The checker knows every type in them and says the line in the HTML. Values are
  escaped by their place: text, attributes, addresses, styles and JSON. New code P011. The example is `examples/tickets/`, an application with accounts and a database.
- Forms that come back with their mistakes: a handler takes `Result<New, Form>`, and `Err` has what was typed and what is wrong with each field. `form(new)` makes a `Form` for rules of your own. An `@action` may answer 422 with the whole page or 303, and both work with JavaScript and without it.
- `http_file("public", path)` answers with a file of a folder, and never with one outside of it.
- **Breaking:** an `HtmlNode` can no longer be read from JSON or a form (C023), because its markup is sent as it stands. Read a Str, and show it with `text(...)`.
- Gamepads and the mouse in 3D: `gamepad(0)` gives sticks, triggers and buttons. `gl_look(w, true)` holds the mouse in the window and gives how far it went, to look around; `gl_mouse`, `gl_clicked` and `gl_dragging` are for menus. The example is `examples/games/moon_garden.tanda`. **Breaking:** `Gamepad` is a type now, so a `struct` or
  `enum` needs another name.
- 3D scenes: `gl_mesh(points, colors)` makes a shape once, and `gl_draw` puts it into a frame as often as wanted, with the light of `gl_light` and the haze of `gl_fog`. `gl_text` writes in front of the scene, and `gl_key_pressed` says whether a key went down since the last frame. The example is
  `examples/games/island_flight.tanda`. **Breaking:** `Mesh` is a type now, so a `struct` or `enum` needs another name.
- Pictures from PNG files: `picture(read_bytes("hero.png"))` makes an Image, and `img.size()` is its width and height. `w.sprite(image, part, place, flip)` draws a part of it in any size, so one file can hold all pictures of a game.
- A handler of `@get`, `@post` and the others takes what it needs as parameters with types: `fn one(id: Int)` for `/orders/:id`, `page: Int = 1` for `?page=2`, and a struct for the body, as JSON or as a form. What does not fit is answered with 400, and the
  handler is not called. It may give any value that JSON can hold, None is 404, and `@status(201)` sets the status. Handlers with `HttpRequest` and `HttpResponse` work as before.
- `@guard("signed_in")` asks a function before a handler, for example whether the visitor may do this. It works with `@ws` too.
- What a server does around many handlers: `@middleware("log")` runs before and after, `@interceptor("envelope")` changes what a handler gave, and `@filter("problem")` makes the answer for errors. They stand on a handler, or on a struct with `@controller("/api")`, and
  then hold for every path below it. [docs/decisions/035-the-way-of-a-request.md](docs/decisions/035-the-way-of-a-request.md) has the order, and what NestJS and ASP.NET call the same.
- A handler can give `Result<T, E>`. `Err(HttpError { status: 409, code: "taken", message: "..." })` is an answer with that status, and a type of your own goes to the `@filter` that takes it.
- `@limit("body", "5 MB")` and `@limit("time", "2 s")` for a handler or for all below a path. Without them a body has at most 1 MB, and a request is worked on for 30 seconds at most, so a handler without an end no longer stops the server.
- `web_ask("GET", "/orders/1", "", {:})` asks the routes of the program itself, without a port. So a `test` can try a whole API.
- Services: `@singleton fn db() -> Db { sqlite("shop.db") }` is made once, before the server listens, and every handler, guard, middleware or filter with a parameter of type `Db` gets it. `@scoped` is made once for each request and can refuse it, so `fn pay(user: User)` runs only for who is signed in. Circles, and a singleton that keeps something of one request, are found before the program runs.
- `Shared<T>` is a value that requests change together: `hits.update(|n| n + 1)`. **Breaking:** `Shared` is a type of the language now, so a `struct` or `enum` needs another name.
- The description of the MCP tool names the builtins for servers only when the user allows `listen`.
- **Breaking:** the message of an error in a handler is not sent to the visitor any more, because it can have paths and data in it. It is printed, and the answer is `{"error": "internal error"}`. For the text of before, write a `@filter` that sends `e.message`.
- `@page("/", "Title")` has a title, and a page that begins with `el("html", ...)` decides about its whole document and still has actions.
- A form with `on:submit` works without JavaScript, and a submit button with a name is sent with its form.
- A server keeps many connections open at once, so an idle one no longer holds up the others. WebSockets have rooms: `ws.join(room)`, `ws.leave(room)` and `ws.broadcast(room, text)`.
- 3D with OpenGL on Linux too, with X11 or Xwayland.
- Pages from the server are made several times faster: a node holds its finished HTML and no tree. A wrong tag is an error at its `el` now, and not at `render_html`.
- **Breaking:** a server is closed to the pages of other sites. A browser that sends a `@post`, `@put`, `@patch`, `@delete`, `@action` or a WebSocket from another site gets 403, and `OPTIONS` no longer allows every site. `web_allow_origin("https://app.example.com")` lets one in, and `"*"` all of them, without cookies.
- **Breaking:** a page of `http_page` or `@page` runs only the scripts that the program put into it with `el("script", ...)`, so an attribute such as `onclick` does nothing. The name of an attribute with a space, a quote or a slash is error R001: before, a name from a visitor could bring an attribute of its own.
- Passwords: `password_hash(password)` gives what to keep, with Argon2id, and `password_check(password, kept)` says if it fits.
- Sessions: `session_start(req, res, {"user": id}, seconds)` signs in, `session(req)` says who asks, and `session_end(req, res)` signs out. The browser gets a random number in a cookie that no script and no other site can use.
- `random_token()` and `random_bytes(n)`, `hmac_sha256(key, text)` for webhooks, `same_secret(a, b)`, and `rate_limit(key, times, seconds)` against many tries.
- Signed tokens for APIs (JWT): `jwt_sign(claims, key, seconds)` and `jwt_check(token, [key], issuer, audience)`, and `jwt_from(token, url, issuer, audience)` for tokens of another service, by its public keys. Issuer, audience, time and signature are always checked. `refresh_start`, `refresh_next` and `refresh_end` give tokens that work
  once and get a new one, and `req.http_bearer()` reads the token of a request. The example is `examples/web_tokens.tanda`.
- Sign in with Google, Microsoft, Keycloak and others (OpenID Connect): `oidc_start(issuer, client_id, back, scope)` sends the visitor there, and `oidc_finish(req, client_secret)` says who came back. PKCE, state and nonce are always checked. The example is `examples/web_signin.tanda`.
- `@guard("may", "orders:write")` gives the function of a guard a text more, so one function can guard many handlers.
- Cookies: `req.http_cookies()` reads them, and `res.http_set_cookie(name, value, seconds)` sets one, safe by default. An answer can set several.
- Each answer of a server has `X-Content-Type-Options: nosniff`, a referrer policy, and a content policy when it is HTML. What the program sets itself stays. [What Tanda protects and what not](https://tandalang.dev/security/).
- A `Dockerfile` for the command, 18 MB to download and without root, and guides with all their files for Docker, WSL, a server with Ubuntu, AWS, Azure and Google Cloud: `deploy/`.
- Faster: a text that grows piece by piece, as every view does, is no longer made anew for each short piece. On Windows the command has an allocator of its own, because the one of the system made programs that build many values take about twice as long; a program starts a few milliseconds later there.
- Faster: a view writes each value straight at the end of its page, without making a text for it first, and `render_html` gives the HTML of a node without copying it. Text with little to escape is escaped and written as JSON sixteen bytes at a time. The steps a program counts are the same as before, and so is what it gives, apart from the repair below.
- Fixed in views: an address or a style that is refused was written as it stands when it was exactly as long as what replaces it, such as `javascript:alert(123)` in `href="{url}..."` or `</style` in a `<style>`.
- `tanda --native` starts programs with loops sooner: it looks at each function in fewer rounds. A function with many loops one after the other, such as more than about 18 that count up to a number, got no checks removed at all before.
- A 3D window on Linux: a key that is held is pressed once, and not again each time the system repeats it. A window that somebody destroys, or whose connection to the screen is cut, closes, and no longer ends the whole run.
- The first `gl_show` gives 0, as the first `w.show()` does, and not the time that the program took until then.
- Drawing takes less work: scenes of many triangles, and sprites in their own size.
- `web_serve` holds up against clients that are slow, silent or many. One that does not read its answer or its messages no longer stops the server for all others (a handler that pours much into its own `ws.send` still waits for that client), and after 10 s of taking nothing it is closed. A request has to be whole 30 s after its first byte (408). At most 900 connections are open, 800 of them WebSockets: a new one takes the place of who kept silent longest.
- `web_serve` does much less work for each request, and each idle connection costs much less.
- Fixed: the time of a request (30 s, or `@limit("time", ...)`) did not count while a handler waited, in `wait`, a request of HTTP, a connection or a started program, so one such handler held up all visitors. Now the request is answered with 503 then, and a started program is stopped.
- Fixed: when the time of a request ended inside of one operation in a `db.transaction`, the transaction stayed open and each later request that used the database failed.
- Faster: `--native` begins sooner for a long program, because the pass that takes away checks no longer copies what it knows at every way between two blocks.
- `--native` is faster where a program reads and then writes the same key of a map, as `count[word] = count.get(word).or(0) + 1;` does, and where long lists of texts or records are grouped or released.

## 0.3.0

- Annotated HTTP and REST routes, live WebSockets with automatic Ping/Pong, and helpers for CORS, decoded query strings and MIME types.
- Server-rendered HTML components, pages and actions with partial updates, and a browser WebAssembly runtime with `tanda wasm`.
- 2D canvas and input on Windows and X11, sound on Windows and PulseAudio-compatible systems, and native OpenGL 3D on Windows.
- Native x86-64 improvements for startup, text splitting, JSON output and nested loops.

- The language, the command `tanda`, the MCP server with the tools `tanda` and `tanda_undo`, the website, and a benchmark with 20 tasks. It comes from an experiment with the name AI Lang, and version 0.1 of that had
  another syntax: its programs do not run here.
- Reports with a fixed form, and `tools/feedback.py`, which runs the program of a report.
- `sin`, `cos` and `atan2` of Float, in radians. They give the same bits on every system: they do not use its C library.
- `pow` of Float has the same bits on every system too. The last digit of some results may change.
- `--steps N` limits the steps of a program: calls, turns of loops, and work on big data. Unlike `--seconds`, it ends a program at the same place on every computer. `Limits::steps` and `run_counted` are the same for programs that
  use the crates. Section 7 of `SPEC.md` says exactly what a step is.
- Json data nested deeper than 256 levels is always refused, at the place where it would be made. Before, a program could hide deeper data behind other parts, and it was found only at the end, or the program crashed. In YAML, anchors inside of anchors count too.
- The Tanda IDE, a program for Windows and Linux: files, an editor with the language server, plan with the differences side by side, run, undo, tests and terminal, in English and Spanish. [editors/ide/app](editors/ide/app/README.md)
- The engine of the IDE alone: `tanda ide-server`, for programs that put another window around it. With `tanda mcp --ide`, an agent can read what is open in such a window, when its user turned that on. [docs/ide-host.md](docs/ide-host.md)
- The crate `tanda-embed`, for programs in Rust that load a Tanda program once and call its functions many times, with values, limits for each call, and no access to anything that they do not give. [docs/embedding.md](docs/embedding.md)
- `Bytes` can be looked into: `b.get(i)`, `b.list()`, `b.hex()`, and `b.int_be(at, size)` and `b.int_le(at, size)` for numbers of 1 to 8 bytes without a sign.
- Programs take arguments: `tanda FILE -- a b`, and `args()` is `["a", "b"]`. `stdin()` is the text that was piped in. Neither needs a `needs`.
- A program can have several files: `use "lib/vec.tanda";` brings the `fn`, `struct`, `enum`, `const` and `extern` of another file of the project. Messages about it begin with its name, and in `--json` such an error has the field `file`. The program declares
  the `needs` of all its files. New code P010. `use std::fs;` without quotes is still ignored. For programs in Rust: `Program::load_with`.
- Bits of Int, as methods: `bit_and`, `bit_or`, `bit_xor`, `bit_not`, `shl` and `shr`. A shift that does not fit is an error. `wrapping_add` and `wrapping_mul` are for hashes and checksums. The messages for `&`, `|`, `^`, `~`, `<<` and `>>` name the method.
- Bytes can be made: `n.bytes_be(size)` and `n.bytes_le(size)` of Int (1 to 8 bytes) and Float (4 or 8), `[1, 2].bytes()`, `"ff00".unhex()`, and `+` joins them. `b.float_be(at, size)` and `b.float_le(at, size)` read a Float.
- `tan`, `ln`, `log2`, `log10` and `exp` of Float, with the same bits on every system.
- `clock()` gives seconds on a clock that never goes back, to measure how long something takes. A host may give a time of its own.
- A text or list inside of a record, list or map cannot grow beyond the limits any more. Before, `r.a += r.a` was not looked at.
- `request(method, url, body, headers)` sends GET, HEAD, POST, PUT, PATCH, DELETE and OPTIONS, and any status is an answer, so a program can check that something is a 404. With `--plan` only GET, HEAD and OPTIONS are sent.
- **Breaking:** an address without two slashes and a host, such as `http:///healthz` or `http:/api.x.com`, is error R013 and says so. Before, `healthz` was taken as the host. Write `http://api.x.com`.
- When the user has not allowed a program, a host or a variable, the message names the option that does: `--allow-net=api.github.com:443`.
- Programs call functions of the libraries of the system: `extern "user32" { fn GetSystemMetrics(index: i32) -> i32; }` with `needs lib("user32")` and the option `--allow-lib=user32`, on Windows and Linux with x86-64. An
  allowed library can do everything that you can, and a wrong declaration can crash the program. Section 5 of `SPEC.md` has the types. **Breaking:** `Ptr` is a type now, so a `struct` or `enum` needs another name.
- `exec` always gives all that a program wrote before it ended. On a busy computer the output could be empty or cut, without an error. Of very long output the middle is still left out, and a line says so. A program that stays in the background still holds a run up for a second at most.
- Things that stay open are values: `Tcp`, `Listener` and `Udp`. A copy refers to the same thing, `close()` closes it, and the end of the run closes the rest. **Breaking:** these names are types now, so a `struct` or `enum` needs another name.
- TCP and UDP: `connect("example.com:80")`, `listen("8080")` with `accept`, `read`, `read_line`, `write` and `wait`, and `udp()` and `listen_udp("8080")` with `send_to`, `receive` and `reply`. Reaching others takes `needs net`, as HTTP does. Waiting for
  others takes the new `needs listen("8080")` and the option `--allow-listen=8080`: only this computer can connect, and `0.0.0.0:8080` is for all. Section 5 of `SPEC.md` has the rest.
- **`--allow-net=localhost` allows more than before:** also raw TCP and UDP, so a program can reach a database or any other service of this computer that asks for no password. Name the port: `--allow-net=localhost:8080`.
- A failed HTTP request says why in the same words on every computer. Before, some came from the system, in its language.
- `s.wait_line(seconds)` is the time for one whole line. With `s.wait(seconds)` alone, a visitor who sends one byte at a time could hold up a server.
- Two ways to write a host are one host, in `needs`, in the options and in the program: `127.1` is `127.0.0.1`. A whole address in `needs` counts with its port, also in the check before the run.
- `par_map` inside of another `par_map` always takes one item after the other. Before, it could use several threads when the outer one did not, and its effects came in any order.
- `par_map` gives each item a thread, 16 at most, when its function uses files, programs or the network, also on a computer with fewer processors.
- `save()` writes all changes so far, together, for a program that goes on. A later error takes back only what came after it, and the output says what stays. `tanda undo` takes back one `save()` at a time.
- `--seconds 0` is no limit of time. Lines of `print` then come out at once. A program that is started still ends after 600 s, with R012, and a request after 30 s.
- `wait(seconds)` does nothing for so long, also under the name `sleep`.
- Ctrl+C and the other ways to stop a run also stop the programs that it started, and say what stays. A second Ctrl+C ends at once. On Windows this holds for closing the console too. A call of the MCP server that is cancelled ends, also when it is in a loop.
- `tanda build app.tanda -o app` makes one file that runs where `tanda` is not installed: a program for Windows, with an icon, a name and a version, or for Linux. What it may do is fixed when it is built, and `app --tanda-needs` shows it. A file with the name
  `build` is now run with `tanda ./build`.
- For programs in Rust: `Limits::seconds` is an `Option`, where `None` is no limit, and `Host` has `going`, which a host can use to end a program. **Breaking:** write `seconds: Some(5)`.
- Of several runs in one project folder, only one writes at a time. Before, two that changed the same file at once could overwrite each other, and both said that it worked.
- `tanda undo` takes back the right run also after the clock was set back.
- `tanda undo` works when two runs overlapped: it goes by the last change of each, and says when it passed over a run. A file that someone else changed is still a reason to take nothing back.
- A program that has called `save()` is not stuck either when `exec` finds a file changed by another program: the changes since the last `save()` are dropped, and the error says so.
- A `save()` that finds a file changed by another program drops all changes since the last one, and says so. Before, every later `save()` could fail too.
- A file that was moved could be lost when the run was killed in that moment and others followed. Now it has its new name before the old one goes, and a run that was cut in the middle stays in `.tanda/undo` until `tanda undo` takes it back.
- What a run that failed could not take back stays for `tanda undo`, also when another run changed the same file since, and it is never in the way of older runs for ever: a note says where the old contents are.
- Two files with the same length and the same time, as after unpacking an archive, are never taken for each other. After a killed run or an undo that was cut, one of them could be lost.
- `tanda undo` also takes back runs that moved or copied a file larger than 1 MB, and, after a crash, what a started program did to files of the run. A folder comes back with its rights.
- Programs that were started also end when `tanda` is stopped twice or killed, as far as the system can do it. SPEC section 6 says how far.
- After many `save()`, the output has one line for a file that was moved and changed in between.
- A playground on the website, `/playground/`: the language runs in the browser, with files that are only in the page, plans, tests, repairs and a link that has the whole project. The complete programs of the documentation open there with "Try it".
- `x.y += z` and `m[k] = v` keep to the limits for one text and one list, like `x += z` and `m.insert(k, v)`. Before, `loop { r.a += r.a }` took all memory.
- A constant keeps to limits too: 256 levels, and a million values. Before, a chain of constants could hold Json data that ended the process, or keep the checker busy without end.
- `--seconds` also ends one operation that takes long, such as `==` of large lists inside of lists, a sort of long texts, or work on Json data whose parts are shared, and loops in which everything fails. It holds for writing the value of the program too.
- A host of `tanda-embed` can have libraries: `Host::foreign` gets the calls of `extern` functions, and what it answers is checked. A `Ptr` that a function gave back can go in again.
- `sort`, `min`, `max`, `sort_by`, `min_by` and `max_by` put NaN after every other Float, whatever its sign. Before, `0.0 / 0.0` came first on some processors and last on others, and `max(1.0, 0.0 / 0.0)` was `1.0` or
  NaN. `==`, `<` and `unique` are the same as before.
- `<` and its relatives on tuples and lists in a `const` give what they give in the rest of the program when there is a NaN or -0.0 inside.
- `assert !(x)` checks that `x` is false. Before, it was read as `assert!(x)` and checked the opposite. The same holds for `print !(x)` and all other names: only written together with its `!` a name is a macro.
- `tanda undo` never takes an edit by hand for the work of the run. When somebody changed a file of the run between two programs that it started, or before a `try` that failed, undo overwrote the edit, or removed a new file with it. Now it refuses and names the file. What a program that goes on in the background writes between two others is refused too. When the run changed such a file again, undo says where its copy of the edit is. After it could say so, the next undo goes past that run to older ones that did not change the same file, and the copy stays as long as a run that ended well, also when the run is too large to be taken back. The journal of a run of an older version does not say it, so there such an edit is still taken for the work of the run.
- TOML keeps to 256 levels, as JSON and YAML do. Before, a short text with long keys inside of tables in one line made thousands of levels, which could end a program that uses `tanda-embed`.
  **Breaking:** valid TOML with more than 256 levels was read before, and is error R004 now. Write it with fewer tables inside of each other.
- **Breaking:** data nested deeper than 256 levels is error R004 and no longer R009, so `try` catches it: in a text that is read as JSON, YAML or TOML, with its line and column, and where a program makes data or text from a value. The same
  holds for YAML with more than 10 million values. Before, one text from somebody else could end a program that answers many. A program in Rust that looks at the code of an error of `tanda-embed` finds R004 there.
- **Breaking:** an answer of `get`, `post` and `request` that is larger than 100 MB is error R013 and no longer R009, so `try` catches it.
- **Breaking:** more limits that somebody else can pass are no longer R009, so `try` catches them: a file or a standard input larger than 100 MB is error R010, a list or map of more than 10 million values that is read from a text of JSON, JSONL, CSV or TOML, or cut out of one text or Bytes by `lines`, `words`, `chars`, `split`, `find_all` and `list`, is
  R004, with its place in JSON, JSONL and CSV, and a text of more than 64 MB from a library is R012. For a host of `tanda-embed` that sets a smaller `items`, the same holds for that number, at any depth of what was read.
- **Breaking:** a proxy of the environment (`ALL_PROXY`, `HTTPS_PROXY`, `HTTP_PROXY`, and these in small letters) is used only when `--allow-net` allows its host and port too. Otherwise nothing is sent, and R011 names the proxy and the option. Before, it got the names of the hosts, and what was sent over http, without having been allowed. `no_proxy` may have spaces after its commas. A SOCKS proxy or an address that cannot be read, also because of its port, is an error when there is no other proxy. Before, the request went out without a proxy. When a proxy does not answer, the message names it and not the site.
- `for i in [] { match i % 3 { 0 => { }, _ => { } } let v = if true { i } else { 3.5 }; }` is accepted, as with `[1]`: what a pattern or a type says about the result of `+ - * / %` is known for its operands too.
  **Breaking**, in rare programs: where nothing says yet whether a name is an Int or a Float, such a pattern can now make it an Int earlier, and with it what stands beside it in a list, `if` or `match`.
  A value that became a Float by a later `let x: Float = v;` can then stay an Int, whose `/` drops the rest, or the program is refused with C023 or C041. Write the type, as in `|a: Float, b: Float|`.
- `"a" + { return x; }`, a sum of texts, lists or Bytes with a side that never gives a value, no longer ends `tanda` with a stack overflow.
- `tanda test` runs the tests of a program that declares more than you allowed, such as `needs net("api.x.com")`. A use that is not allowed is still refused, when a test comes to it, and the message names the option. Such a test fails
  also when a `try` catches the error. Running a program, `--plan` and the MCP server refuse it before it begins, as before.
- On Windows, a path such as `//server/share/x` that the user has not allowed is refused before the other computer is asked. Before, the error was the same, but the question had already gone over the network.
- `tanda test` takes several files and folders: `tanda test .` runs the tests of every `.tanda` file of the project.
- `while let Some(x) = xs.pop() { }`, as in Rust.
- Loops can have a label: `'out: for x in xs { }`, with `break 'out` and `continue 'out`. Texts in single quotes stay what they were.
- `loop` has a value: `let port = loop { ... break 8080; };`.
- The last parameters of a function can have a value for calls that leave them out: `fn hi(name: Str, times: Int = 2)`. It is what a `const` may be.
- A message only offers a repair for a wrong name when one name is the closest. With two that are as near, or a name of one letter, `tanda fix` leaves the program as it is.
- `if Some(x) = f() { }` is repaired to `if let`. Before, the repair was `==`, which did not run.
- A change of a list or map stays fast after `continue`, `break`, `?` or an error in a `try` left the arguments of a call. Before, each later change copied the whole list.
- A long program whose types are found out late, such as thousands of lines `let f = |x| x + 1;` or a long body of a `for` over `[]`, is checked much faster. Before, twice as many lines took four times as long, and 8,000 of them took seconds.
- Things that stay open are values: `Tcp`, `Listener` and `Udp`. A copy refers to the same thing, `close()` closes it, and the end of the run closes the rest. **Breaking:** these names are types now, so a `struct` or `enum` needs another name.
- TCP and UDP: `connect("example.com:80")`, `listen("8080")` with `accept`, `read`, `read_line`, `write` and `wait`, and `udp()` and `listen_udp("8080")` with `send_to`, `receive` and `reply`. Reaching others takes `needs net`, as HTTP does. Waiting for
  others takes the new `needs listen("8080")` and the option `--allow-listen=8080`: only this computer can connect, and `0.0.0.0:8080` is for all. Section 5 of `SPEC.md` has the rest.
- `par_map` inside of another `par_map` always takes one item after the other. Before, it could use several threads when the outer one did not, and its effects came in any order.
- `par_map` gives each item a thread, 16 at most, when its function uses files, programs or the network, also on a computer with fewer processors.
- `save()` writes all changes so far, together, for a program that goes on. A later error takes back only what came after it, and the output says what stays. `tanda undo` takes back one `save()` at a time.
- `--seconds 0` is no limit of time. Lines of `print` then come out at once. A program that is started still ends after 600 s, with R012, and a request after 30 s.
- `wait(seconds)` does nothing for so long, also under the name `sleep`.
- Windows, for games and small apps on Windows and Linux: `let w = window("Title", 320, 240);`, a loop with `w.is_open()` and `w.show()`, smooth drawing with `rect`, `round_rect`, `circle`, `line`, `polygon`, `text` and `image`, and keys, mouse and typed text. It takes the new `needs window`
  and the option `--allow-window`, and a game also `--seconds 0`. In `tanda test` a window has no screen, and takes the option too. Section 5 of `SPEC.md` has the rest. **Breaking:** `Window` and `Image` are types now, so a `struct` or `enum` needs another name.
- Ctrl+C and the other ways to stop a run also stop the programs that it started, and say what stays. A second Ctrl+C ends at once. On Windows this holds for closing the console too. A call of the MCP server that is cancelled ends, also when it is in a loop.
- For programs in Rust: `Limits::seconds` is an `Option`, where `None` is no limit, and `Host` has `going`, which a host can use to end a program. **Breaking:** write `seconds: Some(5)`.
- Sound, on Windows and on Linux with PulseAudio or PipeWire: `sound(read_bytes("shot.wav"))` or, without a file, `tone("square", 660.0, 0.15)`, then `s.play(0.5)` or `s.play_loop(0.5)`, and `volume`, `side`, `stop`, `is_playing` and `finish` for what plays. Playing takes the new `needs sound` and the option
  `--allow-sound`. Without a device a program goes on, and in `tanda test` nothing is heard. Section 5 of `SPEC.md` has the rest. **Breaking:** `Sound` and `Playing` are types now, so a `struct` or `enum` needs another name.
