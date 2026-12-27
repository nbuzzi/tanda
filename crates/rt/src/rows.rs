//! CSV that becomes a list of records: each field goes from the text to its place in the block of the list. `crates/std/src/csv.rs` reads,
//! and has the words of every error.
use crate::heap::{store, text};
use crate::lists::Making;
use crate::run::Rt;
use crate::value::{fault, too_large, Fault};
use tanda_core::{Error, Type, Value};
use tanda_ir::{BlockKind, PartAt, HEAD};
use tanda_layout::{Call, Form};
use tanda_std::Cell;

struct Rows<'r> {
    rt: &'r Rt<'r>,
    out: Making<'r>,
    /// The bytes of an item in the list
    size: usize,
    /// The block of a record that is too large to stand in the list
    boxed: Option<u32>,
    /// Of each field its type, and the kind and place of its components
    fields: Vec<(u32, &'r [PartAt])>,
    /// Where the fields of this record go
    at: *mut u8,
    /// There are more records than the limit allows. The rest is only looked at, because a mistake in it comes first.
    over: bool,
}

impl tanda_std::Records for Rows<'_> {
    fn begin(&mut self) -> Result<(), Error> {
        self.over |= self.out.len() >= self.rt.run.limits.items;
        if self.over {
            return Ok(());
        }
        let new = self.boxed.map(|kind| self.rt.run.heap.new_box(kind)).transpose().map_err(plain)?;
        match new {
            Some(new) => {
                self.out.push(new).map_err(plain)?;
                // SAFETY: a box has its contents after its head.
                self.at = unsafe { new.add(HEAD as usize) };
            }
            None => {
                self.at = self.out.place(self.size).map_err(plain)?;
                // Zeros are None, and nothing to release.
                // SAFETY: room for one item
                unsafe { self.at.write_bytes(0, self.size) };
            }
        }
        Ok(())
    }

    #[inline]
    fn put(&mut self, field: usize, cell: Cell) -> Result<(), Error> {
        if self.over {
            return Ok(());
        }
        let (ty, parts) = self.fields[field];
        let word = match cell {
            Cell::Int(x) => x as u64,
            Cell::Float(x) => x.to_bits(),
            Cell::Bool(x) => u64::from(x),
            Cell::Str(text) => self.rt.run.heap.new_text(text.as_bytes()).map_err(plain)? as u64,
            Cell::Other(value) => return self.value(ty, parts, &value),
        };
        // SAFETY: the type of a field says which cell it gets, and that has one component.
        unsafe { store(self.at.add(parts[0].at as usize), parts[0].mem, word) };
        Ok(())
    }
}

impl Rows<'_> {
    fn value(&self, ty: u32, parts: &[PartAt], value: &Value) -> Result<(), Error> {
        let words = self.rt.run.words_of(ty, value).map_err(plain)?;
        // SAFETY: the components of this field
        unsafe { crate::convert::store_at(self.at, parts, &words) };
        Ok(())
    }
}

#[allow(clippy::boxed_local)]
fn plain(fault: Fault) -> Error {
    *fault
}

/// `text.csv::<T>()` for a record. Everything else is done in `crates/std`.
///
/// # Safety
/// The words are the arguments of this call.
pub unsafe fn csv(rt: &Rt, call: &Call, types: &[Type], words: &[u64]) -> Option<Result<Vec<u64>, Fault>> {
    let run = rt.run;
    let row @ Type::Record(_) = types.first()? else { return None };
    let entry = run.entry(run.item(call.result));
    let Form::Group(ids) = &entry.form else { return Some(Err(fault("a record"))) };
    let (kind, shapes) = (run.entry(call.result).block?, &run.heap.shapes);
    let (boxed, size) = (entry.block.filter(|_| entry.boxed.is_some()), shapes[entry.layout as usize].size);
    // Where the parts of the record lie: in the list, or in a box
    let parts = match boxed.map(|kind| run.heap.blocks[kind as usize]) {
        Some(BlockKind::Box(l)) => &shapes[l as usize].parts,
        _ => &shapes[entry.layout as usize].parts,
    };
    let mut left = &parts[..];
    let mut fields = vec![];
    for id in ids {
        let (these, rest) = left.split_at(run.width(*id));
        fields.push((*id, these));
        left = rest;
    }
    let text = text(words[0] as *mut u8);
    let read = || -> Result<Vec<u64>, Fault> {
        let mut rows = Rows { rt, out: Making::new(&run.heap, kind, 0)?, size, boxed, fields, at: std::ptr::null_mut(), over: false };
        tanda_std::read_records(text, row, &mut rows)?;
        if rows.over {
            return Err(too_large(run.limits.items));
        }
        rt.hurry(rows.out.len() / 8);
        Ok(vec![rows.out.finish() as u64])
    };
    Some(read())
}
