//! Parts of a page: those that come later, while the rest of the page is there, and those that are kept for the next visitors.
//!
//! While the handler of a page runs, `later` leaves a place in it, between two comments, and the function that makes the part waits here.
//! The server sends the page with these places, then runs one function after the other, and sends what each gives behind the page as a
//! `<template>`. The script of the page puts it into its place. Who cannot take it that way gets a page with all parts in it. Outside of
//! the handler of a page, `later` makes the part at once.
use crate::code::Closure;
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tanda_core::Value;
use tanda_web::request::{Request, Version};
use tanda_web::response::Response;

/// A part that is not made yet
pub struct Waiting {
    pub number: u64,
    pub make: Value,
}

/// The parts of the page that is being made
#[derive(Default)]
pub struct Later {
    /// A page is being made.
    open: bool,
    /// So many `html_cached` run right now.
    held: usize,
    next: u64,
    waiting: VecDeque<Waiting>,
}

impl Later {
    /// From here on until `close`, parts may wait.
    pub fn open(&mut self, open: bool) {
        *self = Later { open, held: 0, next: self.next, waiting: VecDeque::new() };
    }

    /// Gives the parts that wait since `open`.
    pub fn close(&mut self) -> VecDeque<Waiting> {
        self.open = false;
        std::mem::take(&mut self.waiting)
    }

    pub fn hold(&mut self) {
        self.held += 1;
    }
    pub fn go_on(&mut self) {
        self.held = self.held.saturating_sub(1);
    }

    /// The place of this part, with what stands there until it comes. None when it has to be made at once.
    pub fn place(&mut self, make: &Value, meanwhile: &Value) -> Option<Value> {
        if !self.open || self.held > 0 {
            return None;
        }
        let meanwhile = tanda_std::ssr::markup(meanwhile)?;
        self.next += 1;
        self.waiting.push_back(Waiting { number: self.next, make: make.clone() });
        let [begin, end] = marks(self.next);
        Some(tanda_std::ssr::from_markup([&begin, meanwhile, &end].concat()))
    }
}

/// No text of a visitor can have a comment in it, because `<` is escaped.
fn marks(number: u64) -> [String; 2] {
    [format!("<!--tanda-later {number}-->"), format!("<!--/tanda-later {number}-->")]
}

/// The bytes between which this part belongs, with its marks
pub fn find(page: &str, number: u64) -> Option<std::ops::Range<usize>> {
    let [begin, end] = marks(number);
    let from = page.find(&begin)?;
    let to = page[from..].find(&end)?;
    Some(from..from + to + end.len())
}

/// How a part is sent behind its page. None is one that could not be made: what stands there meanwhile stays, and the page is told.
pub fn template(number: u64, part: Option<&str>) -> String {
    let failed = if part.is_none() { " data-tanda-failed" } else { "" };
    format!("<template data-tanda-part=\"{number}\"{failed}>{}</template>", part.unwrap_or(""))
}

/// Calls of the function in this value: the function, and its arguments
pub fn call_of(make: &Value) -> Option<(u32, Vec<Value>)> {
    let Value::Func(any) = make else { return None };
    any.downcast_ref::<Closure>().map(|closure| (closure.func, closure.captures.clone()))
}

/// Who asks with this in the address has no JavaScript, and gets the whole page at once.
pub const WHOLE: &str = "tanda-whole";

/// Can the visitor who sent this take parts of a page later?
pub fn may_wait(request: &Request) -> bool {
    request.version == Version::Http11 && !request.query.iter().any(|(name, _)| name == WHOLE)
}

/// A browser without JavaScript asks again, for the whole page.
pub fn without_script(target: &str) -> String {
    let sign = if target.contains('?') { '&' } else { '?' };
    let address = tanda_std::ssr::escaped(&format!("{target}{sign}{WHOLE}=1"));
    format!("<noscript><meta http-equiv=\"refresh\" content=\"0;url={address}\"></noscript>")
}

/// Is this a page that has the script which puts parts into their places?
pub fn fits(response: &Response) -> bool {
    response.status != 304
        && response.header("content-type").is_some_and(|kind| kind.starts_with("text/html"))
        && end_of_body(&response.body).is_some_and(|end| {
            let script = tanda_std::ssr::page_js().as_bytes();
            // It stands right before the end, and perhaps the one of `--watch` behind it.
            let from = end.saturating_sub(script.len() + 200);
            response.body[from..end].windows(script.len()).any(|part| part == script)
        })
}

pub fn end_of_body(page: &[u8]) -> Option<usize> {
    page.windows(7).rposition(|part| part.eq_ignore_ascii_case(b"</body>"))
}

const MOST_PARTS: usize = 10_000;
const MOST_BYTES: usize = 64 << 20;

struct Kept {
    until: Instant,
    part: Value,
    bytes: usize,
}

/// What `html_cached` keeps. It ends with the program.
#[derive(Default)]
pub struct Cache {
    parts: HashMap<Arc<str>, Kept>,
    bytes: usize,
}

impl Cache {
    pub fn get(&mut self, key: &Value) -> Option<Value> {
        let Value::Str(key) = key else { return None };
        self.parts.get(&**key).filter(|kept| kept.until > Instant::now()).map(|kept| kept.part.clone())
    }

    pub fn put(&mut self, key: &Value, seconds: &Value, part: &Value) {
        let (Value::Str(key), Value::Float(seconds), Some(text)) = (key, seconds, tanda_std::ssr::markup(part)) else { return };
        let now = Instant::now();
        self.forget_text(key);
        let until = Duration::try_from_secs_f64(*seconds).ok().filter(|d| !d.is_zero()).and_then(|d| now.checked_add(d));
        let bytes = key.len() + text.len();
        let (Some(until), true) = (until, bytes <= MOST_BYTES) else { return };
        if self.parts.len() >= MOST_PARTS || self.bytes + bytes > MOST_BYTES {
            self.parts.retain(|_, kept| kept.until > now);
            self.bytes = self.parts.iter().map(|(_, kept)| kept.bytes).sum();
            // Too much of it is still good. To begin again costs less than to know which one was used last.
            if self.parts.len() >= MOST_PARTS || self.bytes + bytes > MOST_BYTES {
                self.parts.clear();
                self.bytes = 0;
            }
        }
        self.bytes += bytes;
        self.parts.insert(Arc::from(&**key), Kept { until, part: part.clone(), bytes });
    }

    pub fn forget(&mut self, key: &Value) {
        if let Value::Str(key) = key {
            self.forget_text(key);
        }
    }

    fn forget_text(&mut self, key: &str) {
        if let Some(kept) = self.parts.remove(key) {
            self.bytes -= kept.bytes;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn part(text: &str) -> Value {
        tanda_std::ssr::from_markup(text.into())
    }

    #[test]
    fn the_cache_never_grows_past_its_limit() {
        let mut cache = Cache::default();
        let big = part(&"x".repeat(MOST_BYTES / 4));
        for i in 0..20 {
            cache.put(&Value::str(format!("{i}")), &Value::Float(60.0), &big);
            assert!(cache.bytes <= MOST_BYTES && cache.bytes == cache.parts.values().map(|kept| kept.bytes).sum::<usize>());
            assert!(cache.get(&Value::str(format!("{i}"))).is_some());
        }
        for i in 0..MOST_PARTS + 5 {
            cache.put(&Value::str(format!("small {i}")), &Value::Float(60.0), &part("a"));
        }
        assert!(cache.parts.len() <= MOST_PARTS);
        // The same key is there once, and more than the limit not at all.
        cache.put(&Value::str("a"), &Value::Float(60.0), &part("1"));
        let before = cache.bytes;
        cache.put(&Value::str("a"), &Value::Float(60.0), &part("2"));
        assert_eq!((cache.bytes, cache.get(&Value::str("a")) == Some(part("2"))), (before, true));
        cache.put(&Value::str("a"), &Value::Float(60.0), &part(&"x".repeat(MOST_BYTES)));
        assert!(cache.get(&Value::str("a")).is_none());
    }

    #[test]
    fn what_is_too_old_is_not_given() {
        let mut cache = Cache::default();
        for seconds in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            cache.put(&Value::str("a"), &Value::Float(seconds), &part("1"));
            assert!(cache.get(&Value::str("a")).is_none(), "{seconds}");
        }
        cache.put(&Value::str("a"), &Value::Float(0.02), &part("1"));
        assert!(cache.get(&Value::str("a")).is_some());
        std::thread::sleep(Duration::from_millis(30));
        assert!(cache.get(&Value::str("a")).is_none());
    }
}
