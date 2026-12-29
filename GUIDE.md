# tanda for agents

A small typed language close to Rust, for programs that you write, run once and throw away. One program does what would take many tool calls. It is checked before
it runs, and the files it changes are written all together when it ends well. After any error, no file has changed.

`tanda FILE`, `tanda -e 'CODE'`, `tanda -` (stdin). `tanda plan FILE` shows the diffs and writes nothing, `tanda check` only checks, `tanda test` runs the tests (of a file or folder), `tanda undo` takes
back the last run that wrote files, `tanda builtins WORD` finds functions (`tanda builtins regex`). `tanda build FILE -o app` makes one file that
runs without `tanda`, with what the `--allow` options say.

## A program

```tanda
needs write("reports")

struct Row { name: Str, size: Int, owner: Option<Str> }

fn big(rows: [Row], min: Int) -> [Row] {
  rows.filter(|r| r.size >= min).sort_by(|r| -r.size)
}

let rows = read("sizes.csv").csv::<Row>();
write("reports/big.json", big(rows, 1000).to_json());
big(rows, 1000)
```

- Declarations (`needs const struct enum fn extern test`) in any order, then statements. The last expression without `;` is the result. No `main`.
- `fn f(a: Str, n: Int = 2)`: the last parameters may have a constant as their value. Arguments have no names.
- `fn largest<T: Ordered>(xs: [T]) -> Option<T>`, `struct Page<T> { items: [T] }`, `enum`: the types are found at the call, or written: `load::<Row>(s)`. Bounds: `Ordered` (`<`, sort), `Number`, `Key` (of a map), `Data` (JSON),
  `Row` (CSV). Every `T` can be compared with `==` and shown.
- `struct Mem: Store { rows: [Str], fn get(self, i: Int) -> Str { self.rows[i] } fn add(mut self, s: Str) { self.rows.push(s); } }`. `interface Store { fn get(self, i: Int) -> Str; }` is a bound and a type. No classes.
- `use "lib/a.tanda";` brings the `fn struct enum const extern` of another file of the project. The path begins at the file that has the `use`. Such a file has declarations only.
- `needs` says what a program touches: `write("folder or file")`, `exec("git")`, `net("api.github.com")`, `env("HOME")`, `lib("user32")`. Without arguments it covers everything the user allows.
  Reading inside the project needs nothing. When it is missing, the error shows the line to add.
- Paths are relative to the project and use `/`.
- `tanda FILE -- a b` gives the program arguments: `args()` is `["a", "b"]`. `stdin()` is the text that was piped in.

## Files

```tanda
needs write("src")

for f in files("src/**/*.rs") {
  if read(f.path).contains("old_name") {
    edit_all(f.path, "old_name", "new_name");
  }
}
edit("src/a.rs", "const MAX: u32 = 5;", "const MAX: u32 = 9;");
write("src/c.rs", """
  pub fn three() -> u32 {
      3
  }
  """);
search("src/**", r"fn \w+")
```

- `edit(path, old, new)`: `old` has to be there exactly once, line ends do not matter. When it is not, the error shows the most similar lines or where it repeats.
- `search(glob, regex)` gives `[Hit]` with `path line text`; `files(glob)` gives `[File]` with `path name ext size modified dir`. Both skip what git ignores.
- `append`, `remove`, `remove_all`, `rename`, `copy`, `patch(diff)`, `exists`, `stat`, `read_bytes`, `write_bytes`. The program sees its own changes at once.
- `"""` text is raw: no escapes, and the indentation of the closing `"""` is taken off. For text that comes from a file, `edit` with parts of `read(path)` avoids copying it.

## Data

```tanda
struct Server { host: Str, port: Int, tags: Option<[Str]> }

// Typed: every field has to be there unless it is an Option. The error says where: [3].port: expected Int, found "80x"
let servers = read("servers.json").json::<[Server]>();
// Without a type it is Json, which is read field by field and then taken out
let conf = read("config.json").json();
let port = conf.server.port.int();
let name = conf.get("name").map(|n| n.str()).or("none");
let hosts = conf["hosts"].list().map(|h| h.str());
// An object with any names is a map: for (k, v) works on maps, not on Json
for (key, value) in conf.server.to::<{Str: Int}>() { print(f"{key}={value}"); }
let used = servers.map(|s| (s.host, s.port)).to_map();
print(f"{name} {port} {hosts.len()}");
used
```

`json`, `yaml`, `toml` read a value, `jsonl` and `csv` a list. `to_json()`, `to_json_pretty()`, `to_yaml()`, `rows.csv()` write. To change Json, `let mut` it and assign:

```tanda
needs write("config.json")

let mut conf = read("config.json").json();
conf.server.port = 9000;
conf.set("debug", true);
write("config.json", conf.to_json_pretty() + "\n");
```

Databases take SQL, with `@name` for what is given. The rows are structs, tuples or single values. `postgres(url)` is the same with `needs net("host")`, and has `db.call("procedure", {arg: 1})`. `tanda db` runs migrations:

```tanda
struct User { id: Int, name: Str }

let db = sqlite(":memory:");          // or "shop.db", with needs write("shop.db")
db.run("create table users (id integer primary key, name text)");
db.run("insert into users (name) values (@name)", [{name: "Ana"}, {name: "Beto"}]);
let users = db.query::<User>("select id, name from users where id > @id", {id: 0});
db.transaction(|tx| tx.run("delete from users where id = @id", {id: users[0].id}));
db.update("users", {id: 2, name: "Bea"}, "id");   // db.insert(table, value) too
```

## What may be missing, and errors

There is no null. What may be missing is an `Option`: `.or(x)`, `.expect("message")`, `match`, `if let Some(x) = e { }`. What can go wrong needs nothing: a builtin that fails ends the
program with its message and place, and no file changes. Use `try { }` only to go on; it gives `Result<T, Str>`, and takes back what the block changed.

```tanda
fn port(path: Str) -> Int {
  match try { read(path).json().server.port.int() } {
    Ok(p) => p,
    Err(e) => { print(f"{path}: {e}"); 80 }
  }
}

let total = ["config.json", "none.json"].map(|p| port(p)).sum();
if total < 0 { fail("this cannot be"); }
match [3, 1, 2].find(|n| n > 2) {
  Some(n) => f"found {n}, total {total}",
  None => "nothing",
}
```

## Programs and the network

```tanda
needs exec("git", "cargo"), net("api.github.com")

let changed = exec("git", ["diff", "--name-only"]).out.lines();
let test = try_exec("cargo", ["test", "-q"]);
if test.code != 0 {
  fail(test.out.lines().filter(|l| l.contains("FAILED")).join("\n"));
}
let repo = get("https://api.github.com/repos/rust-lang/rust").body.json();
f"{changed.len()} files, {repo.stargazers_count.int()} stars"
```

No shell: the arguments are a list. `exec` fails when the exit code is not 0, `try_exec` gives it in `code`. Both have `out` and `err`. Changes made before are on disk when the program starts, and are
taken back if yours fails later; what the started program did is not. The user has to allow programs, hosts and variables (`--allow-exec=git`).

Functions of system libraries, with `--allow-lib`: `needs lib("user32")` and `extern "user32" { fn GetSystemMetrics(index: i32) -> i32; }`. Types: `i8`-`i64 u8`-`u64 f32 f64 bool ptr cstr wstr`, `in bytes`, and
`out bytes` for a `let mut` buffer. A result `cstr` or `wstr` is an Option. On Linux the name is that of the file, `"libm.so.6"`. A wrong declaration crashes the program.

## Loops, maps, enums, tests

```tanda
enum Shape { Circle(Float), Box(Float, Float) }

fn area(s: Shape) -> Float
  ensures result >= 0.0
{
  match s { Shape::Circle(r) => 3.14 * r * r, Shape::Box(a, b) => a * b }
}

test "areas" { assert area(Shape::Box(2.0, 3.0)) == 6.0 }

let mut count: {Str: Int} = {:};
for w in "a b a".words() {
  count[w] = count.get(w).or(0) + 1;
}
for (word, n) in count { print(f"{word:<5}{n:>3}"); }
let longest = count.keys().fold("", |best, w| if w.len() > best.len() { w } else { best });
let r = {name: longest, area: area(Shape::Circle(1.5))};
{name: "x", ..r}
```

- Lists `[1, 2]`, maps `{"a": 1}` and `{:}`, records `{a: 1}` or `Row { a: 1 }`, tuples `(1, "x")`, ranges `0..10`. `xs[-1]` is the last, `s[0..5]` a part.
- A lambda takes copies of outside variables and cannot change them: use `for` or `fold`.
- `if`, `match` and blocks have a value; `match` covers every case. `par_map` runs several at once, for `get` and `exec`.
- f-strings: `{x:.2}`, `{n:>8}`, `{n:05}`. In a regex use raw text: `r"(\w+)@"`.

## Not as in Rust

Values are copied when needed, so there is no `&`, `clone()`, `iter()`, `collect()` or lifetime (they are accepted and do nothing). There are no traits, `impl`, macros
or modules. Nothing is converted silently: `str(n)`, `s.int()`, `n.float()`. `1 == "1"` is an error. Types are `Int Float Str Bool Bytes Json`.

## What comes back

Text as it is; a list of records as a table with tabs; a list of simple values one per line; other values as compact JSON; `ok` when there is nothing to show. Then the changed files:
`~ src/a.rs +3 -1`, `+ new.txt +10`, `- old.txt -4`. More than 200 lines or 16 KB is cut: ask for less with `filter`, `take` or `skip`. An error is `CODE line:column message`, then that line
of the program. `P` is the parser and `C` the checker (nothing ran), `R` is an error while running (nothing was written).
