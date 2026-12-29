// The cases of bench/db with Drizzle. Arguments: sqlite or postgres, the case, seconds to warm up, seconds to measure.
import { and, asc, between, eq, inArray, lte, sql } from "drizzle-orm";

const [kind, what, warm, seconds] = process.argv.slice(2);
const lite = kind === "sqlite";
let db, posts, comments, marks, client;
if (lite) {
  const { drizzle } = await import("drizzle-orm/better-sqlite3");
  const { sqliteTable, integer, text, real } = await import("drizzle-orm/sqlite-core");
  const { default: Database } = await import("better-sqlite3");
  posts = sqliteTable("posts", {
    id: integer().primaryKey(), title: text().notNull(), body: text().notNull(), author: text().notNull(), views: integer().notNull(),
    score: real().notNull(), published: integer({ mode: "boolean" }).notNull(), created: text().notNull(), parent: integer(),
  });
  comments = sqliteTable("comments", { id: integer().primaryKey(), post: integer().notNull(), text: text().notNull() });
  marks = sqliteTable("marks", { id: integer().primaryKey(), name: text().notNull(), value: real().notNull() });
  db = drizzle({ client: new Database("bench.db") });
} else {
  const { drizzle } = await import("drizzle-orm/node-postgres");
  const { pgTable, bigint, text, doublePrecision, boolean } = await import("drizzle-orm/pg-core");
  const { default: pg } = await import("pg");
  const int = () => bigint({ mode: "number" });
  posts = pgTable("posts", {
    id: int().primaryKey(), title: text().notNull(), body: text().notNull(), author: text().notNull(), views: int().notNull(),
    score: doublePrecision().notNull(), published: boolean().notNull(), created: text().notNull(), parent: int(),
  });
  comments = pgTable("comments", { id: int().primaryKey(), post: int().notNull(), text: text().notNull() });
  marks = pgTable("marks", { id: int().primaryKey(), name: text().notNull(), value: doublePrecision().notNull() });
  client = new pg.Client(process.env.BENCH_POSTGRES);
  await client.connect();
  db = drizzle({ client });
}

// Prepared, as its page about speed says
const named = (query, name) => (lite ? query.prepare() : query.prepare(name));
const get = lite ? (q, p) => q.get(p) : async (q, p) => (await q.execute(p))[0];
const all = lite ? (q, p) => q.all(p) : (q, p) => q.execute(p);
const id = sql.placeholder("id");
const one = named(db.select().from(posts).where(eq(posts.id, id)), "one");
const value = named(db.select({ views: posts.views }).from(posts).where(eq(posts.id, id)), "value");
const list = named(db.select().from(posts).where(between(posts.id, sql.placeholder("from"), sql.placeholder("to"))), "list");
const every = named(db.select().from(posts), "every");
const of = named(db.select().from(comments).where(eq(comments.post, id)), "of");

const turns = {
  one: async (n) => ((await get(one, { id: ((n * 7919) % 10000) + 1 })) ? 1 : 0),
  value: async (n) => (await get(value, { id: ((n * 7919) % 10000) + 1 })).views * 0 + 1,
  list: async (n) => (await all(list, { from: ((n * 7919) % 9900) + 1, to: ((n * 7919) % 9900) + 100 })).length,
  all: async () => (await all(every)).length,
  in: async (n) => (await db.select().from(posts).where(inArray(posts.id, Array.from({ length: 20 }, (_, i) => ((n * 7919 + i * 31) % 10000) + 1)))).length,
  // It has nothing for several results in one turn, so these are two.
  many: async (n) => {
    const p = { id: ((n * 7919) % 10000) + 1 };
    const post = await get(one, p);
    return (await all(of, p)).length + (post ? 1 : 0);
  },
  insert: async () => {
    const values = Array.from({ length: 1000 }, (_, i) => ({ id: i, name: `mark ${i}`, value: i / 8 }));
    if (lite) {
      return db.transaction((tx) => {
        tx.delete(marks).run();
        return tx.insert(marks).values(values).run().changes;
      });
    }
    return db.transaction(async (tx) => {
      await tx.delete(marks);
      return (await tx.insert(marks).values(values)).rowCount;
    });
  },
};

if (what === "check") {
  const rows = await db.select().from(posts).where(and(lte(posts.id, 500))).orderBy(asc(posts.id));
  const sum = (f) => rows.reduce((s, p) => s + f(p), 0);
  console.log(`${rows.length} ${sum((p) => p.title.length + p.body.length + p.author.length)} ${sum((p) => p.views)} ${sum((p) => p.score).toFixed(3)} ${sum((p) => (p.published === true ? 1 : 0))} ${sum((p) => p.parent ?? 0)}`);
} else if (what === "first") {
  console.log(await turns.one(0));
} else {
  const turn = turns[what];
  let n = 0, rows = 0;
  const now = () => performance.now() / 1000;
  const start = now();
  while (now() - start < +warm) rows = await turn(n++);
  const size = Math.max(1, Math.round((n / +warm) * 0.02));
  const times = [];
  const begin = now();
  while (now() - begin < +seconds) {
    const from = now();
    for (let i = 0; i < size; i++) rows = await turn(n++);
    times.push(((now() - from) / size) * 1e6);
  }
  times.sort((a, b) => a - b);
  console.log(JSON.stringify({ us: times[times.length >> 1], rows, turns: n }));
}
await client?.end();
