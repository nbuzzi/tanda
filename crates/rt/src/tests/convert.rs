//! Values there and back, of many types
use super::*;
use std::sync::Arc;
use tanda_core::types::{EnumType, Shape};
use tanda_core::value::{EnumValue, Key, Map, Record};

/// Numbers that look like chance and are the same in every run
struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 33) as usize % sides
    }

    fn ty(&mut self, depth: usize) -> Type {
        let simple = [Type::Unit, Type::Bool, Type::Int, Type::Float, Type::Str, Type::Bytes, Type::Range, Type::Json];
        if depth == 0 {
            return simple[self.roll(simple.len())].clone();
        }
        let some = |me: &mut Dice, n: usize| (0..n).map(|_| me.ty(depth - 1)).collect::<Vec<_>>();
        match self.roll(12) {
            0 | 1 => Type::List(Box::new(self.ty(depth - 1))),
            2 => Type::Map(Box::new([Type::Str, Type::Int, Type::Bool][self.roll(3)].clone()), Box::new(self.ty(depth - 1))),
            3 | 4 => Type::Option(Box::new(self.ty(depth - 1))),
            5 => Type::Result(Box::new(self.ty(depth - 1)), Box::new(self.ty(depth - 1))),
            6 | 7 => {
                // Often enough for a box
                let n = [1, 2, 3, 5, 20][self.roll(5)];
                Type::Tuple(some(self, n))
            }
            8 | 9 => {
                let n = self.roll(4);
                let fields = some(self, n).into_iter().enumerate().map(|(i, ty)| (Arc::from(format!("f{i}")), ty)).collect();
                Type::Record(Arc::new(Shape {
                    name: (n == 2).then(|| "Row".into()),
                    args: vec![],
                    fields,
                    defaults: Default::default(),
                    guard: Default::default(),
                }))
            }
            _ => {
                let variants = (0..1 + self.roll(4)).map(|i| {
                    let n = self.roll(3);
                    (Arc::from(format!("V{i}")), some(self, n))
                });
                Type::Enum(Arc::new(EnumType { name: "E".into(), args: vec![], interface: false, variants: variants.collect() }))
            }
        }
    }

    fn value(&mut self, ty: &Type) -> Value {
        match ty {
            Type::Bool => Value::Bool(self.roll(2) == 1),
            Type::Int => Value::Int([0, 1, -1, 7, i64::MIN, i64::MAX][self.roll(6)]),
            Type::Float => Value::Float([0.0, -0.0, 1.5, f64::NAN, -f64::NAN, f64::INFINITY][self.roll(6)]),
            Type::Str => Value::str(["", "a", "é", "a longer text", "日本"][self.roll(5)]),
            Type::Bytes => Value::Bytes(Arc::new([&[][..], &[0], &[200], &[1, 2, 3]][self.roll(4)].to_vec())),
            Type::Range => Value::Range(self.roll(5) as i64 - 3, 9),
            Type::Json => match self.roll(4) {
                0 => Value::Null,
                1 => ints(&[1, 2]),
                2 => Value::Map(Arc::new(Map::from_iter([(Key(Value::str("k")), Value::Float(2.5))]))),
                _ => Value::str("text"),
            },
            Type::List(item) => Value::list((0..self.roll(5)).map(|_| self.value(item)).collect()),
            Type::Map(k, v) => {
                let n = self.roll(4);
                Value::Map(Arc::new((0..n).map(|_| (Key(self.value(k)), self.value(v))).collect()))
            }
            Type::Option(inside) if self.roll(2) == 0 => Value::some(self.value(inside)),
            Type::Option(_) => Value::None,
            Type::Result(good, _) if self.roll(2) == 0 => Value::Ok(Arc::new(self.value(good))),
            Type::Result(_, bad) => Value::Err(Arc::new(self.value(bad))),
            Type::Tuple(items) => Value::Tuple(Arc::new(items.iter().map(|ty| self.value(ty)).collect())),
            Type::Record(shape) => Value::Record(Arc::new(Record {
                name: shape.name.clone(),
                names: shape.fields.iter().map(|(name, _)| name.clone()).collect(),
                fields: shape.fields.iter().map(|(_, ty)| self.value(ty)).collect(),
            })),
            Type::Enum(of) => {
                let variant = self.roll(of.variants.len());
                let args = of.variants[variant].1.iter().map(|ty| self.value(ty)).collect();
                Value::Enum(Arc::new(EnumValue { of: of.clone(), variant: variant as u32, args }))
            }
            _ => Value::Unit,
        }
    }
}

#[test]
fn there_and_back() {
    let mut dice = Dice(88172645463325252);
    for round in 0..600 {
        let ty = dice.ty(round % 4);
        let mut plan = Plan::new();
        let id = plan.tables.types.id(&ty);
        let list = plan.tables.types.id(&Type::List(Box::new(ty.clone())));
        let values: Vec<Value> = (0..6).map(|_| dice.value(&ty)).collect();
        // Constants go the same way, and are given out twice.
        plan.tables.constants.push((values[0].clone(), id));
        plan.test(Limits::default(), |kit| {
            let (n, both) = (kit.rt_ref().width(id), 2 * kit.rt_ref().width(id));
            for a in &values {
                for b in &values {
                    let (x, y) = unsafe {
                        let run = kit.rt_ref();
                        let (x, y) = (run.words_of(id, a).unwrap(), run.words_of(id, b).unwrap());
                        assert_eq!(seen(&run.to_value(id, &x)), seen(a), "{ty}");
                        assert_eq!(x.len(), n);
                        (x, y)
                    };
                    let sides = [&x[..], &y[..]].concat();
                    let area = both.min(64);
                    // Longer ones do not exist: a value with many components is a box.
                    assert_eq!(area, both);
                    assert_eq!(kit.rt("same", &[id.into()], &sides).a == 1, a == b, "{ty}: {a:?} == {b:?}");
                    let order = kit.rt("order", &[id.into(), 1], &sides);
                    let want = match crate::value::compare(a, b) {
                        None => 3,
                        Some(order) => order as i64 + 1,
                    };
                    assert_eq!(order, Pair { a: 0, b: want as u64 }, "{ty}: {a:?} and {b:?}");
                    unsafe {
                        let run = kit.rt_ref();
                        run.release_words(run.parts(id), &x);
                        run.release_words(run.parts(id), &y);
                    }
                }
                let words = kit.rt_ref().words_of(id, a).unwrap();
                let shown = kit.rt("show", &[id.into()], &words).a;
                let text = kit.take("Str", &[shown]);
                assert_eq!(text, Value::str(tanda_std::text(a)), "{ty}");
                let run = kit.rt_ref();
                unsafe { run.release_words(run.parts(id), &words) };
            }
            for _ in 0..2 {
                kit.rt("constant", &[0], &[]);
                let words = kit.area()[..n].to_vec();
                let run = kit.rt_ref();
                unsafe {
                    assert_eq!(seen(&run.to_value(id, &words)), seen(&values[0]));
                    run.release_words(run.parts(id), &words);
                }
            }
            // As items of a list, which is copied once
            let all = Value::list(values.clone());
            let run = kit.rt_ref();
            let words = run.words_of(list, &all).unwrap();
            unsafe {
                heap::retain(words[0] as *mut u8);
                let own = run.heap.own_list(words[0] as *mut u8, 1).unwrap().0;
                assert_ne!(own as u64, words[0]);
                assert_eq!(seen(&run.to_value(list, &[own as u64])), seen(&all), "{ty}");
                run.heap.release(own);
                assert_eq!(seen(&run.to_value(list, &words)), seen(&all), "{ty}");
                run.heap.release(words[0] as *mut u8);
            }
        });
    }
}

#[test]
fn another_kind_of_value_leaves_nothing_behind() {
    let mut plan = Plan::new();
    let ty = plan.ty("[(Str, Option<[Str]>, Int)]");
    plan.test(Limits::default(), |kit| {
        let row = |last| Value::Tuple(Arc::new(vec![Value::str("some text"), Value::some(strs(&["a text"])), last]));
        let bad = Value::list(vec![row(Value::Int(1)), row(Value::str("no"))]);
        let error = kit.rt_ref().words_of(ty, &bad).unwrap_err();
        assert_eq!(error.to_string(), "R009 a mistake of tanda itself: the machine expected a value of type Int");
        assert_eq!(kit.run.in_use().0, 0);
    });
}

/// A function goes into a value and comes back as the same block.
#[test]
fn functions_are_opaque() {
    let mut plan = Plan::new();
    let ty = plan.ty("fn(Int) -> Int");
    let text = plan.ty("Str");
    let kind = plan.tables.types.func_block(&[text]);
    let map = plan.ty("{Str: fn(Int) -> Int}");
    plan.test(Limits::default(), |kit| {
        let captured = kit.text("a captured text");
        let f = kit.rt("block_new", &[kind.into()], &[]).a;
        unsafe { heap::write(f as *mut u8, tanda_ir::CAPTURED, captured) };
        let run = kit.rt_ref();
        let value = unsafe { run.to_value(ty, &[f]) };
        assert_eq!(count_of(f), 2);
        assert_eq!(run.words_of(ty, &value).unwrap(), [f]);
        assert_eq!(count_of(f), 3);
        drop(value);
        assert_eq!(count_of(f), 2);
        kit.free(f);
        // A map that has it is freed, and the function with what it captured too.
        let run = kit.rt_ref();
        let entry = unsafe { (Key(Value::str("f")), run.to_value(ty, &[f])) };
        let words = run.words_of(map, &Value::Map(Arc::new(Map::from_iter([entry])))).unwrap();
        kit.free(f);
        assert_eq!(count_of(f), 1);
        // Outside of the run it is only a mark.
        let run = kit.rt_ref();
        run.leaves.set(true);
        let outside = unsafe { run.to_value(map, &words) };
        run.leaves.set(false);
        kit.free(words[0]);
        assert_eq!(kit.run.in_use().0, 0);
        assert_eq!(seen(&outside), r#"{"f": <fn>}"#);
    });
}

#[test]
fn long_and_deep_values_need_no_stack() {
    let mut plan = Plan::new();
    let ty = plan.ty("fn(Int) -> Int");
    let kind = plan.tables.types.func_block(&[ty]);
    plan.test(Limits::default(), |kit| {
        let mut f = 0;
        for _ in 0..300_000 {
            let next = kit.rt("block_new", &[kind.into()], &[]).a;
            unsafe { heap::write(next as *mut u8, tanda_ir::CAPTURED, f) };
            f = next;
        }
        kit.free(f);
        assert_eq!(kit.run.in_use(), (0, 0));
    });
}
