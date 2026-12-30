# How long does work with a database take?

The same seven tasks with the same data, in Tanda, with [Dapper](https://github.com/DapperLib/Dapper), with ADO.NET by hand, with [Drizzle](https://orm.drizzle.team/) and with [sqlx](https://github.com/launchbadge/sqlx), for SQLite and PostgreSQL.

`results.json` has the last measurement, and `report.mjs` makes tables from it. The page [Databases](../../site/src/content/docs/databases.mdx) shows the same numbers.

## Repeat it

Linux with Cargo, Node.js 22 or newer with npm, the SDK of .NET 10, Python 3 and the programs of PostgreSQL. The packages are downloaded with the versions of the lock files.

```sh
cargo build --release
cd bench/db
(cd dapper && dotnet build -c Release)
(cd drizzle && npm ci)
(cd sqlx && cargo build --release --locked)
python3 ../../tools/postgres.py node run.mjs --check     # does everybody read the same?
python3 ../../tools/postgres.py node run.mjs             # measures for some 12 minutes, and writes results.json
node report.mjs                                          # as tables; with --site, for the website
```

`tools/postgres.py` starts a PostgreSQL in a new folder, and takes it away at the end. No database that is there already is touched. Without it, only SQLite is measured.

| Option of `run.mjs` | |
| :-- | :-- |
| `--tanda PATH` | another binary |
| `--only tanda,dapper`, `--databases sqlite`, `--cases one,all` | a part of it |
| `--runs 3`, `--starts 10` | processes for each task, and new ones that read one row |
| `--warm 2`, `--seconds 1` | how long each process works before it counts, and how long it counts |
| `--allow-busy` | measures although other programs use more than 10% of the processors, and marks the result |
| `--out FILE` | instead of `results.json` |

## The tasks

`setup.tanda` makes 10,000 posts with 9 fields of all simple types, one of which may be null, and 30,000 comments. It is always the same data.

| | |
| :-- | :-- |
| `one` | One post by its key, into a model |
| `value` | One number of a post |
| `list` | 100 posts that follow each other |
| `all` | All 10,000 |
| `in` | 20 posts by a list of keys |
| `many` | A post and its three comments: two statements, in one turn where the library can |
| `insert` | A transaction that empties a table and writes 1,000 rows from a list of objects |
| `first` | From the start of a new process to its end, with one post read in between |

The keys change from turn to turn. Before anything is measured, each program reads 500 posts and adds up all of their fields. If one gets something else, nothing is measured.

## How it is measured

- **Each program measures itself.** After the warm-up it counts batches of about 20 ms, and the median of the batches is the result of the process. The report shows the median, the lowest and the highest of all processes.
- **One connection, one thing after the other.** What many at once do to each other is not measured.
- The order is random in each round, so that a slow minute hits all of them.
- PostgreSQL runs on the same computer, reached over TCP without encryption. It does not wait for the disk (`fsync=off`), because the disk is not what is compared.

## What is not equal

- **Each is used as its makers show it, in its fastest way.** Npgsql has `Max Auto Prepare` on, which is off when nobody says anything. Drizzle uses prepared statements. ADO.NET by hand reads by position and sends the 1,000 rows to PostgreSQL as one batch.
- **Dapper runs a list one by one,** as its `Execute` with a list does. For PostgreSQL that is 1,000 ways there and back. Whoever needs more takes `NpgsqlBatch` or `COPY` beside Dapper, which is the column "by hand".
- **Drizzle writes the 1,000 rows as one statement** with 3,000 parameters, and `many` as two statements, because it has nothing else.
- **sqlx is built for many at once.** For SQLite it has a thread of its own and passes every row to it and back, which costs more than SQLite itself. It was given one connection and one thread, as the others.
- **Each brings its SQLite:** Tanda, .NET, better-sqlite3 and sqlx build it with other settings. Tanda and better-sqlite3 keep up to 16 MB of the file in memory, and the others 2 MB as SQLite has it.
- **Texts differ.** .NET and JavaScript turn UTF-8 into their own form, and Tanda and Rust keep it. That is a part of the work there, so it counts.
- **Tanda runs the loop around it in its interpreter,** and the others as code of the processor.

## What the numbers do not show

- **A real network.** With a database on another computer each way takes some 0.5 ms, and most of these differences disappear in it. What stays is how many ways there are.
- **Your queries.** One that takes 20 ms in the database takes 20 ms with everybody.
