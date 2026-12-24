//! From values to words of the processor, and back.
use super::machine::{self, Back, Word};
use crate::fail;
use std::sync::Arc;
use tanda_core::{CType, Error, Extern, Value};

/// A text of a library longer than this is most likely not a text.
const MAX_TEXT: usize = 64 << 20;
/// Far more than any function has. They all go on the stack of the thread.
const MAX_ARGS: usize = 1000;

/// Texts with their zero at the end, which live until the call is over
enum Text {
    Bytes(Vec<u8>),
    Wide(Vec<u16>),
}

/// `address` is where the loader found this function.
pub fn call(address: usize, function: &Extern, args: &mut [Value]) -> Result<Value, Error> {
    if args.len() != function.params.len() || args.len() > MAX_ARGS {
        return Err(fail(format!("{} cannot be called with {} arguments", function.name, args.len())));
    }
    let mut texts = vec![];
    let mut words = Vec::with_capacity(args.len());
    for (i, (value, ty)) in args.iter_mut().zip(&function.params).enumerate() {
        let word = word(value, *ty, &mut texts);
        words.push(word.map_err(|e| Error::new(e.code, format!("argument {} of {}: {}", i + 1, function.name, e.msg)))?);
    }
    function.enter();
    // SAFETY: the words have the types of the declaration. The ones that are pointers lead to `texts`, or to the bytes of `args`, which
    // nobody touches until the call is over; what may be written has one owner. That the declaration is the one of the function, and that
    // the function keeps no pointer for later, only the user who allowed this library can know.
    let back = unsafe { system(address, &words) };
    // The result may lie inside of a text that was lent, as the one of `strstr` does. So they live until it is copied.
    let result = result(function, back);
    drop(texts);
    result
}

/// Windows keeps the last error of a thread, and a program asks for it with a call of its own. So what this program does in between must
/// not change it.
#[cfg(windows)]
unsafe fn system(address: usize, words: &[Word]) -> Back {
    use std::cell::Cell;
    use windows_sys::Win32::Foundation::{GetLastError, SetLastError};
    thread_local!(static LAST: Cell<u32> = const { Cell::new(0) });
    // SAFETY: these two only touch a number of this thread. About the call, see the caller.
    let (back, last) = unsafe {
        SetLastError(LAST.get());
        (machine::call(address, words), GetLastError())
    };
    LAST.set(last);
    back
}

#[cfg(not(windows))]
unsafe fn system(address: usize, words: &[Word]) -> Back {
    // SAFETY: see the caller.
    unsafe { machine::call(address, words) }
}

fn word(value: &mut Value, ty: CType, texts: &mut Vec<Text>) -> Result<Word, Error> {
    let out = |i: i64| Error::new("R001", format!("{i} does not fit in {}", ty.word()));
    let signed = |i: i64, bits: u32| {
        let most = i64::MAX >> (64 - bits);
        (-most - 1..=most).contains(&i).then_some(Word::Int(i as u64)).ok_or_else(|| out(i))
    };
    let unsigned = |i: i64, most: u64| (i >= 0 && i as u64 <= most).then_some(Word::Int(i as u64)).ok_or_else(|| out(i));
    match (value, ty) {
        (Value::Int(i), CType::I8) => signed(*i, 8),
        (Value::Int(i), CType::I16) => signed(*i, 16),
        (Value::Int(i), CType::I32) => signed(*i, 32),
        (Value::Int(i), CType::I64) => signed(*i, 64),
        (Value::Int(i), CType::U8) => unsigned(*i, u8::MAX.into()),
        (Value::Int(i), CType::U16) => unsigned(*i, u16::MAX.into()),
        (Value::Int(i), CType::U32) => unsigned(*i, u32::MAX.into()),
        (Value::Int(i), CType::U64) => unsigned(*i, u64::MAX),
        (Value::Float(x), CType::F64) => Ok(Word::Float(x.to_bits())),
        (Value::Float(x), CType::F32) => {
            // Rounded to the nearest one, as every number with a fraction is. Only what is too large does not fit.
            let small = *x as f32;
            if small.is_infinite() && x.is_finite() {
                return Err(Error::new("R001", format!("{x} does not fit in f32")));
            }
            Ok(Word::Float(small.to_bits().into()))
        }
        (Value::Bool(b), CType::Bool) => Ok(Word::Int((*b).into())),
        (Value::Ptr(p), CType::Ptr) => Ok(Word::Int(*p)),
        (Value::Str(text), CType::Cstr | CType::Wstr) => {
            if let Some(at) = text.find('\0') {
                return Err(Error::new("R004", format!("the text has a zero character at {at}, where C would end it")));
            }
            let text = if ty == CType::Cstr {
                Text::Bytes(text.bytes().chain([0]).collect())
            } else {
                Text::Wide(text.encode_utf16().chain([0]).collect())
            };
            // The buffer of a Vec stays where it is when the Vec moves.
            let at = match &text {
                Text::Bytes(b) => b.as_ptr() as u64,
                Text::Wide(w) => w.as_ptr() as u64,
            };
            texts.push(text);
            Ok(Word::Int(at))
        }
        (Value::Bytes(bytes), CType::In) => Ok(Word::Int(bytes.as_ptr() as u64)),
        // The only owner from here on: a copy is made when anybody else has these bytes, also another argument of this call.
        (Value::Bytes(bytes), CType::Out) => Ok(Word::Int(Arc::make_mut(bytes).as_mut_ptr() as u64)),
        _ => Err(Error::new("R009", format!("a mistake of tanda itself: this is not {}", ty.word()))),
    }
}

fn result(function: &Extern, back: Back) -> Result<Value, Error> {
    let Some(ty) = function.result else { return Ok(Value::Unit) };
    let int = back.int;
    // The register is larger than most types, and what is above them can be anything.
    Ok(match ty {
        CType::I8 => Value::Int((int as i8).into()),
        CType::I16 => Value::Int((int as i16).into()),
        CType::I32 => Value::Int((int as i32).into()),
        CType::I64 => Value::Int(int as i64),
        CType::U8 => Value::Int((int as u8).into()),
        CType::U16 => Value::Int((int as u16).into()),
        CType::U32 => Value::Int((int as u32).into()),
        CType::U64 => {
            let msg = || Error::new("R001", format!("{} gave back {int}, which does not fit in Int", function.name));
            Value::Int(i64::try_from(int).map_err(|_| msg())?)
        }
        CType::F32 => Value::Float(f32::from_bits(back.float as u32).into()),
        CType::F64 => Value::Float(f64::from_bits(back.float)),
        CType::Bool => Value::Bool(int as u8 != 0),
        CType::Ptr => Value::Ptr(int),
        CType::Cstr | CType::Wstr => {
            // SAFETY: the declaration says that the result is null or leads to a text that ends in a zero, and it is copied right away.
            let text = unsafe {
                if ty == CType::Cstr {
                    narrow(int as *const u8)
                } else {
                    wide(int as *const u16)
                }
            };
            let text = text.map_err(|e| Error::new(e.code, format!("the text that {} gave back {}", function.name, e.msg)))?;
            Value::option(text.map(Value::str))
        }
        CType::In | CType::Out => return Err(Error::new("R009", "a mistake of tanda itself: memory is not a result")),
    })
}

/// The units before the zero.
///
/// # Safety
/// `at` is null or leads to units that end in a zero.
unsafe fn units<T: Copy + Default + PartialEq>(at: *const T) -> Result<Option<Vec<T>>, Error> {
    if at.is_null() {
        return Ok(None);
    }
    let mut out = vec![];
    loop {
        // SAFETY: nothing before this one was the zero at the end. A text may stand anywhere in memory, also at an odd address.
        let unit = unsafe { at.add(out.len()).read_unaligned() };
        if unit == T::default() {
            return Ok(Some(out));
        }
        if out.len() * std::mem::size_of::<T>() >= MAX_TEXT {
            return Err(Error::new("R009", format!("has more than {MAX_TEXT} bytes")));
        }
        out.push(unit);
    }
}

/// # Safety
/// As `units`.
unsafe fn narrow(at: *const u8) -> Result<Option<String>, Error> {
    // SAFETY: the caller promises it.
    let Some(bytes) = (unsafe { units(at) })? else { return Ok(None) };
    let text = String::from_utf8(bytes).map_err(|_| Error::new("R004", "is not UTF-8: declare the result as ptr"))?;
    Ok(Some(text))
}

/// # Safety
/// As `units`.
unsafe fn wide(at: *const u16) -> Result<Option<String>, Error> {
    // SAFETY: the caller promises it.
    let Some(units) = (unsafe { units(at) })? else { return Ok(None) };
    let text = String::from_utf16(&units).map_err(|_| Error::new("R004", "is not UTF-16: declare the result as ptr"))?;
    Ok(Some(text))
}
