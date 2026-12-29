// The cases of bench/db with Dapper, and with ADO.NET by hand.
// Arguments: dapper or adonet, sqlite or postgres, the case, seconds to warm up, seconds to measure.
using System.Data.Common;
using System.Diagnostics;
using System.Globalization;
using Dapper;
using Microsoft.Data.Sqlite;
using Npgsql;

const string Post = "select id, title, body, author, views, score, published, created, parent from posts";
const string Comments = "select id, post, text from comments where post = @id";
const string Insert = "insert into marks (id, name, value) values (@Id, @Name, @Value)";

var (way, kind, what) = (args[0], args[1], args[2]);
DbConnection db = kind == "sqlite"
    ? new SqliteConnection("Data Source=bench.db")
    : NpgsqlDataSource.Create(Environment.GetEnvironmentVariable("BENCH_NPGSQL")!).CreateConnection();
db.Open();
// What each connection of Microsoft.Data.Sqlite does by itself is the same as in the others: nothing is set.

if (what == "check")
{
    var posts = db.Query<Post>(Post + " where id <= 500 order by id").AsList();
    long text = 0, views = 0, parents = 0;
    double score = 0;
    foreach (var p in posts)
    {
        text += p.Title.Length + p.Body.Length + p.Author.Length;
        views += p.Views;
        score += p.Score;
        parents += p.Parent ?? 0;
    }
    Console.WriteLine($"{posts.Count} {text} {views} {score.ToString("F3", CultureInfo.InvariantCulture)} {posts.Count(p => p.Published)} {parents}");
    return;
}

var first = what == "first";
if (first) what = "one";
Func<int, int> turn = way == "dapper" ? WithDapper : ByHand;
if (first)
{
    Console.WriteLine(turn(0));
    return;
}
var (warm, seconds) = (double.Parse(args[3], CultureInfo.InvariantCulture), double.Parse(args[4], CultureInfo.InvariantCulture));
int n = 0, rows = 0;
var clock = Stopwatch.StartNew();
while (clock.Elapsed.TotalSeconds < warm) rows = turn(n++);
var size = Math.Max(1, (int)Math.Round(n / warm * 0.02));
var times = new List<double>();
clock.Restart();
while (clock.Elapsed.TotalSeconds < seconds)
{
    var from = Stopwatch.GetTimestamp();
    for (var i = 0; i < size; i++) rows = turn(n++);
    times.Add(Stopwatch.GetElapsedTime(from).TotalMicroseconds / size);
}
times.Sort();
Console.WriteLine($"{{\"us\":{times[times.Count / 2].ToString(CultureInfo.InvariantCulture)},\"rows\":{rows},\"turns\":{n}}}");

static List<Mark> Marks() => Enumerable.Range(0, 1000).Select(i => new Mark { Id = i, Name = $"mark {i}", Value = i / 8.0 }).ToList();

int WithDapper(int n)
{
    long id = (long)n * 7919 % 10000 + 1, first = (long)n * 7919 % 9900 + 1;
    switch (what)
    {
        case "one": return db.QuerySingleOrDefault<Post>(Post + " where id = @id", new { id }) is null ? 0 : 1;
        case "value": return (int)(db.ExecuteScalar<long>("select views from posts where id = @id", new { id }) * 0) + 1;
        case "list": return db.Query<Post>(Post + " where id between @from and @to", new { from = first, to = first + 99 }).AsList().Count;
        case "all": return db.Query<Post>(Post).AsList().Count;
        case "in":
        {
            var ids = new long[20];
            for (var i = 0; i < 20; i++) ids[i] = ((long)n * 7919 + i * 31) % 10000 + 1;
            // As each database wants it: PostgreSQL has arrays, and Dapper writes twenty parameters for the other one.
            return db.Query<Post>(Post + (kind == "sqlite" ? " where id in @ids" : " where id = any(@ids)"), new { ids }).AsList().Count;
        }
        case "many":
        {
            using var all = db.QueryMultiple(Post + " where id = @id; " + Comments, new { id });
            var post = all.ReadSingleOrDefault<Post>();
            return all.Read<Comment>().AsList().Count + (post is null ? 0 : 1);
        }
        case "insert":
        {
            using var tx = db.BeginTransaction();
            db.Execute("delete from marks", transaction: tx);
            var done = db.Execute(Insert, Marks(), tx);
            tx.Commit();
            return done;
        }
        default: throw new ArgumentException(what);
    }
}

DbCommand Command(string sql, params (string, object)[] given)
{
    var command = db.CreateCommand();
    command.CommandText = sql;
    foreach (var (name, value) in given) Add(command, name, value);
    return command;
}

static void Add(DbCommand command, string name, object value)
{
    var p = command.CreateParameter();
    p.ParameterName = name;
    p.Value = value;
    command.Parameters.Add(p);
}

static Post ReadPost(DbDataReader r) => new()
{
    Id = r.GetInt64(0), Title = r.GetString(1), Body = r.GetString(2), Author = r.GetString(3), Views = r.GetInt64(4), Score = r.GetDouble(5),
    Published = r.GetBoolean(6), Created = r.GetString(7), Parent = r.IsDBNull(8) ? null : r.GetInt64(8),
};

static List<T> All<T>(DbDataReader r, Func<DbDataReader, T> read)
{
    var all = new List<T>();
    while (r.Read()) all.Add(read(r));
    return all;
}

int ByHand(int n)
{
    long id = (long)n * 7919 % 10000 + 1, first = (long)n * 7919 % 9900 + 1;
    switch (what)
    {
        case "one":
        {
            using var c = Command(Post + " where id = @id", ("id", id));
            using var r = c.ExecuteReader();
            return r.Read() && ReadPost(r) is not null ? 1 : 0;
        }
        case "value":
        {
            using var c = Command("select views from posts where id = @id", ("id", id));
            return (int)((long)c.ExecuteScalar()! * 0) + 1;
        }
        case "list":
        {
            using var c = Command(Post + " where id between @from and @to", ("from", first), ("to", first + 99));
            using var r = c.ExecuteReader();
            return All(r, ReadPost).Count;
        }
        case "all":
        {
            using var c = Command(Post);
            using var r = c.ExecuteReader();
            return All(r, ReadPost).Count;
        }
        case "in":
        {
            var ids = new long[20];
            for (var i = 0; i < 20; i++) ids[i] = ((long)n * 7919 + i * 31) % 10000 + 1;
            using var c = kind == "sqlite"
                ? Command(Post + " where id in (" + string.Join(", ", ids.Select((_, i) => $"@i{i}")) + ")", ids.Select((v, i) => ($"i{i}", (object)v)).ToArray())
                : Command(Post + " where id = any(@ids)", ("ids", ids));
            using var r = c.ExecuteReader();
            return All(r, ReadPost).Count;
        }
        case "many":
        {
            using var c = Command(Post + " where id = @id; " + Comments, ("id", id));
            using var r = c.ExecuteReader();
            var post = r.Read() ? ReadPost(r) : null;
            r.NextResult();
            return All(r, r => new Comment { Id = r.GetInt64(0), Post = r.GetInt64(1), Text = r.GetString(2) }).Count + (post is null ? 0 : 1);
        }
        case "insert":
        {
            using var tx = db.BeginTransaction();
            using (var delete = Command("delete from marks"))
            {
                delete.Transaction = tx;
                delete.ExecuteNonQuery();
            }
            var done = 0;
            if (db is NpgsqlConnection pg)
            {
                // All of them in one way there and back
                using var batch = new NpgsqlBatch(pg, (NpgsqlTransaction)tx);
                foreach (var m in Marks())
                {
                    var one = new NpgsqlBatchCommand("insert into marks (id, name, value) values ($1, $2, $3)");
                    one.Parameters.Add(new NpgsqlParameter<long> { TypedValue = m.Id });
                    one.Parameters.Add(new NpgsqlParameter<string> { TypedValue = m.Name });
                    one.Parameters.Add(new NpgsqlParameter<double> { TypedValue = m.Value });
                    batch.BatchCommands.Add(one);
                }
                done = batch.ExecuteNonQuery();
            }
            else
            {
                using var insert = Command(Insert, ("Id", 0L), ("Name", ""), ("Value", 0.0));
                insert.Transaction = tx;
                insert.Prepare();
                foreach (var m in Marks())
                {
                    insert.Parameters[0].Value = m.Id;
                    insert.Parameters[1].Value = m.Name;
                    insert.Parameters[2].Value = m.Value;
                    done += insert.ExecuteNonQuery();
                }
            }
            tx.Commit();
            return done;
        }
        default: throw new ArgumentException(what);
    }
}

class Post
{
    public long Id { get; set; }
    public string Title { get; set; } = "";
    public string Body { get; set; } = "";
    public string Author { get; set; } = "";
    public long Views { get; set; }
    public double Score { get; set; }
    public bool Published { get; set; }
    public string Created { get; set; } = "";
    public long? Parent { get; set; }
}

class Comment
{
    public long Id { get; set; }
    public long Post { get; set; }
    public string Text { get; set; } = "";
}

class Mark
{
    public long Id { get; set; }
    public string Name { get; set; } = "";
    public double Value { get; set; }
}
