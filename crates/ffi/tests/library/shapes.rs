//! Functions of a library with the shapes that no function of the system has. The tests build it with rustc.
#![allow(clippy::missing_safety_doc, clippy::too_many_arguments)]
use std::ffi::{c_char, CStr};

/// Writes what it got into `out`, so that every argument is seen at its place.
#[no_mangle]
pub unsafe extern "C" fn mixed(
    out: *mut u8,
    a: i8,
    b: f32,
    c: u8,
    d: f64,
    e: i16,
    f: f32,
    g: u16,
    h: f64,
    i: i32,
    j: f32,
    k: u32,
    l: f64,
    m: i64,
    n: f32,
    o: u64,
    p: f64,
    q: bool,
    r: f32,
    s: *const c_char,
    t: f64,
    u: f32,
    v: i8,
    w: f64,
    x: bool,
) -> i32 {
    let s = CStr::from_ptr(s).to_str().unwrap();
    let text = format!("{a} {b} {c} {d} {e} {f} {g} {h} {i} {j} {k} {l} {m} {n} {o} {p} {q} {r} {s} {t} {u} {v} {w} {x}");
    std::ptr::copy_nonoverlapping(text.as_ptr(), out, text.len());
    text.len() as i32
}

#[no_mangle]
pub extern "C" fn half(x: f32) -> f32 {
    x / 2.0
}

/// Ten Floats of 32 bits: two of them are on the stack in one convention, and six in the other.
#[no_mangle]
pub extern "C" fn small_floats(a: f32, b: f32, c: f32, d: f32, e: f32, f: f32, g: f32, h: f32, i: f32, j: f32) -> f32 {
    a + b * 2.0 + c * 3.0 + d * 4.0 + e * 5.0 + f * 6.0 + g * 7.0 + h * 8.0 + i * 9.0 + j * 10.0
}

/// The whole register. Declared with a smaller result, everything above it is dirt.
#[no_mangle]
pub extern "C" fn same(x: u64) -> u64 {
    x
}

/// What the stack is off by from a multiple of 16 when a function begins. It has to be 8.
#[no_mangle]
#[unsafe(naked)]
pub extern "C" fn stack() -> u64 {
    std::arch::naked_asm!("mov rax, rsp", "and rax, 15", "ret")
}

#[no_mangle]
pub extern "C" fn nothing() {}

#[no_mangle]
pub unsafe extern "C" fn fill(out: *mut u8, len: usize, with: u8) {
    std::ptr::write_bytes(out, with, len);
}

/// 0: null, 1: a text, 2: not UTF-8, 3: empty
#[no_mangle]
pub extern "C" fn narrow(which: i32) -> *const u8 {
    match which {
        0 => std::ptr::null(),
        1 => "añ€\0".as_ptr(),
        2 => b"a\xff\0".as_ptr(),
        _ => b"\0".as_ptr(),
    }
}

/// The same in UTF-16. 4: at an odd address
#[no_mangle]
pub extern "C" fn wide(which: i32) -> *const u8 {
    static TEXT: [u16; 5] = [0x61, 0xf1, 0xd83d, 0xde00, 0];
    static BAD: [u16; 2] = [0xd83d, 0];
    static ODD: [u16; 4] = [0, 0x6100, 0, 0];
    match which {
        0 => std::ptr::null(),
        1 => TEXT.as_ptr().cast(),
        2 => BAD.as_ptr().cast(),
        3 => TEXT[4..].as_ptr().cast(),
        _ => ODD.as_ptr().cast::<u8>().wrapping_add(3),
    }
}

/// How many units there are before the zero
#[no_mangle]
pub unsafe extern "C" fn units(text: *const u16) -> i32 {
    (0..).find(|i| *text.add(*i as usize) == 0).unwrap()
}

/// Is there a file?
#[no_mangle]
pub unsafe extern "C" fn there(path: *const c_char) -> bool {
    std::path::Path::new(CStr::from_ptr(path).to_str().unwrap()).exists()
}

/// Goes away without any goodbye, as a library with a mistake does.
#[no_mangle]
pub extern "C" fn crash() {
    std::process::abort()
}
