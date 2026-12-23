//! The part of the runtime that is the contract: cells of the context, steps, places, words.
use crate::context::{Context, Limits, Tables};
use crate::{abi, limits};
use std::mem::offset_of;
use tanda_core::{Change, Error, Host, Need, Span, Type, Value};
use tanda_ir::{context, interp, text, Place};

struct Nobody;
impl Host for Nobody {
    fn call(&self, name: &str, _: &[Value], _: &[Type]) -> Result<Value, Error> {
        Err(Error::new("R011", name))
    }
    fn declare(&self, _: &[Need]) -> Result<(), Error> {
        Ok(())
    }
    fn savepoint(&self) -> usize {
        3
    }
    fn rollback(&self, _: usize) -> Result<(), Error> {
        Ok(())
    }
    fn commit(&self) -> Result<Vec<Change>, Error> {
        Ok(vec![])
    }
    fn print(&self, _: &str) {}
}

fn limited(steps: u64) -> Limits {
    Limits { seconds: 60, items: 100, depth: 10, bytes: 1000, steps }
}

#[test]
fn cells_are_where_the_ir_looks() {
    assert_eq!(offset_of!(Context, out) as i32, context::OUT);
    assert_eq!(offset_of!(Context, fuel) as i32, context::FUEL);
    assert_eq!(offset_of!(Context, room) as i32, context::ROOM);
    assert_eq!(offset_of!(Context, place) as i32, context::PLACE);
    assert_eq!(offset_of!(Context, rest), context::SIZE);
}

/// However the steps come, in ones, in lots, from the fuel or from behind it, exactly the limit can be taken.
#[test]
fn steps_are_exact() {
    let tables = Tables::default();
    for limit in [0, 1, 5, limits::MARK - 1, limits::MARK, limits::MARK + 1, 3 * limits::MARK + 7, u64::MAX] {
        for size in [0, 1, 3, 1000, limits::MARK, 2 * limits::MARK + 1] {
            let limits = limited(limit);
            let mut c = Context::new(&limits, &tables, &Nobody);
            let mut taken = 0;
            for turn in 0..200_000 {
                limits::hurry(&mut c, turn % 5);
                assert_eq!(c.used(), taken);
                let done = limits::pay(&mut c, size);
                if taken + size > limit {
                    assert_eq!(done.unwrap_err(), Error::new("R009", format!("more than {limit} steps")));
                    assert_eq!(c.used(), limit);
                    break;
                }
                done.unwrap();
                taken += size;
                if size == 0 || limit == u64::MAX && turn > 1000 {
                    break;
                }
            }
        }
    }
}

#[test]
fn the_clock_is_seen() {
    let (limits, tables) = (Limits { seconds: 0, ..limited(u64::MAX) }, Tables::default());
    let mut c = Context::new(&limits, &tables, &Nobody);
    // Nobody looks while there is fuel.
    limits::pay(&mut c, limits::MARK).unwrap();
    assert_eq!(limits::pay(&mut c, 1).unwrap_err().msg, "it took more than 0 s");
}

/// Generated code, here in the interpreter of the IR, with the functions that exist.
#[test]
fn the_interpreter_runs_with_it() {
    let source = "
        door @f
        rt @more(i64) fails limits
        rt @fail_int(i64, i64, i64)
        rt @fail_deep()
        rt @try_begin() -> (i64)
        func @f(%a: i64, %n: i64) -> (i64) fails {
        ^entry:
          %one = iconst 1
          %deep = enter
          br %deep, ^deep, ^open
        ^open:
          %save = callrt @try_begin()
          leave
          %short = step %n
          br %short, ^more, ^on
        ^more cold:
          %over = callrt @more(%n)
          br %over, ^out, ^on
        ^on:
          %x, %wrong = iadd.o %a, %save
          br %wrong, ^bad, ^good
        ^good:
          ret %x
        ^bad cold:
          %zero = iconst 0
          callrt @fail_int(%zero, %a, %save)
          jump ^out
        ^deep cold:
          callrt @fail_deep()
          jump ^out
        ^out cold:
          place 5..9
          fail
        }";
    let module = text::parse(source).unwrap();
    tanda_ir::verify::verify(&module).unwrap();
    for r in &module.runtime {
        assert_eq!(abi::declare(&r.name).as_ref(), Some(r));
    }
    let program = interp::load(&module, &abi::address).unwrap();
    let tables = Tables::default();
    let run = |limits: Limits, a: i64, n: u64| {
        let mut c = Context::new(&limits, &tables, &Nobody);
        // SAFETY: the module only uses the functions above.
        let end = unsafe { program.run(std::ptr::from_mut(&mut c).cast(), 0, &[a as u64, n], &mut 1000) }.unwrap();
        match end {
            interp::Outcome::Done(results) => Ok((results[0] as i64, c.used())),
            interp::Outcome::Failed => {
                let error = c.take_error();
                assert_eq!(error.span, Some(Span::new(5, 9)));
                Err(error.to_string())
            }
        }
    };
    assert_eq!(run(limited(1_000_000), 4, 900_000), Ok((7, 900_000)));
    assert_eq!(run(limited(899_999), 4, 900_000), Err("R009 more than 899999 steps".into()));
    assert_eq!(run(limited(9), i64::MAX, 1), Err(format!("R001 {} + 3 does not fit in Int", i64::MAX)));
    assert_eq!(run(Limits { depth: 0, ..limited(9) }, 1, 1), Err("R009 more than 0 calls inside of each other".into()));
}

#[test]
fn an_error_keeps_the_place_that_it_has() {
    let (limits, tables) = (limited(1), Tables::default());
    let mut c = Context::new(&limits, &tables, &Nobody);
    let mut error = Error::new("R010", "x");
    error.span = Some(Span::new(0, 0));
    assert_eq!(c.raise(error.clone()), 1);
    assert_eq!(Place::from_cell(c.place), Some(Place::default()));
    assert_eq!(c.take_error(), error);
    c.raise(Error::new("R010", "x"));
    assert_eq!(c.place, 0);
}
