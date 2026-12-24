# 016: Serving many clients

Status: the form is accepted, and was changed after seven programs were written against it and after an attack by clients on paper. Nothing of it is built.

**Question.** Web pages, APIs, services and online games have many clients at once. A server written with `listen` and `par_map` has room for 16, one silent client holds a thread, one error ends all of them, and they cannot share anything. How does a
program in Tanda serve many, with nothing to install, on Windows and Linux?

**Answer.** One builtin, `serve(place, ROUTES, &mut state)`. The host does all the waiting. The program is a table of its own functions, and one of them runs for each whole request, message or tick. The functions that change the state run one after
the other. The others get a copy of it and run at the same time. **Each run of a function is all or nothing:** its change of the state, its files, its messages and its answer happen together, or none of them does.

```rust
needs listen("8080")

const ROUTES = { "GET /hello/{name}": hello }

fn hello(name: Str) -> Reply { reply(200, f"hello {name}") }

serve("8080", ROUTES);
```

This is what section 4 of [010](010-libraries-and-the-system.md) asks for: a function of the program for each request, and a server that goes on after an error.

## 1. The form

Who writes programs needs this section and the programs in it. The rest is what the host does by itself, and why.

### The table

The table is a `const`, or is written in the call. It is a map with texts as keys, and its values are names of functions of the program. So the checker knows all of it before anything runs.

| Key | Runs | The function, after the state |
|---|---|---|
| `"GET /tasks/{id}"`, also `POST PUT PATCH DELETE OPTIONS HEAD` | for a whole request | `fn(id: Int, r: Req) -> Reply` |
| `"GET /static/{path...}"` with a text as its value | never: the host gives the files of this folder | |
| `"OPEN /rooms/{room}"` | when a WebSocket wants to open | `fn(who: Client, room: Str, r: Req)` |
| `"MESSAGE /rooms/{room}"` | for a whole message | `fn(who: Client, room: Str, text: Str)`, or `data: Bytes` |
| `"CLOSE /rooms/{room}"` | once, when one that had opened is gone | `fn(who: Client, room: Str)` |
| `"EVERY 1 min"`, `"EVERY 1/60 s"`, `"EVERY 6 h"` | at the start, and then again and again | `fn(dt: Float)`, the seconds since it last began, 0.0 at first |
| `"AT"` with `"https://app.example.com"` as its value | never: this is a name of this server. More of them stand in the same text, with spaces. It is needed behind a proxy, and for every name when the place is for others | |
| `"FROM https://other.example"` with `"GET POST"` as its value | never: pages of this other site may send these, without cookies. `"FROM *": "GET"` is for data that everybody may read | |

**The names in a path are parameters,** with the same name and in the same order, as Int or Str. What is no Int is a 400. None can be left out, so a name that is written wrong is an error of the checker, and a test can call the function with its values. `r: Req` and `dt: Float` can be left out when they are not used.

The patterns are those of `tanda-web`: a word wins over `{id}`, and `{id}` over `{path...}`, whatever the order is. 404, 405 with `Allow`, and HEAD come by themselves.

### In turn, or beside

| The function | What it gets | When it runs |
|---|---|---|
| begins with `s: &mut State`, or changes files | the state, to change it | **in turn**: one at a time, in the order in which things came, and by turns between addresses |
| begins with `s: State` | a copy, with nothing in it that could still be taken back (section 4) | **beside** the others, up to 16 at once |
| has no state | | beside the others |

**What runs in turn may not wait for anybody.** `get`, `post`, `request`, `connect`, plain sockets, `exec`, `wait`, a library and `password_hash` are an error of the checker there, because everybody would wait too. The review asked for a warning. It is an error (decided) because the checker has no warnings, because a pair is always there instead, and because then
every function in turn can be taken back without a rest, which section 4 needs.

**A pair** `(work, store)` is that way out: slow work whose result changes the state. `work` always runs beside, also with `exec` or a library, and changes no files. Its result is the last argument of `store`, which runs in turn: `"POST /login": (check, enter)`, `"EVERY 1 min": (fetch, store)`. When `work` fails or refuses, `store` does not run.
Between the two the state may have changed, so `store` looks again at what matters.
**When the last parameter of `store` is a `Result<T, Str>`, `store` always runs,** also after an error of `work` or the end of its time. Only a `refuse` still ends both. This is for counting tries, and for a list on which one bad entry must not hold up the others.

**The `work` of a request may ask, and never pay.** Two buyers can both be at work when one thing is left, and a client whose connection breaks sends its request again. So what changes something somewhere else is an order in the state, and an `EVERY` carries it out: section 3 has the program. The checker does not say this for `post`, because many servers are asked with POST too, and it would be wrong often.

**Files with a name from outside.** `read(f"notes/{name}.json")` could read everything in the project. So in a function of the table, and in what it calls, a path has to stand in the program as a literal, or lie in a place of `needs`: `read("notes")`, or `write("notes")`, which covers reading there. This holds inside of the project too. Without any such `needs` it is an error of the checker,
and with one the host looks at each path.

**Libraries** often want the same thread each time, and one call after the other. All functions that call a library run on one more thread, one after the other, and hold up only each other. A library that was opened before `serve`, on the thread of the program, and insists on that thread does not work inside of `serve`.

### The other names

| | |
|---|---|
| `Req` | A record: `method path params query headers body from`. `body` is Bytes. Names of headers are in small letters. `from` is the address of the other side, without its port |
| `r.json::<T>()` | The body as T |
| `r.fields::<T>()` | The same for a form: for POST, PUT and PATCH the body, and for the others the query. T is a struct of Str, Int, Float, Bool, lists of these, and Options. An empty text is None for an Option |
| `r.cookie("sid")` | `Option<Str>` |
| `reply(200, x)` | A `Reply`. A Str is plain text, Bytes are bytes, everything else that fits in JSON is JSON. `page(200, html)` is HTML. `.with("Location", "/")` gives it one more header, and does that for a `req` too |
| `refuse(401, x)` | Ends the function here, takes everything back, and answers this. The number is from 400 to 599, and that of `reply` from 200 to 599 |
| `text.escape_html()` | For everything from outside that goes into a page |
| `Client` | A thing that stays open (010, section 3): `send(x)`, with any x as in `reply`, `send_latest(x)`, `close()`, `is_open()`, and `id()`, an Int that begins at 1. Sending to one that is gone does nothing: a program cannot know that moment. It is no JSON, so what is saved is a struct without it |
| `random_bytes` `password_hash` `password_fits` `hmac` `hmac_fits` | Section 9 |
| `req("POST /tasks", body)` `answer(ROUTES, r, &mut s)` `client()` `c.sent()` | For tests, section 10 |

**When `json` or `fields` do not fit,** the client gets a 400 with all fields that are wrong, and not only the first: `{"error": "page: not a whole number", "fields": {"page": "not a whole number", "text": "is missing"}}`. A name in the path that does not fit gives the same.

**`refuse` or `reply(400, ..)`?** `refuse` takes back what the function changed, and any function can call it, so a helper `me(db, r)` can answer 401 for all that need a login. Its type is `!`, as that of `fail`, but no line goes to the output, and a `try` does not catch it. **A Reply that is returned is an answer like every other, whatever its number is: the changes stay.**
That is needed too: a 401 that counts how often somebody has tried, as in the sixth program.

### The checker

**An error about the table always has the right key or signature in it,** with the names and the types of this program, so that it can be copied:

| Written | The message |
|---|---|
| `"GTE /tasks": list` | `GTE is no word for a key: "GET /tasks"?` With nothing near it, all the words are listed |
| `"EVERY 5": tick` | `"EVERY 5" has no unit: "EVERY 5 s", "EVERY 5 min" or "EVERY 5 h"` |
| `"GET /a/{x}"` beside `"GET /a/{y}"` | `"GET /a/{x}" and "GET /a/{y}" are the same: take one of them away` |
| `fn finish(r: Req) -> Str` | `"PUT /tasks/{id}/done" needs fn finish(s: &mut Tasks, id: Int, r: Req) -> Reply` |
| `mut s: Tasks` | `this changes only a copy: s: &mut Tasks changes the state` |
| `r.headers.get("x")?` in a function of the table | C023: `there is nothing to return here: match r.headers.get("x") { Some(x) => x, None => refuse(400, "..") }`. In a helper that gives an Option, `?` stays right |
| `OPEN` that takes `&mut Chat`, and no `CLOSE` | `who is added in join is never taken away: "CLOSE /chat" needs fn leave(s: &mut Chat, who: Client)` |
| `get(..)` in a function in turn | `everybody waits for this: make a pair, "POST /order": (ask, order), and call get in fn ask(s: Shop, r: Req)` |
| `read(f"notes/{name}.json")` | `name can lead anywhere in the project: needs read("notes")` |
| `"AT": "app.example.com"` | `"AT" needs the whole beginning of the address: "https://app.example.com"` |
| `"FROM null"` | `every page can call itself null, so it cannot be let in` |
| `"GET /{path...}": "."` | `this would give everybody main.tanda and db.json: put the files for the browser into a folder of their own` |
| `reply(200, x.to_json())` | `this would be text: reply(200, x)` |

### Six programs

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

fn list(s: Tasks) -> Reply { reply(200, s.all) }

fn add(s: &mut Tasks, r: Req) -> Reply {
  let task = Task { id: s.next, text: r.json::<New>().text, done: false };
  s.next += 1;
  s.all.push(task);
  write("tasks.json", s.to_json());
  reply(201, task)
}

fn finish(s: &mut Tasks, id: Int) -> Reply {
  match s.all.position(|t| t.id == id) {
    Some(i) => {
      s.all[i].done = true;
      write("tasks.json", s.to_json());
      reply(200, s.all[i])
    }
    None => refuse(404, {error: f"there is no task {id}"}),
  }
}

let mut tasks = Tasks { next: 1, all: [] };
if exists("tasks.json") { tasks = read("tasks.json").json::<Tasks>(); }
serve("8080", ROUTES, &mut tasks);

test "a task is added and finished" {
  let mut s = Tasks { next: 1, all: [] };
  assert answer(ROUTES, req("POST /tasks", "{\"text\": \"milk\"}"), &mut s).status == 201;
  assert finish(&mut s, 1).status == 200;
  assert s.all[0].done;
  assert answer(ROUTES, req("PUT /tasks/x/done", ""), &mut s).status == 400;
  assert answer(ROUTES, req("DELETE /tasks", ""), &mut s).status == 405;
}
```

**A page with files.** It has no state: the notes are files.

```rust
needs listen("8080"), write("notes")

struct Note { text: Str }

const ROUTES = {
  "GET /": home,
  "POST /notes": add,
  "GET /static/{path...}": "public",
}

fn home() -> Reply {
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
  let text = r.fields::<Note>().text.trim();
  if text.is_empty() || text.len() > 500 { refuse(400, "a note has 1 to 500 characters"); }
  write(f"notes/{now()}-{random_bytes(8).hex()}.txt", text);
  reply(303, "").with("Location", "/")
}

serve("8080", ROUTES);
```

**A chat with rooms:**

```rust
needs listen("8080")

struct Person { client: Client, name: Str }
struct Room { people: [Person], last: [Str] }
struct Chat { rooms: {Str: Room} }
struct Hello { name: Str }

const ROUTES = {
  "GET /{path...}": "chat",
  "OPEN /rooms/{room}": join,
  "MESSAGE /rooms/{room}": say,
  "CLOSE /rooms/{room}": leave,
}

fn tell(here: Room, line: Str) {
  for p in here.people { p.client.send(line); }
}

fn join(c: &mut Chat, who: Client, room: Str, r: Req) {
  let name = r.fields::<Hello>().name.trim();
  if name.is_empty() || name.len() > 20 { refuse(400, "a name has 1 to 20 characters"); }
  let mut here = c.rooms.get(room).or(Room { people: [], last: [] });
  if here.people.any(|p| p.name == name) { refuse(409, "this name is taken"); }
  for line in here.last { who.send(line); }
  here.people.push(Person { client: who, name: name });
  tell(here, f"* {name} is here");
  c.rooms[room] = here;
}

fn say(c: &mut Chat, who: Client, room: Str, text: Str) {
  if text.is_empty() || text.len() > 500 { refuse(400, "1 to 500 characters"); }
  let person = c.rooms[room].people.find(|p| p.client == who).expect("who speaks has joined");
  let line = f"{person.name}: {text}";
  c.rooms[room].last.push(line);
  if c.rooms[room].last.len() > 50 { c.rooms[room].last.remove(0); }
  tell(c.rooms[room], line);
}

fn leave(c: &mut Chat, who: Client, room: Str) {
  if let Some(i) = c.rooms[room].people.position(|p| p.client == who) {
    let person = c.rooms[room].people.remove(i);
    tell(c.rooms[room], f"* {person.name} is gone");
  }
  if c.rooms[room].people.is_empty() { c.rooms.remove(room); }
}

let mut chat = Chat { rooms: {:} };
serve("8080", ROUTES, &mut chat);

test "what one says all in the room hear" {
  let mut c = Chat { rooms: {:} };
  let ana = client();
  let bo = client();
  join(&mut c, ana, "tea", req("GET /rooms/tea?name=Ana", ""));
  join(&mut c, bo, "tea", req("GET /rooms/tea?name=Bo", ""));
  say(&mut c, ana, "tea", "hello");
  leave(&mut c, ana, "tea");
  assert bo.sent() == ["* Bo is here", "Ana: hello", "* Ana is gone"];
}
```

**A game server** that decides everything itself, 60 times a second. Its rooms have 20 players. All 200 in one list would be some 290 Mbit/s: 200 clients, 20 times a second, 200 players of 45 bytes. Clients send only which way they want to go, and get what the server says 20 times a second. **There is one `try` for each room:** without it, a mistake in one room takes back the tick of all of them, 60 times a second. A `try` that fails puts the room back, and also drops the messages that were sent in it.

```rust
needs listen("8080")

const WIDE = 800.0;
const SPEED = 200.0;

struct Wish { x: Int }
struct Player { client: Client, x: Float, wish: Int }
struct Game { rooms: {Str: [Player]}, ticks: Int }

const ROUTES = {
  "GET /{path...}": "game",
  "OPEN /play/{room}": enter,
  "MESSAGE /play/{room}": steer,
  "CLOSE /play/{room}": leave,
  "EVERY 1/60 s": tick,
}

fn enter(g: &mut Game, who: Client, room: Str) {
  let mut here = g.rooms.get(room).or([]);
  if here.len() >= 20 { refuse(503, "this room is full"); }
  here.push(Player { client: who, x: WIDE / 2.0, wish: 0 });
  g.rooms[room] = here;
  who.send({you: who.id()});
}

// What is no Wish is an error, and closes the connection.
fn steer(g: &mut Game, who: Client, room: Str, text: Str) {
  let wish = text.json::<Wish>().x.max(-1).min(1);
  if let Some(i) = g.rooms[room].position(|p| p.client == who) { g.rooms[room][i].wish = wish; }
}

fn leave(g: &mut Game, who: Client, room: Str) {
  g.rooms[room] = g.rooms[room].filter(|p| p.client != who);
  if g.rooms[room].is_empty() { g.rooms.remove(room); }
}

fn tick(g: &mut Game, dt: Float) {
  g.ticks += 1;
  let show = g.ticks % 3 == 0;
  for room in g.rooms.keys() {
    match try { step(&mut g.rooms[room], dt, show) } {
      Ok(_) => {}
      Err(e) => print(f"room {room}: {e}"),
    }
  }
}

fn step(all: &mut [Player], dt: Float, show: Bool) {
  // After a pause of the computer nobody jumps across the field.
  let way = SPEED * dt.min(0.1);
  for i in 0..all.len() {
    all[i].x = (all[i].x + all[i].wish.float() * way).max(0.0).min(WIDE);
  }
  if show {
    let now = all.map(|p| {id: p.client.id(), x: p.x.round()});
    for p in all { p.client.send_latest(now); }
  }
}

let mut game = Game { rooms: {:}, ticks: 0 };
serve("8080", ROUTES, &mut game);

test "a player walks and stops at the wall" {
  let mut g = Game { rooms: {:}, ticks: 0 };
  let ana = client();
  enter(&mut g, ana, "a");
  steer(&mut g, ana, "a", "{\"x\": 9}");
  tick(&mut g, 0.1);
  assert g.rooms["a"][0].x == 420.0;
  for i in 0..100 { tick(&mut g, 0.1); }
  assert g.rooms["a"][0].x == WIDE;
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

fn show(s: Rates) -> Reply {
  if s.at == 0 { refuse(503, {error: "there is no rate yet"}); }
  reply(200, {at: date(s.at), usd: s.usd})
}

fn fetch() -> Float { get("https://api.example.com/rate").body.json::<Answer>().usd }

fn store(s: &mut Rates, usd: Float) {
  s.at = now();
  s.usd = usd;
  append("rates.csv", f"{date(s.at)},{usd}\n");
}

let mut rates = Rates { at: 0, usd: 0.0 };
serve("8080", ROUTES, &mut rates);
```

**An API with accounts.** The slow hash of a password is in the first function of a pair, so nobody waits for it:

```rust
needs listen("8080"), write("db.json")

struct Account { id: Int, mail: Str, hash: Str }
struct Token { account: Int, until: Int }
struct Item { id: Int, owner: Int, text: Str }
struct Db { next: Int, accounts: [Account], tokens: {Str: Token}, tries: {Str: Int}, items: [Item] }
struct Login { mail: Str, password: Str }
struct New { text: Str }
struct Page { page: Option<Int>, text: Option<Str> }

const ROUTES = {
  "AT": "https://app.example.com",
  "POST /accounts": (hashed, register),
  "POST /login": (check, enter),
  "GET /items": list,
  "POST /items": add,
  "DELETE /items/{id}": drop_item,
  "EVERY 10 min": sweep,
}

fn keep(db: Db) { write("db.json", db.to_json()); }

fn me(db: Db, r: Req) -> Int {
  let token = r.headers.get("authorization").or("").replace("Bearer ", "");
  match db.tokens.get(token.sha256()) {
    Some(t) => if t.until > now() { t.account } else { refuse(401, {error: "log in again"}) },
    None => refuse(401, {error: "log in first"}),
  }
}

fn hashed(r: Req) -> Str {
  let l = r.json::<Login>();
  if !l.mail.matches(r"^\S+@\S+$") { refuse(400, {error: "this is no address"}); }
  if l.password.len() < 10 { refuse(400, {error: "a password has at least 10 characters"}); }
  password_hash(l.password)
}

fn register(db: &mut Db, r: Req, hash: Str) -> Reply {
  let mail = r.json::<Login>().mail;
  if db.accounts.any(|a| a.mail == mail) { refuse(409, {error: "this address has an account"}); }
  let a = Account { id: db.next, mail: mail, hash: hash };
  db.next += 1;
  db.accounts.push(a);
  keep(db);
  reply(201, {id: a.id, mail: a.mail})
}

fn who(r: Req) -> Str { f"{r.from} {r.json::<Login>().mail}" }

fn check(db: Db, r: Req) -> Option<Int> {
  if db.tries.get(who(r)).or(0) >= 10 { refuse(429, {error: "too many tries: wait 10 minutes"}); }
  let l = r.json::<Login>();
  let a = db.accounts.find(|a| a.mail == l.mail);
  // Without an account it takes as long, so the time does not tell who has one.
  if password_fits(l.password, a.map(|a| a.hash).or("")) { a.map(|a| a.id) } else { None }
}

fn enter(db: &mut Db, r: Req, account: Option<Int>) -> Reply {
  match account {
    Some(id) => {
      let token = random_bytes(32).hex();
      db.tokens[token.sha256()] = Token { account: id, until: now() + 86400 };
      db.tries.remove(who(r));
      keep(db);
      reply(200, {token: token})
    }
    None => {
      // reply and not refuse: the count has to stay
      db.tries[who(r)] = db.tries.get(who(r)).or(0) + 1;
      reply(401, {error: "wrong address or password"})
    }
  }
}

fn list(db: Db, r: Req) -> Reply {
  let id = me(db, r);
  let p = r.fields::<Page>();
  let all = db.items.filter(|i| i.owner == id && i.text.contains(p.text.or("")));
  reply(200, {total: all.len(), items: all.skip((p.page.or(1).max(1) - 1) * 50).take(50)})
}

fn add(db: &mut Db, r: Req) -> Reply {
  let item = Item { id: db.next, owner: me(db, r), text: r.json::<New>().text.trim() };
  if item.text.is_empty() { refuse(400, {error: "the text is empty"}); }
  db.next += 1;
  db.items.push(item);
  keep(db);
  reply(201, item)
}

fn drop_item(db: &mut Db, id: Int, r: Req) -> Reply {
  let owner = me(db, r);
  match db.items.position(|i| i.id == id && i.owner == owner) {
    Some(i) => { db.items.remove(i); keep(db); reply(204, "") }
    None => refuse(404, {error: f"there is no item {id}"}),
  }
}

fn sweep(db: &mut Db) {
  db.tokens = db.tokens.pairs().filter(|p| p.1.until > now()).to_map();
  db.tries = {:};
}

let mut db = Db { next: 1, accounts: [], tokens: {:}, tries: {:}, items: [] };
if exists("db.json") { db = read("db.json").json::<Db>(); }
serve("8080", ROUTES, &mut db);

test "only who is logged in sees items" {
  let mut db = Db { next: 1, accounts: [], tokens: {:}, tries: {:}, items: [] };
  let ana = {mail: "ana@example.com", password: "a long password"}.to_json();
  assert answer(ROUTES, req("GET /items", ""), &mut db).status == 401;
  assert answer(ROUTES, req("POST /accounts", ana), &mut db).status == 201;
  let token = answer(ROUTES, req("POST /login", ana), &mut db).body.text().json::<{token: Str}>().token;
  assert answer(ROUTES, req("GET /items?page=x", "").with("authorization", f"Bearer {token}"), &mut db).status == 400;
  assert answer(ROUTES, req("GET /items", "").with("authorization", f"Bearer {token}"), &mut db).status == 200;
}
```

### What lost

- **A loop of the program with one wait for any of many:** `loop { match web.next() { Event::Request(r) => r.answer(...), ... } }`. It needs nothing new in the checker or the machine. It lost because of what happens when the program says nothing: without a `try` around each arm, the first request with bad JSON ends the server for everybody, and nothing in the language
  could remind an agent of it. Such a loop also has one thread for everything, and 405, routes and pairs would be written again in each program.
- **Light tasks,** one for each connection, as in Go. Tasks that share a state need locks or channels, which a program can forget. What comes out depends on who was faster, so a test proves little. And 010 has ruled out `async`.
- **More threads for `par_map`.** A thread has 64 MB of reserved stack in `parallel.rs`, a silent client holds one, and nothing is shared.
- **New syntax,** `serve "8080" { GET "/tasks" => ... }`. Every agent would have to learn it, and it says no more than the table.
- **One function for everything that happens,** `fn handle(s: &mut State, e: Event)`. Each program writes its own routes, forgets 405, and has one function that runs in turn for all.
- **`fn(State, Req) -> (State, Reply)`,** which would work without `own-types`. Whoever returns the state from before loses a change in silence.
- **A reply of 400 or more takes everything back by itself.** Then a wrong password could not be counted, and one number would change what a program does.

## 2. The state

**One thread runs what changes the state.** So there is no race, no lock, nothing to forget, and the same events in the same order give the same state.

**A copy is what makes the rest parallel.** Values never change in another copy, and a copy of the whole state is one counter more. So a function with `s: State` sees one moment of it, as long as it runs, while others go on changing. It follows from rules that exist.

**What it costs:**

- **A change copies each large list that it touches,** once for each function that runs, because the old state is kept until the files are on the disk. 014 measured it, on a busy machine: 85 to 312 microseconds for a list with 10,000 numbers, and 1.2 to 1.7 ms with 100,000. A server that changes such a list with
  each request is held to some hundreds of requests a second by that alone. Undoing by steps, which 014 describes, would end this, and no program would notice.
- **What calculates in turn holds up everybody.** A function that needs 20 ms allows 50 changes a second. The ways out, in this order: take `s: State` when nothing changes; make a pair; `par_map` inside of a function that runs in turn.
- **At most 16 run beside,** also on a computer with more processors, as for `par_map`. Those that reach out (HTTP, `connect`, `exec`, `wait`) take at most 12 of these places, so slow other servers never hold up the rest. The 17th waits in the queue. What has waited 10 s there, or for its turn, is answered with 503 and does not run. `password_hash` and `password_fits` have places of their own: section 9.
- **Reading files** beside gives what was saved, never what another function is in the middle of changing. A read waits for a save that is running. Between two reads of one function there can be a save, so what belongs together goes into one file, or into the state.
- **Writing the whole state as JSON with each change** will be the first limit of most programs that keep it in a file, and not the disk: perhaps some tens of changes a second with 100,000 records. That is a guess, and is going to be measured. Step 8 is about it.
- A program whose work is nearly all changes of one large state gets one processor. For that, today, Tanda is the wrong language.

Events of one connection are never at work at the same time, so its messages stay in order.

**`EVERY`:** the same key never overlaps itself, also as a pair: its next turn begins only when `store` is done. Turns that were missed do not come later. One runs, as soon as it can, with a larger `dt`. A tick that is due goes before everything that waits. **A tick that is always late does not stop the others:** what waited when it began runs before the next one, for as long as the time of one tick at most.

## 3. An error, and one run of a function

| What happens in a function | The client | The program |
|---|---|---|
| It ends well | gets the answer, after the files are on the disk | state, files and messages count |
| `refuse(409, x)` | gets it | everything is taken back, no line |
| `json`, `fields` or a name in the path do not fit | 400 and all wrong fields | the same, and the 400s are counted, see below |
| Any other error, `fail`, `requires`, `ensures`, a header with a line end | 500 and nothing else | everything is taken back, and a line: `R002 31:9 there is no item 7 in a list of 3 (PUT /tasks/{id}/done)` |
| It takes more than 30 s, calls too deep, makes a value that is too large | 500 | the same |
| The whole run is over: Ctrl+C, its limit of time or of steps | section 6 | |

And without a request:

| | `refuse(409, x)` | An error |
|---|---|---|
| `OPEN` | The browser cannot read the answer to a WebSocket that is refused. So the host accepts it, sends x, and closes with 4409, which is 4000 and the number | closed with 1011 |
| `MESSAGE` | x is sent, and the connection stays | closed with 1011, and then `CLOSE` runs |
| `CLOSE`, `EVERY` | an error of the checker | a line, and the next `EVERY` comes at its time |

**After an `OPEN` that was refused or failed, `CLOSE` does not run,** because nobody has come. What it sent before does not arrive either: it was taken back like the rest. So the client gets x and nothing else. After an `OPEN` that ended well there is exactly one `CLOSE`, also when it called `who.close()`. When that `CLOSE` fails, who has gone stays in the state. An `EVERY` that sweeps finds them with `is_open()`: `here.people.filter(|p| p.client.is_open())`.

- **`try`** is for errors that the program wants to do something about. It takes back files and drops messages that were sent inside of it.
- **Messages and printed lines wait** until the function has ended well. What an `exec`, a library or an HTTP request did stays done, as always.
- **Files.** A 201 means that it is on the disk. Several functions share one save, which section 4 describes, and what comes out is as if each had its own. `save()` itself is R011 inside of a function of the table: what it saved would stay after an error.
- **400s are counted for each key,** and told at the first one and then once a minute at most: `POST /hook: 12 answers with 400 in the last minute, the last one: cents is missing`. A struct that is wrong for a webhook would otherwise lose payments without a word. There is never a value of the client in it.
- **Errors:** a line has the key of the table and never the path of the client. At most 10 lines a second go out, and then one with how many are missing.
- **Time.** A function has 30 s. The `work` of an `EVERY` pair has none but that of the run, because no client waits for it. After 10 minutes there is a line that says that it is still at work. `get`, `post`, `request` and `connect` have 10 s inside of `serve`, and not the 30 s of today, so that a `try` with something else to do instead is reached. `request` takes a shorter time as its last argument: `request("GET", url, "", {:}, 3.0)`.
- **`--steps N`** counts everything together, runs all functions in turn, gives each its own save, and ends the server where it passes N.
- **`--seconds`** is for the whole run. A server needs `--seconds 0`, which only the user gives. Without it, it ends after 60 s with R009, and the message names the option.
- **Memory.** Each value has its limit, as today. There is no limit for the whole process, today or with this: a state that grows with every request is a mistake that nothing stops.

### Work that takes longer, and work after a change

Both are a list in the state and an `EVERY` pair, and there is no other form for them.

- **A payment or a mail after an order.** The function in turn saves the order, and the pair pays for one after the other. The id comes from the client, who makes it once and sends it again when it had no answer, so a request that is repeated gives the same order. It also goes to the other server, which then knows a payment that is tried again:

```rust
struct New { id: Str, item: Int }
struct Order { id: Str, item: Int, state: Str, tries: Int }

const ROUTES = { "POST /orders": order, "EVERY 1 s": (pay, paid) }

fn order(s: &mut Shop, r: Req) -> Reply {
  let new = r.json::<New>();
  if let Some(o) = s.orders.find(|o| o.id == new.id) { return reply(200, o); }
  if s.left.get(new.item).or(0) == 0 { refuse(409, {error: "it is sold out"}); }
  s.left[new.item] -= 1;
  let o = Order { id: new.id, item: new.item, state: "new", tries: 0 };
  s.orders.push(o);
  keep(s);
  reply(202, o)
}

fn pay(s: Shop) -> Option<Str> {
  let o = s.orders.find(|o| o.state == "new")?;
  post("https://pay.example.com/charges", {order: o.id, item: o.item}.to_json(), {"idempotency-key": o.id});
  Some(o.id)
}

fn paid(s: &mut Shop, done: Result<Option<Str>, Str>) {
  let i = match done {
    Ok(id) => s.orders.position(|o| Some(o.id) == id),
    Err(_) => s.orders.position(|o| o.state == "new"),
  };
  if let Some(i) = i {
    let mut o = s.orders.remove(i);
    o.tries += 1;
    o.state = if done.is_ok() { "paid" } else if o.tries == 5 { "failed" } else { "new" };
    s.orders.push(o);   // at the end, so that one bad order does not hold up the others
    keep(s);
  }
}
```

  A pair the other way round, `(store, after)`, would be shorter, and lost: a crash between the two loses the payment, and nobody knows.
- **Ten minutes of work with progress:** the job is in the state, and `"EVERY 1 s": (slice, store)` does one piece of it and stores how far it is. `GET /jobs/{id}` shows that. After a new start it goes on where it was. One long `exec` can be the `work`, without progress. It begins again after a stop.

## 4. Saving together

One `save()` waits for the disk several times. On a Windows computer 200 of them took 18.3 s, about 90 ms each, nearly all of it waiting. With one for each function, an API that writes would do about 11 requests a second.

**So functions share a save. The rule: what comes out is what one save for each function would have given,** the answers, the files and the state. Only the time differs, and how far one `tanda undo` goes.

**No function in turn runs while a save is running.** Whoever comes during a save waits in the queue. When it ends, all that wait run one after the other, and share the next one. Nobody waits longer than if they went on beside the save: what a function makes on top of a state that is not on the disk could not go out before that save has ended either.
So nothing ever runs on top of something that is being written. Inside of one group functions do run on top of each other, and that is what the marks below are for. The price: a tick of a game stands still while another function saves, 90 ms on that computer. A game that saves does it rarely.

### The order of events

The thread of the program has a **group**: the functions that ended and wait for their save. For each it keeps the event, the state before it (a copy, one counter), a **mark** (`savepoint()` before it), and what it wants to send: answer, messages, closes, lines. The **settled state** is the one that functions beside get a copy of.

1. Take the next event, note state and mark, and run the function.
2. After an error or `refuse`: state and files back to its mark. Its answer waits like the others, because the error may come from what a function before it did. One more case goes back to its mark: the function touched a path that an earlier one of the group took away, moved or made from another file. It runs again as the first of the next group, because one save cannot
   always do both.
3. Has nobody in the group changed a file? Then the state is settled now, everything goes out, and the group is empty: chats and games without files never wait here. Otherwise it goes on with step 1 as long as an event waits. **Nobody waits for more to come.** The group is closed when no event waits, when it has 64 functions, 50 ms
   after its first change of a file, or when the old files that it replaces measure 32 MB.
4. **Save.** One `save` for all, on this thread: the lock of the project, a look whether the files are still as the program knows them, backups, journal, new files in their places, wait until the disk has them, journal closed. A file that ten functions changed is written once, with its last contents.
5. The last state becomes the settled one.
6. The answers, messages and lines of all go out, in the order in which the functions ran. The group is empty.

5 comes before 6, so a client that has its answer sees its own change with the next request. A connection gives its next event only when its last one is through step 6.

The numbers in step 3 are chosen and not measured. 64 functions for each save of 90 ms would be some 700 a second. That is arithmetic for functions that change one file and take no time, and not a promise. One client that waits for each answer before it asks again still gets about 11 a second there: its own save is what it waits for.

### When the shared save fails

After an error in step 4 all files are as before, and nothing has gone out. What happens depends on whose fault it is.

**A path is the reason.** Another program changed a file (R010), or one cannot be written. Let *J* be the first function of the group that touched this path, also as the source of a copy or a move.

1. Files and state go back to the mark of *J*. *J* and all after it lose what they made and wanted to send.
2. Those before *J* did not touch the path and did not see what *J* made. They are saved now, and steps 5 and 6 come for them. If this fails for another path, the same begins again with an earlier *J*.
3. **Another program changed the file:** *J* gets a 500 and its line, `R010 tasks.json was changed by another program (PUT /tasks/7/done)`, and does not run again. It would write over the change of the other one without a word, and that is what R010 is there to prevent. With a save of its own it would have got the same.
   Only what the program knew about the paths that *J* touched is forgotten, so the next function that changes them begins with what is there now.
   **Any other reason:** *J* runs again, alone, and its own save decides. So it never gets a 500 for what a later function did to the same path.
4. **Those after *J* ran on top of a state that is gone. They run again,** in the same order, from the state without *J*, as a new group. A tick gets the same `dt`, and `store` the same result of its `work`. Nobody saw their first run: nothing of it was sent, printed or written, and functions in turn can do no more than that (section 1). One that has an R010 of its own finds it now.

Each round gives at least one function its answer, so it ends.

**No path is the reason:** the disk is full, the journal cannot be written, or another run holds the lock of the project for 30 s. Trying them one by one would only take longer. The state goes back to the settled one, every function that changed files gets a 500, and there is one line. The others run again.

So the state in memory never has something in it that the disk refused, and no client was ever told of it. All this is rare: a file that is read only, or that was changed by hand since the last save, is noticed when the function writes it (`Tree::old`), and then only that function has an error, in step 2.

### Kill, power cut, undo, stop

- **Killed before the end of step 4:** no answer of this group went out, and every file is whole, as after a `save()` that was cut. But some files may be new and others old, and now they can be those of several functions. A server is started again by a script, and nobody is there who types `tanda undo`. So one thing is added (decided): **before a program
  with `serve` begins, a group of the same program that was cut is taken back,** with a line that says so. This happens before its first statement, because it reads its state there. The same program is the same file, or the same text when it has no file. A group of another program that is still there is not touched, and there is the note of today.
  **In two cases the server does not begin,** because its state could come from half a group: somebody has changed one of the files since, or the program of the group is not there any more, because it was renamed or moved by an update. The message has the reason, the files, and what to do:
  `R010 tasks.json was changed after this server was killed in the middle of writing it. Its old contents are in .tanda/undo/<run>. Make the file right, move that folder out of .tanda/undo, and keep it until you are sure`. In the other case it begins with `server.tanda, which is not there any more, was killed in the middle of writing tasks.json`.
  So a server that begins after a kill has all functions of a group in its files, or none, or what a person has decided.
- **Killed after step 4 and before step 6:** the changes are on the disk, and the clients do not know it. That is so with one save for each too, and in every server.
- **`tanda undo`** takes back a whole group, and not one function out of it: it goes in larger steps, and with the 20 that are kept also further. What it goes back to was on the disk once, with all its answers sent, and it refuses files that somebody changed since, as today. What a program did that `exec` started beside is not in it.
- **Stop:** no new event, the group is saved, its answers go out, and then `serve` returns. When the 5 seconds end before that, the changes of the group are taken back, and nobody had an answer.

### Many files, and long files

**Many files in a group** are waited for one after the other. A small Python program wrote new files of 2,000 bytes and waited for the disk, on one Windows computer, the lowest and highest of 5 rounds, in ms:

| Files | 1 | 10 | 50 |
|---|---|---|---|
| one after the other | 5 to 8 | 66 to 88 | 336 to 403 |
| with 8 threads | 6 | 12 to 15 | 51 to 87 |

So `Run::settle`, and the waiting for the backups in `try_apply`, should use 8 threads. This is good for every `save()`. It was not measured on Linux or in Tanda.

**`append` writes the whole file again.** Today `rewrite` in `host/src/lib.rs` reads the file, puts the new text behind it in memory, and the save writes a new file with all of it. So one line for a log of 50 MB costs reading and writing 50 MB, and the file cannot grow over the limit for one file. In a group it is once for all, and still too much. It needs a repair of its own,
for every program: only the new bytes are written, the journal keeps the length from before, and taking back cuts the file there. The hard part is that a crash can then leave half a line, which today cannot happen, and that the comparison by contents has to know the hash without reading everything. Until then: one file for each day.

### What it needs from `save-and-stay`

Read on that branch as it is today (`crates/host/src`):

| There | Used as it is, or what is missing |
|---|---|
| `Tree::savepoint`, `rollback` | As they are. A mark is a savepoint. A failed `write_all` leaves the pending changes in `history` |
| `Tree::save` | **Second way out.** Today, when another program changed something, `maybe_drop` drops everything since the last save. A group needs the pending changes to stay, and the answer *which paths*. `write_all` stays the common part, and `save_group(marks)` beside `save` gives done, the number of *J*, or nobody |
| `failure()`, `changed()` in `store.rs` | They make a text of path and reason. The path has to come along, also from `plan`, `know_contents` and `unchanged` |
| `Event::Set(path, old)` | Finds *J*: the first event for this path, for one above or below it, or for a node that has it as its source; and the mark just before it |
| `changed_by_others` | As it is. It tells the two kinds of reason apart |
| `Run::apply`, `revert`, the journal | As they are. One journal for each group |
| `Run::settle` | **It drops its errors** (`let _ = disk::settle`), because a started program may have taken the file away. An answer promises more: an error for a file that is still there has to fail the save, before `floor` moves, so that `rollback` can still take it back. This would be right for `save()` too |
| `Lock::take` | As it is, with an end after 30 s through `going` |
| `look_at_cut`, `undo` | The journal needs a field that says that it is of a group, and of which program. `look_at_cut` makes a normal run of one that was cut when all old contents are there. For a group it has to remember that it was cut, so that the next start finds it |
| `LocalHost::change()` | `save` holds it to the end, so a read beside waits. The thread with the connections never asks the tree: it reads the files of a folder from the disk, and may give one that a failed save takes back a moment later |

It is tested with `trouble::step` and `trouble::point`, which can fail or end the process at every step of a save: at each of them, for groups of three functions with one file, with three files and with a stranger who changes the second, the answers that went out are compared with the files after a new start.

### What lost here

- **A thread of its own that saves while functions go on.** It needs two layers of pending changes in `Tree`, an error takes back functions that ran on a state that never was, and their answers would have to wait anyway.
- **A 500 for all in the group.** One file that somebody edits by hand would give errors to clients who have nothing to do with it.
- **Running *J* again after R010.** It hides a change that was lost.
- **Answers before the disk has it,** as an option. Then a 201 means nothing.
- **Waiting some ms for more functions.** It makes a single client slower, and with many of them the queue fills during the save by itself.

## 5. Permissions

Nothing becomes wider.

- `serve` needs `listen`, with the same places as `listen()`. `"8080"` is for this computer only. `"0.0.0.0:8080"` has to be written in the program, in `needs`, and allowed with `--allow-listen=0.0.0.0:8080`.
- The checker sees what every function of the table touches, as if the program called it. A folder in the table counts as `read` of that folder, so one outside of the project needs `needs read` and the option.
- A `Client` needs nothing: who has one was allowed to listen. It reaches nobody but who came.
- With `--plan` it is R011. So it is inside of `par_map`, and inside of another `serve`.
- **MCP:** only when the user started it with `--allow-listen`. The call goes on until its time is over or it is cancelled. `tanda-embed` asks its host, which has no servers unless it brings one.

## 6. The end

Ctrl+C, SIGTERM and a cancelled call all do this, for at most 5 seconds together:

1. No new connection and no new request.
2. Functions that run come to their end, for 3 s at most, and their answers go out. 2 of the 5 seconds are kept for step 4. The `work` of an `EVERY` pair is not waited for.
3. Every WebSocket gets a close with 1001. `CLOSE` does not run: who would hear it is going too.
4. `serve` returns, and **the program goes on after it**, for what is left, and at least 2 s. There it can write its state, without the `Client`s in it: `serve("8080", ROUTES, &mut game); write("best.json", game.best.to_json());`.

A program that comes to its end like this ended well, and **the exit code is 0** (decided). When the 5 seconds are over it is stopped as today, with 130, and what was saved stays. A second Ctrl+C ends it at once, as today. Windows may give less time when its console is closed. After a power cut there is what the functions wrote. A state that is only in memory is gone.

This needs a second kind of stop in `Job` (`crates/cli/src/run.rs`), where today one flag closes the door to the host at once.

## 7. What comes from outside

The limits of the protocol are those of `tanda-web`. The other numbers are chosen and **not measured**. Programs cannot change them in the first steps. **All of this the host does by itself:**

| | Limit | Then |
|---|---|---|
| Line, headers | 8 KB, 32 KB and 100 | 414, 431 |
| Body, and one message | 1 MB | 413, or close with 1009 |
| Bodies and messages that wait | 8 MB for one address, 64 MB together | 503 |
| Answers and messages that go out | 64 MB together. A text that goes to many counts once | the connection with the most that waits closes |
| Until the headers are there, the body | 10 s, 30 s | closed, 408 |
| A client that reads its answer | something within 30 s, and 10 KB a second over the whole answer after that | closed |
| What waits for one WebSocket | 1 MB | closed: it is too slow |
| Nothing new on an open connection | 60 s | closed |
| Ping | every 30 s | closed after 60 s without a pong or a message. An empty fragment is no sign of life |
| Connections | 1000 | first closes one that never completed a request, then an idle one of the address with the most, and never an open WebSocket. Else 503 |
| From one other address | none up to 500 connections in all, and from there on 100 | 503 |
| Unfinished handshakes of TLS (step 5) | 100, and 10 s for each | closed |
| Wrong fields in one 400 | 20 | the others are not named |

| | What the host does |
|---|---|
| An address | One of IPv4, or the /64 of IPv6. A school or a proxy is one address, so its limit is there only when places become few |
| The queue | One event of each address after the other |
| After a 413 | It ends its own side and reads on, 1 MB or 2 s at most, so that the client gets the answer |
| A refused `OPEN` | It has 5 s for its close |
| `fields` with another kind of body | 415. It never reads the query because the client says so |
| A name twice, for a field that is no list | 400 |
| An Int in a path | `7`, `-7` and `0`. `07` and `+7` are a 400, so one thing has one address |
| Files of a folder | They go out in pieces, and never one outside of it. The name is judged after opening, by what the system says that it has opened: so a link, a `\`, a drive or `:`, a device such as `NUL`, `ENV~1`, and a dot or space at the end lead nowhere. Nothing that begins with a dot, and no list of a folder. `index.html` answers for the folder itself |
| A folder in the table | Refused when the source of the program, `.tanda`, or a file or folder that the program writes lies in it. A folder that is itself written, or lies in a written one, is right, for pictures that were sent in. Its files get `Content-Security-Policy: sandbox`, so that a page among them can do nothing in the name of this server |
| Always written | `X-Content-Type-Options: nosniff`, and `Vary: Origin` where the answer depends on it |
| Never written | The text of an error and its place, the path of a file, the version of Tanda. A CR, LF or NUL in a header is an error. The program cannot write `Content-Length`, `Transfer-Encoding`, `Connection` and `Date` |

- **A slow client costs memory and never a thread.** The function runs when the request is whole, and is done before its answer goes out.
- **`send_latest(x)`** is for the state of a game: of these at most one waits for each client, and a new one takes its place. `send(x)` is for what nobody may miss.

### Names, and pages of other sites

A browser sends requests to `localhost`, or to a computer in the same network, for any page that is open in it. And a page can point its own name at 192.168.1.5, and is then no other site for the browser. So the host looks at two headers before the program sees anything:

| | Right is |
|---|---|
| `Host`, always | `localhost` and the addresses of this computer; with a place for others every IP address; the names in `AT`. `*` never |
| `Origin`, for `OPEN` and every method but GET, HEAD and OPTIONS | the same as `Host`; the names in `AT`; those of a `FROM`, for the methods in its value, of which `OPEN` is one. `null` never. A program that is no browser sends none, and that is right |

For a `FROM` the host writes the CORS headers, also for GET, answers the OPTIONS that a browser sends before, and **takes the cookies out of `r`**, for `OPEN` too: another site shows who it is with a token in a header.

**The refusal says why,** as the text of the 403 and as a line in the output, because a browser hides the text from the page that asked. Only for a page on this computer it has the line to write, because somebody would copy it for a stranger too:

- `403 a page of http://localhost:3000 may not send POST to localhost:8080. To allow it: "FROM http://localhost:3000": "POST"`
- `403 a page of https://other.example was refused. That is right unless it is yours`
- `403 a request for the name other.example was refused. That is right unless it is a name of this server: then it belongs into "AT"`

What the client sent is shown only with the characters that an address can have, and at most 200 of them.

## 8. TLS

**`rustls`, in the host, with the certificate given by the user:** `--tls=cert.pem,key.pem`. The program does not know about it and never sees the key, so the same program runs on a desk and on a server.

- It is there already. `Cargo.lock` has `rustls` 0.23.49 because `ureq` brings it, with `aws-lc-rs` for the ciphers, and `rustls-pki-types` 1.16.0, which reads PEM. A server needs only a line for `rustls` in `crates/host/Cargo.toml`. Its `ServerConnection` takes bytes and gives bytes, as `tanda-web` does.
  How much larger `tanda` gets was not measured.
- **The system's own** lost: Windows has one, Linux has none that is always there.
- **A proxy in front** works from the first step on, with an `AT`, and stays right where several programs share a computer. As the only way it would break "nothing to install". Behind one, `from` is the address of the proxy.
- **The certificate** comes from a program outside in the first version, such as `certbot`, and the host reads the files again when they change. Getting one from here (ACME) is a decision of its own, later (decided).
- A place for others without `--tls` works, and the first line of the output says that everybody on the way can read it.

## 9. Secrets

| | |
|---|---|
| `random_bytes(n)` | 1 to 1024 Bytes from the system, which nobody can guess. `random_bytes(32).hex()` is a token |
| `password_hash(text) -> Str` | Slow on purpose, with a salt and its own numbers in the text |
| `password_fits(text, hash) -> Bool` | With a text that is no hash it takes as long, and is false |
| `data.hmac(key) -> Str`, `data.hmac_fits(key, given) -> Bool` | HMAC with SHA-256, in hex, for a Str or Bytes. The second is for a signature that came from outside: it takes the same time wherever the first difference is |

- **All of them are part of step 1.** Without them a program makes its tokens from `clock()`, and its passwords with one `sha256`. They work in every program, need no `needs`, and cannot stand in a contract.
- **Nothing is written by us.** Random bytes: `getrandom` 0.4.4, which asks the kernel on Linux and `ProcessPrng` on Windows. Password: PBKDF2 with HMAC-SHA-256 from `aws-lc-rs` 1.20.0, which `rustls` brings. Both are in `Cargo.lock`, and each is one line in `crates/host/Cargo.toml`. `argon2`, which uses memory too and is harder to attack, is not there. The text begins with
  the name and the number of rounds, so a better one can come later and old ones still fit. HMAC: from `aws-lc-rs` too. `tanda-embed` asks its host for all of them.
- **PBKDF2 for now** (decided). Kind and rounds are read from the stored text, never assumed.
- **600,000 rounds,** which OWASP recommends for this kind. With Python this took 385 to 599 ms on one busy Windows computer. This is why `password_hash` and `password_fits` are an error in turn, and **have places of their own:** a quarter of the processors, at least 1, and one address after the other. So somebody who sends many wrong passwords holds up other logins, and nothing else. The program counts tries, as the sixth one does.
- **Tests stay the same:** in a `test`, `random_bytes` gives a fixed row that begins again with each test, the SHA-256 of 0, 1, 2 and so on. So two tokens of a test differ, and are the same on every computer. A password has 1 round there. Inside of `par_map` in a test it is R011, because the order is not fixed. When the system gives nothing, it is R010 and never a weaker number.
- It is not for dice in a game: those want a row that can be repeated, from a number that the program chooses.

## 10. Tests

- **A function of the table is a function.** Most tests call it: `finish(&mut s, 7)`, `say(&mut c, ana, "tea", "hello")`. Time comes in as `dt`, and a `Client` comes from `client()`, which has nobody at the other end. `c.sent()` is the list of what it was sent, as texts. `client()` and `sent()` are R011 outside of a test. A `refuse` that nobody answers is an error of the test, with its number and text.
- **`answer(ROUTES, req("PUT /tasks/7/done", body), &mut s)`** gives what a client would get, with everything that `serve` does between a request and an answer: the routes, pairs, 400, 404, 405, and 500 with its line. No thread, no socket, no clock. So it is the same on every computer.
- `serve` in a `test` is R011, and says to use `answer`. The files of a test are taken back, as always.
- **Ours,** in Rust: `tanda-web` has its tests of bytes. The part that waits is tested with real connections to port 0 of this computer, waiting for a state and never for a time. Two that must be there: 1000 silent clients while one more gets its answers, and an error in the middle of a function while others read the state.

## 11. How it is built

**In the host, `crates/host/src/serve.rs`, new:** one thread that has all connections. It asks the system once about all of them, as `pause` in `socket.rs` does for one, gives the bytes to `tanda-web`, and puts whole events into a queue. A small UDP socket to itself wakes it when there is something to send, because `WSAPoll` knows
nothing but sockets. No new crate: `mio` and `polling` are not in `Cargo.lock`.

Asking about all of them each time is the slow way, and enough for 1000. One look at N open connections of which one has something, from a small Python program that calls `poll` and `WSAPoll`, the lowest and highest of 5 rounds of 200, in microseconds of the clock. The Linux machine was very busy, so there the lowest counts:

| Connections | 10 | 100 | 1000 |
|---|---|---|---|
| Windows | 4 to 8 | 19 to 26 | 482 to 544 |
| Linux | 1 | 12 to 419 | 59 to 1105 |

A wait of 17 ms in the same function took 16.9 to 17.5 ms on that Windows, so 60 ticks a second need no special clock there. Other computers were not tried. Ticks have fixed times, and one that is late does not move the next.

**In the machine, `crates/vm/src/serve.rs`, new,** beside `parallel.rs` and made like it: a loop on the thread of the program. It asks the host for the next event, calls the function, and tells the host how it ended. The threads for what runs beside have their own `Vm` with the same `Code`, as `Job::work` makes them.

| Place | What is needed |
|---|---|
| `Host` in `core/src/host.rs` | No new method: the machine uses `call` with names that are in no table, `serve.open`, `serve.next`, `serve.end` |
| `savepoint` and `rollback` | They count the changes of all threads together. So a `try` beside would take back files of the function in turn. Those threads get a host whose `savepoint` and `rollback` do nothing, which is right because they change no files. In turn, a savepoint also notes how many messages wait |
| `Tree` in `host/src/tree.rs` | Reading beside has to pass over pending changes. A mark for the thread, as `works_for` in `core/src/host.rs` is one. `exec` and libraries beside have nothing of their own to `flush`: they wait for a save that is running, and begin |
| `&mut` in `own-types` | `Op::Take`, `Op::Give` with `keep`, and `RetGive` are what `serve` does for each function. It does not make function values of them, so 014 stays as it is |
| `vm/src/exec.rs` | `refuse` ends `run` as R009 does, past every `try`, with a code of its own. A misfit of `json` and `fields` has another one, and `try` catches it |
| `check/src/calls.rs`, `consts.rs` | `serve` and `answer` are checked by a rule of their own, as `list.par_map` has one. A `const` can be a table of names of functions, and is good for nothing else |
| What waits, in turn | `Code::parallel` says whether a function has both a `try` and writes, and whether it reaches the host at all. It does not know `get`, `exec` or `wait` one by one. So the error of section 1 needs an analysis of its own in the checker, over all that a function calls. A function value can hide one: for that there is R011 while it runs, from the host, which knows that this thread is in turn |
| Paths | The checker hands over the literals of the program, and the host lets through a path of a function of the table when it is one of them or lies in `needs` |
| `serve.open` | **The only place that can refuse** `--plan`, a `test`, a `par_map` and a missing permission: for each of them there is a test, `serve_in_a_plan`, `serve_in_a_test`, `serve_in_par_map`, `serve_without_needs` and `serve_without_the_option`, and each also looks that no port is open |
| `core/src/open.rs` | One line for `Client` in `KINDS` |
| Native code | `serve` runs in the interpreter only, until somebody writes that loop for it |

### The time of one function

Today R009 ends the whole run. In `recursive-types` also `==`, JSON and text stop in the middle when the time is over, with a result that means nothing, and the `Cut` of the run (`core/src/work.rs`) then says for good that nothing of this run may go out. For a server that would mean: one slow request, and it is over. **So each
function is a run of its own for the machine,** with its own `Cut`, its own `Vm` and its own `Watch`. All parts exist. In `vm/src/serve.rs`, for each function:

```rust
let own = work::Cut::default();
let end = earlier(self.until, Instant::now() + LONGEST);        // 30 s
let mut vm = Vm::new(self.code, self.outside, &limits, Some(end), &own);
let watch = vm.watch();                                         // this thread now counts for `own`
let result = vm.run(&mut stack, func, 0);
let cut = vm.cut_short();                                       // asked before the watch goes
drop(watch);                                                    // this thread counts for the run again
```

1. **`limits`** has `seconds` 30, so that the message is right, and as `steps` what the run has left. Afterwards `serve` pays `vm.used()` in its own `Vm`.
2. **`Watch` puts back** what the thread had before, and tells only `own`. The test `the_time_is_seen_after_so_many_values` in `work.rs` shows this for two `Cut`s inside of each other. So the `Cut` of the run stays clean.
3. **`par_map` inside of the function** makes its threads with `vm.worker()`, which passes on `cut` and `until` of this `Vm`: they are those of the function without a change.
4. **When `cut` is true, or `result` is an error,** nothing of it is used: not the value, not the registers (the stack is cleared, as `Machine::enter` does), and not the state, of which the one from before was kept. A `try` in the function does not catch it, because `run` returns at R009, and this is how it should be.
5. **Then `serve` asks whether the run itself is over:** `host.going()`, `self.look()` for its time and its own `Cut`, and whether the steps are used up. If so, that ends `serve`. If not, it was only this function. It does not guess from the code R009, which too many calls inside of each other have too.
6. **Beside** each thread does the same for each function, with a `Cut` of its own, and `vm.alone(..)`, so that 16 functions do not start 16 threads each.

**One thing is missing: the host has only the time of the run.** `LocalHost::left()` looks at `end`, which is set once. A function that waits for `get` or `exec` would wait past its 30 s. The end has to be known for each thread, as `works_for` is: `serve` sets it before a function, `par_map` hands it to its threads, and `left()` takes the
earlier one, with a message that names the 30 s. A function of a library cannot be stopped, as today.

It is tested without a clock: `work::rehearse` ends every watch after so many values. With it, a function with a long `==` gets its 500, the state is the old one, and the next function gets its answer. Waiting in the queue and the save of section 4 do not count among the 30 s.

### Steps

Each is a pull request that is useful by itself.

| | What the user has then | Files | Needs |
|---|---|---|---|
| **1** | `serve` without a state: pages, forms, files of a folder, APIs whose data are files. 1000 clients, `refuse`, `fields`, names of the path, `AT` and `FROM`, all limits, `req` and `answer`, and section 9. Each function that changes files has its own save | `host/src/serve.rs`, `vm/src/serve.rs`, `check/src/calls.rs`, `core` builtins and records, `cli/src/run.rs`, SPEC, GUIDE, site | `sockets` (PR 22), `save-and-stay` (PR 17), `tanda-web` (PR 20) |
| **1b** | Saving together: the same results, faster. It changes no program, so it can be measured against step 1 | `host/src/tree.rs`, `store.rs`, `vm/src/serve.rs` | step 1 |
| **2** | The state, copies of it, pairs, the thread for libraries, and an end that leaves time: APIs with accounts | `check`, `vm/src/serve.rs`, `cli/src/run.rs`, `host/src/lib.rs` | `own-types`; `recursive-types` for `Cut` |
| **3** | WebSocket: chats, and pages that change by themselves | `host/src/serve.rs`, `core/src/open.rs`, `check` | step 2 |
| **4** | `EVERY` and `send_latest`: games, jobs, mails | `vm/src/serve.rs`, `check` | step 2, and step 3 for a game |
| **5** | `--tls` | `host/src/serve.rs`, `cli/src/args.rs` | step 1 |
| **6** | Large files. A size in the key, `"PUT /files/{name} 2 GB"`, puts the body into a temporary file, and the function gets `file: Upload` with `path` and `size` where `r` would be. `rename` keeps it, else it goes. Files of a folder with ranges, and a file as the body of a reply | `host/src/serve.rs`, `check` | step 1 |
| **7** | UDP for games: `"PACKET 8081"` with the same `Client`. Until then no UDP inside of `serve` | `host/src/serve.rs`, `check` | step 4, and an answer to the question below |
| **8** | **A state that is saved by its changes** and not whole. It has to keep three things: after a kill each change is there whole or not at all; `tanda undo` goes back as with every file; and a person can read the file and change it by hand. A decision of its own, after the measurement | `host/src/store.rs`, `core` | step 2, and `append` |

`append` that writes only what is new is a pull request beside these.

Step 1 runs functions that change files in turn and the others beside from the start, and holds their answers back until their end, so nothing changes its meaning later. Its functions have 30 s too: when `recursive-types` is there before it, it gives each its `Cut`, and otherwise only its `until`, and step 2 adds the rest.

### What the review of the sockets asked for

| | |
|---|---|
| More than 16 connections | Step 1 for HTTP, step 3 for WebSocket |
| A time for one read, write or accept | Here the host has it. With plain sockets, `x.wait(seconds)`, and the repair of `sockets` that is under way |
| An error ends only its own | Step 1 |
| Half close, and reading an exact number of bytes | Not here. For protocols of one's own over TCP, as small builtins of `Tcp` |
| The address of the other side | `r.from`. For `accept`, with the ones above |
| TLS | Step 5 |
| Shared state | Step 2 |
| Bodies as Bytes | Step 1 |
| UTF-8 cut between messages | A message is whole when it comes, and `tanda-web` has checked its text |
| UDP to everybody in a network | Not here |

**The description of the MCP tool** names only `serve` (decided). It has less than 2,900 characters, and a test guards that. The other names are in `tanda guide`.

## What it does not do

- Many connections with a protocol of one's own over TCP. That stays with `listen` and `par_map`, up to 16. When a real program needs it, `"LINE 7000"` in the table would fit.
- HTTP/2 and 3, compression, `multipart/form-data`, answers in pieces. A page sends a file with `fetch` and the file as the body.
- `exec` on a file that the same function has just written. It is a job: section 3.
- More than one process or computer with the same state.

## Open questions

- **UDP can be used against others.** Anybody can send a packet with the address of somebody else, and a game that answers with 60 packets a second then floods that one. Before step 7 it has to be clear that a client is where it says, by a number that it sends back, without a protocol that only we speak.
- **Names that programs have already,** such as a struct `Client` or a function `page`. From reading `check/src/lib.rs` and `calls.rs`, those of the program win over the builtin ones. It was not tried, and has to be a test of step 1.
- **Behind a proxy all clients are one address.** Then the limits and turns by address say nothing. The proxy knows better, in a header that everybody can write too, so it can be believed only from a proxy that the program names. Not decided.
- **A GET that changes the state** can be sent by a page of another site, because a browser names no `Origin` for it. The checker could ask for POST. But then a page could not count its visitors. Not decided.

## What would change this

A program of a real user that spends its time waiting for its turn; a measurement in which the copies of the state cost more than the work; one in which a server calculates while the disk is idle, which would be the reason for a thread that saves; or more than 1000 clients at once, which would need `epoll` and its relative on Windows in the place of `poll`.
