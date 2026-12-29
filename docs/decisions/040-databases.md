# 040: Databases

**Status: accepted for the parts that are in the changelog, proposed for the rest.**

**Question.** The owner asked for access to databases in the style of Dapper, and faster: SQL that somebody writes, results that are models, stored procedures and migrations. How does that fit a language that shows what a program touches before it runs, converts nothing silently, and has no null?

## What it looks like

```rust
needs write("shop.db")

struct User { id: Int, name: Str, email: Option<Str> }

let db = sqlite("shop.db");
let adults = db.query::<User>("select id, name, email from users where age >= @min order by name", {min: 18});
let one: Option<User> = db.one("select id, name, email from users where id = @id", 7);
let changed = db.run("update users set name = @name where id = @id", {id: 7, name: "Ana"});
db.transaction(|tx| {
  tx.run("update accounts set balance = balance - @n where id = @id", {id: 1, n: 50});
  tx.run("update accounts set balance = balance + @n where id = @id", {id: 2, n: 50});
});
```

## Decisions

### 1. SQL stays SQL

There is no language of queries of our own and no object that follows its changes. Whoever knows SQL knows all of it, an agent too. What the language adds is before and after: parameters go in with their types, rows come out as models.

### 2. Which databases, in this order

| | Why | What it is |
|---|---|---|
| SQLite | It needs no server: the first program with a database is one line, and tests need nothing | The library of its authors, built into `tanda` |
| PostgreSQL | The one that most new services choose, with an open and stable protocol | The protocol, written here |
| SQL Server | Where people come from who use Dapper | The protocol (TDS), later |
| MySQL and MariaDB | Many old sites | The protocol, later |

- **SQLite is a library and not a protocol.** Its file format has thirty years of care in it, and nobody should write it again. It is built in, with one version for all systems. The one of the system is missing on many computers, differs in what it can do, and would need `lib`, which allows everything.
  It makes the command larger; the table at the end has by how much. It needs a C compiler to build `tanda`, and nothing to use it.
- **PostgreSQL is a protocol of messages with a length.** Writing it here is little code, and the bytes that arrive become the values of the program without a third form between them. That is where the time goes that others lose. Encryption and the password are different: TLS is `rustls` and the hashes are the crates that everybody uses, as [010](010-libraries-and-the-system.md) says.

### 3. Two builtins open one, and no new word in `needs`

`sqlite(path)` counts as `write(path)`, because it is a file. `postgres(url)` counts as `net("host:port")`, because whoever may reach that port could speak the protocol with `connect` already. So the options that a user knows, `--allow-write` and `--allow-net`, say everything, and a new word would promise a protection that is not there.

- A name and a password come from the environment: `postgres(env("DATABASE_URL").expect("..."))` needs `env("DATABASE_URL")` too. No message shows the password.
- `sqlite(":memory:")` touches nothing and needs nothing.
- `attach` and `vacuum into` could reach files that nobody allowed. They are refused with R011. Extensions cannot be loaded.

### 4. Parameters are bound, and the checker looks at them

- A parameter is `@name`, as in Dapper, for every database. Its value is the field with this name: of a record, of a model, or the entry of a map. Where the text has only one name, the value may stand alone: `db.one("... where id = @id", id)`.
- When the SQL is a literal, **the checker compares its names with the fields**: a name without a field is C020, and so is a field of a record written there that the SQL does not use. Dapper finds the first when it runs, and never the second.
- An f-string with holes where the SQL stands is C023, with the way to write it. A text that was built before is accepted, because a column to sort by cannot be a parameter.
- A list after `in` is every item: `where id in @ids`. Elsewhere a list or a record is JSON, or an array of PostgreSQL.

### 5. Rows become models, strictly

- A struct takes the columns with the names of its fields, in any order. A column more is left out, as a field more in JSON. A field without a column is R003, also when it is an `Option`: the SQL is written beside it, so it is a slip.
- A tuple takes the columns by their place, and anything else takes the only column. Without a type a row is Json.
- **Null is `None`**, and an error for a field that is no `Option`.
- An Int is never cut and a text never becomes a number. An Int fits a Float field, as everywhere. `numeric` is exact: it fits Str, or Int when it is whole, and not Float. Times are texts as `date` writes them.
- A Bool is 0 or 1 in SQLite. An enum without values is its name. A field of another type, such as a list or a struct, is read from JSON in the column.

### 6. Many rows, several results, time

- `db.query` makes the whole list. `db.cursor(sql, params)` gives rows one by one with `next`, and holds no more than one part of them.
- `db.many::<([User], Option<Order>)>(sql, params)` runs several statements in one turn and gives a tuple with the result of each.
- A statement ends with the run. `db.limit(seconds)` sets less, and then the statement is stopped in the database too.

### 7. Transactions are a function

`db.transaction(|tx| ...)` commits when the function gives a value. An error rolls back and goes on as an error; so does an `Err(...)`, which is given back. Inside of another one it is a savepoint. Using `db` inside of its own transaction would wait for itself, so it is an error that says to use `tx`.

### 8. Files are taken back, databases are not

A database is written when a statement or transaction ends, and others see it. So a program that fails later leaves it, as with what `exec` did, and the output says so. Holding everything back until the end of the program would lock the database for all others, and a service has no end.

With `--plan` and in `tanda test` nothing is written: SQLite runs on a copy in memory, so the program goes all the way and the plan says how many rows would change. On a server a plan can only read, and a test takes back what it wrote.

### 9. Fast because less happens

- The statement, the order of its parameters and the way of each column into the model are worked out once, and kept by the text of the SQL with the connection.
- A value goes from the page of SQLite or the buffer of the socket into the value of the program, with nothing in between.
- A list of records for `db.run` is one transaction with one statement, and on a server many of them travel together.

It keeps up to 16 MB of a file of SQLite in memory for each connection, and not 2 MB as SQLite does when nobody says anything. Several statements that only read look at the file once.

Whether it is faster than Dapper is what [bench/db](../../bench/db) measures, with the same database, statements and machine. The numbers are published as they come out.

### 10. Migrations are files with SQL

[041](041-migrations.md) has them. A model does not make tables: what changes data that exists should be read by a person before.

### 11. What PostgreSQL does differently

- **`db.call(name, params)`** calls a procedure or function by its name. The kind is looked up once, and each field goes to the argument with its name. A name that is more than a name is refused, because it becomes a part of the SQL.
- **Encrypted unless the server is this computer.** `libpq` prefers encryption, and goes on without it when the server says no, so somebody in between can switch it off. Here another host means `verify-full`, and less has to be written into the address. This is stricter than what others do, and the page says how to loosen it.
- **A connection can be lost at any time.** Before one is used that was idle, a look at the socket says whether the server has closed it, without asking the server. A prepared statement that no longer fits, because a table has changed, is prepared again when no transaction is open.
- **Beginning a transaction costs no way of its own.** `begin` travels with the first statement.
- **A test is one transaction that is never written**, with a savepoint around each statement, because PostgreSQL takes nothing more in a transaction after an error. A copy, as with SQLite, is not to be had there.
- **An error has the message and not the detail**: `Key (email)=(ana@example.com) already exists` has data of a person in it, and messages end in logs and answers.
- The crate `postgres` was looked at and not taken: it builds rows of its own before ours, and brings a runtime for tasks that `tanda` does not have.

## What it costs

| | |
|---|---|
| Size of the command | 18.1 MB before, 20.5 MB with SQLite and 21.7 MB with PostgreSQL too, for Linux on x86-64 (December 2026) |
| Description of the MCP tool | It has the new names, and stays under its limit |
| New names of types | `Db` and `Cursor`: **Breaking** for a struct with one of them |
| New code | R015: a database refused a statement, or gave another number of rows than was asked for |

## Not decided

- Transactions of two databases together.
- `listen` and `notify` of PostgreSQL, and copying millions of rows in.
- Whether a struct could name another column for a field.
