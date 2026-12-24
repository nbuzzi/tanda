//! Steps, the clock, errors, `try`, and running out of memory
use super::*;
use std::sync::Arc;

#[test]
fn steps_end_where_they_should() {
    Plan::new().test(Limits { steps: 40_000, ..Limits::default() }, |kit| {
        // As compiled code does it: takes one, and asks when there was none
        for _ in 0..40_000 {
            kit.context().left -= 1;
            if kit.context().left < 0 {
                assert_eq!(kit.rt("look", &[1, 1], &[]).a, 0);
            }
        }
        assert_eq!(kit.steps(), 40_000);
        kit.context().left -= 1;
        assert!(kit.context().left < 0);
        kit.fails("look", &[1, 1], &[], "R009 more than 40000 steps");
        assert_eq!(kit.steps(), 40_000);
    });
}

#[test]
fn many_steps_at_once() {
    Plan::new().test(Limits { steps: 1_000_000, ..Limits::default() }, |kit| {
        kit.context().left -= 900_000;
        assert_eq!(kit.rt("look", &[900_000, 1], &[]).a, 0);
        assert_eq!(kit.steps(), 900_000);
        // What does not count only brings the clock nearer.
        kit.context().left -= 1;
        let _ = kit.rt("look", &[1, 1], &[]);
        let before = kit.context().left;
        kit.run.rt().hurry(5000);
        assert_eq!((before - kit.context().left, kit.steps()), (5000, 900_001));
        kit.context().left -= 200_000;
        kit.fails("look", &[200_000, 1], &[], "R009 more than 1000000 steps");
    });
}

#[test]
fn time_and_depth() {
    Plan::new().test(Limits { seconds: 0, depth: 12, ..Limits::default() }, |kit| {
        assert_eq!(kit.context().depth, 12);
        while kit.context().left >= 0 {
            kit.context().left -= 1000;
        }
        kit.fails("look", &[1000, 1], &[], "R009 it took more than 0 s");
        kit.fails("too_deep", &[1], &[], "R009 more than 12 calls inside of each other");
    });
}

#[test]
fn errors() {
    let mut plan = Plan::new();
    let (text, list) = (plan.ty("Str"), plan.ty("[Str]"));
    let checks = [
        plan.check("R006", "requires of f does not hold", None, false),
        plan.check("R005", "a == b", Some("[Str]"), false),
        plan.check("R005", "a == b", Some("Int"), true),
        plan.check("R005", "ok", None, true),
    ];
    plan.test(Limits::default(), |kit| {
        let (min, one) = (i64::MIN as u64, (-1i64) as u64);
        kit.fails("fail_int", &[0, i64::MAX as u64, 1, 1], &[], "R001 9223372036854775807 + 1 does not fit in Int");
        kit.fails("fail_int", &[1, min, 1, 1], &[], "R001 -9223372036854775808 - 1 does not fit in Int");
        kit.fails("fail_int", &[2, min, one, 1], &[], "R001 -9223372036854775808 * -1 does not fit in Int");
        kit.fails("fail_int", &[3, min, one, 1], &[], "R001 -9223372036854775808 / -1 does not fit in Int");
        kit.fails("fail_int", &[3, 5, 0, 1], &[], "R001 5 / 0: division by zero");
        kit.fails("fail_int", &[4, 5, 0, 1], &[], "R001 5 % 0: division by zero");
        kit.fails("fail_none", &[1], &[], "R008 there is no value here, it is None");
        kit.fails("fail_index", &[one, 0, 1], &[], "R002 no item -1 in a list of 0");
        let (word, words) = (kit.text("broken"), kit.one("[Str]", strs(&["a", "b"])));
        kit.fails("fail_text", &[word, 1], &[], "R008 broken");
        kit.fails("fail_err", &[text.into(), 1], &[word], "R008 broken");
        kit.fails("fail_err", &[list.into(), 1], &[words], "R008 [\"a\",\"b\"]");
        kit.fails("fail_check", &[checks[0], 1], &[], "R006 requires of f does not hold");
        let sides = "R005 assert a == b: left is [\"a\", \"b\"], right is [\"a\", \"b\"]";
        kit.fails("fail_check", &[checks[1], 1], &[words, words], sides);
        kit.fails("fail_check", &[checks[2], 1], &[1, 2, word], "R005 broken (assert a == b: left is 1, right is 2)");
        kit.fails("fail_check", &[checks[3], 1], &[word], "R005 broken (assert ok)");
        [word, words].into_iter().for_each(|t| kit.free(t));
    });
}

#[test]
fn catching() {
    Plan::new().test(Limits::default(), |kit| {
        assert_eq!(kit.rt("savepoint", &[], &[]).a, 7);
        assert_eq!(kit.rt("fail_none", &[1], &[]).a, 1);
        let caught = kit.rt("catch", &[7], &[]);
        assert_eq!(caught.a, 0);
        assert_eq!(kit.take("Str", &[caught.b]), Value::str("there is no value here, it is None"));
        assert_eq!(kit.said(), ["back to 7"]);
        // This one goes on.
        assert_eq!(kit.rt("too_deep", &[1], &[]).a, 1);
        assert_eq!(kit.rt("catch", &[7], &[]), Pair { a: 1, b: 0 });
        assert_eq!(kit.error(), "R009 more than 1000 calls inside of each other @3");
        assert!(kit.said().is_empty());
    });
}

/// A mistake of ours is an error and not the end of the process.
#[test]
fn panics_stay_inside() {
    let mut plan = Plan::new();
    plan.builtin("list.len", &["[Int]"], "Int");
    plan.test(Limits::default(), |kit| {
        assert_eq!(kit.rt("fail_int", &[9, 1, 1, 1], &[]).a, 1);
        assert_eq!(kit.error(), "R009 error inside of tanda: index out of bounds: the len is 5 but the index is 9 ");
        assert_eq!(kit.rt("call", &[55, 1], &[]).a, 1);
        assert!(kit.error().starts_with("R009 error inside of tanda: "));
    });
}

/// Does many things, and frees everything also when something fails.
fn busy(kit: &mut Kit, sort: u64, set: u64) -> Result<(), ()> {
    fn ok(pair: Pair) -> Result<u64, ()> {
        if pair.a == 0 {
            Ok(pair.b)
        } else {
            Err(())
        }
    }
    let words = strs(&["zebra", "a much longer text than the others", "apple"]);
    let ty = kit.ty("[Str]");
    let list = kit.rt_ref().words_of(ty, &words).map_err(|_| ())?[0];
    let sorted = ok(kit.rt("call", &[sort, 1], &[list])).map(|_| kit.area()[0]);
    kit.free(list);
    let grown = ok(kit.rt("list_room", &[sorted?, 9, 1], &[]))?;
    let shared = {
        kit.keep(grown);
        ok(kit.rt("list_extend", &[grown, grown, 1], &[]))
    };
    kit.free(grown);
    kit.free(shared?);
    let map = kit.ty("{Str: [Str]}");
    let empty = Value::Map(Arc::default());
    let place = kit.rt_ref().words_of(map, &empty).map_err(|_| ())?[0];
    let ty = kit.ty("(Str, [Str])");
    let args = kit.rt_ref().words_of(ty, &Value::Tuple(Arc::new(vec![Value::str("key"), words])));
    let Ok(args) = args else {
        kit.free(place);
        return Err(());
    };
    let done = kit.rt("change", &[set, 1, 1], &[place, args[0], args[1]]);
    let place = kit.area()[0];
    kit.free(place);
    args.iter().for_each(|w| kit.free(*w));
    ok(done).map(|_| ())
}

#[test]
fn memory_ends_at_every_request() {
    for fail_at in 1.. {
        let mut plan = Plan::new();
        plan.ty("(Str, [Str])");
        let sort = plan.builtin("list.sort", &["[Str]"], "[Str]");
        let set = plan.call(What::Set(vec![tanda_layout::Step::Index], None), Some("{Str: [Str]}"), &["Str", "[Str]"], "()");
        let ended = std::cell::Cell::new(false);
        plan.test_with(Limits::default(), Checks { keep: true, fail_at: Some(fail_at) }, |kit| {
            ended.set(busy(kit, sort, set).is_ok());
            let error = kit.run.rt().take_error();
            assert!(error.is_none_or(|e| e.to_string() == "R009 there is no more memory"));
        });
        if ended.get() {
            assert!(fail_at > 12, "{fail_at} requests");
            return;
        }
    }
}

/// What has no status leaves everything at once. Here it unwinds, because Rust called it.
#[test]
fn functions_without_a_status_leave() {
    let mut plan = Plan::new();
    let text = plan.ty("Str");
    let list = plan.ty("[Int]");
    let block = plan.tables.types.list[list as usize].block.unwrap();
    let (module, host) = (plan.module(), Outside::default());
    let checks = Checks { keep: true, fail_at: Some(3) };
    let mut run = Run::new(&module, &plan.tables, &host, &Limits::default(), &checks);
    let context = run.context();
    let left = std::panic::catch_unwind(|| {
        let i = find("list_new").unwrap() as usize;
        let make = crate::FUNCTIONS[i];
        for _ in 0..5 {
            assert_ne!(unsafe { make(context, block.into(), 10, 0, 0, 0) }.a, 0);
        }
        unreachable!("it went on without memory")
    });
    assert!(left.unwrap_err().is::<crate::run::Left>());
    assert_eq!(run.end(1, text).0.unwrap_err().to_string(), "R009 there is no more memory");
}

#[test]
fn mistakes_with_memory_are_found() {
    let ends = |mistake: fn(&mut Run, u64)| {
        let plan = Plan::new();
        let (module, host) = (plan.module(), Outside::default());
        let checks = Checks { keep: true, fail_at: None };
        let mut run = Run::new(&module, &plan.tables, &host, &Limits::default(), &checks);
        let text = run.runtime().words_of(plan.tables.types.find(&Type::Str).unwrap(), &Value::str("some text")).unwrap()[0];
        mistake(&mut run, text);
        run.end(0, plan.tables.types.find(&Type::Unit).unwrap()).0.map_err(|e| e.msg)
    };
    let left = ends(|_, _| {}).unwrap_err();
    assert_eq!(left, "a mistake of tanda itself: 1 blocks with 41 bytes were not freed");
    let changed = ends(|run, p| unsafe {
        run.runtime().heap.release(p as *mut u8);
        heap::write(p as *mut u8, 32, b'X');
    });
    assert_eq!(changed.unwrap_err(), "a mistake of tanda itself: a block was changed after it was freed");
    assert!(ends(|run, p| unsafe { run.runtime().heap.release(p as *mut u8) }).is_ok());
}
