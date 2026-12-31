---
title: Builtin functions
description: All 352 builtin functions and methods, with their types and what they touch.
editUrl: false
---

<!-- Made by tools/builtins.mjs. Change crates/core/src/builtins.rs or src/data/builtins.*.json instead. -->

This page has every function that comes with Tanda, so that you can look up a name, its types and what it touches. There are 352. `tanda builtins WORD` finds the same in the terminal.

`[T].map(fn(T) -> U) -> [U]` is a method: it is called as `xs.map(f)`. `T`, `U`, `K`, `V` and `E` stand for any type. A function without a dot in front can also be called as a method of its first argument: `read(p)` and `p.read()` are the same. A range works wherever a list of Int does.

A builtin that fails stops the program, and no file changes. [Errors](/errors/) says how to go on instead.

## Files

| Form | Touches | What it does |
|---|---|---|
| <code id="fn-read"><b>read</b>(Str) <i>-&#62;</i> Str</code> | `read` | The text of a file, with `\n` as line end whatever the file has. Error R010 when the file is not there, and R004 when it is not valid UTF-8 or UTF-16: use `read_bytes` for those. A file over 100 MB is R010 too. |
| <code id="fn-read_bytes"><b>read_bytes</b>(Str) <i>-&#62;</i> Bytes</code> | `read` | The bytes of any file, unchanged. Error R010 when the file is not there. To compare files, `read_bytes(path).sha256()` is enough. |
| <code id="fn-exists"><b>exists</b>(Str) <i>-&#62;</i> Bool</code> | `read` | Whether there is a file or a folder at this path. A link counts by where it leads. It sees what the program itself wrote or deleted before. |
| <code id="fn-stat"><b>stat</b>(Str) <i>-&#62;</i> File</code> | `read` | What is known about one file or folder: path, name, extension without its point, size in bytes, seconds since 1970 of its last change, and whether it is a folder. The size of a folder is 0. Error R010 when it is not there. |
| <code id="fn-files"><b>files</b>(Str) <i>-&#62;</i> [File]</code> | `read` | The files that fit a glob, sorted by path. `*` and `?` stay inside of one folder name, `**` goes through folders, and `[ab]` and `{a,b}` work too. A path without these signs is that file, or every file below that folder. It leaves out what git ignores and `.git`. When nothing fits, the list is empty; error R010 only when the folder before the first sign is not there. |
| <code id="fn-search"><b>search</b>(Str, Str) <i>-&#62;</i> [Hit]</code> | `read` | Every line that fits a regex in the files of a glob, with its path and its number, which starts at 1. The glob comes first: `search("src/**/*.ts", r"TODO\|FIXME")`. Files that are not text are skipped, and no line at all is an empty list. More than 10 000 lines are error R009, a wrong regex is R004. |
| <code id="fn-write"><b>write</b>(Str, Str)</code> | `write` | Creates a file or replaces all of its text. Folders that are missing are created. A file that is already there keeps its BOM, its coding and its line ends, and writing the same text again is no change. |
| <code id="fn-write_bytes"><b>write_bytes</b>(Str, Bytes)</code> | `write` | Creates a file or replaces all of its bytes, exactly as given. Folders that are missing are created. |
| <code id="fn-append"><b>append</b>(Str, Str)</code> | `write` | Adds text at the end of a file, and creates the file when it is not there. It adds no line break by itself: `append("log.txt", "done\n")`. |
| <code id="fn-edit"><b>edit</b>(Str, Str, Str)</code> | `write` | Replaces the one place where the old text stands. Error R014 when it is not there, with the most similar lines, or when it stands there more than once, with the numbers of the lines. Line ends do not matter. `edit("app.toml", "port = 80", "port = 8080")`. |
| <code id="fn-edit_all"><b>edit_all</b>(Str, Str, Str) <i>-&#62;</i> Int</code> | `write` | Replaces every place where the old text stands, and says how many there were. Error R014 when there is none. |
| <code id="fn-patch"><b>patch</b>(Str) <i>-&#62;</i> Int</code> | `write` | Applies a unified diff, as `git diff` writes it, to one or several files, and says how many. It can create, delete and rename files. A part may stand up to 200 lines away from where the diff says. When one part does not fit, nothing is applied: error R014 with the line that differs. |
| <code id="fn-remove"><b>remove</b>(Str)</code> | `write` | Deletes a file, a link or an empty folder. Error R010 when it is not there or when the folder has something in it: use `remove_all` for that. |
| <code id="fn-remove_all"><b>remove_all</b>(Str) <i>-&#62;</i> Int</code> | `write` | Deletes a folder with everything in it, also what git ignores, and says how many files that were. Error R010 when it is not there. |
| <code id="fn-rename"><b>rename</b>(Str, Str)</code> | `write` | Moves a file or a folder to another path, and creates the folders that are missing there. Error R010 when something stands at the new path already. |
| <code id="fn-copy"><b>copy</b>(Str, Str)</code> | `write` | Copies one file. A file at the new path is replaced, and folders that are missing are created. A folder cannot be copied at once: go through `files(...)`. |
| <code id="fn-save"><b>save</b>()</code> | `read` | Writes all changes to files so far, together, for a program that goes on for a long time. When it fails, nothing was written. A later error takes back only what came after it, also inside of `try`, and `tanda undo` takes back one `save()` at a time. In a plan and in a test it writes nothing. Inside of `par_map` it is error R011. |
| <code id="fn-clock"><b>clock</b>() <i>-&#62;</i> Float</code> | `read` | Seconds on a clock that never goes back, to measure: `let start = clock();`, and later `clock() - start`. One value alone says nothing, because where the clock begins is not fixed. For the date there is `now()`. |
| <code id="fn-http_file"><b>http_file</b>(Str, Str) <i>-&#62;</i> HttpResponse</code> | `read` | An answer with a file of a folder, for styles, pictures and scripts: `http_file("public", path)`. `path` may come from a visitor: what leads out of the folder, names with a dot in front and files that are not there are 404. The type of the file goes by its ending, and a browser that has it already gets 304. |
| <code id="fn-log_debug"><b>log_debug</b>(Str)</code> | `read` | A line for who looks for a fault: `log_debug(f"asked {url}")`. It is left out unless `log_level("debug")` was called. |
| <code id="fn-log_info"><b>log_info</b>(Str)</code> | `read` | A line with the time and `INFO` on standard error, so it does not mix with what the program prints: `log_info(f"order {id} paid")`. Line ends and other control characters in the text are escaped, so what a visitor sent cannot begin a line of its own. Where the output is collected for the caller, as with the MCP server, the line is part of it. |
| <code id="fn-log_warn"><b>log_warn</b>(Str)</code> | `read` | The same with `WARN`: something is wrong and the program goes on. |
| <code id="fn-log_error"><b>log_error</b>(Str)</code> | `read` | The same with `ERROR`: something failed. It does not end the program. |
| <code id="fn-log_level"><b>log_level</b>(Str)</code> | `read` | Leaves out the lines below this level: `debug`, `info` (the usual one), `warn`, `error`, or `off` for none. `log_level(env("LOG")?.or("info"))` lets who runs the program choose. Error R001 for another text. |

## Databases: Db and Cursor

| Form | Touches | What it does |
|---|---|---|
| <code id="fn-sqlite"><b>sqlite</b>(Str) <i>-&#62;</i> Db</code> | `write` | Opens a database of SQLite in a file, and makes it when it is not there. The program needs `write` for the file. `sqlite(":memory:")` has no file and needs nothing. Opening the same file again gives the same `Db`. With `--plan` and in tests it works on a copy in memory. Error R010 when the folder is not there. See [Databases](/databases/). |
| <code id="fn-postgres"><b>postgres</b>(Str) <i>-&#62;</i> Db</code> | `net` | Connects to a PostgreSQL: `postgres(env("DATABASE_URL").expect("no DATABASE_URL"))` with `postgres://user:password@host:5432/database`. For another computer it is encrypted and the certificate is checked; `?sslmode=require` or `disable` ask for less, and `sslrootcert=FILE` trusts others. The same address gives the same `Db` again, with up to 16 connections behind it. |
| <code id="fn-db-query">Db.<b>query</b>(Str, P) <i>-&#62;</i> [T]</code> | `read` | Every row of a statement, as the type that is asked for: `db.query::<User>("select * from users where age > @min", {min: 18})`. A struct takes the columns with the names of its fields, a tuple takes them in their order, and any other type takes the only column. Without a type, rows are Json. The parameters are a record, a map, or one value when the SQL has one `@name`. Error R015 when the database refuses the SQL, R003 for a field without a column, and R004 for a value that does not fit, such as null without an `Option`. |
| <code id="fn-db-one">Db.<b>one</b>(Str, P) <i>-&#62;</i> Option&#60;T&#62;</code> | `read` | The only row, or None: `db.one::<User>("select * from users where id = @id", id)`. More than one row is error R015. Types and parameters are as in `query`. |
| <code id="fn-db-run">Db.<b>run</b>(Str, P) <i>-&#62;</i> Int</code> | `read` | Runs SQL that changes something, and says how many rows were inserted, updated or deleted. Given a list of records, it runs the statement once for each, all of them or none. Without parameters the text may have several statements, such as those that make the tables. |
| <code id="fn-db-many">Db.<b>many</b>(Str, P) <i>-&#62;</i> T</code> | `read` | Several statements in one turn, with a tuple for their results: a list takes every row, and an `Option` the only one. `db.many::<([User], Option<Int>)>("select * from users; select count(*) from users")`. Statements that give no rows are run and have no place in the tuple. |
| <code id="fn-db-call">Db.<b>call</b>(Str, P) <i>-&#62;</i> [T]</code> | `read` | Calls a stored procedure or a function of PostgreSQL by its name, with its arguments by their names, and gives its rows: `db.call::<Move>("bank.transfer", {source: 1, target: 2})`. SQLite has none, and says so with error R015. |
| <code id="fn-db-insert">Db.<b>insert</b>(Str, P) <i>-&#62;</i> Int</code> | `read` | Writes one struct, record or map as a new row, or a list of them, and says how many: `db.insert("users", User { id: None, name: "Ana" })`. The names of the fields are the columns. A field that is None in all of them is left out, so the database gives an `id` or what the table says. A list is written whole or not at all. |
| <code id="fn-db-update">Db.<b>update</b>(Str, P, Str) <i>-&#62;</i> Int</code> | `read` | Changes the row whose key has the value of that field, and says how many rows there were: `db.update("users", {id: 7, name: "Ana"}, "id")`. The other fields are the columns that change, and None writes null. It takes a list too, all of them or none. |
| <code id="fn-db-migrate">Db.<b>migrate</b>(Str) <i>-&#62;</i> [Str]</code> | `read` | Runs the files with SQL of a folder that this database does not have yet, in their order, and gives their names: `db.migrate("migrations")`. Each is a transaction of its own. A folder outside of the project needs `read`, as with `read(...)`. Error R015 when one fails or has changed after it ran, and R010 when the folder is not there. See [Migrations](/migrations/). |
| <code id="fn-db-cursor">Db.<b>cursor</b>(Str, P) <i>-&#62;</i> Cursor</code> | `read` | The rows of a statement one by one, for more of them than should be in memory: `let rows = db.cursor("select * from log"); while let Some(r) = rows.next::<Entry>() { }`. It keeps a connection for itself until its last row, or until `close()`. |
| <code id="fn-db-transaction">Db.<b>transaction</b>(fn(Db) <i>-&#62;</i> T) <i>-&#62;</i> T</code> | `undefined` | All or nothing. The function gets the transaction, which is a `Db` too, and everything that it does with it is written when it ends. An error, or an `Err` as its value, takes all of it back. The value of the function is the value of the call. One inside of another can be taken back alone. Using `db` itself inside of its own transaction is error R015. |
| <code id="fn-db-limit">Db.<b>limit</b>(Float)</code> | `read` | The most seconds that one statement of this database may take from now on. After that it is stopped, with error R015. Without it only the end of the run stops a statement. |
| <code id="fn-cursor-next">Cursor.<b>next</b>() <i>-&#62;</i> Option&#60;T&#62;</code> | `read` | The next row, or None after the last one: `rows.next::<User>()`. The types are those of `query`. |

## Programs, network and environment

| Form | Touches | What it does |
|---|---|---|
| <code id="fn-exec"><b>exec</b>(Str, [Str]) <i>-&#62;</i> Out</code> | `exec` | Runs a program and gives its exit code, output and errors. Error R012 when the code is not 0, with what the program said, or when there is no such program. There is no shell, so each argument arrives as it is: `exec("git", ["log", "-1", "--format=%s"]).out.trim()`. |
| <code id="fn-try_exec"><b>try_exec</b>(Str, [Str]) <i>-&#62;</i> Out</code> | `exec` | Like `exec`, but a code other than 0 is no error: look at `.code`. It is still error R012 when the program is not there. |
| <code id="fn-exec_in"><b>exec_in</b>(Str, [Str], Str) <i>-&#62;</i> Out</code> | `exec` | Like `exec`, and gives the program a text as its input: `exec_in("sort", ["-u"], "b\na\n").out`. |
| <code id="fn-get"><b>get</b>(Str) <i>-&#62;</i> Resp</code> | `net` | Asks for an address with HTTP GET. Error R013 when there is no connection within 30 seconds, when the status is 400 or more, after 10 redirects, and when the answer is not text. The names in `headers` are in small letters: `get(url).headers["content-type"]`. |
| <code id="fn-post"><b>post</b>(Str, Str, &#123;Str: Str&#125;) <i>-&#62;</i> Resp</code> | `net` | Sends a text with HTTP POST and these headers. Without a `content-type` it is sent as plain text, so JSON needs one: `post(url, data.to_json(), {"content-type": "application/json"})`. Errors as in `get`. It is refused in a plan, and nothing can take it back. |
| <code id="fn-request"><b>request</b>(Str, Str, Str, &#123;Str: Str&#125;) <i>-&#62;</i> Resp</code> | `net` | Sends a request with any of the methods GET, HEAD, POST, PUT, PATCH, DELETE and OPTIONS, written like this; another one is error R013. `""` is no body and `{:}` is no headers. Any status is an answer, also 404 and 500: `request("HEAD", url, "", {:}).status == 404`. Only no connection, no answer within 30 seconds, more than 10 redirects and an answer that is broken, not text or larger than 100 MB are error R013. A body without a `content-type` is sent as plain text. In a plan only GET, HEAD and OPTIONS work. |
| <code id="fn-connect"><b>connect</b>(Str) <i>-&#62;</i> Tcp</code> | `net` | Connects to a host and port: `connect("example.com:80")`, `connect("[::1]:80")`. It tries for 30 seconds at most. Error R013 when nobody answers. There is no encryption. |
| <code id="fn-listen"><b>listen</b>(Str) <i>-&#62;</i> Listener</code> | `listen` | Waits for connections at a port. `listen("8080")` is only for programs of this computer, and `listen("0.0.0.0:8080")` for all who reach it (`[::]:8080` for IPv6). With `"0"` the system chooses a free port, and `l.port()` tells it. |
| <code id="fn-udp"><b>udp</b>() <i>-&#62;</i> Udp</code> | `read` | Something that sends packets with `send_to`. It receives only from those that it sent to. When the first packet goes to this computer, it only reaches this computer. |
| <code id="fn-listen_udp"><b>listen_udp</b>(Str) <i>-&#62;</i> Udp</code> | `listen` | Receives packets from everybody, at a place written as in `listen`. |
| <code id="fn-env"><b>env</b>(Str) <i>-&#62;</i> Option&#60;Str&#62;</code> | `env` | The value of a variable of the environment, or None when it is not set. A variable that is set and empty is `Some("")`. |
| <code id="fn-args"><b>args</b>() <i>-&#62;</i> [Str]</code> | `read` | The texts that stand after `--` on the command line: with `tanda p.tanda -- a.csv 10`, `args()` is `["a.csv", "10"]`. An empty list without them, and always for the tool of the MCP server. A number is read with `args()[1].int()`. |
| <code id="fn-stdin"><b>stdin</b>() <i>-&#62;</i> Str</code> | `read` | The text of the standard input, all of it: `git log \| tanda p.tanda`. Asked for again it is the same text. Error R010 when nothing is piped in, for a program that came from the standard input itself (`tanda -`), in tests, for the tool of the MCP server, and for more than 100 MB. |
| <code id="fn-wait"><b>wait</b>(Float)</code> | `read` | Does nothing for this many seconds: `wait(0.5)`. Between two looks at something that changes, it leaves the computer to others. It counts against the limit of time, so a program that stays needs the option `--seconds 0`. A negative time is error R001. |

## Everywhere

| Form | What it does |
|---|---|
| <code id="fn-print"><b>print</b>(T)</code> | Shows one value on a line before the result. It takes any type, but only one argument: `print(f"{name}: {size}")`. None is shown as `None`, lists and records as JSON. |
| <code id="fn-fail"><b>fail</b>(Str) <i>-&#62;</i> !</code> | Stops the program with error R008 and this message, and no file changes. It fits where a value of any type is expected, for example in an arm of `match`. Inside of `try` the message becomes the `Err`. |
| <code id="fn-min"><b>min</b>(T, T) <i>-&#62;</i> T</code> | The smaller of two values that have an order: numbers, texts, Bool, and tuples and lists of these. `min(3, 8)` is `3`. For a list there is `xs.min()`. |
| <code id="fn-max"><b>max</b>(T, T) <i>-&#62;</i> T</code> | The larger of two values that have an order. `max("a", "b")` is `"b"`. Of `NaN` and a number it is `NaN`, and `min` is the number. For a list there is `xs.max()`. |
| <code id="fn-str"><b>str</b>(T) <i>-&#62;</i> Str</code> | Any value as text: a Str as it is, a list or record as JSON in one line. `str(2.0)` is `"2.0"` and `str([1, 2])` is `"[1,2]"`. An f-string does the same: `f"{x}"`. |
| <code id="fn-now"><b>now</b>() <i>-&#62;</i> Int</code> | The time as whole seconds since the start of 1970 in UTC. `now() - f.modified` is the age of a file. |
| <code id="fn-date"><b>date</b>(Int) <i>-&#62;</i> Str</code> | Seconds since 1970 as a date in UTC. `date(0)` is `"1970-01-01T00:00:00Z"`, and `date(0)[..10]` is `"1970-01-01"`. Outside of the years 0 to 9999 it is error R001. |
| <code id="fn-path_join"><b>path_join</b>(Str, Str) <i>-&#62;</i> Str</code> | Joins two parts of a path with exactly one `/`. `path_join("src/", "/a.ts")` is `"src/a.ts"`, and an empty part adds nothing. It does not work out `..`. |
| <code id="fn-to_json"><b>to_json</b>(T) <i>-&#62;</i> Str</code> | Any value as JSON on one line, with fields and keys in their order. `[1, 2].to_json()` is `"[1,2]"`. None is null, and keys that are no text become text. `inf` and `NaN` are error R004. Functions and Bytes are refused by the checker. |
| <code id="fn-to_json_pretty"><b>to_json_pretty</b>(T) <i>-&#62;</i> Str</code> | The same as `to_json`, over several lines with 2 spaces. It has no line break at the end: `write("a.json", data.to_json_pretty() + "\n")`. |
| <code id="fn-to_yaml"><b>to_yaml</b>(T) <i>-&#62;</i> Str</code> | Any value as YAML. Text that could be read as something else, such as `"yes"` or `"007"`, gets quotes. Comments of a file that was read are not kept. |
| <code id="fn-shared"><b>shared</b>(T) <i>-&#62;</i> Shared&#60;T&#62;</code> | Makes a place that everybody who has it reads and changes together. Every other value of the language is copied, so this is what a server keeps between requests: `let hits = shared(0);`. Inside there can be any data, but no function and no other `Shared` (C023). [Services and state](/services/) shows it. |
| <code id="fn-web_serve"><b>web_serve</b>(Str)</code> | Listens on an address such as `"127.0.0.1:8080"` and calls the function whose annotation fits each request: `@get`, `@post`, `@page`, `@ws` and the others. Prints `listening http://...` when it is ready, and ends when the program is stopped. Needs `listen`, and `--seconds 0` to go on for more than a minute. Many connections can be open together, and one handler runs at a time. [Build a web API](/web-api/) shows it. |
| <code id="fn-web_ask"><b>web_ask</b>(Str, Str, T, &#123;Str: Str&#125;) <i>-&#62;</i> HttpResponse</code> | Sends a request to the routes of the program itself and gives the answer, without a port: `web_ask("GET", "/hello/Ana", "", {:}).status`. The body is a Str, or Bytes for what is no text, such as a [form with files](/forms/#files). Everything around the handler runs too, so a `test` can try a whole API. The names of the headers are in small letters. Error R004 for a method that there is not, or an address that does not begin with `/`. [Around your handlers](/middleware/) shows it. |
| <code id="fn-web_use"><b>web_use</b>(T)</code> | In a `test`: this value takes the place of the service with its type, for every `web_ask` after it. So a test has a database in memory, or somebody who is signed in. Outside of tests it is C023. [Rules, OpenAPI and tests](/validation/) shows it. |
| <code id="fn-web_tick"><b>web_tick</b>(Int)</code> | In a `test`: runs the jobs of `@every` that a server would run in so many seconds, in the order of their times, without waiting. `web_tick(60)` runs a job of `"30 s"` twice. The time of the test goes on from call to call, and `clock()` and `now()` do not follow it. When runs failed, all the others still happen and then `web_tick` is the error of the first, so `try { web_tick(60) }` can look at it. Error R001 for a negative number or more than 366 days, R009 for more than 10,000 runs, and C023 outside of tests. |
| <code id="fn-openapi"><b>openapi</b>(Str, Str) <i>-&#62;</i> Json</code> | Describes the routes of the program in OpenAPI 3.1, with their types and the rules of their fields: `@get("/openapi.json") fn docs() -> Json { openapi("Shop", "1.0") }`. The texts are the title and the version of your API. [Rules, OpenAPI and tests](/validation/) shows it. |
| <code id="fn-mistakes"><b>mistakes</b>(T) <i>-&#62;</i> &#123;Str: Str&#125;</code> | What breaks the rules of a struct, such as `@min(1)` before a field, by the name of the field: `{"units": "it is less than 1"}`. An empty map says that all is right. The body of a request is looked at by itself, so this is for values from files, for databases and for tests. [Rules, OpenAPI and tests](/validation/) shows it. |
| <code id="fn-http_json"><b>http_json</b>(Int, T) <i>-&#62;</i> HttpResponse</code> | An answer with a value as JSON, and its `Content-Type`. `http_json(404, {error: "no such order"})`. The status is a number from 100 to 599. |
| <code id="fn-http_text"><b>http_text</b>(Int, Str) <i>-&#62;</i> HttpResponse</code> | An answer with plain text in UTF-8. |
| <code id="fn-http_html"><b>http_html</b>(Int, Str) <i>-&#62;</i> HttpResponse</code> | An answer with a text that is HTML already. What comes from a visitor has to be escaped before: `text` and `render_html` do that. |
| <code id="fn-http_page"><b>http_page</b>(Str, HtmlNode) <i>-&#62;</i> HttpResponse</code> | A whole page from a title and a tree of `el` and `text`, with a small style and the script that makes `on:click` and `on:submit` work. Only the scripts that you put into it with `el("script", ...)` run. [Pages from the server](/ssr/) goes through it. |
| <code id="fn-http_response"><b>http_response</b>(Int, Str, &#123;Str: Str&#125;) <i>-&#62;</i> HttpResponse</code> | An answer with everything by hand. To send somebody elsewhere: `http_response(303, "", {"Location": "/"})`. |
| <code id="fn-el"><b>el</b>(Str, &#123;Str: Str&#125;, [HtmlNode]) <i>-&#62;</i> HtmlNode</code> | An element of a page: its tag, its attributes and what is in it. Error R001 for a tag that is not a plain name. `"on:click": "/path"` as an attribute sends a click to the function with `@action("/path")`. |
| <code id="fn-text"><b>text</b>(Str) <i>-&#62;</i> HtmlNode</code> | A text of a page. `<`, `>`, `&` and quotes are escaped, so it never becomes a tag. |
| <code id="fn-fragment"><b>fragment</b>([HtmlNode]) <i>-&#62;</i> HtmlNode</code> | Several nodes as one, without an element around them. |
| <code id="fn-render_html"><b>render_html</b>(HtmlNode) <i>-&#62;</i> Str</code> | The HTML of a node. `render_html(el("b", {:}, [text("1 < 2")]))` gives `<b>1 &lt; 2</b>`. |
| <code id="fn-form"><b>form</b>(T) <i>-&#62;</i> Form</code> | A `Form` from a struct: each field as text in `values`, and no `errors`. A page shows a [form](/forms/) with it, and rules add what is wrong: `form.errors["seats"] = "From 1 to 8"`. |
| <code id="fn-http_cors"><b>http_cors</b>(HttpResponse, Str) <i>-&#62;</i> HttpResponse</code> | The same answer, with the headers that let the pages of another site read it: `http_json(200, 1).http_cors("https://shop.example")`. `"*"` is for all sites. It only adds headers to this answer: to let another site send something too, use `web_allow_origin`. |
| <code id="fn-mime_type"><b>mime_type</b>(Str) <i>-&#62;</i> Str</code> | The `Content-Type` for the name of a file, by its ending. `mime_type("a.css")` gives `text/css; charset=utf-8`, and an ending that it does not know `application/octet-stream`. |
| <code id="fn-later"><b>later</b>(fn() <i>-&#62;</i> HtmlNode, HtmlNode) <i>-&#62;</i> HtmlNode</code> | A part of a page that takes time: `later(\|\| reviews(id), text("One moment..."))`. The page is sent with the second one in its place, and the first follows when it is ready. Outside of a page it is made at once. In a [view](/views/#parts-that-take-time) it is `@later`. |
| <code id="fn-html_cached"><b>html_cached</b>(Str, Float, fn() <i>-&#62;</i> HtmlNode) <i>-&#62;</i> HtmlNode</code> | Makes a part of a page and keeps it: `html_cached("menu", 60, \|\| menu())`. For so many seconds, the same key gives the same part without calling the function, for all visitors. Up to 64 MB are kept, in memory. In a [view](/views/#parts-that-take-time) it is `@cache`. |
| <code id="fn-html_forget"><b>html_forget</b>(Str)</code> | Takes the part with this key out of what `html_cached` keeps, so that the next one is made anew. For a key that is not there it does nothing. |
| <code id="fn-service_run"><b>service_run</b>(Str, fn() <i>-&#62;</i> Bool)</code> | Calls the function again and again until it gives false or somebody stops the program. When Windows started the program as a service with this name, it talks to the service manager; otherwise it runs in the terminal. |

## Servers and their visitors

| Form | What it does |
|---|---|
| <code id="fn-http_cookies"><b>http_cookies</b>(HttpRequest) <i>-&#62;</i> &#123;Str: Str&#125;</code> | The cookies that the browser sent, as a map. Of two with the same name, the first one. A visitor can send any cookie with any value, so it proves nothing: who is signed in is said by `session`. |
| <code id="fn-http_bearer"><b>http_bearer</b>(HttpRequest) <i>-&#62;</i> Option&#60;Str&#62;</code> | The token of the header `Authorization: Bearer ...`, or None when there is none or the header has another form. |
| <code id="fn-http_set_cookie"><b>http_set_cookie</b>(HttpResponse, Str, Str, Int) <i>-&#62;</i> HttpResponse</code> | The same answer, which also sets a cookie: `http_text(200, "ok").http_set_cookie("theme", "dark", 86400)`. The last number is how many seconds it stays, and `0` takes it away. No script can read it, it is sent only over a safe connection or to `localhost`, and not with a form of another site. Error R001 for a value with spaces, commas, semicolons or letters outside of ASCII. |
| <code id="fn-web_allow_origin"><b>web_allow_origin</b>(Str)</code> | Lets the pages of another site use this server: read answers, send requests that change something, and open WebSockets. `web_allow_origin("https://app.example.com")` before `web_serve`. `"*"` is for all sites, and then a request with cookies does not count. Error R001 for an address with a path. |
| <code id="fn-random_token"><b>random_token</b>() <i>-&#62;</i> Str</code> | A text of 43 letters, digits, `-` and `_` that nobody can guess, for API keys and links in mails. Keep only its `sha256()`, so that a copy of the data opens nothing. |
| <code id="fn-random_bytes"><b>random_bytes</b>(Int) <i>-&#62;</i> Bytes</code> | So many random bytes, up to 1048576. `random_bytes(32).hex()` is a key of 64 characters. |
| <code id="fn-password_hash"><b>password_hash</b>(Str) <i>-&#62;</i> Str</code> | What to keep in place of a password, made with Argon2id. It is another text each time, and nobody can turn it back. It takes some hundredths of a second on purpose. Error R001 for an empty password or one of more than 1024 bytes. |
| <code id="fn-password_check"><b>password_check</b>(Str, Str) <i>-&#62;</i> Bool</code> | Whether the password is the one from which `password_hash` made this text. For a name that nobody has, give `""`: it works as long and says no, so the time does not tell which names exist. Error R001 when the text is no hash. |
| <code id="fn-hmac_sha256"><b>hmac_sha256</b>(Str, Str) <i>-&#62;</i> Str</code> | A code in hex that only somebody with the key can make for this text (HMAC with SHA-256). Services sign their webhooks with it: compare with `same_secret`. Error R001 for an empty key. |
| <code id="fn-same_secret"><b>same_secret</b>(Str, Str) <i>-&#62;</i> Bool</code> | Whether two secrets are the same. `==` stops at the first letter that differs, and its time tells a visitor how much was right. |
| <code id="fn-session_start"><b>session_start</b>(HttpRequest, HttpResponse, &#123;Str: Str&#125;, Int) <i>-&#62;</i> HttpResponse</code> | Signs somebody in: `session_start(req, res, {"user": "7"}, 3600)` keeps the map on the server and gives the browser a cookie with a random number. The last number is how many seconds without use end it, and 30 days end it in any case. An older session of this browser ends. All of them end when the program does. Error R001 for more than 4096 bytes: keep an id, and not the data. |
| <code id="fn-session"><b>session</b>(HttpRequest) <i>-&#62;</i> Option&#60;&#123;Str: Str&#125;&#62;</code> | What `session_start` kept for this visitor, or None when they are not signed in or it is over. Made for a guard: `if session(req).is_some() { None } else { Some(http_text(401, "sign in")) }`. |
| <code id="fn-session_end"><b>session_end</b>(HttpRequest, HttpResponse) <i>-&#62;</i> HttpResponse</code> | Signs somebody out: the session ends on the server, and the answer takes the cookie away. |
| <code id="fn-session_file"><b>session_file</b>(Str)</code> | Keeps the sessions of `session_start` in a file too, so a restart signs nobody out: `session_file(".sessions")` before `web_serve`, with `needs write`. The file has the hash of each token and never the token, and the data of each session as it is, so keep it where no visitor can get it: a name with a dot is never sent by `http_file`. One program at a time uses a file, and `.lock` is beside it. Error R010 after the first `session_start`, for a second file, or when another program has it, and R004 when the file is damaged. A `test` and a plan do not touch it. |
| <code id="fn-jwt_sign"><b>jwt_sign</b>(T, Str, Int) <i>-&#62;</i> Str</code> | A signed token (JWT, HS256): `jwt_sign({iss: "https://api.example.com", aud: "shop", sub: "7"}, key, 900)`. The claims are a map or a struct, and `iss` and `aud` have to be there. The last number is how many seconds it counts, 30 days at most. Everybody can read a token, so put no secrets in it. Error R001 for a key of less than 32 characters: `random_token()` gives one. |
| <code id="fn-jwt_check"><b>jwt_check</b>(Str, [Str], Str, Str) <i>-&#62;</i> Result&#60;Json, Str&#62;</code> | The claims of a token of `jwt_sign`, or `Err` with why it does not count: `jwt_check(token, [key], "https://api.example.com", "shop")`. It always looks at the signature, the issuer, the audience and the time. With `[new_key, old_key]` tokens of both count. Error R001 when a key is too short or there is none. |
| <code id="fn-jwt_from"><b>jwt_from</b>(Str, Str, Str, Str) <i>-&#62;</i> Result&#60;Json, Str&#62;</code> | The same for a token that another service signed: `jwt_from(token, "https://login.example.com/.well-known/jwks.json", issuer, audience)` with the address of its public keys. They are kept for 10 minutes, and asked for again when a new one comes. Needs `net`. Error R001 for an address without https, and R013 when the keys cannot be had. |
| <code id="fn-refresh_start"><b>refresh_start</b>(&#123;Str: Str&#125;, Int) <i>-&#62;</i> Str</code> | A random token that gets a new one: `refresh_start({"user": "7"}, 1209600)` keeps the map on the server, and the token counts for so many seconds. Error R001 for more than 4096 bytes or 30 days. |
| <code id="fn-refresh_next"><b>refresh_next</b>(Str) <i>-&#62;</i> Option&#60;(Str, &#123;Str: Str&#125;)&#62;</code> | The next token and the map that was kept, or None. Each token works once. When one comes back later, somebody has a copy, so its whole sign-in ends. All of them end when the program does. |
| <code id="fn-refresh_end"><b>refresh_end</b>(Str) <i>-&#62;</i> Bool</code> | Ends the sign-in of this token, also with an old one. It says whether there was one. |
| <code id="fn-oidc_start"><b>oidc_start</b>(Str, Str, Str, Str) <i>-&#62;</i> HttpResponse</code> | Sends a visitor to sign in with another service (OpenID Connect): `oidc_start("https://accounts.google.com", client_id, "https://my.site/back", "email")` is the answer for the address behind the button. The third text is where they come back to. Needs `net` for the hosts of the service. Error R001 for an address without https, apart from this computer, and R013 when the service cannot be reached. |
| <code id="fn-oidc_finish"><b>oidc_finish</b>(HttpRequest, Str) <i>-&#62;</i> Result&#60;Json, Str&#62;</code> | For the address where they come back: `oidc_finish(req, client_secret)` gives who they are, as the service says it, or `Err` with why nobody is signed in. `who.sub` is what stays the same for a person. Then make a session with `session_start`. Needs `net`. Error R013 when the service does not take the secret of the app. |
| <code id="fn-rate_limit"><b>rate_limit</b>(Str, Int, Int) <i>-&#62;</i> Bool</code> | Whether something may be done once more. `rate_limit(f"signin {name}", 5, 300)` is true five times at once, and then once a minute. The key says what is counted. It counts in the memory of this program. |

## Text: Str

| Form | What it does |
|---|---|
| <code id="fn-str-len">Str.<b>len</b>() <i>-&#62;</i> Int</code> | The number of characters, and not of bytes. `"añb".len()` is `3`; `"añb".bytes().len()` is `4`. |
| <code id="fn-str-is_empty">Str.<b>is_empty</b>() <i>-&#62;</i> Bool</code> | Whether it has no characters at all. A text with one space is not empty: `" ".is_empty()` is `false`. |
| <code id="fn-str-lines">Str.<b>lines</b>() <i>-&#62;</i> [Str]</code> | The lines without their line ends. A line break at the end adds no empty line: `"a\nb\n".lines()` is `["a", "b"]`. Of an empty text it is `[]`. |
| <code id="fn-str-words">Str.<b>words</b>() <i>-&#62;</i> [Str]</code> | The parts between spaces, tabs and line breaks, without empty ones. `"  a  b ".words()` is `["a", "b"]`. |
| <code id="fn-str-chars">Str.<b>chars</b>() <i>-&#62;</i> [Str]</code> | Each character as a Str. `"añ".chars()` is `["a", "ñ"]`. |
| <code id="fn-str-split">Str.<b>split</b>(Str) <i>-&#62;</i> [Str]</code> | The parts between a separator, with the empty ones. `"a,,b".split(",")` is `["a", "", "b"]`, and an empty text gives one empty part. An empty separator is error R004: use `chars()`. |
| <code id="fn-str-split_once">Str.<b>split_once</b>(Str) <i>-&#62;</i> Option&#60;(Str, Str)&#62;</code> | What stands before and after the first separator, or None when it is not there. `"a=b=c".split_once("=")` is `Some(("a", "b=c"))`. |
| <code id="fn-str-trim">Str.<b>trim</b>() <i>-&#62;</i> Str</code> | Without the spaces, tabs and line breaks at both ends. `" a b\n".trim()` is `"a b"`. |
| <code id="fn-str-trim_start">Str.<b>trim_start</b>() <i>-&#62;</i> Str</code> | Without the spaces, tabs and line breaks at the beginning. `"  a ".trim_start()` is `"a "`. |
| <code id="fn-str-trim_end">Str.<b>trim_end</b>() <i>-&#62;</i> Str</code> | Without the spaces, tabs and line breaks at the end. `"  a \n".trim_end()` is `"  a"`. |
| <code id="fn-str-strip_prefix">Str.<b>strip_prefix</b>(Str) <i>-&#62;</i> Option&#60;Str&#62;</code> | What comes after this beginning, or None when the text begins in another way. `"v1.2".strip_prefix("v")` is `Some("1.2")`. |
| <code id="fn-str-strip_suffix">Str.<b>strip_suffix</b>(Str) <i>-&#62;</i> Option&#60;Str&#62;</code> | What comes before this end, or None when the text ends in another way. `"a.ts".strip_suffix(".ts")` is `Some("a")`. |
| <code id="fn-str-upper">Str.<b>upper</b>() <i>-&#62;</i> Str</code> | All letters as capitals, in any language. `"añ".upper()` is `"AÑ"`. |
| <code id="fn-str-lower">Str.<b>lower</b>() <i>-&#62;</i> Str</code> | All letters as small ones. To compare without regard to case: `a.lower() == b.lower()`. |
| <code id="fn-str-contains">Str.<b>contains</b>(Str) <i>-&#62;</i> Bool</code> | Whether this text stands somewhere in it. `"abc".contains("bc")` is `true`. An empty text is always there. For a regex use `matches`. |
| <code id="fn-str-starts_with">Str.<b>starts_with</b>(Str) <i>-&#62;</i> Bool</code> | Whether it begins with this text. To take the beginning away as well, use `strip_prefix`. |
| <code id="fn-str-ends_with">Str.<b>ends_with</b>(Str) <i>-&#62;</i> Bool</code> | Whether it ends with this text. `"a.ts".ends_with(".ts")` is `true`. |
| <code id="fn-str-find">Str.<b>find</b>(Str) <i>-&#62;</i> Option&#60;Int&#62;</code> | The position of the first place where this text begins, counted in characters from 0, or None. `"añb".find("b")` is `Some(2)`. |
| <code id="fn-str-replace">Str.<b>replace</b>(Str, Str) <i>-&#62;</i> Str</code> | Every place of the old text with the new one. When the old text is not there, nothing changes and it is no error. `"a-b-c".replace("-", "")` is `"abc"`. |
| <code id="fn-str-repeat">Str.<b>repeat</b>(Int) <i>-&#62;</i> Str</code> | The text this many times. `"ab".repeat(3)` is `"ababab"`, and 0 times is `""`. A negative number is error R002. |
| <code id="fn-str-int">Str.<b>int</b>() <i>-&#62;</i> Int</code> | The whole number in the text. Spaces around it and a sign are fine: `" +5 ".int()` is `5`. Anything else, such as `"12kb"`, `"1.5"` or an empty text, is error R004. To go on without it: `(try { t.int() }).or(0)`. |
| <code id="fn-str-float">Str.<b>float</b>() <i>-&#62;</i> Float</code> | The number in the text, also with an exponent. `"1e3".float()` is `1000.0`. A comma for decimals is error R004. |
| <code id="fn-str-matches">Str.<b>matches</b>(Str) <i>-&#62;</i> Bool</code> | Whether a regex fits somewhere in the text. Write `^` and `$` to ask for all of it: `"a12".matches(r"\d")` is `true` and `"a12".matches(r"^\d+$")` is `false`. A wrong regex is error R004. |
| <code id="fn-str-captures">Str.<b>captures</b>(Str) <i>-&#62;</i> Option&#60;[Str]&#62;</code> | The first fit of a regex: item 0 is all of it, and the groups follow. `"v1.20".captures(r"(\d+)\.(\d+)")` is `Some(["1.20", "1", "20"])`. None when it does not fit, and `""` for a group that took no part. |
| <code id="fn-str-find_all">Str.<b>find_all</b>(Str) <i>-&#62;</i> [Str]</code> | Every fit of a regex, from left to right. `"a1 b22".find_all(r"\d+")` is `["1", "22"]`, and an empty list when there is none. It gives all of each fit and not its groups. |
| <code id="fn-str-replace_re">Str.<b>replace_re</b>(Str, Str) <i>-&#62;</i> Str</code> | Every fit of a regex with a new text, in which `$1` is a group, `$0` all of the fit and `$$` a dollar sign. Write `${1}` when a letter or digit follows. `"a-b".replace_re(r"(\w)-(\w)", "$2-$1")` is `"b-a"`. |
| <code id="fn-str-bytes">Str.<b>bytes</b>() <i>-&#62;</i> Bytes</code> | The bytes of the text in UTF-8. `"ñ".bytes().len()` is `2`. |
| <code id="fn-str-sha256">Str.<b>sha256</b>() <i>-&#62;</i> Str</code> | The SHA-256 of the text in UTF-8, in hexadecimal with small letters. `"a".sha256()[..8]` is `"ca978112"`. |
| <code id="fn-str-base64">Str.<b>base64</b>() <i>-&#62;</i> Str</code> | The text in UTF-8 as Base64. `"hi".base64()` is `"aGk="`. |
| <code id="fn-str-unbase64">Str.<b>unbase64</b>() <i>-&#62;</i> Bytes</code> | The bytes behind a Base64 text. It also reads the form for addresses, with `-` and `_`, and a text without `=` at the end. Anything else is error R004. `"aGk=".unbase64().text()` is `"hi"`. |
| <code id="fn-str-url_encode">Str.<b>url_encode</b>() <i>-&#62;</i> Str</code> | The text as one part of a path or a query, so it cannot add a second one: only letters, digits and `- _ . ~` stay, and the other bytes of its UTF-8 are written as `%` and 2 digits. `"a b&c".url_encode()` is `"a%20b%26c"`. In a [view](/views/) this happens by itself. |
| <code id="fn-str-unhex">Str.<b>unhex</b>() <i>-&#62;</i> Bytes</code> | The bytes behind a text in hexadecimal, with 2 digits for each, small or capital. Spaces and line breaks between bytes are skipped. `"6869".unhex().text()` is `"hi"`. Anything else is error R004, also `0x` at the start. |
| <code id="fn-str-json">Str.<b>json</b>() <i>-&#62;</i> T</code> | Reads JSON as the type that is asked for, or as Json. `"[1, 2]".json::<[Int]>()` is `[1, 2]`. A missing field, a value of another kind and text that is not JSON are error R004, with the path or the line. Fields that the type does not have are ignored. Comments, a comma at the end and a key that is there twice are refused. |
| <code id="fn-str-jsonl">Str.<b>jsonl</b>() <i>-&#62;</i> [T]</code> | Reads one JSON value from each line, and skips empty lines. `"1\n\n2\n".jsonl::<Int>()` is `[1, 2]`. Error R004 with the number of the line. An empty text gives an empty list. |
| <code id="fn-str-yaml">Str.<b>yaml</b>() <i>-&#62;</i> T</code> | Reads one YAML 1.2 document, as a type or as Json. `no`, `007` and dates are text there, and not other values. Anchors and `<<` work; a second document, more than 256 levels and more than 10 million values are error R004. An empty text is null. |
| <code id="fn-str-toml">Str.<b>toml</b>() <i>-&#62;</i> T</code> | Reads TOML, as a type or as Json. Dates become text. `"port = 80".toml().port.int()` is `80`. To change one value and keep the comments of a file, use `edit`. |
| <code id="fn-str-obj">Str.<b>obj</b>() <i>-&#62;</i> Obj</code> | Reads the shape of a 3D model from the text of an OBJ file: `read("ship.obj").obj()` is `Obj {points, materials, uvs}`, with three points and one material name for each triangle, ready for `gl_mesh`. `uvs` has the place in a picture of each point, for `gl_textured_mesh`, and is empty when a corner names none. The file of materials and directions for light are passed over. A face with more corners is cut around its first one. Error R004 with the number of the line. |
| <code id="fn-str-csv">Str.<b>csv</b>() <i>-&#62;</i> [T]</code> | Reads CSV with commas and a header. Without a type, each row is a map of texts: `"a,b\n1,2\n".csv()[0]["b"]` is `"2"`. With `csv::<Row>()`, each field is read as the type of the field with its name, and an empty one is None or `""`. Error R004 for a row with another number of fields, a missing column or a value that does not fit. An empty text gives an empty list. |

## Int

| Form | What it does |
|---|---|
| <code id="fn-int-abs">Int.<b>abs</b>() <i>-&#62;</i> Int</code> | The number without its sign. `(-3).abs()` is `3`. Without the parentheses, `-3.abs()` is `-3`, because the method comes before the sign. |
| <code id="fn-int-pow">Int.<b>pow</b>(Int) <i>-&#62;</i> Int</code> | The number to a power. `2.pow(10)` is `1024`. A negative power, or a result that does not fit in 64 bits, is error R001. |
| <code id="fn-int-float">Int.<b>float</b>() <i>-&#62;</i> Float</code> | The same number as Float. `3.float()` is `3.0`. It is rarely needed, since an Int becomes a Float beside another Float. |
| <code id="fn-int-bit_and">Int.<b>bit_and</b>(Int) <i>-&#62;</i> Int</code> | The bits that both numbers have. `0b1100.bit_and(0b1010)` is `8`, and `flags.bit_and(4) != 0` asks for one flag. There is no operator `&` for this. |
| <code id="fn-int-bit_or">Int.<b>bit_or</b>(Int) <i>-&#62;</i> Int</code> | The bits that at least one of the numbers has. `0b1100.bit_or(0b1010)` is `14`. |
| <code id="fn-int-bit_xor">Int.<b>bit_xor</b>(Int) <i>-&#62;</i> Int</code> | The bits that only one of the numbers has. `0b1100.bit_xor(0b1010)` is `6`. |
| <code id="fn-int-bit_not">Int.<b>bit_not</b>() <i>-&#62;</i> Int</code> | Every one of the 64 bits the other way, which is `-x - 1`. `0.bit_not()` is `-1`. To stay within 32 bits: `x.bit_xor(0xffffffff)`. |
| <code id="fn-int-shl">Int.<b>shl</b>(Int) <i>-&#62;</i> Int</code> | Shifts the bits left by 0 to 63 places, which is `x * 2.pow(n)`. `1.shl(10)` is `1024`. A result that does not fit in 64 bits is error R001, and so is another number of places. `x.wrapping_mul(1.shl(n))` drops the upper bits instead. |
| <code id="fn-int-shr">Int.<b>shr</b>(Int) <i>-&#62;</i> Int</code> | Shifts the bits right by 0 to 63 places and keeps the sign, so it divides and rounds down. `1000.shr(3)` is `125` and `(-5).shr(1)` is `-3`. For zeros from the left, `x.shr(1).bit_and(0x7fffffffffffffff)` is a shift by 1. Error R001 for another number of places. |
| <code id="fn-int-wrapping_add">Int.<b>wrapping_add</b>(Int) <i>-&#62;</i> Int</code> | The sum without the bits above 64, for hashes and checksums, where `+` would be error R001. `0x7fffffffffffffff.wrapping_add(1)` is `-9223372036854775808`. A difference is `x.wrapping_add(-y)`. |
| <code id="fn-int-wrapping_mul">Int.<b>wrapping_mul</b>(Int) <i>-&#62;</i> Int</code> | The product without the bits above 64, for hashes. One step of FNV-1a is `h.bit_xor(b).wrapping_mul(0x100000001b3)`. |
| <code id="fn-int-bytes_be">Int.<b>bytes_be</b>(Int) <i>-&#62;</i> Bytes</code> | `n.bytes_be(size)` writes the number in 1 to 8 bytes with the largest part first. `258.bytes_be(2).hex()` is `"0102"`. A negative number is written as two's complement: `(-1).bytes_be(2).hex()` is `"ffff"`, which `int_be` reads as `65535`. Error R001 when it does not fit. Parts of a file are joined with `+`. |
| <code id="fn-int-bytes_le">Int.<b>bytes_le</b>(Int) <i>-&#62;</i> Bytes</code> | As `bytes_be`, with the smallest part first. `258.bytes_le(4).hex()` is `"02010000"`. |

## Float

| Form | What it does |
|---|---|
| <code id="fn-float-abs">Float.<b>abs</b>() <i>-&#62;</i> Float</code> | The number without its sign. `(-1.5).abs()` is `1.5`. |
| <code id="fn-float-sqrt">Float.<b>sqrt</b>() <i>-&#62;</i> Float</code> | The square root. `9.0.sqrt()` is `3.0`. Of a negative number it is `NaN`, and no error. |
| <code id="fn-float-pow">Float.<b>pow</b>(Float) <i>-&#62;</i> Float</code> | The number to a power, which may have decimals. `9.0.pow(0.5)` is `3.0`. A result that is too large is `inf`. |
| <code id="fn-float-sin">Float.<b>sin</b>() <i>-&#62;</i> Float</code> | The sine of an angle in radians: `1.0.sin()` is `0.8414709848078965`. From degrees: `(a * 3.141592653589793 / 180).sin()`. Of `inf` it is `NaN`, and no error. The result has the same digits on every system. |
| <code id="fn-float-cos">Float.<b>cos</b>() <i>-&#62;</i> Float</code> | The cosine of an angle in radians. `0.0.cos()` is `1.0`. As in `sin`, of `inf` it is `NaN`, and the digits are the same on every system. |
| <code id="fn-float-tan">Float.<b>tan</b>() <i>-&#62;</i> Float</code> | The tangent of an angle in radians. `1.0.tan()` is `1.5574077246549023`. As in `sin`, of `inf` it is `NaN`, and the digits are the same on every system. |
| <code id="fn-float-atan2">Float.<b>atan2</b>(Float) <i>-&#62;</i> Float</code> | The angle from the center to the point (x, y) in radians, from -pi to pi, with y before the dot: `1.0.atan2(-1.0)` is `2.356194490192345`, which is 135 degrees. Nothing is divided, so x may be 0. The arc tangent of one number is `x.atan2(1.0)`. The digits are the same on every system. |
| <code id="fn-float-ln">Float.<b>ln</b>() <i>-&#62;</i> Float</code> | The natural logarithm. `2.0.ln()` is `0.6931471805599453`. Of 0 it is `-inf` and of a negative number `NaN`, and no error. With another base: `x.ln() / b.ln()`. The digits are the same on every system. |
| <code id="fn-float-log2">Float.<b>log2</b>() <i>-&#62;</i> Float</code> | The logarithm with base 2. `8.0.log2()` is `3.0`, and it is exact for every power of 2. Otherwise as `ln`. |
| <code id="fn-float-log10">Float.<b>log10</b>() <i>-&#62;</i> Float</code> | The logarithm with base 10. `1000.0.log10()` is `3.0`, exact for the powers of 10 up to 10^22. Otherwise as `ln`. |
| <code id="fn-float-exp">Float.<b>exp</b>() <i>-&#62;</i> Float</code> | The number e to this power. `1.0.exp()` is `2.718281828459045`. A result that is too large is `inf`. The digits are the same on every system. |
| <code id="fn-float-bytes_be">Float.<b>bytes_be</b>(Int) <i>-&#62;</i> Bytes</code> | `x.bytes_be(size)` writes the number in 4 or 8 bytes, as IEEE 754 says, with the sign first. `1.5.bytes_be(4).hex()` is `"3fc00000"`. In 4 bytes it is the nearest number that they can hold. Error R001 when it is too large for them, R004 for another size. |
| <code id="fn-float-bytes_le">Float.<b>bytes_le</b>(Int) <i>-&#62;</i> Bytes</code> | As `bytes_be`, in the other order. `1.5.bytes_le(4).hex()` is `"0000c03f"`. |
| <code id="fn-float-floor">Float.<b>floor</b>() <i>-&#62;</i> Int</code> | Down to a whole number. `(-1.5).floor()` is `-2`. Error R001 for `NaN` and for what does not fit in an Int. |
| <code id="fn-float-ceil">Float.<b>ceil</b>() <i>-&#62;</i> Int</code> | Up to a whole number. `1.2.ceil()` is `2`. Error R001 as in `floor`. |
| <code id="fn-float-round">Float.<b>round</b>() <i>-&#62;</i> Int</code> | To the nearest whole number, and from the middle away from zero. `2.5.round()` is `3` and `(-2.5).round()` is `-3`. For decimals use `fixed` or `f"{x:.2}"`. Error R001 as in `floor`. |
| <code id="fn-float-fixed">Float.<b>fixed</b>(Int) <i>-&#62;</i> Str</code> | A text with exactly this many decimals, 0 to 1000. `3.14159.fixed(2)` is `"3.14"` and `2.0.fixed(0)` is `"2"`. |

## Bytes

| Form | What it does |
|---|---|
| <code id="fn-bytes-len">Bytes.<b>len</b>() <i>-&#62;</i> Int</code> | The number of bytes. A part of them is cut out as with a list: `b[..4]`. |
| <code id="fn-bytes-text">Bytes.<b>text</b>() <i>-&#62;</i> Str</code> | The bytes read as UTF-8. Error R004 when they are not valid, with the place of the first wrong one. |
| <code id="fn-bytes-sha256">Bytes.<b>sha256</b>() <i>-&#62;</i> Str</code> | The SHA-256 as 64 small letters and digits in hexadecimal. Of a file: `read_bytes(path).sha256()`. |
| <code id="fn-bytes-base64">Bytes.<b>base64</b>() <i>-&#62;</i> Str</code> | The bytes as Base64 in the usual alphabet, with `=` at the end. `"hi".bytes().base64()` is `"aGk="`. |
| <code id="fn-bytes-get">Bytes.<b>get</b>(Int) <i>-&#62;</i> Option&#60;Int&#62;</code> | The byte at this position as an Int from 0 to 255, or None when it is not there. Positions begin at 0. `"hi".bytes().get(0)` is `Some(104)`. |
| <code id="fn-bytes-list">Bytes.<b>list</b>() <i>-&#62;</i> [Int]</code> | Every byte as an Int from 0 to 255. `"hi".bytes().list()` is `[104, 105]`. Error R004 for more than 10 million bytes. |
| <code id="fn-bytes-hex">Bytes.<b>hex</b>() <i>-&#62;</i> Str</code> | The bytes in hexadecimal, 2 small letters or digits for each. `"hi".bytes().hex()` is `"6869"`. |
| <code id="fn-bytes-int_be">Bytes.<b>int_be</b>(Int, Int) <i>-&#62;</i> Int</code> | `b.int_be(at, size)` reads the number without a sign in `size` bytes, 1 to 8, beginning at the position `at`, with the largest part first. `"AQI=".unbase64().int_be(0, 2)` is `258`. Error R002 when it goes over the end, R001 when 8 bytes are more than an Int holds. |
| <code id="fn-bytes-int_le">Bytes.<b>int_le</b>(Int, Int) <i>-&#62;</i> Int</code> | As `int_be`, with the smallest part first. `"AQI=".unbase64().int_le(0, 2)` is `513`. |
| <code id="fn-bytes-float_be">Bytes.<b>float_be</b>(Int, Int) <i>-&#62;</i> Float</code> | `b.float_be(at, size)` reads the Float in 4 or 8 bytes, beginning at the position `at`, with the sign first. `"3fc00000".unhex().float_be(0, 4)` is `1.5`. Error R002 when it goes over the end, R004 for another size. |
| <code id="fn-bytes-float_le">Bytes.<b>float_le</b>(Int, Int) <i>-&#62;</i> Float</code> | As `float_be`, in the other order. `"0000c03f".unhex().float_le(0, 4)` is `1.5`. |

## Json

| Form | What it does |
|---|---|
| <code id="fn-json-get">Json.<b>get</b>(Str) <i>-&#62;</i> Option&#60;Json&#62;</code> | A field as an Option: None when it is not there or is null. Error R004 when the Json is no object. `j.get("port").map(\|p\| p.int()).or(80)`. |
| <code id="fn-json-has">Json.<b>has</b>(Str) <i>-&#62;</i> Bool</code> | Whether there is a field with this name. A field that is null counts as there, unlike in `get`. |
| <code id="fn-json-keys">Json.<b>keys</b>() <i>-&#62;</i> [Str]</code> | The names of the fields, in the order of the data. Error R004 when the Json is no object. |
| <code id="fn-json-list">Json.<b>list</b>() <i>-&#62;</i> [Json]</code> | The items of a list, each as Json. Error R004 when it is not one. `for x in j` works without it. |
| <code id="fn-json-str">Json.<b>str</b>() <i>-&#62;</i> Str</code> | The text in it. Error R004 when it is something else, also for a number: `str(j)` gives the text of any value. |
| <code id="fn-json-int">Json.<b>int</b>() <i>-&#62;</i> Int</code> | The whole number in it. Error R004 when it is something else. `1.0` is no whole number here: use `.float()`. |
| <code id="fn-json-float">Json.<b>float</b>() <i>-&#62;</i> Float</code> | The number in it, whole or not. Error R004 when it is something else. |
| <code id="fn-json-bool">Json.<b>bool</b>() <i>-&#62;</i> Bool</code> | The `true` or `false` in it. Error R004 when it is something else, also for 0, 1 and texts. |
| <code id="fn-json-is_null">Json.<b>is_null</b>() <i>-&#62;</i> Bool</code> | Whether it is null. A field that is not there is an error before that: use `j.get("a").is_none()` for both cases. |
| <code id="fn-json-to">Json.<b>to</b>() <i>-&#62;</i> T</code> | The Json as a type, with the rules of `json::<T>()`: `j.to::<Row>()`. Error R004 with the path of what does not fit. |
| <code id="fn-json-set">Json.<b>set</b>(Str, Json)</code> | Adds a field or replaces its value, which keeps its place. `j.set("port", 80)` is the same as `j["port"] = 80`. Error R004 when the Json is no object. Changes the variable. |
| <code id="fn-json-remove">Json.<b>remove</b>(Str) <i>-&#62;</i> Bool</code> | Takes a field away and says whether it was there. The other fields keep their order. Error R004 when the Json is no object. Changes the variable. |

## Lists: [T]

| Form | What it does |
|---|---|
| <code id="fn-list-csv">[T].<b>csv</b>() <i>-&#62;</i> Str</code> | Records as CSV: a header with the names, then a line for each. Fields with a comma, a quote or a line break get quotes, and None is empty. `[{a: 1, b: "x"}].csv()` is `"a,b\n1,x\n"`. Of an empty list it is `""`. Fields that hold lists or records are refused by the checker. |
| <code id="fn-list-len">[T].<b>len</b>() <i>-&#62;</i> Int</code> | The number of items. To count some of them, use `count`. |
| <code id="fn-list-is_empty">[T].<b>is_empty</b>() <i>-&#62;</i> Bool</code> | Whether it has no items. |
| <code id="fn-list-first">[T].<b>first</b>() <i>-&#62;</i> Option&#60;T&#62;</code> | The first item, or None when the list is empty. `[5, 6].first()` is `Some(5)`. |
| <code id="fn-list-last">[T].<b>last</b>() <i>-&#62;</i> Option&#60;T&#62;</code> | The last item, or None when the list is empty. `xs[-1]` is the same with error R002 instead of None. |
| <code id="fn-list-get">[T].<b>get</b>(Int) <i>-&#62;</i> Option&#60;T&#62;</code> | The item at a position, or None when it is not there. Negative positions count from the end: `[5, 6].get(-1)` is `Some(6)`. |
| <code id="fn-list-contains">[T].<b>contains</b>(T) <i>-&#62;</i> Bool</code> | Whether an equal item is in it. For a condition use `any`. |
| <code id="fn-list-index_of">[T].<b>index_of</b>(T) <i>-&#62;</i> Option&#60;Int&#62;</code> | The position of the first item that is equal, or None. For a condition use `position`. |
| <code id="fn-list-take">[T].<b>take</b>(Int) <i>-&#62;</i> [T]</code> | The first items, at most this many. `[1, 2, 3].take(2)` is `[1, 2]`. More than there are is all of them; a negative number is error R002. |
| <code id="fn-list-skip">[T].<b>skip</b>(Int) <i>-&#62;</i> [T]</code> | All but the first ones. `[1, 2, 3].skip(1)` is `[2, 3]`. More than there are gives an empty list; a negative number is error R002. |
| <code id="fn-list-rev">[T].<b>rev</b>() <i>-&#62;</i> [T]</code> | A copy in the opposite order. `[1, 2, 3].rev()` is `[3, 2, 1]`. |
| <code id="fn-list-sort">[T].<b>sort</b>() <i>-&#62;</i> [T]</code> | A sorted copy, from small to large; the list itself stays as it is. Works on numbers, texts, Bool, and tuples and lists of these. For records use `sort_by`, and for the opposite order add `.rev()`. `NaN` comes after every other Float. |
| <code id="fn-list-unique">[T].<b>unique</b>() <i>-&#62;</i> [T]</code> | Without repeated items; the first of each stays, in its place. `[2, 1, 2].unique()` is `[2, 1]`. The list does not need to be sorted. |
| <code id="fn-list-flatten">[[T]].<b>flatten</b>() <i>-&#62;</i> [T]</code> | The items of the lists in a list, one level deep. `[[1], [2, 3], [4]].flatten()` is `[1, 2, 3, 4]`. |
| <code id="fn-list-bytes">[Int].<b>bytes</b>() <i>-&#62;</i> Bytes</code> | Bytes from a list of numbers from 0 to 255. `[104, 105].bytes().text()` is `"hi"`. Another number is error R001. Empty Bytes to begin with: `"".bytes()`. |
| <code id="fn-list-join">[Str].<b>join</b>(Str) <i>-&#62;</i> Str</code> | One text from many, with a separator between them. `["a", "b"].join(", ")` is `"a, b"`. Of an empty list it is `""`. For numbers, first `.map(\|n\| str(n))`. |
| <code id="fn-list-sum">[T].<b>sum</b>() <i>-&#62;</i> T</code> | The items added up. `[1, 2, 3].sum()` is `6`, and 0 for an empty list. A sum that does not fit in an Int is error R001. For a field: `rows.map(\|r\| r.size).sum()`. |
| <code id="fn-list-min">[T].<b>min</b>() <i>-&#62;</i> Option&#60;T&#62;</code> | The smallest item, or None when the list is empty. `[3, 1, 2].min()` is `Some(1)`. |
| <code id="fn-list-max">[T].<b>max</b>() <i>-&#62;</i> Option&#60;T&#62;</code> | The largest item, or None when the list is empty. `[3, 1, 2].max()` is `Some(3)`. |
| <code id="fn-list-zip">[T].<b>zip</b>([U]) <i>-&#62;</i> [(T, U)]</code> | Pairs of the items at the same position, as many as the shorter list has. `[1, 2].zip(["a", "b", "c"])` is `[(1, "a"), (2, "b")]`. |
| <code id="fn-list-enumerate">[T].<b>enumerate</b>() <i>-&#62;</i> [(Int, T)]</code> | Each item with its position, from 0. `["a", "b"].enumerate()` is `[(0, "a"), (1, "b")]`. In a loop: `for (i, x) in xs.enumerate()`. |
| <code id="fn-list-chunks">[T].<b>chunks</b>(Int) <i>-&#62;</i> [[T]]</code> | Lists of this many items, the last one with the rest. `[1, 2, 3].chunks(2)` is `[[1, 2], [3]]`. A size below 1 is error R002. |
| <code id="fn-list-to_map">[(K, V)].<b>to_map</b>() <i>-&#62;</i> &#123;K: V&#125;</code> | A map from pairs of key and value. `[("a", 1), ("b", 2)].to_map()` is `{"a": 1, "b": 2}`. When a key is there twice, the later value stays. |
| <code id="fn-list-push">[T].<b>push</b>(T)</code> | Adds an item at the end. It gives nothing back, so it stands alone as a statement. Changes the variable. |
| <code id="fn-list-pop">[T].<b>pop</b>() <i>-&#62;</i> Option&#60;T&#62;</code> | Takes the last item away and gives it, or None when the list is empty. Changes the variable. |
| <code id="fn-list-insert">[T].<b>insert</b>(Int, T)</code> | Puts an item before the one at this position; the length as position is the end. Any other position that is not there is error R002. Changes the variable. |
| <code id="fn-list-remove">[T].<b>remove</b>(Int) <i>-&#62;</i> T</code> | Takes the item at a position away and gives it. Negative positions count from the end. Error R002 when it is not there. To remove by value, use `filter`. Changes the variable. |
| <code id="fn-list-extend">[T].<b>extend</b>([T])</code> | Adds all items of another list at the end. For a new list, `xs + ys` does the same. Changes the variable. |
| <code id="fn-list-map">[T].<b>map</b>(fn(T) <i>-&#62;</i> U) <i>-&#62;</i> [U]</code> | A list with the result of the function for each item, in the same order. `[1, 2].map(\|n\| n * 10)` is `[10, 20]`. |
| <code id="fn-list-par_map">[T].<b>par_map</b>(fn(T) <i>-&#62;</i> U) <i>-&#62;</i> [U]</code> | Like `map`, with several items at once on up to 16 threads, for slow work such as `get` or `exec`. The order of the results is that of the list. When some fail, the error is that of the first of them in the list. Functions that change files run one after the other. |
| <code id="fn-list-filter">[T].<b>filter</b>(fn(T) <i>-&#62;</i> Bool) <i>-&#62;</i> [T]</code> | The items for which the function gives true. `[1, 2, 3].filter(\|n\| n > 1)` is `[2, 3]`. |
| <code id="fn-list-filter_map">[T].<b>filter_map</b>(fn(T) <i>-&#62;</i> Option&#60;U&#62;) <i>-&#62;</i> [U]</code> | Map and filter in one: keeps what is in each `Some`, and leaves out None. `["a1", "b"].filter_map(\|t\| t.strip_prefix("a"))` is `["1"]`. |
| <code id="fn-list-flat_map">[T].<b>flat_map</b>(fn(T) <i>-&#62;</i> [U]) <i>-&#62;</i> [U]</code> | Map with a function that gives a list, and all these lists as one. `["a b", "c"].flat_map(\|t\| t.words())` is `["a", "b", "c"]`. |
| <code id="fn-list-each">[T].<b>each</b>(fn(T) <i>-&#62;</i> U)</code> | Calls the function for each item and gives nothing back. The function cannot change variables from outside: for that, use `for`. |
| <code id="fn-list-fold">[T].<b>fold</b>(U, fn(U, T) <i>-&#62;</i> U) <i>-&#62;</i> U</code> | Goes through the list with a value: the function takes the value so far and the item, and gives the next value. `[1, 2, 3].fold(10, \|sum, n\| sum + n)` is `16`. Of an empty list it is the first value. |
| <code id="fn-list-any">[T].<b>any</b>(fn(T) <i>-&#62;</i> Bool) <i>-&#62;</i> Bool</code> | Whether the function gives true for at least one item. It stops at the first one, and is false for an empty list. |
| <code id="fn-list-all">[T].<b>all</b>(fn(T) <i>-&#62;</i> Bool) <i>-&#62;</i> Bool</code> | Whether the function gives true for every item. It stops at the first false, and is true for an empty list. |
| <code id="fn-list-find">[T].<b>find</b>(fn(T) <i>-&#62;</i> Bool) <i>-&#62;</i> Option&#60;T&#62;</code> | The first item for which the function gives true, or None. `[1, 5, 7].find(\|n\| n > 3)` is `Some(5)`. |
| <code id="fn-list-position">[T].<b>position</b>(fn(T) <i>-&#62;</i> Bool) <i>-&#62;</i> Option&#60;Int&#62;</code> | The position of the first item for which the function gives true, or None. `[1, 5, 7].position(\|n\| n > 3)` is `Some(1)`. |
| <code id="fn-list-count">[T].<b>count</b>(fn(T) <i>-&#62;</i> Bool) <i>-&#62;</i> Int</code> | For how many items the function gives true. `[1, 5, 7].count(\|n\| n > 3)` is `2`. |
| <code id="fn-list-sort_by">[T].<b>sort_by</b>(fn(T) <i>-&#62;</i> U) <i>-&#62;</i> [T]</code> | A copy sorted by a key, from small to large. `["ccc", "a", "bb"].sort_by(\|t\| t.len())` is `["a", "bb", "ccc"]`. Items with the same key keep their order. For large numbers first use `-r.size`, and for two keys a tuple: `(r.kind, r.name)`. |
| <code id="fn-list-min_by">[T].<b>min_by</b>(fn(T) <i>-&#62;</i> U) <i>-&#62;</i> Option&#60;T&#62;</code> | The item with the smallest key, or None when the list is empty. Of several, the first one. `["ccc", "a"].min_by(\|t\| t.len())` is `Some("a")`. |
| <code id="fn-list-max_by">[T].<b>max_by</b>(fn(T) <i>-&#62;</i> U) <i>-&#62;</i> Option&#60;T&#62;</code> | The item with the largest key, or None when the list is empty. Of several, the first one: `["a", "bb", "cc"].max_by(\|t\| t.len())` is `Some("bb")`. |
| <code id="fn-list-group_by">[T].<b>group_by</b>(fn(T) <i>-&#62;</i> K) <i>-&#62;</i> &#123;K: [T]&#125;</code> | A map from each key to the list of its items. The keys stand in the order in which they come. `[1, 2, 3].group_by(\|n\| n % 2)` is `{1: [1, 3], 0: [2]}`. |
| <code id="fn-list-partition">[T].<b>partition</b>(fn(T) <i>-&#62;</i> Bool) <i>-&#62;</i> ([T], [T])</code> | Two lists: the items for which the function gives true, and the others. `[1, 2, 3].partition(\|n\| n > 1)` is `([2, 3], [1])`. |

## Maps: {K: V}

| Form | What it does |
|---|---|
| <code id="fn-map-len">&#123;K: V&#125;.<b>len</b>() <i>-&#62;</i> Int</code> | The number of keys. |
| <code id="fn-map-is_empty">&#123;K: V&#125;.<b>is_empty</b>() <i>-&#62;</i> Bool</code> | Whether it has no keys. |
| <code id="fn-map-get">&#123;K: V&#125;.<b>get</b>(K) <i>-&#62;</i> Option&#60;V&#62;</code> | The value of a key, or None when the key is not there. `m[k]` is the same with error R002 instead of None. To count: `m[w] = m.get(w).or(0) + 1`. |
| <code id="fn-map-has">&#123;K: V&#125;.<b>has</b>(K) <i>-&#62;</i> Bool</code> | Whether the key is there. `{"a": 1}.has("b")` is `false`. |
| <code id="fn-map-keys">&#123;K: V&#125;.<b>keys</b>() <i>-&#62;</i> [K]</code> | All keys in the order in which they came. For another order: `m.keys().sort()`. |
| <code id="fn-map-values">&#123;K: V&#125;.<b>values</b>() <i>-&#62;</i> [V]</code> | All values in the order of their keys. |
| <code id="fn-map-pairs">&#123;K: V&#125;.<b>pairs</b>() <i>-&#62;</i> [(K, V)]</code> | Every key with its value, as tuples. `{"a": 1}.pairs()` is `[("a", 1)]`. By the largest value: `m.pairs().sort_by(\|(k, v)\| -v)`. |
| <code id="fn-map-insert">&#123;K: V&#125;.<b>insert</b>(K, V)</code> | Adds a key with its value, or replaces the value, which keeps its place. The same as `m[k] = v`. Changes the variable. |
| <code id="fn-map-remove">&#123;K: V&#125;.<b>remove</b>(K) <i>-&#62;</i> Option&#60;V&#62;</code> | Takes a key away and gives its value, or None when it was not there. The other keys keep their order. Changes the variable. |

## Option

| Form | What it does |
|---|---|
| <code id="fn-option-is_some">Option&#60;T&#62;.<b>is_some</b>() <i>-&#62;</i> Bool</code> | Whether there is a value. To use the value as well, `if let Some(x) = o { ... }` is shorter. |
| <code id="fn-option-is_none">Option&#60;T&#62;.<b>is_none</b>() <i>-&#62;</i> Bool</code> | Whether there is no value. |
| <code id="fn-option-or">Option&#60;T&#62;.<b>or</b>(T) <i>-&#62;</i> T</code> | The value, or this one when there is none. `[].first().or(0)` is `0`. The other value is always worked out, also when it is not needed. |
| <code id="fn-option-expect">Option&#60;T&#62;.<b>expect</b>(Str) <i>-&#62;</i> T</code> | The value, or error R008 with this message when there is none. Say what was expected: `rows.first().expect("the file has no rows")`. |
| <code id="fn-option-ok_or">Option&#60;T&#62;.<b>ok_or</b>(E) <i>-&#62;</i> Result&#60;T, E&#62;</code> | A Result: `Ok` with the value, or `Err` with this reason when there is none. `Some(1).ok_or("no")` is `Ok(1)`. |
| <code id="fn-option-map">Option&#60;T&#62;.<b>map</b>(fn(T) <i>-&#62;</i> U) <i>-&#62;</i> Option&#60;U&#62;</code> | Changes the value when there is one, and leaves None as it is. `Some(2).map(\|n\| n * 2)` is `Some(4)`. |
| <code id="fn-option-and_then">Option&#60;T&#62;.<b>and_then</b>(fn(T) <i>-&#62;</i> Option&#60;U&#62;) <i>-&#62;</i> Option&#60;U&#62;</code> | Like `map`, with a function that gives an Option itself, so that no Option stands in another. `Some("v1").and_then(\|t\| t.strip_prefix("v"))` is `Some("1")`. |

## Result

| Form | What it does |
|---|---|
| <code id="fn-result-is_ok">Result&#60;T, E&#62;.<b>is_ok</b>() <i>-&#62;</i> Bool</code> | Whether it is `Ok`. |
| <code id="fn-result-is_err">Result&#60;T, E&#62;.<b>is_err</b>() <i>-&#62;</i> Bool</code> | Whether it is `Err`. `(try { "x".int() }).is_err()` is `true`. |
| <code id="fn-result-or">Result&#60;T, E&#62;.<b>or</b>(T) <i>-&#62;</i> T</code> | The value of `Ok`, or this one for `Err`. `(try { "x".int() }).or(0)` is `0`. |
| <code id="fn-result-ok">Result&#60;T, E&#62;.<b>ok</b>() <i>-&#62;</i> Option&#60;T&#62;</code> | The value of `Ok` as an Option, and None for `Err`. To keep what worked: `xs.filter_map(\|t\| (try { t.int() }).ok())`. |
| <code id="fn-result-err">Result&#60;T, E&#62;.<b>err</b>() <i>-&#62;</i> Option&#60;E&#62;</code> | The reason in `Err` as an Option, and None for `Ok`. After `try` it is the message: `(try { fail("no") }).err()` is `Some("no")`. |
| <code id="fn-result-map">Result&#60;T, E&#62;.<b>map</b>(fn(T) <i>-&#62;</i> U) <i>-&#62;</i> Result&#60;U, E&#62;</code> | Changes the value of `Ok`, and leaves `Err` as it is. `(try { "4".int() }).map(\|n\| n * 2)` is `Ok(8)`. |

## One value for everybody: Shared<T>

| Form | What it does |
|---|---|
| <code id="fn-shared-get">Shared&#60;T&#62;.<b>get</b>() <i>-&#62;</i> T</code> | What is inside now. It is a copy like any other value, so a later change of the `Shared` does not change it. |
| <code id="fn-shared-set">Shared&#60;T&#62;.<b>set</b>(T)</code> | Puts another value in the place of the old one. Error R010 inside of a function that `update` or `change` calls for the same `Shared`. |
| <code id="fn-shared-update">Shared&#60;T&#62;.<b>update</b>(fn(T) <i>-&#62;</i> T) <i>-&#62;</i> T</code> | Calls the function with the value that is there, keeps what it gives and gives that back: `let n = hits.update(\|n\| n + 1);`. When the function fails, nothing is changed. The function cannot change the same `Shared` in another way, which is error R010. For a list or a map that grows, `push`, `put` and `update_at` do not copy all of it. |
| <code id="fn-shared-change">Shared&#60;T&#62;.<b>change</b>(fn(T) <i>-&#62;</i> (T, U)) <i>-&#62;</i> U</code> | Like `update` for a function that gives two values: the first one is kept, and the second one comes back. So one can look and take in one step: `queue.change(\|all\| (all.skip(1), all.first()))`. |
| <code id="fn-shared-push">Shared&#60;[T]&#62;.<b>push</b>(T)</code> | Adds a value at the end of the list that is inside. |
| <code id="fn-shared-put">Shared&#60;&#123;K: V&#125;&#62;.<b>put</b>(K, V)</code> | Puts a value under a key of the map that is inside, in the place of the one that was there. |
| <code id="fn-shared-find">Shared&#60;&#123;K: V&#125;&#62;.<b>find</b>(K) <i>-&#62;</i> Option&#60;V&#62;</code> | What is under this key of the map that is inside, or None. |
| <code id="fn-shared-remove">Shared&#60;&#123;K: V&#125;&#62;.<b>remove</b>(K) <i>-&#62;</i> Option&#60;V&#62;</code> | Takes a key out of the map that is inside, and gives what was under it, or None. |
| <code id="fn-shared-update_at">Shared&#60;&#123;K: V&#125;&#62;.<b>update_at</b>(K, V, fn(V) <i>-&#62;</i> V) <i>-&#62;</i> V</code> | `update` for one key of the map that is inside. When there is nothing under it, the function gets the value that is given: `hits.update_at("/", 0, \|n\| n + 1)`. |

## WebSocket connections

| Form | What it does |
|---|---|
| <code id="fn-ws-recv">WebSocket.<b>recv</b>() <i>-&#62;</i> Option&#60;Str&#62;</code> | Waits for the next text of the other side, and gives None when the connection was closed. Pings are answered by itself. Error R004 for a message that is not text. |
| <code id="fn-ws-send">WebSocket.<b>send</b>(Str)</code> | Sends a text. Error R013 when the connection ends while it is sent. |
| <code id="fn-ws-join">WebSocket.<b>join</b>(Str)</code> | Adds this WebSocket connection to a named broadcast room. Calling it again for the same room has no effect. Error R010 when the WebSocket is closed. |
| <code id="fn-ws-leave">WebSocket.<b>leave</b>(Str)</code> | Removes this WebSocket connection from a named broadcast room. Leaving a room it is not in has no effect. Error R010 when the WebSocket is closed. |
| <code id="fn-ws-broadcast">WebSocket.<b>broadcast</b>(Str, Str)</code> | Sends a text message to every open WebSocket currently joined to the given room. Connections that fail to send are closed and removed from all rooms without stopping delivery to others. Error R010 when the sender WebSocket is closed. |
| <code id="fn-ws-close">WebSocket.<b>close</b>()</code> | Ends the connection in order, with code 1000. Closing it again does nothing. |

## Connections: Tcp

| Form | Touches | What it does |
|---|---|---|
| <code id="fn-tcp-read">Tcp.<b>read</b>(Int) <i>-&#62;</i> Bytes</code> | `read` | Waits until something has come and gives at most this many bytes. Empty means that the other side has ended. The parts have nothing to do with how it was sent: read until you have what you need. |
| <code id="fn-tcp-read_line">Tcp.<b>read_line</b>() <i>-&#62;</i> Option&#60;Str&#62;</code> | `read` | The next line without its end, or None when no more come. Error R013 for a line of more than 1 MB, and then the next line follows. For a time of your own, ask `wait_line` first. |
| <code id="fn-tcp-write">Tcp.<b>write</b>(T)</code> | `read` | Sends all of a text or Bytes, and waits while the other side is slow. It adds no line end. |
| <code id="fn-tcp-wait">Tcp.<b>wait</b>(Float) <i>-&#62;</i> Bool</code> | `read` | Waits this many seconds at most, and tells whether `read` has something to do: something has come, or the other side has ended. It is no error when the time is over. |
| <code id="fn-tcp-wait_line">Tcp.<b>wait_line</b>(Float) <i>-&#62;</i> Bool</code> | `read` | Waits this many seconds at most for a whole line, and tells whether `read_line` can go on without waiting. The other side may send a line in many small parts, and this is the time for all of them. |

## Waiting for connections: Listener

| Form | Touches | What it does |
|---|---|---|
| <code id="fn-listener-accept">Listener.<b>accept</b>() <i>-&#62;</i> Tcp</code> | `read` | Waits for the next connection. For a time of your own, ask `wait` first. When 1000 things are open, it waits a second for room, and then it is error R013, which `try` catches. |
| <code id="fn-listener-wait">Listener.<b>wait</b>(Float) <i>-&#62;</i> Bool</code> | `read` | Waits this many seconds at most, and tells whether there is a connection to accept. |
| <code id="fn-listener-port">Listener.<b>port</b>() <i>-&#62;</i> Int</code> | `read` | Its port, also when the system chose it. |

## Packets: Udp

| Form | Touches | What it does |
|---|---|---|
| <code id="fn-udp-send_to">Udp.<b>send_to</b>(Str, T)</code> | `net` | Sends a text or Bytes as one packet of at most 65507 bytes: `u.send_to("example.com:53", data)`. It can be lost, and nobody says so. |
| <code id="fn-udp-receive">Udp.<b>receive</b>() <i>-&#62;</i> (Str, Bytes)</code> | `read` | Waits for a packet and gives the address of the sender and what is in it: `let (from, data) = u.receive();`. |
| <code id="fn-udp-reply">Udp.<b>reply</b>(Str, T)</code> | `read` | Sends a packet back to an address that `receive` of the same Udp gave. |
| <code id="fn-udp-wait">Udp.<b>wait</b>(Float) <i>-&#62;</i> Bool</code> | `read` | Waits this many seconds at most, and tells whether there is a packet. |
| <code id="fn-udp-port">Udp.<b>port</b>() <i>-&#62;</i> Int</code> | `read` | Its port. One from `udp()` has a port after its first packet. |

## Everything that stays open: Tcp, Listener, Udp, Window, GlWindow, Image, Playing

| Form | Touches | What it does |
|---|---|---|
| <code id="fn-open-close">T.<b>close</b>()</code> | `read` | Closes it, for every copy of the value. Closing it again does nothing, and using it afterwards is error R010, also for whoever waits for it in another thread. What is still open is closed when the program ends, also with an error. |

## Windows: Window, GlWindow, Image

| Form | Touches | What it does |
|---|---|---|
| <code id="fn-window"><b>window</b>(Str, Int, Int) <i>-&#62;</i> Window</code> | `window` | Opens a window with a canvas of this size in pixels: `window("Stones", 320, 240)`. The window shows the canvas as big as it can. It needs the option `--allow-window`, and in a test it has no screen. Error R012 if there is no screen. |
| <code id="fn-gamepad"><b>gamepad</b>(Int) <i>-&#62;</i> Option&#60;Gamepad&#62;</code> | `window` | The gamepad 0 to 3, asked once in each frame: its sticks `left` and `right` from -1.0 to 1.0, to the right and down, its `triggers` from 0.0 to 1.0, and the names of the buttons that are `held` and that were `pressed` now, such as `"a"`, `"start"` and `"left_bumper"`. `"a"` is the lower one of the four, whatever is written on it. None when there is no gamepad. |
| <code id="fn-image"><b>image</b>(Int, Int, Bytes) <i>-&#62;</i> Image</code> | `read` | A picture from Bytes: 4 for each pixel (red, green, blue, alpha), row by row from the top. Error R004 if the number of bytes does not fit. |
| <code id="fn-picture"><b>picture</b>(Bytes) <i>-&#62;</i> Image</code> | `read` | A picture from a PNG file: `picture(read_bytes("hero.png"))`. Error R004 if the file is damaged or no PNG, and R009 if it is too big. |
| <code id="fn-window-show">Window.<b>show</b>() <i>-&#62;</i> Float</code> | `read` | Shows what was drawn, waits for the next of 60 frames a second, and takes in what the user did. It gives the seconds since the last frame, to move things equally fast on every computer: `x += 100.0 * dt`. |
| <code id="fn-window-is_open">Window.<b>is_open</b>() <i>-&#62;</i> Bool</code> | `read` | Until the user or the program closes it: `while w.is_open() { ... }`. The only method that is no error after `w.close()`. |
| <code id="fn-window-held">Window.<b>held</b>(Str) <i>-&#62;</i> Bool</code> | `read` | Tells whether a key is down now. Names are those of an English keyboard: `"left"`, `"a"`, `"space"`, `"enter"`, `"escape"`, `"shift"`. |
| <code id="fn-window-pressed">Window.<b>pressed</b>(Str) <i>-&#62;</i> Bool</code> | `read` | Tells whether a key went down since the last frame, once for each time. |
| <code id="fn-window-typed">Window.<b>typed</b>() <i>-&#62;</i> Str</code> | `read` | The text that was typed since the last frame, in the language of the keyboard. Enter and backspace are keys and not text. |
| <code id="fn-window-mouse">Window.<b>mouse</b>() <i>-&#62;</i> (Float, Float)</code> | `read` | Where the mouse is, in pixels of the canvas: `let (x, y) = w.mouse();`. It can lie outside. |
| <code id="fn-window-wheel">Window.<b>wheel</b>() <i>-&#62;</i> Float</code> | `read` | How far the wheel was turned since the last frame. Up is positive. |
| <code id="fn-window-clicked">Window.<b>clicked</b>(Str) <i>-&#62;</i> Bool</code> | `read` | Tells whether a button of the mouse went down since the last frame: `"left"`, `"middle"` or `"right"`. |
| <code id="fn-window-dragging">Window.<b>dragging</b>(Str) <i>-&#62;</i> Bool</code> | `read` | Tells whether a button of the mouse is down now. |
| <code id="fn-window-clear">Window.<b>clear</b>(Str)</code> | `read` | Fills the whole canvas. Colors are `"#ff8800"`, `"#ff880080"` with alpha, or a name such as `"red"`. |
| <code id="fn-window-rect">Window.<b>rect</b>(Float, Float, Float, Float, Str)</code> | `read` | A filled rectangle: `w.rect(x, y, width, height, color)`, with x and y at its left upper corner. |
| <code id="fn-window-round_rect">Window.<b>round_rect</b>(Float, Float, Float, Float, Float, Str)</code> | `read` | A filled rectangle with round corners: `w.round_rect(x, y, width, height, radius, color)`. The radius is at most half of the shorter side. |
| <code id="fn-window-circle">Window.<b>circle</b>(Float, Float, Float, Str)</code> | `read` | A filled circle: `w.circle(x, y, radius, color)`, with x and y in the middle. |
| <code id="fn-window-line">Window.<b>line</b>(Float, Float, Float, Float, Float, Str)</code> | `read` | A line of this width: `w.line(x1, y1, x2, y2, width, color)`. |
| <code id="fn-window-polygon">Window.<b>polygon</b>([(Float, Float)], Str)</code> | `read` | A filled shape with these corners, 4096 at most: `w.polygon([(0.0, 0.0), (9.0, 0.0), (0.0, 9.0)], "red")`. |
| <code id="fn-window-text">Window.<b>text</b>(Float, Float, Float, Str, Str)</code> | `read` | Writes a text: `w.text(x, y, size, text, color)`, with x and y at its left upper corner. `size` is the height of a line in pixels. |
| <code id="fn-window-text_width">Window.<b>text_width</b>(Float, Str) <i>-&#62;</i> Float</code> | `read` | How wide a text will be: `w.text_width(size, text)`. In the middle of the canvas it begins at `(width - w.text_width(size, text)) / 2.0`. Of several lines the widest counts. |
| <code id="fn-window-image">Window.<b>image</b>(Image, Float, Float)</code> | `read` | Draws a picture that `picture` or `image` made, with its left upper corner here. |
| <code id="fn-window-sprite">Window.<b>sprite</b>(Image, (Float, Float, Float, Float), (Float, Float, Float, Float), Bool, Float)</code> | `read` | Draws a part of a picture in any size: `w.sprite(sheet, (16, 0, 16, 16), (x, y, 48, 48), false)`. Both are x, y, width and height, first in pixels of the picture and then in those of the canvas. The fourth mirrors it from left to right. A fifth, which may be left out, turns it around the middle of its place: an angle in radians, clockwise. Pixels stay sharp. |
| <code id="fn-window-camera">Window.<b>camera</b>(Float, Float, Float)</code> | `read` | Sees what is drawn next from another place: `w.camera(x, y, zoom)` puts the point x, y at the left upper corner and makes everything `zoom` times as big. `w.camera(0.0, 0.0, 1.0)` ends it. It moves shapes, pictures and text, and not `clear` or `mouse`. Error R001 if the zoom is not above 0 or a number is not finite. |
| <code id="fn-image-size">Image.<b>size</b>() <i>-&#62;</i> (Int, Int)</code> | `read` | The width and height of a picture, in pixels. |
| <code id="fn-window-view">Window.<b>view</b>() <i>-&#62;</i> (Float, Float, Float)</code> | `read` | Where the canvas stands in the window: left, top and scale, in pixels of the window. For a library that draws into the window; it changes with the size of the window. |
| <code id="fn-window-handle">Window.<b>handle</b>() <i>-&#62;</i> Ptr</code> | `lib` | The number of the window in the system, for a library that draws into it: the HWND on Windows. It is `Ptr::NULL` in a test. |
| <code id="fn-gl_open"><b>gl_open</b>(Str, Int, Int) <i>-&#62;</i> GlWindow</code> | `window` | Opens a depth-buffered 3D OpenGL window (`GlWindow`) under `needs window` and `--allow-window`. Loads `opengl32.dll` dynamically on Windows; returns R012 on platforms without OpenGL support yet. |
| <code id="fn-gl_is_open"><b>gl_is_open</b>(GlWindow) <i>-&#62;</i> Bool</code> | `read` | True until the user or the program closes the 3D window. |
| <code id="fn-gl_clear"><b>gl_clear</b>(GlWindow, Float, Float, Float)</code> | `read` | Sets the 3D frame background RGB color (0.0 to 1.0) and clears queued triangles. Error R001 outside 0..=1. |
| <code id="fn-gl_camera"><b>gl_camera</b>(GlWindow, Float, Float, Float, Float, Float, Float, Float)</code> | `read` | Sets camera position `(px, py, pz)`, target `(tx, ty, tz)`, and vertical field of view in degrees (0 < fov < 180). |
| <code id="fn-gl_cube"><b>gl_cube</b>(GlWindow, Float, Float, Float, Float, Float, Float, Float, Float, Float, Float)</code> | `read` | Queues a rotated, scaled shaded cube (12 triangles) at `(x, y, z)` with Euler radians `(rx, ry, rz)`, positive `size`, and RGB color (0.0 to 1.0). |
| <code id="fn-gl_triangles"><b>gl_triangles</b>(GlWindow, [(Float, Float, Float)], [(Float, Float, Float)])</code> | `read` | Queues raw colored triangles from matching lists of `(Float, Float, Float)` vertices and RGB colors (multiple of 3 vertices, at most 100,000 triangles per frame). |
| <code id="fn-gl_mesh"><b>gl_mesh</b>([(Float, Float, Float)], [(Float, Float, Float)]) <i>-&#62;</i> Mesh</code> | `read` | A shape for 3D from triangles, made once: a list of corners and one of colors (red, green and blue from 0.0 to 1.0), three for each triangle. It needs no window and has at most 100,000 triangles. Error R001 if the lists do not fit. |
| <code id="fn-gl_textured_mesh"><b>gl_textured_mesh</b>([(Float, Float, Float)], [(Float, Float)], Image) <i>-&#62;</i> Mesh</code> | `read` | A shape for 3D with a picture on it: `gl_textured_mesh(points, uvs, image)`. `uvs` has for each point a place in the picture, with `(0.0, 0.0)` left and below and `(1.0, 1.0)` right and above; beyond that the picture repeats. The sides of the picture are powers of two from 1 to 1024, such as 64 or 256. Draw it with `gl_draw`; light and fog work as for `gl_mesh`. Transparency is not used. Error R001 if the lists do not fit or the picture has other sides. |
| <code id="fn-gl_draw"><b>gl_draw</b>(GlWindow, Mesh, Float, Float, Float, Float, Float, Float, Float)</code> | `read` | Puts a mesh into the frame: `gl_draw(w, mesh, x, y, z, rx, ry, rz, size)`. The turns are in radians. The same mesh can be drawn many times. |
| <code id="fn-gl_light"><b>gl_light</b>(GlWindow, Float, Float, Float, Float)</code> | `read` | Where the sun stands, and the part of each color that is seen without it, from 0.0 to 1.0. It is for meshes and stays until it is changed. |
| <code id="fn-gl_fog"><b>gl_fog</b>(GlWindow, Float, Float)</code> | `read` | From the first distance to the second, meshes take the color of `gl_clear`. Call `gl_clear` and `gl_camera` before `gl_draw`. |
| <code id="fn-gl_text"><b>gl_text</b>(GlWindow, Float, Float, Float, Str, Str)</code> | `read` | Writes in front of the 3D scene: `gl_text(w, x, y, size, text, color)`, in pixels of the size that the window was opened with. The color is a text, as for `w.text`, without transparency. |
| <code id="fn-gl_show"><b>gl_show</b>(GlWindow) <i>-&#62;</i> Float</code> | `read` | Renders and swaps the 3D frame, returning seconds since the previous frame. Error R010 after closing or 600 frames past user close. |
| <code id="fn-gl_key_held"><b>gl_key_held</b>(GlWindow, Str) <i>-&#62;</i> Bool</code> | `read` | True while the named key (same names as 2D windows) is held down in the 3D window. |
| <code id="fn-gl_key_pressed"><b>gl_key_pressed</b>(GlWindow, Str) <i>-&#62;</i> Bool</code> | `read` | Whether a key went down since the last frame, also when it is up again. For jumps and menus; `gl_key_held` is for walking. |
| <code id="fn-gl_mouse"><b>gl_mouse</b>(GlWindow) <i>-&#62;</i> (Float, Float)</code> | `read` | Where the mouse is in a 3D window, in the places of `gl_text`. It can lie outside. |
| <code id="fn-gl_look"><b>gl_look</b>(GlWindow, Bool) <i>-&#62;</i> (Float, Float)</code> | `read` | To look around with the mouse, in each frame: `true` holds it in the window, unseen, and gives how far it went since the last one, to the right and down. `false` lets it go. When another window has the keyboard, the mouse is free by itself. |
| <code id="fn-gl_clicked"><b>gl_clicked</b>(GlWindow, Str) <i>-&#62;</i> Bool</code> | `read` | Whether a button of the mouse went down since the last frame: `"left"`, `"right"`, `"middle"`. |
| <code id="fn-gl_dragging"><b>gl_dragging</b>(GlWindow, Str) <i>-&#62;</i> Bool</code> | `read` | True while a button of the mouse is down in a 3D window. |
| <code id="fn-gl_close"><b>gl_close</b>(GlWindow)</code> | `read` | Closes the 3D window and releases its OpenGL context. |

## Sound: Sound, Playing

| Form | Touches | What it does |
|---|---|---|
| <code id="fn-sound"><b>sound</b>(Bytes) <i>-&#62;</i> Sound</code> | `read` | A sound from the Bytes of a WAV file: `sound(read_bytes("shot.wav"))`. 8, 16, 24 or 32 bits or float, with one or two channels. Error R004 for anything else, such as MP3. |
| <code id="fn-tone"><b>tone</b>(Str, Float, Float) <i>-&#62;</i> Sound</code> | `read` | A sound without a file: `tone("square", 660.0, 0.15)` with a wave, its pitch in Hz and its seconds, 60 at most. `"sine"` is soft, `"square"` sharp and `"noise"` has no pitch. It gets softer until its end. |
| <code id="fn-sound-play">Sound.<b>play</b>(Float) <i>-&#62;</i> Playing</code> | `sound` | Starts the sound and does not wait. The volume 1.0 is as it was recorded, and 10.0 the most. It needs the option `--allow-sound`. Without a device it is no error, and in a test nothing is heard. |
| <code id="fn-sound-play_loop">Sound.<b>play_loop</b>(Float) <i>-&#62;</i> Playing</code> | `sound` | The same, again and again until `p.stop()`: for music. |
| <code id="fn-playing-volume">Playing.<b>volume</b>(Float)</code> | `read` | Changes the volume while it plays. |
| <code id="fn-playing-side">Playing.<b>side</b>(Float)</code> | `read` | From which side it is heard: -1.0 is left, 1.0 is right. |
| <code id="fn-playing-stop">Playing.<b>stop</b>()</code> | `read` | Ends it. After its end this and all other methods do nothing. |
| <code id="fn-playing-is_playing">Playing.<b>is_playing</b>() <i>-&#62;</i> Bool</code> | `read` | Tells whether it still plays. |
| <code id="fn-playing-finish">Playing.<b>finish</b>()</code> | `read` | Waits until its end: `tone("sine", 880.0, 0.3).play(0.5).finish();`. Error R010 for one that repeats. |

## Records that builtins give back

These are ordinary records with a name.

| Record | Fields |
|---|---|
| <span id="record-file">`File`</span> | `path: Str, name: Str, ext: Str, size: Int, modified: Int, dir: Bool` |
| <span id="record-hit">`Hit`</span> | `path: Str, line: Int, text: Str` |
| <span id="record-out">`Out`</span> | `code: Int, out: Str, err: Str` |
| <span id="record-resp">`Resp`</span> | `status: Int, body: Str, headers: {Str: Str}` |
| <span id="record-gamepad">`Gamepad`</span> | `left: (Float, Float), right: (Float, Float), triggers: (Float, Float), held: [Str], pressed: [Str]` |
| <span id="record-httprequest">`HttpRequest`</span> | `method: Str, path: Str, body: Str, query: {Str: Str}, headers: {Str: Str}, params: {Str: Str}` |
| <span id="record-httpresponse">`HttpResponse`</span> | `status: Int, body: Str, headers: {Str: Str}` |
| <span id="record-httperror">`HttpError`</span> | `status: Int, code: Str, message: Str` |
| <span id="record-htmlnode">`HtmlNode`</span> | `node: Json` |
| <span id="record-obj">`Obj`</span> | `points: [(Float, Float, Float)], materials: [Str], uvs: [(Float, Float)]` |
| <span id="record-form">`Form`</span> | `values: {Str: Str}, errors: {Str: Str}` |
| <span id="record-upload">`Upload`</span> | `name: Str, type: Str, data: Bytes` |

## Names from other languages

These names are accepted and mean the builtin beside them.

| Accepted | Means |
|---|---|
| `length` | `len` |
| `size` | `len` |
| `count` | `len` |
| `to_uppercase` | `upper` |
| `to_lowercase` | `lower` |
| `toUpperCase` | `upper` |
| `toLowerCase` | `lower` |
| `startsWith` | `starts_with` |
| `startswith` | `starts_with` |
| `endsWith` | `ends_with` |
| `endswith` | `ends_with` |
| `strip` | `trim` |
| `includes` | `contains` |
| `contains_key` | `has` |
| `unwrap_or` | `or` |
| `reverse` | `rev` |
| `reversed` | `rev` |
| `sorted` | `sort` |
| `dedup` | `unique` |
| `forEach` | `each` |
| `for_each` | `each` |
| `reduce` | `fold` |
| `flatMap` | `flat_map` |
| `indexOf` | `index_of` |
| `append` | `push` |
| `entries` | `pairs` |
| `items` | `pairs` |
| `split_whitespace` | `words` |
| `sort_by_key` | `sort_by` |
| `sleep` | `wait` |
| `bitand` | `bit_and` |
| `bitor` | `bit_or` |
| `bitxor` | `bit_xor` |

These methods of other languages are accepted and do nothing, because values are copied when needed: `iter`, `into_iter`, `iter_mut`, `collect`, `clone`, `cloned`, `copied`, `to_vec`, `to_owned`, `as_str`, `to_string_lossy`.
