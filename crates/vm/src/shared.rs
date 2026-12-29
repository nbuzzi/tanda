//! `Shared`: one value that all who have it read and change, such as the state of a server.
//!
//! The machine runs one thing after the other wherever a program changes one: requests are served one at a time, and a `par_map` whose
//! function uses a `Shared` takes one item after the other. So there is nothing to wait for, and what a program does with it is the same
//! each time. The lock is only there because values can go to other threads.
use crate::code::Closure;
use crate::exec::Vm;
use crate::values::{error, fault, too_large, weight, Fault};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use tanda_core::open::Kind;
use tanda_core::value::{Blob, Key, Map};
use tanda_core::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SharedOp {
    New,
    Get,
    Set,
    Update,
    Change,
    Push,
    Put,
    Find,
    Remove,
    UpdateAt,
}

impl SharedOp {
    pub fn of(name: &str) -> Option<SharedOp> {
        Some(match name {
            "shared" => SharedOp::New,
            "shared.get" => SharedOp::Get,
            "shared.set" => SharedOp::Set,
            "shared.update" => SharedOp::Update,
            "shared.change" => SharedOp::Change,
            "shared.push" => SharedOp::Push,
            "shared.put" => SharedOp::Put,
            "shared.find" => SharedOp::Find,
            "shared.remove" => SharedOp::Remove,
            "shared.update_at" => SharedOp::UpdateAt,
            _ => return None,
        })
    }
    pub fn args(self) -> usize {
        match self {
            SharedOp::New | SharedOp::Get => 1,
            SharedOp::Set | SharedOp::Update | SharedOp::Change | SharedOp::Push | SharedOp::Find | SharedOp::Remove => 2,
            SharedOp::Put => 3,
            SharedOp::UpdateAt => 4,
        }
    }
    /// Does it call a function of the program?
    pub fn calls(self) -> bool {
        matches!(self, SharedOp::Update | SharedOp::Change | SharedOp::UpdateAt)
    }
}

/// The most arguments that one of them has
pub const ARGS: usize = 4;

struct Cell {
    value: Mutex<Value>,
    /// A function is making its next value.
    busy: AtomicBool,
}

impl Cell {
    fn value(&self) -> MutexGuard<'_, Value> {
        self.value.lock().unwrap_or_else(PoisonError::into_inner)
    }
    /// To change it. Not while a function makes the next value: that one would win, and this change would be lost without a word.
    fn change(&self) -> Result<MutexGuard<'_, Value>, Fault> {
        if self.busy.load(Ordering::Acquire) {
            return Err(busy());
        }
        Ok(self.value())
    }
    fn begin(&self) -> Result<Busy<'_>, Fault> {
        if self.busy.swap(true, Ordering::AcqRel) {
            return Err(busy());
        }
        Ok(Busy(self))
    }
}

struct Busy<'a>(&'a Cell);

impl Drop for Busy<'_> {
    fn drop(&mut self) {
        self.0.busy.store(false, Ordering::Release);
    }
}

fn busy() -> Fault {
    error("R010", "this Shared is being updated already: the function that makes its next value cannot change it too")
}

fn map(value: &mut Value) -> Result<&mut Map, Fault> {
    if let Value::Map(map) = value {
        Ok(Arc::make_mut(map))
    } else {
        Err(fault("a map"))
    }
}

/// What a change copies first, because somebody else still has the value as it was.
fn copied(value: &Value) -> usize {
    match value {
        Value::List(items) if Arc::strong_count(items) > 1 => weight(value),
        Value::Map(map) if Arc::strong_count(map) > 1 => weight(value),
        _ => 0,
    }
}

impl Vm<'_> {
    pub(crate) fn shared(&mut self, stack: &mut Vec<Value>, base: usize, what: SharedOp, args: [Value; ARGS]) -> Result<Value, Fault> {
        let [first, a, b, c] = args;
        if what == SharedOp::New {
            let kind = Kind::of("Shared").ok_or_else(|| fault("Shared"))?;
            let cell = Cell { value: Mutex::new(first), busy: AtomicBool::new(false) };
            return Ok(Value::Data(kind, Arc::new(Blob { inside: Box::new(cell), bytes: 0 })));
        }
        let Value::Data(_, blob) = &first else { return Err(fault("a Shared")) };
        let Some(cell) = blob.inside.downcast_ref::<Cell>() else { return Err(fault("a Shared")) };
        let most = self.limits.items;
        Ok(match what {
            SharedOp::New | SharedOp::Get => cell.value().clone(),
            SharedOp::Set => {
                // What was there goes after the lock.
                let _old = std::mem::replace(&mut *cell.change()?, a);
                Value::Unit
            }
            SharedOp::Push => {
                let mut value = cell.change()?;
                self.hurry(copied(&value));
                let Value::List(items) = &mut *value else { return Err(fault("a list")) };
                if items.len() >= most {
                    return Err(too_large(most));
                }
                Arc::make_mut(items).push(a);
                Value::Unit
            }
            SharedOp::Put => {
                let mut value = cell.change()?;
                self.hurry(copied(&value));
                put(&mut value, Key(a), b, most)?;
                Value::Unit
            }
            SharedOp::Find => match &*cell.value() {
                Value::Map(map) => Value::option(map.get(&Key(a)).cloned()),
                _ => return Err(fault("a map")),
            },
            SharedOp::Remove => {
                let mut value = cell.change()?;
                // Everything behind it moves.
                self.hurry(copied(&value) + weight(&value));
                Value::option(map(&mut value)?.shift_remove(&Key(a)))
            }
            SharedOp::Update => {
                let _busy = cell.begin()?;
                let old = cell.value().clone();
                let new = self.within(stack, base, &a, old)?;
                let _old = std::mem::replace(&mut *cell.value(), new.clone());
                new
            }
            SharedOp::Change => {
                let _busy = cell.begin()?;
                let old = cell.value().clone();
                let made = self.within(stack, base, &a, old)?;
                let Value::Tuple(pair) = made else { return Err(fault("a tuple")) };
                let pair = Arc::try_unwrap(pair).unwrap_or_else(|pair| (*pair).clone());
                let [new, more] = <[Value; 2]>::try_from(pair).map_err(|_| fault("a tuple of two"))?;
                let _old = std::mem::replace(&mut *cell.value(), new);
                more
            }
            SharedOp::UpdateAt => {
                let _busy = cell.begin()?;
                let key = Key(a);
                let old = match &*cell.value() {
                    Value::Map(map) => map.get(&key).cloned().unwrap_or(b),
                    _ => return Err(fault("a map")),
                };
                let new = self.within(stack, base, &c, old)?;
                let mut value = cell.value();
                self.hurry(copied(&value));
                put(&mut value, key, new.clone(), most)?;
                new
            }
        })
    }

    /// Calls a function of the program, in a run of its own.
    fn within(&mut self, stack: &mut Vec<Value>, base: usize, f: &Value, arg: Value) -> Result<Value, Fault> {
        let Value::Func(f) = f else { return Err(fault("a function")) };
        let Some(f) = f.downcast_ref::<Closure>() else { return Err(fault("a function")) };
        if self.maps == 0 {
            return Err(error("R009", format!("more than {} functions that update a Shared inside of each other", crate::MAX_MAPS)));
        }
        self.maps -= 1;
        let result = self.invoke(stack, base, f, arg);
        self.maps += 1;
        result
    }
}

fn put(value: &mut Value, key: Key, new: Value, most: usize) -> Result<(), Fault> {
    let map = map(value)?;
    if map.len() >= most && !map.contains_key(&key) {
        return Err(too_large(most));
    }
    map.insert(key, new);
    Ok(())
}
