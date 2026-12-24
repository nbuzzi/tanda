//! What every kind of thing that stays open has in common.
use super::*;
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};

struct Counts(Arc<AtomicUsize>);
impl Thing for Counts {
    fn close(&self) {
        self.0.fetch_add(1, SeqCst);
    }
}

#[test]
fn what_is_open_is_closed_with_the_run() {
    let closed = Arc::new(AtomicUsize::new(0));
    let count = || closed.load(SeqCst);
    let open = |p: &Project| p.host.keep("Tcp", Counts(closed.clone()));
    let close = |p: &Project, value: &Value| p.host.call("open.close", std::slice::from_ref(value), &[]);

    let mut p = Project::new(&[]);
    let first = open(&p).unwrap();
    open(&p).unwrap();
    // A `try` takes back changes of files, and what is open stays open.
    p.host.rollback(p.host.savepoint()).unwrap();
    assert_eq!(count(), 0);
    close(&p, &first).unwrap();
    close(&p, &first).unwrap();
    assert_eq!(count(), 1);
    p.commit();
    assert_eq!(count(), 2, "at the end");

    p.again(|_| {});
    open(&p).unwrap();
    p.host.stop().unwrap();
    assert_eq!(count(), 3, "after an error");
    assert_eq!(open(&p).unwrap_err().to_string(), "R009 stopped");
    assert_eq!((count(), p.host.open.len()), (4, 0));

    p.again(|o| o.plan = true);
    open(&p).unwrap();
    p.commit();
    assert_eq!(count(), 5, "after a plan");
    open(&p).unwrap();
    drop(p);
    assert_eq!(count(), 6, "without an end");

    let p = Project::new(&[]);
    open(&p).unwrap();
    p.ok("save", &[]);
    assert_eq!(count(), 6, "a save closes nothing");
    p.host.take_back().unwrap();
    assert_eq!(count(), 7, "after an error");
}

#[test]
fn a_run_has_a_limit_of_open_things() {
    let p = Project::new(&[]);
    let open = || p.host.keep("Udp", Counts(Arc::default()));
    let all: Vec<Value> = (0..MAX_OPEN).map(|_| open().unwrap()).collect();
    assert_eq!(open().unwrap_err().code, "R009");
    p.host.call("open.close", &all[..1], &[]).unwrap();
    open().unwrap();
}
