//! `==`, `<` and the weight of values of any type, on their components. Unsafe for the same reason as `convert.rs`.
use crate::convert::words_at;
use crate::heap::{bytes, len, value_of};
use crate::run::Runtime;
use crate::value;
use std::cmp::Ordering;
use tanda_core::Type;
use tanda_layout::Form;

impl Runtime<'_> {
    /// How many components a value has, to take two of them apart that follow each other
    pub fn width(&self, ty: u32) -> usize {
        self.parts(ty).len()
    }

    /// The weight of a value, as in SPEC.md, section 7
    ///
    /// # Safety
    /// See `convert.rs`.
    pub unsafe fn weight(&self, ty: u32, words: &[u64]) -> usize {
        match &self.entry(ty).ty {
            Type::Str | Type::Bytes => len(words[0] as *const u8) / 1024,
            Type::List(_) => len(words[0] as *const u8) / 32,
            Type::Map(..) => len(words[0] as *const u8) / 16,
            Type::Json => value::weight(value_of(words[0] as *mut u8)),
            _ => 0,
        }
    }

    /// # Safety
    /// See `convert.rs`.
    pub unsafe fn equal(&self, ty: u32, a: &[u64], b: &[u64]) -> bool {
        let entry = self.entry(ty);
        match (&entry.form, &entry.ty) {
            (Form::Unit, _) => true,
            (Form::Range, _) => a == b,
            (Form::One, Type::Float) => f64::from_bits(a[0]) == f64::from_bits(b[0]),
            (Form::One, Type::Bool | Type::Int) => a[0] == b[0],
            (Form::One, Type::Str | Type::Bytes) => bytes(a[0] as *const u8) == bytes(b[0] as *const u8),
            (Form::One, Type::Map(..)) => self.maps_equal(ty, a[0] as *mut u8, b[0] as *mut u8),
            (Form::One, Type::Json) => value_of(a[0] as *mut u8) == value_of(b[0] as *mut u8),
            (Form::One, Type::List(_)) => {
                let (a, b) = (a[0] as *mut u8, b[0] as *mut u8);
                let (id, parts) = (self.item(ty), &self.heap.shape(a).parts);
                let item = |list, i| words_at(self.heap.item(list, i), parts);
                len(a) == len(b) && (0..len(a)).all(|i| self.equal(id, &item(a, i), &item(b, i)))
            }
            // Functions are never equal.
            (Form::One, _) => false,
            (Form::Group(ids), _) => self.all_equal(ids, &self.unboxed(ty, a), &self.unboxed(ty, b)),
            (form, _) => {
                let ((which, a), (other, b)) = (self.open(ty, a), self.open(ty, b));
                which == other
                    && match form {
                        Form::Plain { inside, .. } if which == 1 => self.equal(*inside, &a, &b),
                        Form::Tagged(variants) => self.all_equal(&variants[which as usize].fields, &a, &b),
                        _ => true,
                    }
            }
        }
    }

    unsafe fn all_equal(&self, ids: &[u32], a: &[u64], b: &[u64]) -> bool {
        let mut at = 0;
        ids.iter().all(|id| {
            let place = at..at + self.width(*id);
            at = place.end;
            self.equal(*id, &a[place.clone()], &b[place])
        })
    }

    /// For `<` and the like. None when a Float that is not a number decides.
    ///
    /// # Safety
    /// See `convert.rs`.
    pub unsafe fn order(&self, ty: u32, a: &[u64], b: &[u64]) -> Option<Ordering> {
        let entry = self.entry(ty);
        match (&entry.form, &entry.ty) {
            (Form::One, Type::Float) => f64::from_bits(a[0]).partial_cmp(&f64::from_bits(b[0])),
            (Form::One, Type::Bool | Type::Int) => Some((a[0] as i64).cmp(&(b[0] as i64))),
            (Form::One, Type::Str | Type::Bytes) => Some(bytes(a[0] as *const u8).cmp(bytes(b[0] as *const u8))),
            (Form::One, Type::List(_)) => {
                let (a, b) = (a[0] as *mut u8, b[0] as *mut u8);
                let (id, parts) = (self.item(ty), &self.heap.shape(a).parts);
                let item = |list, i| words_at(self.heap.item(list, i), parts);
                for i in 0..len(a).min(len(b)) {
                    match self.order(id, &item(a, i), &item(b, i)) {
                        Some(Ordering::Equal) => {}
                        other => return other,
                    }
                }
                Some(len(a).cmp(&len(b)))
            }
            (Form::Group(ids), Type::Tuple(_)) => {
                let (a, b, mut at) = (self.unboxed(ty, a), self.unboxed(ty, b), 0);
                for id in ids {
                    let place = at..at + self.width(*id);
                    at = place.end;
                    match self.order(*id, &a[place.clone()], &b[place]) {
                        Some(Ordering::Equal) => {}
                        other => return other,
                    }
                }
                Some(Ordering::Equal)
            }
            _ => value::compare(&self.to_value(ty, a), &self.to_value(ty, b)),
        }
    }
}
