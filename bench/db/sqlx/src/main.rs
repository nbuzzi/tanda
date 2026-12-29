//! The cases of bench/db with sqlx. Arguments: sqlite or postgres, the case, seconds to warm up, seconds to measure.
use sqlx::{Connection, FromRow};
use std::time::Instant;

#[derive(FromRow)]
#[allow(dead_code)]
struct Post {
    id: i64,
    title: String,
    body: String,
    author: String,
    views: i64,
    score: f64,
    published: bool,
    created: String,
    parent: Option<i64>,
}

#[derive(FromRow)]
#[allow(dead_code)]
struct Comment {
    id: i64,
    post: i64,
    text: String,
}

struct Mark {
    id: i64,
    name: String,
    value: f64,
}

macro_rules! post {
    ($end:literal) => {
        concat!("select id, title, body, author, views, score, published, created, parent from posts", $end)
    };
}

macro_rules! cases {
    ($name:ident, $connection:ty, $in:expr) => {
        async fn $name(db: &mut $connection, what: &str, n: i64) -> sqlx::Result<usize> {
            let (id, from) = (n * 7919 % 10000 + 1, n * 7919 % 9900 + 1);
            Ok(match what {
                "one" => usize::from(sqlx::query_as::<_, Post>(post!(" where id = $1")).bind(id).fetch_optional(&mut *db).await?.is_some()),
                "value" => sqlx::query_scalar::<_, i64>("select views from posts where id = $1").bind(id).fetch_one(&mut *db).await? as usize * 0 + 1,
                "list" => sqlx::query_as::<_, Post>(post!(" where id between $1 and $2")).bind(from).bind(from + 99).fetch_all(&mut *db).await?.len(),
                "all" => sqlx::query_as::<_, Post>(post!("")).fetch_all(&mut *db).await?.len(),
                "in" => {
                    let ids: Vec<i64> = (0..20).map(|i| (n * 7919 + i * 31) % 10000 + 1).collect();
                    $in(db, ids).await?
                }
                // It has nothing for several results in one turn with parameters, so these are two.
                "many" => {
                    let post = sqlx::query_as::<_, Post>(post!(" where id = $1")).bind(id).fetch_optional(&mut *db).await?;
                    let comments = sqlx::query_as::<_, Comment>("select id, post, text from comments where post = $1").bind(id).fetch_all(&mut *db).await?;
                    comments.len() + usize::from(post.is_some())
                }
                "insert" => {
                    let marks: Vec<Mark> = (0..1000).map(|id| Mark { id, name: format!("mark {id}"), value: id as f64 / 8.0 }).collect();
                    let mut tx = db.begin().await?;
                    sqlx::query("delete from marks").execute(&mut *tx).await?;
                    let mut done = 0;
                    for m in &marks {
                        let q = sqlx::query("insert into marks (id, name, value) values ($1, $2, $3)").bind(m.id).bind(&m.name).bind(m.value);
                        done += q.execute(&mut *tx).await?.rows_affected() as usize;
                    }
                    tx.commit().await?;
                    done
                }
                "check" => {
                    let posts = sqlx::query_as::<_, Post>(post!(" where id <= 500 order by id")).fetch_all(&mut *db).await?;
                    let units = |s: &str| s.encode_utf16().count();
                    let text: usize = posts.iter().map(|p| units(&p.title) + units(&p.body) + units(&p.author)).sum();
                    let (views, score) = (posts.iter().map(|p| p.views).sum::<i64>(), posts.iter().map(|p| p.score).sum::<f64>());
                    let parents: i64 = posts.iter().filter_map(|p| p.parent).sum();
                    println!("{} {text} {views} {score:.3} {} {parents}", posts.len(), posts.iter().filter(|p| p.published).count());
                    0
                }
                _ => panic!("no case {what}"),
            })
        }
    };
}

async fn in_sqlite(db: &mut sqlx::SqliteConnection, ids: Vec<i64>) -> sqlx::Result<usize> {
    let mut q = sqlx::QueryBuilder::<sqlx::Sqlite>::new(post!(" where id in ("));
    let mut list = q.separated(", ");
    ids.into_iter().for_each(|id| drop(list.push_bind(id)));
    q.push(")");
    Ok(q.build_query_as::<Post>().fetch_all(db).await?.len())
}

async fn in_postgres(db: &mut sqlx::PgConnection, ids: Vec<i64>) -> sqlx::Result<usize> {
    Ok(sqlx::query_as::<_, Post>(post!(" where id = any($1)")).bind(ids).fetch_all(db).await?.len())
}

cases!(sqlite, sqlx::SqliteConnection, in_sqlite);
cases!(postgres, sqlx::PgConnection, in_postgres);

macro_rules! measure {
    ($turn:ident, $db:expr, $args:expr) => {{
        let (mut db, what) = ($db, &*$args[2]);
        if what == "check" {
            $turn(&mut db, what, 0).await?;
            return Ok(());
        }
        if what == "first" {
            println!("{}", $turn(&mut db, "one", 0).await?);
            return Ok(());
        }
        let (warm, seconds): (f64, f64) = ($args[3].parse().unwrap(), $args[4].parse().unwrap());
        let (mut n, mut rows) = (0, 0);
        let start = Instant::now();
        while start.elapsed().as_secs_f64() < warm {
            rows = $turn(&mut db, what, n).await?;
            n += 1;
        }
        let size = ((n as f64 / warm * 0.02).round() as i64).max(1);
        let (mut times, begin) = (vec![], Instant::now());
        while begin.elapsed().as_secs_f64() < seconds {
            let from = Instant::now();
            for _ in 0..size {
                rows = $turn(&mut db, what, n).await?;
                n += 1;
            }
            times.push(from.elapsed().as_secs_f64() / size as f64 * 1e6);
        }
        times.sort_by(f64::total_cmp);
        println!("{{\"us\":{},\"rows\":{rows},\"turns\":{n}}}", times[times.len() / 2]);
    }};
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> sqlx::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    if args[1] == "sqlite" {
        measure!(sqlite, sqlx::SqliteConnection::connect("sqlite://bench.db").await?, args);
    } else {
        measure!(postgres, sqlx::PgConnection::connect(&std::env::var("BENCH_POSTGRES").unwrap()).await?, args);
    }
    Ok(())
}
