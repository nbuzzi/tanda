//! A connection for `tanda test`: what the test writes is there for the test, and never for anybody else.
use super::{Address, Pg};
use crate::{Ask, Connection, Going};
use std::sync::Arc;
use tanda_core::{Error, Type, Value};

/// Everything stands in a transaction that is never written. A statement of its own gets a savepoint, because after an error
/// PostgreSQL takes nothing more in a transaction.
pub struct Trial {
    pg: Pg,
    /// The transactions of the program that are open
    depth: usize,
}

impl Trial {
    pub fn open(address: &Arc<Address>, roots: Option<&[u8]>, going: Going) -> Result<Trial, Error> {
        let mut pg = Pg::open(address, roots, false, going)?;
        pg.begin(0, going)?;
        Ok(Trial { pg, depth: 0 })
    }

    fn alone<T>(&mut self, going: Going, work: impl FnOnce(&mut Pg) -> Result<T, Error>) -> Result<T, Error> {
        if self.depth > 0 {
            return work(&mut self.pg);
        }
        self.pg.begin(1, going)?;
        let done = work(&mut self.pg).and_then(|done| self.pg.commit(1, going).map(|()| done));
        done.inspect_err(|_| drop(self.pg.rollback(1)))
    }
}

impl Connection for Trial {
    fn query(&mut self, ask: &Ask, ty: &Type) -> Result<Value, Error> {
        self.alone(ask.going, |pg| pg.query(ask, ty))
    }
    fn one(&mut self, ask: &Ask, ty: &Type) -> Result<Value, Error> {
        self.alone(ask.going, |pg| pg.one(ask, ty))
    }
    fn run(&mut self, ask: &Ask) -> Result<i64, Error> {
        self.alone(ask.going, |pg| pg.run(ask))
    }
    fn batch(&mut self, ask: &Ask, items: &[Value]) -> Result<i64, Error> {
        self.pg.batch(ask, items)
    }
    fn many(&mut self, ask: &Ask, types: &[Type]) -> Result<Vec<Value>, Error> {
        self.alone(ask.going, |pg| pg.many(ask, types))
    }
    fn begin(&mut self, depth: usize, going: Going) -> Result<(), Error> {
        self.pg.begin(depth + 1, going)?;
        self.depth = depth + 1;
        Ok(())
    }
    fn commit(&mut self, depth: usize, going: Going) -> Result<(), Error> {
        self.pg.commit(depth + 1, going)?;
        self.depth = depth;
        Ok(())
    }
    fn rollback(&mut self, depth: usize) -> Result<(), Error> {
        self.depth = depth;
        self.pg.rollback(depth + 1)
    }
    fn open(&mut self, ask: &Ask, id: u64) -> Result<(), Error> {
        self.alone(ask.going, |pg| Connection::open(pg, ask, id))
    }
    fn next(&mut self, id: u64, ty: &Type, going: Going) -> Result<Option<Value>, Error> {
        self.pg.next(id, ty, going)
    }
    fn shut(&mut self, id: u64) {
        self.pg.shut(id);
    }
    fn changed(&mut self) -> u64 {
        self.pg.changed()
    }
    fn call(&mut self, name: &str, args: &[&str], going: Going) -> Result<String, Error> {
        self.alone(going, |pg| pg.call(name, args, going))
    }
    fn is_good(&self) -> bool {
        self.depth == 0 && self.pg.goes()
    }
}
