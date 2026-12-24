//! Checks every program with the assertion at the end of `settle`. PROGRAMS, SHRINK (0 or 1), OUT for the small ones
use std::panic::catch_unwind;
fn does(source: &str) -> Option<String> {
    let parsed = tanda_syntax::parse(source).ok()?;
    let found = catch_unwind(|| tanda_check::check(&parsed, source));
    Some(match found {
        Ok(Ok(p)) => format!("OK {}", p.main.result),
        Ok(Err(d)) => format!("NO {} {}", d[0].code, d[0].msg),
        Err(e) => format!("PANIC {}", e.downcast_ref::<String>().cloned().or(e.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default()),
    })
}
fn fires(source: &str) -> bool {
    does(source).is_some_and(|s| s.starts_with("PANIC a job was not looked at again"))
}
fn tokens(source: &str) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for c in source.chars() {
        let word = |c: char| c.is_alphanumeric() || c == '_';
        match out.last_mut() {
            Some(last) if word(c) && last.chars().all(word) => last.push(c),
            _ => out.push(c.to_string()),
        }
    }
    out
}
fn smaller(source: &str) -> String {
    let mut now = tokens(source);
    loop {
        let before = now.len();
        for size in (1..=now.len().min(60)).rev() {
            let mut at = 0;
            while at + size <= now.len() {
                let less: String = now[..at].iter().chain(&now[at + size..]).map(String::as_str).collect();
                if fires(&less) { now = tokens(&less) } else { at += 1 }
            }
        }
        if now.len() == before { return now.concat() }
    }
}
#[test]
fn judge() {
    assert!(cfg!(debug_assertions));
    std::panic::set_hook(Box::new(|_| {}));
    let all = std::fs::read_to_string(std::env::var("PROGRAMS").unwrap()).unwrap();
    let all: Vec<&str> = all.split('\0').collect();
    let start = std::time::Instant::now();
    let (mut ok, mut no, mut unread, mut fired, mut other, mut seen) = (0, 0, 0, vec![], vec![], 0);
    let mut kinds = [0; 3];
    for (i, source) in all.iter().enumerate() {
        if start.elapsed().as_secs() > 300 { break }
        seen += 1;
        match does(source) {
            None => unread += 1,
            Some(s) if s.starts_with("OK") => ok += 1,
            Some(s) if s.starts_with("NO") => no += 1,
            Some(s) if s.contains("was not looked at again") => { kinds[(i > 30_000) as usize + (i > 40_001) as usize] += 1; fired.push(*source) }
            Some(s) => other.push((*source, s)),
        }
    }
    println!("looked at {seen} of {}: accepted {ok}, refused {no}, not parsed {unread}, ASSERTION FIRED {} (late, list, wild: {kinds:?}), other panics {}, {:.0?}", all.len(), fired.len(), other.len(), start.elapsed());
    other.iter().take(3).for_each(|(p, s)| println!("OTHER {s}\n{p}"));
    if all.len() < 50 { all.iter().for_each(|p| println!("{:?} <- {p}", does(p))) }
    if std::env::var("SHRINK").unwrap() == "1" {
        fired.sort_by_key(|p| p.len());
        let mut small: Vec<String> = vec![];
        for p in fired.iter().step_by((fired.len() / 14).max(1)) {
            if start.elapsed().as_secs() > 420 { break }
            let s = smaller(p);
            if !small.contains(&s) { println!("SMALL {s}"); small.push(s) }
        }
        std::fs::write(std::env::var("OUT").unwrap(), small.join("\0")).unwrap();
    } else { fired.iter().take(3).for_each(|p| println!("FIRED {p}")) }
}
