//! What the tests of the runtime share: a host, random types and values, and calls of the functions of the table by their names, with the
//! words that generated code hands over.
#![allow(dead_code)]
use std::sync::{Arc, Mutex};
use tanda_core::types::{parse, EnumType, Shape};
use tanda_core::value::{EnumValue, Key, Map, Record};
use tanda_core::{Change, Error, Host, Need, Type, Value};
use tanda_rt::abi::{self, Code};
use tanda_rt::border;
use tanda_rt::layout::Ty;
use tanda_rt::object::At;
use tanda_rt::{Call, Context, Limits, Tables};

#[derive(Default)]
pub struct Memory {
    pub printed: Mutex<Vec<String>>,
    pub rolled: Mutex<Vec<usize>>,
    /// What `call` does: `panic`, `fail`, or gives its first argument
    pub mood: &'static str,
}

impl Host for Memory {
    fn call(&self, name: &str, args: &[Value], _: &[Type]) -> Result<Value, Error> {
        match self.mood {
            "panic" => panic!("the host fell over in {name}"),
            "fail" => Err(Error::new("R010", format!("no {name}"))),
            "wrong" => Ok(Value::Unit),
            _ => Ok(args[0].clone()),
        }
    }
    fn declare(&self, _: &[Need]) -> Result<(), Error> {
        Ok(())
    }
    fn savepoint(&self) -> usize {
        assert!(self.mood != "panic", "no savepoint");
        7
    }
    fn rollback(&self, savepoint: usize) -> Result<(), Error> {
        self.rolled.lock().unwrap().push(savepoint);
        if self.mood == "fail" {
            return Err(Error::new("R010", "cannot take it back"));
        }
        Ok(())
    }
    fn commit(&self) -> Result<Vec<Change>, Error> {
        Ok(vec![])
    }
    fn print(&self, line: &str) {
        self.printed.lock().unwrap().push(line.to_string());
    }
}

pub fn limits() -> Limits {
    Limits { seconds: 600, items: 10_000_000, depth: 1000, bytes: 256 << 20, steps: u64::MAX }
}

/// Room for any value that is not in a box, and for the arguments of a builtin
pub type Room = Box<[u64; 64]>;
pub fn room() -> Room {
    Box::new([0xabab_abab_abab_abab; 64])
}
pub fn at(room: &mut Room) -> u64 {
    room.as_mut_ptr() as u64
}

/// Calls a function of the table. The error is without its place, which nobody gave.
pub fn call(c: &mut Context, name: &str, args: &[u64]) -> Result<u64, Error> {
    let entry = abi::find(name).unwrap_or_else(|| panic!("there is no {name}"));
    let c = std::ptr::from_mut(c);
    // SAFETY: the tests hand over what `abi` says.
    let word = unsafe {
        match (entry.code, args) {
            (Code::W0(f), []) => f(c),
            (Code::W1(f), [a]) => f(c, *a),
            (Code::W2(f), [a, b]) => f(c, *a, *b),
            (Code::W3(f), [x, y, z]) => f(c, *x, *y, *z),
            (Code::W4(f), [x, y, z, w]) => f(c, *x, *y, *z, *w),
            (Code::W5(f), [x, y, z, w, v]) => f(c, *x, *y, *z, *w, *v),
            _ => panic!("{name} takes {} words", entry.code.words()),
        }
    };
    let c = unsafe { &mut *c };
    match (abi::signature(entry.sig).fails, word) {
        (false, word) => Ok(word),
        (true, 0) => Ok(c.out),
        (true, 1) => Err(c.take_error()),
        (true, other) => panic!("{name} gave {other}"),
    }
}

/// Writes a value to new room.
pub fn put(c: &mut Context, ty: Ty, value: &Value) -> Room {
    let mut to = room();
    unsafe { border::write(c, ty, value, at(&mut to) as At) }.unwrap();
    to
}

/// Reads the value and releases it.
pub fn take(c: &mut Context, ty: Ty, from: &mut Room) -> Value {
    unsafe {
        let value = border::read(c, ty, at(from) as At);
        border::release(c, ty, at(from) as At);
        value
    }
}

pub fn look(c: &mut Context, ty: Ty, from: &mut Room) -> Value {
    unsafe { border::read(c, ty, at(from) as At) }
}

/// Equal in everything that can be seen, also what is not a number, and the sign of 0
pub fn same(a: &Value, b: &Value) -> bool {
    format!("{a:?}") == format!("{b:?}")
}

pub struct Random(pub u64);

impl Random {
    pub fn next(&mut self) -> u64 {
        // SplitMix64
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
    pub fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
    pub fn one<'a, T>(&mut self, of: &'a [T]) -> &'a T {
        &of[self.below(of.len())]
    }
    pub fn int(&mut self) -> i64 {
        match self.below(20) {
            0 => i64::MAX,
            1 => i64::MIN,
            2 => self.next() as i64,
            _ => self.below(14) as i64 - 4,
        }
    }
    pub fn float(&mut self) -> f64 {
        match self.below(12) {
            0 => f64::NAN,
            1 => -0.0,
            2 => f64::INFINITY,
            3 => -f64::NAN,
            4 => f64::from_bits(self.next()),
            _ => (self.below(20) as f64 - 6.0) / 2.0,
        }
    }
    pub fn text(&mut self) -> String {
        let n = match self.below(30) {
            0 => 1000 + self.below(3000),
            1..=4 => 10 + self.below(40),
            _ => self.below(6),
        };
        let plain = self.below(3) > 0;
        (0..n).map(|_| *if plain { self.one(&['a', 'b', ' ', '1', '\n']) } else { self.one(&['a', 'b', 'ñ', '€', '😀', '-']) }).collect()
    }

    /// A value of a type
    pub fn value(&mut self, ty: &Type) -> Value {
        let many = |r: &mut Random| match r.below(25) {
            0 => 30 + r.below(80),
            1 | 2 => 8 + r.below(12),
            _ => r.below(5),
        };
        match ty {
            Type::Unit => Value::Unit,
            Type::Bool => Value::Bool(self.below(2) == 0),
            Type::Int => Value::Int(self.int()),
            Type::Float => Value::Float(self.float()),
            Type::Str => Value::str(self.text()),
            Type::Bytes => Value::Bytes(Arc::new(self.text().into_bytes())),
            Type::Range => Value::Range(self.below(9) as i64 - 3, self.below(9) as i64),
            Type::Json => self.data(3),
            Type::List(item) => Value::list((0..many(self)).map(|_| self.value(item)).collect()),
            Type::Map(k, v) => {
                let entries = (0..many(self)).map(|_| (Key(self.value(k)), self.value(v)));
                Value::Map(Arc::new(entries.collect::<Map>()))
            }
            Type::Tuple(items) => Value::Tuple(Arc::new(items.iter().map(|t| self.value(t)).collect())),
            Type::Record(shape) => {
                let names = shape.fields.iter().map(|(n, _)| n.clone()).collect();
                let fields = shape.fields.iter().map(|(_, t)| self.value(t)).collect();
                Value::Record(Arc::new(Record { name: shape.name.clone(), names, fields }))
            }
            Type::Option(item) => Value::option((self.below(3) > 0).then(|| self.value(item))),
            Type::Result(good, bad) => {
                if self.below(2) == 0 {
                    Value::Ok(Arc::new(self.value(good)))
                } else {
                    Value::Err(Arc::new(self.value(bad)))
                }
            }
            Type::Enum(of) => {
                let variant = self.below(of.variants.len());
                let args = of.variants[variant].1.iter().map(|t| self.value(t)).collect();
                Value::Enum(Arc::new(EnumValue { of: of.clone(), variant: variant as u32, args }))
            }
            other => panic!("no value of {other}"),
        }
    }

    pub fn data(&mut self, deep: usize) -> Value {
        match self.below(if deep == 0 { 5 } else { 8 }) {
            0 => Value::Null,
            1 => Value::Bool(self.below(2) == 0),
            2 => Value::Int(self.int()),
            3 => Value::Float((self.below(20) as f64 - 6.0) / 2.0),
            4 => Value::str(self.text()),
            5 => Value::list((0..self.below(5)).map(|_| self.data(deep - 1)).collect()),
            _ => {
                let entries = (0..self.below(5)).map(|_| (Key(Value::str(*self.one(&["a", "b", "ñ", "x y"]))), self.data(deep - 1)));
                Value::Map(Arc::new(entries.collect::<Map>()))
            }
        }
    }
}

pub fn record(name: Option<&str>, fields: &[(&str, &str)]) -> Type {
    let fields = fields.iter().map(|(n, t)| (Arc::from(*n), parse(t))).collect();
    Type::Record(Arc::new(Shape { name: name.map(Arc::from), fields }))
}

pub fn shape() -> Type {
    let variants = vec![
        (Arc::from("Dot"), vec![]),
        (Arc::from("Circle"), vec![Type::Float]),
        (Arc::from("Text"), vec![Type::Str, Type::Bool]),
        (Arc::from("Many"), vec![parse("[Str]"), parse("Option<Int>")]),
    ];
    Type::Enum(Arc::new(EnumType { name: Arc::from("Shape"), variants }))
}

/// Types of every kind: one register and many, flat and in a box, with null and with a tag
pub fn types() -> Vec<Type> {
    let mut out: Vec<Type> = [
        "Int",
        "Float",
        "Bool",
        "Str",
        "()",
        "Bytes",
        "Json",
        "Range",
        "[Int]",
        "[Bool]",
        "[Str]",
        "[()]",
        "[[Str]]",
        "{Str: Int}",
        "{Int: [Str]}",
        "{(Int, Str): Float}",
        "{Bool: Bool}",
        "(Int, Str)",
        "(Bool, Float, Bool)",
        "Option<Int>",
        "Option<Str>",
        "Option<Option<Str>>",
        "Option<()>",
        "Result<Int, Str>",
        "Result<(), [Str]>",
        "Option<Result<Str, Str>>",
        "[Option<Str>]",
        "[(Str, Int)]",
        "File",
        "[Json]",
    ]
    .iter()
    .map(|t| parse(t))
    .collect();
    out.push(record(Some("Row"), &[("name", "Str"), ("size", "Int"), ("tags", "[Str]"), ("rate", "Option<Float>")]));
    out.push(record(None, &[("a", "Bool"), ("b", "Int")]));
    out.push(shape());
    // The largest that is flat, the smallest that is not, and one that gets into a box by being an Option.
    out.push(Type::Tuple(vec![Type::Int; 16]));
    out.push(Type::Tuple(vec![Type::Str; 17]));
    out.push(Type::Option(Box::new(Type::Tuple(vec![Type::Float; 16]))));
    out.push(Type::List(Box::new(Type::Tuple(vec![Type::Str; 20]))));
    out
}

pub fn keys() -> Vec<Type> {
    let mut out: Vec<Type> = ["Int", "Str", "Bool", "(Int, Str)", "(Bool, (Str, Int))"].iter().map(|t| parse(t)).collect();
    out.push(Type::Tuple(vec![Type::Int; 18]));
    out
}

/// Tables with one call of a builtin.
pub fn one_call(name: &str, letters: &[Type], args: &[Type], place: Option<&Type>, result: &Type) -> Tables {
    let mut tables = Tables::default();
    let id = tanda_core::builtins::find(name).unwrap().0;
    let args = tables.types.add_fields(args);
    let place = place.map(|t| tables.types.add(t));
    let result = tables.types.add(result);
    tables.calls.push(Call { id, types: letters.to_vec(), args, place, result });
    tables
}

/// Runs a program in the machine that decides what is right.
pub fn vm(source: &str) -> Result<Value, Error> {
    let program = tanda_check::check(&tanda_syntax::parse(source).unwrap(), source).unwrap_or_else(|e| panic!("{source}: {e:?}"));
    tanda_vm::run(&program, &Memory::default(), &tanda_vm::Limits::default()).map_err(|e| Error { span: None, ..e })
}
