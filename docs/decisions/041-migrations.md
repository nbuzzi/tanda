# 041 · Migrations

Status: accepted, December 2026

## The question

Tables change while a program lives. Everybody who has the program, and each of its servers, has to get the same changes in the same order, once.

## Decided

### 1. Files with SQL, and nothing that guesses

A migration is a file in `migrations/`, such as `0002_add_email.sql`:

```sql
-- up
alter table users add column email text;

-- down
alter table users drop column email;
```

EF Core and Drizzle compare the models with the last state and write the SQL. That is comfortable until a renamed field becomes "drop this column, add that one", and the data is gone. Here a person writes the SQL, or an agent does and a person reads it.

- `-- up` and `-- down` stand alone in their lines. The part for the way back may be missing. Then going back is an error that says so, because some changes cannot be taken back.
- The order is the one of the names, compared as numbers where they begin with one. `tanda db new` gives the next number.
- Two files with the same number are an error, which is what happens when two branches of a team meet. It is found before anything runs.

### 2. The database knows what it has

The table `tanda_migrations` has a row for each: its name, when it ran, and a hash of the part `up`. A file that was changed after it ran is an error: the databases of others would never see the change. Line ends do not count.

A file that is older than the last one and has not run, runs. Teams get those with each merge.

### 3. Each in its own transaction

SQLite and PostgreSQL can take back `create table` too. So a migration that fails leaves nothing, and the ones before it stay. A few statements of PostgreSQL refuse to be in a transaction, such as `create index concurrently`: the line `-- up without transaction` allows that, and a mistake in the middle is left to the person then.

Two servers that start together do not both run them: PostgreSQL has a lock for that, held until all have run, and SQLite allows only one that writes.

### 4. Two ways to use them

- **`tanda db`** for people: `new NAME`, `state`, `plan`, `up` and `down`. The database is `--url`, or `DATABASE_URL`: an address of PostgreSQL or the path of a file for SQLite. Whoever types the command allows it by that, as with `git`, so there are no `--allow` options.
- **`db.migrate("migrations")`** for programs: it runs what is missing and gives the names of what ran. A small service calls it when it starts. It counts as reading the folder. There is no way back from a program: going back can delete data, and somebody should be looking.

### 5. A plan shows the SQL

`tanda db plan` shows the SQL that `up` would run. For SQLite it also runs it, on a copy in memory, so a mistake is found before it costs something. For PostgreSQL it only shows it: trying it would lock tables that others are using.

### 6. A helper for one row, and no mapper of objects

`db.insert("users", user)` and `db.update("users", user, "id")` write the statement for one struct or a list of them, because `insert into users (id, name, email, ...) values (@id, @name, @email, ...)` says everything twice. The names of fields are the names of columns. That is all: no relations, no tracking of changes, no queries made of functions. SQL is the language for that.

- The name of the table and the fields become a part of the SQL, so they have to be nothing but names. They are quoted.
- An `id: Option<Int>` that is None is left out by `insert`, so the database gives one. Both say how many rows they changed. Whoever wants the new key writes `insert ... returning id` with `db.one`: a helper that gives a key would have to know which column that is.

## Not taken

- **Migrations in the language**, as Rails and EF have them: a second language for what SQL already says, which has to learn every database.
- **Running them by themselves** when a program connects. Somebody should decide when tables change.
- **One file with the whole state of the tables.** Useful to read, and `pg_dump` and `.schema` make it.
