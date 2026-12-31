//! Random values, passwords, sessions and limits, for the builtins of a server that protects its users. The work is done in `tanda-secure`.
use crate::kept::{self, Keep};
use crate::{lock, paths, text, wrong, LocalHost};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};
use tanda_core::value::{Key, Map, Record};
use tanda_core::{Error, Value};
use tanda_secure::{Limits, Refresh, Sessions, Trouble, LONGEST};
use tanda_web::cookie::{guarded, parse_cookies, SESSION, SET_COOKIE};

/// The most bytes that `random_bytes` gives
const MOST_RANDOM: i64 = 1 << 20;
/// The most bytes of names and values in one session. They stay in memory, and there may be many.
const MOST_DATA: usize = 4096;

/// What the server remembers about its visitors. It is gone when the program ends, except for sessions with a file.
#[derive(Default)]
pub struct Visitors {
    sessions: Mutex<Sessions<Arc<Map>>>,
    /// The file of `session_file`. Taken only by who has `sessions`, so that the lines stand in the order of what happened.
    keep: Mutex<Option<Keep>>,
    /// Where it is, to be asked without waiting for a write
    file: OnceLock<PathBuf>,
    limits: Mutex<Limits>,
    pub(crate) refresh: Mutex<Refresh<Arc<Map>>>,
    /// Signs the cookies of those who are on the way to sign in. It is new each time the program starts.
    pub(crate) sign_in: std::sync::OnceLock<String>,
    pub(crate) issuers: Mutex<crate::tokens::Issuers>,
}

pub(crate) fn trouble(e: Trouble) -> Error {
    Error::new("R001", e.to_string())
}

pub(crate) fn number(args: &[Value], i: usize) -> Result<i64, Error> {
    match args.get(i) {
        Some(Value::Int(n)) => Ok(*n),
        _ => Err(wrong()),
    }
}

pub(crate) fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// The field with this name of an `HttpRequest` or `HttpResponse`
fn headers(args: &[Value], i: usize) -> Result<(&Record, usize, &Arc<Map>), Error> {
    let Some(Value::Record(record)) = args.get(i) else { return Err(wrong()) };
    let at = record.names.iter().position(|name| &**name == "headers").ok_or_else(wrong)?;
    match &record.fields[at] {
        Value::Map(map) => Ok((record, at, map)),
        _ => Err(wrong()),
    }
}

/// The token that the browser of this request sent
fn brought(args: &[Value]) -> Result<Option<String>, Error> {
    cookie(args, SESSION)
}

/// The cookie with this name of the request that is the first argument
pub(crate) fn cookie(args: &[Value], which: &str) -> Result<Option<String>, Error> {
    let (_, _, headers) = headers(args, 0)?;
    let Some(Value::Str(sent)) = headers.get(&Key(Value::str("cookie"))) else { return Ok(None) };
    Ok(parse_cookies(sent).into_iter().find(|(name, _)| name == which).map(|(_, value)| value))
}

/// The same answer, which also gives the browser this session. Without a token it takes the cookie away.
fn with_session(args: &[Value], token: Option<&str>) -> Result<Value, Error> {
    let (record, at, headers) = headers(args, 1)?;
    // The server decides when a session is over, and a cookie that lives longer opens nothing.
    let seconds = if token.is_some() { LONGEST as i64 } else { 0 };
    let line = guarded(SESSION, token.unwrap_or(""), seconds).to_header().map_err(|e| Error::new("R001", e.to_string()))?;
    let mut headers = (**headers).clone();
    headers.insert(Key(Value::str(format!("{SET_COOKIE}{SESSION}"))), Value::str(line));
    // What belongs to one visitor is not for the store of a proxy.
    let cache = |key: &Key| matches!(&key.0, Value::Str(name) if name.eq_ignore_ascii_case("cache-control"));
    if !headers.keys().any(cache) {
        headers.insert(Key(Value::str("Cache-Control")), Value::str("no-store"));
    }
    let mut fields = record.fields.clone();
    fields[at] = Value::Map(Arc::new(headers));
    Ok(Value::Record(Arc::new(Record { name: record.name.clone(), names: record.names.clone(), fields })))
}

impl LocalHost {
    /// What is kept for a visitor stays in memory.
    pub(crate) fn small(&self, data: &Map) -> Result<(), Error> {
        let size = |value: &Value| if let Value::Str(text) = value { text.len() } else { 0 };
        if data.iter().map(|(key, value)| size(&key.0) + size(value)).sum::<usize>() > MOST_DATA {
            let msg = format!("{MOST_DATA} bytes at most are kept for a sign-in: keep an id there, and the rest where your data is");
            return Err(Error::new("R001", msg));
        }
        Ok(())
    }

    /// `session_file(path)`: from now on the sessions are in this file too.
    pub(crate) fn session_file(&self, name: &str) -> Result<(), Error> {
        let path = {
            let tree = self.tree();
            let path = self.writable(&tree, name)?;
            if tree.held(&path).is_some() {
                let msg = format!("{}: the program has written this file, so it cannot keep the sessions", self.shown(&path));
                return Err(Error::new("R010", msg));
            }
            path
        };
        let _ = self.visitors.file.set(path.clone());
        // A plan writes nothing, and a test begins with nobody signed in.
        if self.options.plan || self.options.hold {
            return Ok(());
        }
        let mut all = lock(&self.visitors.sessions);
        let mut keep = lock(&self.visitors.keep);
        if let Some(there) = keep.as_ref() {
            return match there.path == path {
                true => Ok(()),
                false => Err(Error::new("R010", "the sessions are in another file already: session_file is called once")),
            };
        }
        if !all.is_empty() {
            return Err(Error::new("R010", "session_file stands before the first session_start"));
        }
        let (kept, mut restored) = Keep::open(path.clone(), self.shown(&path), now(), MOST_DATA, || self.left().map(drop))?;
        restored.record();
        (*all, *keep) = (restored, Some(kept));
        Ok(())
    }

    /// Does this with the sessions, and writes into their file what happened. With `must`, a write that fails is an error.
    fn sessions<T>(&self, must: bool, run: impl FnOnce(&mut Sessions<Arc<Map>>) -> T) -> Result<T, Error> {
        let mut all = lock(&self.visitors.sessions);
        let out = run(&mut all);
        let changes = all.changes();
        if let Some(keep) = lock(&self.visitors.keep).as_mut() {
            // After a write that failed, a sign-out that is tried again changes nothing in memory and still has to reach the file.
            if !changes.is_empty() || must && keep.file.is_none() {
                let wrote = keep.add(&mut all, changes);
                if must {
                    wrote?;
                }
            }
        }
        Ok(out)
    }

    /// Is this the file of the sessions, or one beside it? No visitor gets one of these.
    pub(crate) fn of_sessions(&self, path: &Path) -> bool {
        self.visitors.file.get().is_some_and(|file| kept::ENDS.iter().any(|end| paths::key(path) == paths::key(&kept::beside(file, end))))
    }

    pub fn secure(&self, name: &str, args: &[Value]) -> Result<Value, Error> {
        match name {
            "random_token" => tanda_secure::token().map(Value::str).map_err(trouble),
            "random_bytes" => {
                let size = number(args, 0)?;
                if !(0..=MOST_RANDOM).contains(&size) {
                    return Err(Error::new("R001", format!("random_bytes gives 0 to {MOST_RANDOM} bytes, and not {size}")));
                }
                tanda_secure::random(size as usize).map(|bytes| Value::Bytes(Arc::new(bytes))).map_err(trouble)
            }
            "password_hash" => tanda_secure::hash_password(text(args, 0)?).map(Value::str).map_err(trouble),
            "password_check" => tanda_secure::check_password(text(args, 0)?, text(args, 1)?).map(Value::Bool).map_err(trouble),
            "hmac_sha256" => {
                let key = text(args, 0)?;
                if key.is_empty() {
                    return Err(Error::new("R001", "the key is empty, so everybody has it"));
                }
                let code = tanda_secure::hmac_sha256(key.as_bytes(), text(args, 1)?.as_bytes());
                Ok(Value::str(code.iter().map(|b| format!("{b:02x}")).collect::<String>()))
            }
            "same_secret" => Ok(Value::Bool(tanda_secure::same(text(args, 0)?.as_bytes(), text(args, 1)?.as_bytes()))),
            "session_start" => {
                let Some(Value::Map(data)) = args.get(2) else { return Err(wrong()) };
                let seconds = number(args, 3)?;
                if !(1..=LONGEST as i64).contains(&seconds) {
                    return Err(Error::new("R001", format!("a session lasts 1 to {LONGEST} seconds without use, and not {seconds}")));
                }
                self.small(data)?;
                let before = brought(args)?;
                let start = self.sessions(true, |all| all.start(before.as_deref(), data.clone(), seconds as u64, now()))?;
                with_session(args, Some(&start.map_err(trouble)?))
            }
            "session" => {
                let Some(token) = brought(args)? else { return Ok(Value::None) };
                // Who only looks is answered also when the file cannot be written.
                let data = self.sessions(false, |all| all.get(&token, now()))?;
                Ok(data.map_or(Value::None, |data| Value::some(Value::Map(data))))
            }
            "session_end" => {
                if let Some(token) = brought(args)? {
                    self.sessions(true, |all| all.end(&token))?;
                }
                with_session(args, None)
            }
            "rate_limit" => {
                let (times, seconds) = (number(args, 1)?, number(args, 2)?);
                let Some(times) = u32::try_from(times).ok().filter(|&n| n > 0) else {
                    return Err(Error::new("R001", format!("rate_limit allows a number of times from 1 on, and not {times}")));
                };
                if seconds < 1 {
                    return Err(Error::new("R001", format!("rate_limit counts over 1 second or more, and not {seconds}")));
                }
                let now = self.start.elapsed().as_secs_f64();
                Ok(Value::Bool(lock(&self.visitors.limits).take(text(args, 0)?, times, seconds as f64, now)))
            }
            _ => Err(wrong()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Options;
    use std::fs::File;
    use tanda_core::Host;
    use tanda_core::{Effect, Need};

    /// A server that writes its sessions into the file `s` of this folder.
    fn server(root: &std::path::Path) -> LocalHost {
        let host = LocalHost::new(Options { root: root.into(), ..Options::default() }).unwrap();
        host.declare(&[Need { effect: Effect::Write, scope: vec![] }]).unwrap();
        host.session_file("s").unwrap();
        host
    }

    #[test]
    fn a_sign_out_that_could_not_be_written_is_written_when_it_is_tried_again() {
        let dir = tempfile::tempdir().unwrap();
        let host = server(dir.path());
        let token = host.sessions(true, |all| all.start(None, Arc::default(), 600, now())).unwrap().unwrap();
        // The disk takes nothing.
        let read_only = File::open(dir.path().join("s")).unwrap();
        lock(&host.visitors.keep).as_mut().unwrap().file = Some(read_only);
        assert!(host.sessions(true, |all| all.end(&token)).is_err());
        // The visitor tries again, and is told that it worked.
        host.sessions(true, |all| all.end(&token)).unwrap();
        drop(host);
        let host = server(dir.path());
        assert!(host.sessions(false, |all| all.get(&token, now())).unwrap().is_none(), "signed out, and back after the restart");
    }
}
