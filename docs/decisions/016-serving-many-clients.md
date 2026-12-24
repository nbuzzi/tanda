# 016: Serving many clients

Status: proposed. Nothing of it is built.

**Question.** Web pages, APIs, services and online games have many clients at once. A server written with `listen` and `par_map` has room for 16, one silent client holds a thread, one error ends all of them, and they cannot share anything. How does a
program in Tanda serve many, with nothing to install, on Windows and Linux?

**Answer.** One builtin, `serve(place, ROUTES, &mut state)`. The host does all the waiting. The program is a table of its own functions, and one of them runs for each whole request, message or tick. The functions that change the state run one after
the other. The others get a copy of it and run at the same time. **Each run of a function is all or nothing:** its change of the state, its files, its messages and its answer happen together, or none of them does and the client gets a 500.

```rust
needs listen("8080")

const ROUTES = { "GET /hello/{name}": hello }

fn hello(r: Req) -> Reply { reply(200, f"hello {r.str("name")}") }

serve("8080", ROUTES);
```

This is what section 4 of [010](010-libraries-and-the-system.md) asks for: a function of the program for each request, and a server that goes on after an error.

## 1. The form

### The table

The table is a `const`, or is written in the call. It is a map with texts as keys, and its values are names of functions of the program. So the checker knows all of it before anything runs. The first word of a key says when the function runs and what it is given:

| Key | Runs | The function |
|---|---|---|
| `"GET /tasks/{id}"`, also `POST PUT PATCH DELETE OPTIONS HEAD` | for a whole request | `fn(r: Req) -> Reply` |
| `"GET /static/{path...}"` with a text as its value | never: the host gives the files of this folder | |
| `"OPEN /chat"` | when a WebSocket wants to open | `fn(who: Client, r: Req)` |
| `"MESSAGE /chat"` | for a whole message | `fn(who: Client, text: Str)`, or `data: Bytes` |
| `"CLOSE /chat"` | once, when one that had opened is gone | `fn(who: Client)` |
| `"EVERY 1 min"`, `"EVERY 1/60 s"`, `"EVERY 6 h"` | at the start, and then again and again | `fn(dt: Float)`, the seconds since the last time, 0.0 at first |

In front of these, a function may take the state:

| First parameter | What it gets | When it runs |
|---|---|---|
| `s: &mut State` | the state, to change it | **in turn**: one at a time, in the order in which things came |
| `s: State` | a copy, as the state is when it begins | **beside** the others, up to 16 at once |
| none | | beside the others |

A function that changes files, starts a program or calls a library runs in turn, whatever it takes. `Code::parallel` in `crates/vm/src/code.rs` finds that out today, for `par_map`.

**A pair** `(work, store)` is for slow work whose result changes the state, such as asking another server. `work` runs beside with a copy, and its result is one more, last argument of `store`, which runs in turn: `"EVERY 1 min": (fetch, store)`, `"POST /login": (check, enter)`.

The patterns are those of `tanda-web`: a word wins over `{id}`, and `{id}` over `{path...}`, whatever the order is. 404, 405 with `Allow`, and HEAD come by themselves. A wrong pattern, two that are the same, and a function that does not fit its key are errors of the checker, with what the
function should look like: `"MESSAGE /chat" needs fn say(s: &mut Chat, who: Client, text: Str), or with data: Bytes`.

### The other names

| | |
|---|---|
| `Req` | A record: `method path params query headers body from`. `body` is Bytes. Names of headers are in small letters. `from` is the address of the other side |
| `r.json::<T>()` `r.form()` `r.str("id")` `r.int("id")` `r.cookie("sid")` | What the client sent, read as asked. `str` and `int` look at the path and then at the query. **When it does not fit, the client gets a 400 with the reason** and no line goes to the output: that is a mistake of the client (code R015, new) |
| `Reply` | A record: `status`, `headers`, `body` as Bytes. `reply(200, x)` makes one: a Str is plain text, Bytes are bytes, everything else that fits in JSON is JSON. `page(200, html)` is HTML |
| `a.with("Location", "/")` | The same reply with one more header |
| `text.escape_html()` | For everything from outside that goes into a page |
| `Client` | A thing that stays open (010, section 3): `send(x)`, `close()`, and `id()`, an Int that begins at 1, for keys of maps. Sending to one that is gone does nothing, as with a sound that has ended: a program cannot know that moment |
| `req("POST /tasks", body)` `answer(ROUTES, r, &mut s)` `client()` `c.sent()` | For tests, section 8 |

`reply(200, x.to_json())` would be text and not JSON. The checker says so, and its repair takes the `.to_json()` away.

### Five programs

They use the `&mut` parameters of decision 014, which is on the branch `own-types`. They are sketches: no parser has read them yet.

**A JSON API** that keeps its data in a file:

```rust
needs listen("8080"), write("tasks.json")

struct Task { id: Int, text: Str, done: Bool }
struct New { text: Str }
struct Tasks { next: Int, all: [Task] }

const ROUTES = {
  "GET /tasks": list,
  "POST /tasks": add,
  "PUT /tasks/{id}/done": finish,
}

fn list(s: Tasks, r: Req) -> Reply { reply(200, s.all) }

fn add(s: &mut Tasks, r: Req) -> Reply {
  let task = Task { id: s.next, text: r.json::<New>().text, done: false };
  s.next += 1;
  s.all.push(task);
  write("tasks.json", s.to_json());
  reply(201, task)
}

fn finish(s: &mut Tasks, r: Req) -> Reply {
  let id = r.int("id");
  match s.all.position(|t| t.id == id) {
    Some(i) => {
      s.all[i].done = true;
      write("tasks.json", s.to_json());
      reply(200, s.all[i])
    }
    None => reply(404, {error: f"there is no task {id}"}),
  }
}

let mut tasks = Tasks { next: 1, all: [] };
if exists("tasks.json") { tasks = read("tasks.json").json::<Tasks>(); }
serve("8080", ROUTES, &mut tasks);

test "a task is added and finished" {
  let mut s = Tasks { next: 1, all: [] };
  assert answer(ROUTES, req("POST /tasks", "{\"text\": \"milk\"}"), &mut s).status == 201;
  assert answer(ROUTES, req("PUT /tasks/1/done", ""), &mut s).status == 200;
  assert s.all[0].done;
  assert answer(ROUTES, req("PUT /tasks/x/done", ""), &mut s).status == 400;
  assert answer(ROUTES, req("DELETE /tasks", ""), &mut s).status == 405;
}
```

**A page with files.** It has no state: the notes are files.

```rust
needs listen("8080"), write("notes")

const ROUTES = {
  "GET /": home,
  "POST /notes": add,
  "GET /static/{path...}": "public",
}

fn home(r: Req) -> Reply {
  let items = files("notes/*.txt").map(|n| f"<li>{read(n.path).escape_html()}</li>").join("");
  page(200, f"""
    <!doctype html>
    <html lang="en">
    <head><meta charset="utf-8"><title>Notes</title><link rel="stylesheet" href="/static/site.css"></head>
    <body>
    <h1>Notes</h1>
    <ul>{items}</ul>
    <form method="post" action="/notes"><input name="text" required><button>Add</button></form>
    </body>
    </html>
    """)
}

fn add(r: Req) -> Reply {
  let text = r.form().get("text").or("").trim();
  if text.is_empty() || text.len() > 500 {
    return reply(400, "a note has 1 to 500 characters");
  }
  write(f"notes/{now()}-{text.sha256()}.txt", text);
  reply(303, "").with("Location", "/")
}

serve("8080", ROUTES);
```

**A chat:**

```rust
needs listen("8080")

struct Person { client: Client, name: Str }
struct Chat { people: [Person], last: [Str] }

const ROUTES = {
  "GET /{path...}": "chat",
  "OPEN /chat": join,
  "MESSAGE /chat": say,
  "CLOSE /chat": leave,
}

fn tell(c: Chat, line: Str) {
  for p in c.people { p.client.send(line); }
}

fn join(c: &mut Chat, who: Client, r: Req) {
  let name = r.str("name").trim();
  if name.is_empty() || name.len() > 20 || c.people.any(|p| p.name == name) {
    return who.close();
  }
  for line in c.last { who.send(line); }
  c.people.push(Person { client: who, name: name });
  tell(c, f"* {name} is here");
}

fn say(c: &mut Chat, who: Client, text: Str) {
  if text.is_empty() || text.len() > 500 { return; }
  let person = c.people.find(|p| p.client == who).expect("who speaks has joined");
  let line = f"{person.name}: {text}";
  c.last.push(line);
  if c.last.len() > 50 { c.last.remove(0); }
  tell(c, line);
}

fn leave(c: &mut Chat, who: Client) {
  if let Some(i) = c.people.position(|p| p.client == who) {
    let person = c.people.remove(i);
    tell(c, f"* {person.name} is gone");
  }
}

let mut chat = Chat { people: [], last: [] };
serve("8080", ROUTES, &mut chat);

test "what one says all hear" {
  let mut c = Chat { people: [], last: [] };
  let ana = client();
  let bo = client();
  join(&mut c, ana, req("GET /chat?name=Ana", ""));
  join(&mut c, bo, req("GET /chat?name=Bo", ""));
  say(&mut c, ana, "hello");
  leave(&mut c, ana);
  assert bo.sent() == ["* Bo is here", "Ana: hello", "* Ana is gone"];
}
```

**A game server** that decides everything itself, 60 times a second. Clients send only which way they want to go, and get what the server says 20 times a second.

```rust
needs listen("8080")

const WIDE = 800.0;
const HIGH = 600.0;
const SPEED = 200.0;

struct Wish { x: Int, y: Int }
struct Player { client: Client, x: Float, y: Float, wish: Wish }
struct Game { players: [Player], ticks: Int }

const ROUTES = {
  "GET /{path...}": "game",
  "OPEN /play": enter,
  "MESSAGE /play": steer,
  "CLOSE /play": leave,
  "EVERY 1/60 s": tick,
}

fn enter(g: &mut Game, who: Client, r: Req) {
  if g.players.len() >= 100 { return who.close(); }
  g.players.push(Player { client: who, x: WIDE / 2.0, y: HIGH / 2.0, wish: Wish { x: 0, y: 0 } });
  who.send({you: who.id()}.to_json());
}

fn steer(g: &mut Game, who: Client, text: Str) {
  match try { text.json::<Wish>() } {
    Ok(w) => {
      if let Some(i) = g.players.position(|p| p.client == who) {
        // Never more than one step each way, whatever the client says
        g.players[i].wish = Wish { x: w.x.max(-1).min(1), y: w.y.max(-1).min(1) };
      }
    }
    Err(_) => who.close(),
  }
}

fn leave(g: &mut Game, who: Client) {
  g.players = g.players.filter(|p| p.client != who);
}

fn tick(g: &mut Game, dt: Float) {
  // After a pause of the computer nobody jumps across the field.
  let way = SPEED * dt.min(0.1);
  for i in 0..g.players.len() {
    let p = g.players[i];
    g.players[i].x = (p.x + p.wish.x.float() * way).max(0.0).min(WIDE);
    g.players[i].y = (p.y + p.wish.y.float() * way).max(0.0).min(HIGH);
  }
  g.ticks += 1;
  if g.ticks % 3 == 0 {
    let all = g.players.map(|p| {id: p.client.id(), x: p.x.round(), y: p.y.round()}).to_json();
    for p in g.players { p.client.send(all); }
  }
}

let mut game = Game { players: [], ticks: 0 };
serve("8080", ROUTES, &mut game);

test "a player walks and stops at the wall" {
  let mut g = Game { players: [], ticks: 0 };
  let ana = client();
  enter(&mut g, ana, req("GET /play", ""));
  steer(&mut g, ana, "{\"x\": 9, \"y\": 0}");
  tick(&mut g, 0.1);
  assert g.players[0].x == 420.0;
  for i in 0..100 { tick(&mut g, 0.1); }
  assert g.players[0].x == WIDE;
}
```

**A service** that also does something every minute. When the other server does not answer, `fetch` fails: one line goes to the output, the state stays, and it is tried again a minute later. `show` answers meanwhile.

```rust
needs listen("8080"), net("api.example.com"), write("rates.csv")

struct Rates { at: Int, usd: Float }
struct Answer { usd: Float }

const ROUTES = {
  "GET /rate": show,
  "EVERY 1 min": (fetch, store),
}

fn show(s: Rates, r: Req) -> Reply {
  if s.at == 0 { return reply(503, {error: "there is no rate yet"}); }
  reply(200, {at: date(s.at), usd: s.usd})
}

fn fetch(s: Rates, dt: Float) -> Float {
  get("https://api.example.com/rate").body.json::<Answer>().usd
}

fn store(s: &mut Rates, dt: Float, usd: Float) {
  s.at = now();
  s.usd = usd;
  append("rates.csv", f"{date(s.at)},{usd}\n");
}

let mut rates = Rates { at: 0, usd: 0.0 };
serve("8080", ROUTES, &mut rates);
```

### What lost

- **A loop of the program with one wait for any of many:** `loop { match web.next() { Event::Request(r) => r.answer(...), ... } }`. It needs nothing new in the checker or the machine, has the state in a plain variable, and looks like the loop of a window in 011. It lost because of what happens when the program says
  nothing: without a `try` around each arm, the first request with bad JSON ends the server for everybody, and no agent sees that when it tries its program. There is nothing in the language that could remind it. Such a loop also has one thread for everything, and 405, routes and pairs would be written again in each program.
- **Light tasks,** one for each connection, as in Go. The machine could do it, because calls of the program are frames in a list and not calls of Rust. But tasks that share a state need locks or channels, which a program can forget. What comes out depends on who was faster, so a test proves little. And 010 has ruled out `async`.
- **More threads for `par_map`.** A thread has 64 MB of reserved stack in `parallel.rs`, a silent client holds one, and nothing is shared.
- **New syntax,** `serve "8080" { GET "/tasks" => ... }`. It is short, and every agent would have to learn it. It touches the parser, both checkers, the editor and the site, and says no more than the table.
- **One function for everything that happens,** `fn handle(s: &mut State, e: Event)`. One name less in the table, and each program writes its own routes with `if`, forgets 405, and has one function that runs in turn for all.
- **`fn(State, Req) -> (State, Reply)`,** which would work without `own-types`. Whoever returns the state from before loses a change in silence.
- **`server.get("/tasks", f)`,** called once for each route. The checker cannot see the whole table, and a function value cannot have a `&mut` parameter (014).

## 2. The state

**One thread runs what changes the state.** So there is no race, no lock, nothing to forget, and the same events in the same order give the same state.

**A copy is what makes the rest parallel.** Values never change in another copy, and a copy of the whole state is one counter more. So a function with `s: State` sees one moment of it, as long as it runs, while others go on changing. Nothing has to be added to the values for it: it follows from rules that exist.

**What it costs:**

- **A change copies each large list that it touches,** once for each function that runs, because the old state is kept in case of an error. 014 measured it, on a busy machine: 85 to 312 microseconds for a list with 10,000 numbers, and 1.2 to 1.7 ms with 100,000. A server that changes such a list with
  each request is held to some hundreds of requests a second by that alone. Undoing by steps, which 014 describes, would end this, and no program would notice.
- **What calculates in turn holds up everybody.** A function that needs 20 ms allows 50 changes a second and makes every other change wait. The ways out, in this order: take `s: State` when nothing changes; make a pair, with the calculation in the first function; `par_map` inside of a function that runs in turn, which has its threads there.
- **At most 16 beside,** also on a computer with more processors, as for `par_map`. Slow requests to other servers take these places too.
- **Reading files** beside gives what was saved, never what another function is in the middle of changing.
- A program whose work is nearly all changes of one large state gets one processor. For that, today, Tanda is the wrong language.

Events of one connection are never at work at the same time: the next message of a client waits until the last one is done, so its messages stay in order.

## 3. An error, and one run of a function

| What happens in a function | The client | The program |
|---|---|---|
| It ends well | gets the answer, after the files are on the disk | state, files and messages count |
| `r.json()`, `r.int()` and the others do not fit | 400 and the reason | everything is taken back, no line |
| Any other error, `fail`, `requires`, `ensures`, a header with a line end | 500 and nothing else | everything is taken back, and a line: `R002 31:9 there is no item 7 in a list of 3 (PUT /tasks/7/done)` |
| It takes more than 30 s, calls too deep, makes a value that is too large | 500 | the same |
| `CLOSE` or `EVERY` fails | | the same. The next `EVERY` comes at its time |
| `MESSAGE` fails | its WebSocket closes with 1011 | the same, and then `CLOSE` runs |
| The whole run is over: Ctrl+C, its limit of time or of steps | section 5 | |

- **`try`** is what it is everywhere. It is for errors that the program wants to do something about.
- **Messages wait** until the function has ended well. So a chat never hears of something that did not happen. What an `exec`, a library or an HTTP request did stays done, as always.
- **Files.** The end of a function that changed files is a `save()`. The answer goes out after it: a 201 means that it is on the disk. When the `save()` fails, because another program changed the file, it is an error like the others. `save()` itself is R011 inside of a function of the table, as in `par_map`:
  what it saved would stay after an error. For `tanda undo` each of them counts as one run, and it keeps 20, so in a server it goes back only a short way.
- **The first error of a kind matters, and not the thousandth.** At most 10 lines a second go out, and then one with how many are missing. No line has a body or a header of the client in it.
- **`--steps N`** counts everything together, runs all functions in turn, and ends the server where it passes N.
- **`--seconds`** is for the whole run. A server needs `--seconds 0`, which only the user gives. Without it, it ends after 60 s with R009, and the message names the option.
- **Memory.** Each value has its limit, as today. There is no limit for the whole process, today or with this: a state that grows with every request is a mistake that nothing stops.

## 4. Permissions

Nothing becomes wider.

- `serve` needs `listen`, with the same places as `listen()`. `"8080"` is for this computer only. `"0.0.0.0:8080"` has to be written in the program, in `needs`, and allowed with `--allow-listen=0.0.0.0:8080`.
- The checker sees what every function of the table touches, as if the program called it. A folder in the table counts as `read` of that folder, so one outside of the project needs `needs read` and the option.
- A `Client` needs nothing: who has one was allowed to listen. It reaches nobody but who came.
- With `--plan` it is R011. So it is inside of `par_map`, and inside of another `serve`.
- **MCP:** only when the user started it with `--allow-listen`. The call goes on until its time is over or it is cancelled. `tanda-embed` asks its host, which has no servers unless it brings one.

## 5. The end

Ctrl+C, SIGTERM and a cancelled call all do this, for at most 5 seconds together:

1. No new connection and no new request.
2. Functions that run come to their end, and their answers go out.
3. Every WebSocket gets a close with 1001. `CLOSE` does not run: who would hear it is going too.
4. `serve` returns, and **the program goes on after it**, for what is left of the 5 seconds. There it can write its state: `serve("8080", ROUTES, &mut game); write("game.json", ...)`.

A program that comes to its end like this ended well: its files are written and the exit code is 0. When the 5 seconds are over it is stopped as today, with 130, and what was saved stays. A second Ctrl+C ends it at once, as today. Windows may give less time when its console is closed.

After a power cut there is what the functions wrote. A state that is only in memory is gone.

This needs a second kind of stop in `Job` (`crates/cli/src/run.rs`), where today one flag closes the door to the host at once.

## 6. What comes from outside

The limits of the protocol are those of `tanda-web`. The others are chosen and **not measured**. Programs cannot change them in the first steps.

| | Limit | Then |
|---|---|---|
| Line, headers | 8 KB, 32 KB and 100 | 414, 431 |
| Body, and one message | 1 MB | 413, or close with 1009 |
| All bodies and messages that wait, together | 64 MB | 503 |
| Until the headers are there | 10 s | closed |
| Until the body is there | 30 s | 408 |
| Nothing new on an open connection | 60 s | closed |
| Connections | 1000 | the one that is idle longest closes, else 503 |
| From one other address | 100 | 503 |
| A client that does not read its answer | 30 s | closed |
| What waits for one WebSocket | 1 MB | closed: it is too slow |
| Ping | every 30 s | closed after 60 s without a sign |

- **A slow client costs memory and never a thread.** The function runs when the request is whole, and is done before its answer goes out.
- **Pages of other sites.** A browser sends requests to `localhost` for any page that is open in it. So: with a place for this computer only, a `Host` that is not this computer is refused with 403. And `OPEN` and every method but GET, HEAD and OPTIONS is refused with 403 when the browser names another `Origin` than `Host`.
  Programs that are no browser name none, and are not touched.
- **Files of a folder:** never outside of it, also not through a link, a `\`, a drive, or a name that Windows treats in its own way. Nothing that begins with a dot. No list of a folder. `index.html` answers for the folder itself, also when the rest of the pattern is empty.
- **Never written:** the text of an error and its place, the path of a file, the version of Tanda. A CR, LF or NUL in a header is an error, which `tanda-web` checks. The program cannot write `Content-Length`, `Transfer-Encoding`, `Connection` and `Date`.
  Always written: `X-Content-Type-Options: nosniff`.

## 7. TLS

**`rustls`, in the host, with the certificate given by the user:** `--tls=cert.pem,key.pem`. The program does not know about it and never sees the key, so the same program runs on a desk and on a server.

- It is there already. `Cargo.lock` has `rustls` 0.23.49 because `ureq` brings it, with `aws-lc-rs` for the ciphers, and `rustls-pki-types` 1.16.0, which reads PEM. A server needs no new crate, only a line for `rustls` in `crates/host/Cargo.toml`. Its `ServerConnection` takes bytes and gives bytes, as `tanda-web` does, so it fits between socket and parser.
  How much larger `tanda` gets was not measured.
- **The system's own** lost: Windows has one, Linux has none that is always there, so it would be two ways with `unsafe` code, and one of them would need something installed.
- **A proxy in front** works from the first step on, and stays right where several programs share a computer. As the only way it would break "nothing to install". Behind one, `from` is the address of the proxy.
- **What is still missing then is the certificate itself.** Somebody has to get it and get a new one every few months, with a program such as `certbot`. The host reads the files again when they change. Getting one from here (ACME) would be a decision of its own.
- A place for others without `--tls` works, and the first line of the output says that everybody on the way can read it.

## 8. Tests

- **A function of the table is a function.** Most tests call it: `say(&mut c, ana, "hello")`. Time comes in as `dt`, and a `Client` comes from `client()`, which has nobody at the other end. `c.sent()` is the list of texts that it was sent. `client()` and `sent()` are R011 outside of a test.
- **`answer(ROUTES, req("PUT /tasks/7/done", body), &mut s)`** gives what a client would get, with everything that `serve` does between a request and an answer: the routes, 400, 404, 405, and 500 with its line. No thread, no socket, no clock. So it is the same on every computer.
- `serve` in a `test` is R011, and says to use `answer`. The files of a test are taken back, as always.
- **Ours,** in Rust: `tanda-web` has its tests of bytes. The part that waits is tested with real connections to port 0 of this computer, waiting for a state and never for a time. Two that must be there: 1000 silent clients while one more gets its answers, and an error in the middle of a function while others read the state.

## 9. How it is built

**In the host, `crates/host/src/serve.rs`, new:** one thread that has all connections. It asks the system once about all of them, as `pause` in `socket.rs` does for one, gives the bytes to `tanda-web`, and puts whole events into a queue. A small UDP socket to itself wakes it when there is something to send, because `WSAPoll` knows
nothing but sockets. No new crate: `mio` and `polling` are not in `Cargo.lock`.

Asking about all of them each time is the slow way, and enough for 1000. One look at N open connections of which one has something, from a small Python program that calls `poll` and `WSAPoll`, the lowest and highest of 5 rounds of 200, in microseconds of the clock. The Linux machine was very busy, so there the lowest counts:

| Connections | 10 | 100 | 1000 |
|---|---|---|---|
| Windows | 4 to 8 | 19 to 26 | 482 to 544 |
| Linux | 1 | 12 to 419 | 59 to 1105 |

A wait of 17 ms in the same function took 16.9 to 17.5 ms on that Windows, so 60 ticks a second need no special clock there. Other computers were not tried. Ticks have fixed times, and one that is late does not move the next. One that is due goes before everything that waits. When more than one is due, one runs, with a larger `dt`.

**In the machine, `crates/vm/src/serve.rs`, new,** beside `parallel.rs` and made like it: a loop on the thread of the program. It asks the host for the next event, calls the function, and tells the host how it ended. The threads for what runs beside have their own `Vm` with the same `Code`, as `Job::work` makes them.

| Place | What is needed |
|---|---|
| `Host` in `core/src/host.rs` | No new method: the machine uses `call` with names that are in no table, `serve.open`, `serve.next`, `serve.end` |
| `Vm::until` in `vm/src/exec.rs` | It exists. Each function gets its own time |
| R009 | `run` ends everything with it today. `serve` has to tell the time of one function from that of the run. In `recursive-types` a run in which something was cut short is over for good (`Cut` in `core/src/work.rs`): each function needs its own `Cut` |
| `savepoint` and `rollback` | They count the changes of all threads together. So a `try` beside would take back files of the function in turn. Those threads get a host whose `savepoint` and `rollback` do nothing, which is right because they change no files |
| `Tree` in `host/src/tree.rs` | Reading beside has to pass over pending changes. A mark for the thread, as `works_for` in `core/src/host.rs` is one |
| `&mut` in `own-types` | `Op::Take`, `Op::Give` with `keep`, and `RetGive` are what `serve` does for each function. It does not make function values of them, so 014 stays as it is |
| `check/src/calls.rs`, `consts.rs` | `serve` and `answer` are checked by a rule of their own, as `list.par_map` has one. A `const` can be a table of names of functions, and is good for nothing else |
| `core/src/open.rs` | One line for `Client` in `KINDS` |
| Native code | `serve` runs in the interpreter only, until somebody writes that loop for it |

### Steps

Each is a pull request that is useful by itself.

| | What the user has then | Files | Needs |
|---|---|---|---|
| **1** | `serve` without a state: pages, forms, files of a folder, APIs whose data are files. 1000 clients, errors are 500, all limits, `req` and `answer` | `host/src/serve.rs`, `vm/src/serve.rs`, `check/src/calls.rs`, `core` builtins and records, `cli/src/run.rs`, SPEC, GUIDE, site | `sockets` (PR 22), `save-and-stay` (PR 17), `tanda-web` (PR 20) |
| **2** | The state, copies of it, and an end that leaves time to write it: real APIs | `check`, `vm/src/serve.rs`, `cli/src/run.rs`, `host/src/lib.rs` | `own-types`; `recursive-types` for `Cut` |
| **3** | WebSocket: chats, and pages that change by themselves | `host/src/serve.rs`, `core/src/open.rs`, `check` | step 2 |
| **4** | `EVERY` and pairs: games, and services that do things by the clock | `vm/src/serve.rs`, `check` | step 2, and step 3 for a game |
| **5** | `--tls` | `host/src/serve.rs`, `cli/src/args.rs` | step 1 |
| **6** | UDP for games: `"PACKET 8081"` with the same `Client` | `host/src/serve.rs`, `check` | step 4, and an answer to the question below |

Step 1 runs functions that change files in turn and the others beside from the start, so nothing changes its meaning later. The last argument of `serve` and `answer` only gets added.

### What the review of the sockets asked for

| | |
|---|---|
| More than 16 connections | Step 1, for HTTP and WebSocket |
| A time for one read, write or accept | Here the host has it. With plain sockets, `x.wait(seconds)`, and the repair of `sockets` that is under way |
| An error ends only its own | Step 1 |
| Half close, and reading an exact number of bytes | Not here. For protocols of one's own over TCP, as small builtins of `Tcp` |
| The address of the other side | `r.from`. For `accept`, with the ones above |
| TLS | Step 5 |
| Shared state | Step 2 |
| Bodies as Bytes | Step 1 |
| UTF-8 cut between messages | A message is whole when it comes, and `tanda-web` has checked its text |
| UDP to everybody in a network | Not here |

## What it does not do

- Many connections with a protocol of one's own over TCP. That stays with `listen` and `par_map`, up to 16. When a real program needs it, `"LINE 7000"` in the table would fit.
- HTTP/2 and 3, compression, parts of files, uploads of more than 1 MB, `multipart/form-data`, answers in pieces, and pages of other sites that may use an API (CORS).
- Sessions and logins. They need random numbers that nobody can guess, and Tanda has no builtin for that, nor one for passwords.
- More than one process or computer with the same state.

## Open questions

- **UDP can be used against others.** Anybody can send a packet with the address of somebody else, and a game that answers with 60 packets a second then floods that one. Before step 6 it has to be clear that a client is where it says, by a number that it sends back, without a protocol that only we speak.
- **The names cost room.** The description of the MCP tool has less than 2,900 characters, and a test guards that. About 15 names come. Perhaps it names only `serve`, and `tanda guide` has the rest.
- **Names that programs have already,** such as a struct `Client` or a function `page`. From reading `check/src/lib.rs` and `calls.rs`, those of the program win over the builtin ones. It was not tried, and has to be a test of step 1.
- **Behind a proxy** all clients have its address, so the limit for one address must not hold for this computer, and `from` says little.

## What would change this

A program of a real user that spends its time waiting for its turn; a measurement in which the copies of the state cost more than the work; or more than 1000 clients at once, which would need `epoll` and its relative on Windows in the place of `poll`.
