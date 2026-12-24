//! Between the components of compiled code and the values of the interpreter, both ways, for every type. This copies, and goes away with
//! the functions that need it, one after the other.
//!
//! All functions here are unsafe for one reason: the words have to be the components of a value of the type that they are said to be.
use crate::heap::{self, load, retain, store};
use crate::run::Runtime;
use crate::value::{fault, Fault};
use std::any::Any;
use std::sync::Arc;
use tanda_core::value::{EnumValue, Key, Map, Record};
use tanda_core::{Type, Value};
use tanda_ir::{Mem, PartAt, HEAD, ITEMS, LEN};
use tanda_layout::{Entry, Form, Part};

/// A function of the program inside of a value of the interpreter, where nobody can look into it. It keeps one reference to its block.
pub struct Function {
    block: *mut u8,
    heap: *const heap::Heap,
}

// SAFETY: a run and all of its values stay on one thread. The host gets values with functions only if a builtin of the host takes one, and
// there is none.
unsafe impl Send for Function {}
// SAFETY: as above.
unsafe impl Sync for Function {}

impl Drop for Function {
    fn drop(&mut self) {
        // SAFETY: values with functions do not leave the run, whose heap is there until all of them are gone.
        unsafe { (*self.heap).release(self.block) }
    }
}

/// Components that lie in memory, as words
///
/// # Safety
/// `at` has them.
pub unsafe fn words_at(at: *const u8, parts: &[PartAt]) -> Vec<u64> {
    parts.iter().map(|p| load(at.add(p.at as usize), p.mem)).collect()
}

/// # Safety
/// `at` has room for them.
pub unsafe fn store_at(at: *mut u8, parts: &[PartAt], words: &[u64]) {
    parts.iter().zip(words).for_each(|(p, w)| store(at.add(p.at as usize), p.mem, *w));
}

/// # Safety
/// They are the components.
pub unsafe fn retain_words(parts: &[Part], words: &[u64]) {
    for (part, word) in parts.iter().zip(words) {
        if part.mem == Mem::Ptr {
            retain(*word as *mut u8);
        }
    }
}

impl<'a> Runtime<'a> {
    pub fn entry(&self, ty: u32) -> &'a Entry {
        &self.tables.types.list[ty as usize]
    }

    pub fn parts(&self, ty: u32) -> &'a [Part] {
        &self.entry(ty).parts
    }

    /// The type of the items of a list
    pub fn item(&self, list: u32) -> u32 {
        let Type::List(item) = &self.entry(list).ty else { panic!("a type that is no list") };
        self.tables.types.find(item).expect("the type of an item")
    }

    /// Gives the references in these words away.
    ///
    /// # Safety
    /// See above.
    pub unsafe fn release_words(&self, parts: &[Part], words: &[u64]) {
        for (part, word) in parts.iter().zip(words) {
            if part.mem == Mem::Ptr {
                self.heap.release(*word as *mut u8);
            }
        }
    }

    /// The components that the form of a type speaks of: those in the box when it is one.
    ///
    /// # Safety
    /// See above.
    pub unsafe fn unboxed(&self, ty: u32, words: &[u64]) -> Vec<u64> {
        if self.entry(ty).boxed.is_none() {
            return words.to_vec();
        }
        let p = words[0] as *mut u8;
        words_at(p.add(HEAD as usize), &self.heap.shape(p).parts)
    }

    /// The other way: it takes the references in the words, also when there is no memory for a box.
    ///
    /// # Safety
    /// See above.
    pub unsafe fn boxed(&self, ty: u32, inside: Vec<u64>) -> Result<Vec<u64>, Fault> {
        let entry = self.entry(ty);
        let (Some(parts), Some(block)) = (&entry.boxed, entry.block) else { return Ok(inside) };
        match self.heap.new_box(block) {
            Ok(p) => {
                store_at(p.add(HEAD as usize), &self.heap.shape(p).parts, &inside);
                Ok(vec![p as u64])
            }
            Err(error) => {
                self.release_words(parts, &inside);
                Err(error)
            }
        }
    }

    /// Which variant a value is, and the components of what it has inside, one field after the other. Still borrowed. For an Option None is
    /// 0, for a Result Ok.
    ///
    /// # Safety
    /// See above. The type is an Option, a Result or an enum.
    pub unsafe fn open(&self, ty: u32, words: &[u64]) -> (u32, Vec<u64>) {
        let inside = self.unboxed(ty, words);
        match &self.entry(ty).form {
            Form::Plain { sign, .. } if inside[*sign as usize] == 0 => (0, vec![]),
            Form::Plain { .. } => (1, inside),
            Form::Tagged(variants) => {
                let tag = inside[0] as u32;
                (tag, variants[tag as usize].places.iter().map(|at| inside[*at as usize]).collect())
            }
            _ => panic!("a type without variants"),
        }
    }

    /// The other way. It takes the references in the words.
    ///
    /// # Safety
    /// See above.
    pub unsafe fn close(&self, ty: u32, variant: u32, fields: Vec<u64>) -> Result<Vec<u64>, Fault> {
        let entry = self.entry(ty);
        let inside = match &entry.form {
            Form::Plain { .. } if variant == 0 => vec![0; entry.inside().len()],
            Form::Plain { .. } => fields,
            Form::Tagged(variants) => {
                let mut inside = vec![0; entry.inside().len()];
                inside[0] = u64::from(variant);
                variants[variant as usize].places.iter().zip(fields).for_each(|(at, word)| inside[*at as usize] = word);
                inside
            }
            _ => panic!("a type without variants"),
        };
        self.boxed(ty, inside)
    }

    // To a value

    /// The words are borrowed.
    ///
    /// # Safety
    /// See above.
    pub unsafe fn to_value(&self, ty: u32, words: &[u64]) -> Value {
        #[cfg(test)]
        self.converted.set(self.converted.get() + 1);
        let entry = self.entry(ty);
        match (&entry.form, &entry.ty) {
            (Form::Unit, _) => Value::Unit,
            (Form::Range, _) => Value::Range(words[0] as i64, words[1] as i64),
            (Form::One, _) => self.one_to_value(ty, words[0]),
            (Form::Group(ids), of) => {
                let fields = self.fields_to_values(ids, &self.unboxed(ty, words));
                match of {
                    Type::Record(shape) => {
                        let names = self.names(ty, shape);
                        Value::Record(Arc::new(Record { name: shape.name.clone(), names, fields }))
                    }
                    _ => Value::Tuple(Arc::new(fields)),
                }
            }
            (form, outer) => {
                let (variant, words) = self.open(ty, words);
                let ids = match form {
                    Form::Plain { inside, .. } if variant == 1 => std::slice::from_ref(inside),
                    Form::Tagged(variants) => &variants[variant as usize].fields,
                    _ => &[],
                };
                let mut fields = self.fields_to_values(ids, &words);
                match (outer, variant) {
                    (Type::Enum(of), variant) => Value::Enum(Arc::new(EnumValue { of: of.clone(), variant, args: fields })),
                    (Type::Option(_), 0) => Value::None,
                    (outer, variant) => {
                        let inside = Arc::new(fields.pop().unwrap_or(Value::Unit));
                        match (outer, variant) {
                            (Type::Option(_), _) => Value::Some(inside),
                            (_, 0) => Value::Ok(inside),
                            _ => Value::Err(inside),
                        }
                    }
                }
            }
        }
    }

    unsafe fn fields_to_values(&self, ids: &[u32], words: &[u64]) -> Vec<Value> {
        let mut at = 0;
        let field = |id: &u32| {
            let n = self.parts(*id).len();
            at += n;
            self.to_value(*id, &words[at - n..at])
        };
        ids.iter().map(field).collect()
    }

    unsafe fn one_to_value(&self, ty: u32, word: u64) -> Value {
        let (entry, p) = (self.entry(ty), word as *mut u8);
        match &entry.ty {
            Type::Bool => Value::Bool(word != 0),
            Type::Int => Value::Int(word as i64),
            Type::Float => Value::Float(f64::from_bits(word)),
            Type::Str => {
                self.worked(heap::len(p) / 1024);
                Value::Str(heap::text(p).into())
            }
            Type::Bytes => {
                self.worked(heap::len(p) / 1024);
                Value::Bytes(Arc::new(heap::bytes(p).to_vec()))
            }
            Type::Json => heap::value_of(p).clone(),
            Type::Map(..) if self.leaves.get() && has_functions(&entry.ty) => without_functions(heap::value_of(p)),
            Type::Map(..) => heap::value_of(p).clone(),
            Type::Fn(..) if self.leaves.get() => Value::Func(Arc::new(())),
            Type::Fn(..) => {
                retain(p);
                Value::Func(Arc::new(Function { block: p, heap: &self.heap }))
            }
            Type::List(item) => {
                let n = heap::len(p);
                self.worked(n / 32);
                let (first, size) = (p.add(ITEMS as usize), self.heap.shape(p).size);
                let ints = |i: usize| first.cast::<u64>().add(i).read();
                Value::list(match &**item {
                    Type::Int => (0..n).map(|i| Value::Int(ints(i) as i64)).collect(),
                    Type::Float => (0..n).map(|i| Value::Float(f64::from_bits(ints(i)))).collect(),
                    _ => {
                        let id = self.item(ty);
                        let parts = &self.heap.shape(p).parts;
                        (0..n).map(|i| self.to_value(id, &words_at(first.add(i * size), parts))).collect()
                    }
                })
            }
            other => panic!("a value of type {other}"),
        }
    }

    // From a value

    /// The components of a new value, which who calls owns. Nothing is left behind after an error.
    pub fn words_of(&self, ty: u32, value: &Value) -> Result<Vec<u64>, Fault> {
        #[cfg(test)]
        self.converted.set(self.converted.get() + 1);
        let entry = self.entry(ty);
        // SAFETY: everything that is released or put together here was made here, with these types.
        unsafe {
            let (ids, fields, variant): (&[u32], &[Value], u32) = match (&entry.form, value) {
                (Form::Unit, _) => return Ok(vec![]),
                (Form::Range, Value::Range(a, b)) => return Ok(vec![*a as u64, *b as u64]),
                (Form::One, value) => return Ok(vec![self.word_of(ty, value)?]),
                (Form::Group(ids), Value::Tuple(items)) => (ids, items, 0),
                (Form::Group(ids), Value::Record(r)) => (ids, &r.fields, 0),
                (Form::Plain { .. } | Form::Tagged(_), Value::None) => return self.close(ty, 0, vec![]),
                (Form::Plain { inside, .. }, Value::Some(v)) => (std::slice::from_ref(inside), std::slice::from_ref(&**v), 1),
                (Form::Tagged(variants), value) => {
                    let (variant, fields) = match value {
                        Value::Some(v) | Value::Err(v) => (1, std::slice::from_ref(&**v)),
                        Value::Ok(v) => (0, std::slice::from_ref(&**v)),
                        Value::Enum(e) => (e.variant, &e.args[..]),
                        _ => return Err(self.other(entry)),
                    };
                    (&variants[variant as usize].fields, fields, variant)
                }
                _ => return Err(self.other(entry)),
            };
            if ids.len() != fields.len() {
                return Err(self.other(entry));
            }
            let mut words = vec![];
            for (i, (id, field)) in ids.iter().zip(fields).enumerate() {
                match self.words_of(*id, field) {
                    Ok(more) => words.extend(more),
                    Err(error) => {
                        let mut at = 0;
                        for id in &ids[..i] {
                            self.release_words(self.parts(*id), &words[at..]);
                            at += self.parts(*id).len();
                        }
                        return Err(error);
                    }
                }
            }
            if let Form::Group(_) = entry.form {
                self.boxed(ty, words)
            } else {
                self.close(ty, variant, words)
            }
        }
    }

    #[cold]
    fn other(&self, entry: &Entry) -> Fault {
        fault(&format!("a value of type {}", entry.ty))
    }

    unsafe fn word_of(&self, ty: u32, value: &Value) -> Result<u64, Fault> {
        let entry = self.entry(ty);
        Ok(match (&entry.ty, value) {
            (Type::Bool, Value::Bool(b)) => u64::from(*b),
            (Type::Int, Value::Int(x)) => *x as u64,
            (Type::Float, Value::Float(x)) => x.to_bits(),
            (Type::Str, Value::Str(s)) => {
                self.worked(s.len() / 1024);
                self.heap.new_text(s.as_bytes())? as u64
            }
            (Type::Bytes, Value::Bytes(b)) => {
                self.worked(b.len() / 1024);
                self.heap.new_text(b)? as u64
            }
            (Type::Json, value) => self.heap.new_value(value.clone())? as u64,
            (Type::Map(..), Value::Map(_)) => self.heap.new_value(value.clone())? as u64,
            (Type::Fn(..), Value::Func(any)) => {
                let f = <dyn Any>::downcast_ref::<Function>(&**any).ok_or_else(|| self.other(entry))?;
                retain(f.block);
                f.block as u64
            }
            (Type::List(_), Value::List(items)) => {
                self.worked(items.len() / 32);
                let id = self.item(ty);
                let block = entry.block.expect("a list has a block");
                let p = self.heap.new_list(block, items.len())?;
                let parts = &self.heap.shape(p).parts;
                for (i, item) in items.iter().enumerate() {
                    match self.words_of(id, item) {
                        Ok(words) => store_at(self.heap.item(p, i), parts, &words),
                        Err(error) => {
                            self.heap.release(p);
                            return Err(error);
                        }
                    }
                    heap::write(p, LEN, i as u64 + 1);
                }
                p as u64
            }
            _ => return Err(self.other(entry)),
        })
    }
}

fn has_functions(ty: &Type) -> bool {
    match ty {
        Type::Fn(..) => true,
        Type::List(a) | Type::Option(a) => has_functions(a),
        Type::Map(a, b) | Type::Result(a, b) => has_functions(a) || has_functions(b),
        Type::Tuple(items) => items.iter().any(has_functions),
        Type::Record(shape) => shape.fields.iter().any(|(_, ty)| has_functions(ty)),
        Type::Enum(of) => of.variants.iter().flat_map(|(_, types)| types).any(has_functions),
        _ => false,
    }
}

/// A function cannot leave the run, because its code goes away. Who gets the result only sees that there is one.
fn without_functions(value: &Value) -> Value {
    let all = |items: &[Value]| items.iter().map(without_functions).collect::<Vec<_>>();
    let one = |value: &Value| Arc::new(without_functions(value));
    match value {
        Value::Func(_) => Value::Func(Arc::new(())),
        Value::List(items) => Value::list(all(items)),
        Value::Tuple(items) => Value::Tuple(Arc::new(all(items))),
        Value::Map(map) => {
            let entries = map.iter().map(|(k, v)| (Key(k.0.clone()), without_functions(v)));
            Value::Map(Arc::new(entries.collect::<Map>()))
        }
        Value::Record(r) => Value::Record(Arc::new(Record { fields: all(&r.fields), ..(**r).clone() })),
        Value::Enum(e) => Value::Enum(Arc::new(EnumValue { args: all(&e.args), ..(**e).clone() })),
        Value::Some(v) => Value::Some(one(v)),
        Value::Ok(v) => Value::Ok(one(v)),
        Value::Err(v) => Value::Err(one(v)),
        other => other.clone(),
    }
}
