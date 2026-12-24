//! Calls of every shape: functions of the system, and a library of our own for what the system does not have.
#![cfg(all(target_arch = "x86_64", target_pointer_width = "64", any(windows, target_os = "linux")))]
mod library;

use library::library;
use std::sync::Arc;
use tanda_core::{CType, CType::*, Error, Extern, Value};
use tanda_ffi::Library;

fn declared(lib: &str, name: &str, params: &[CType], result: Option<CType>) -> Extern {
    Extern { lib: lib.into(), name: name.into(), params: params.to_vec(), result, closing: None, span: Default::default() }
}

fn system(lib: &str, name: &str, params: &[CType], result: Option<CType>, args: &mut [Value]) -> Result<Value, Error> {
    tanda_ffi::call(Library::Name(lib), &declared(lib, name, params, result), args, &mut |_| {})
}

fn own(name: &str, params: &[CType], result: Option<CType>, args: &mut [Value]) -> Result<Value, Error> {
    let path = library();
    tanda_ffi::call(Library::File(path), &declared(path.to_str().unwrap(), name, params, result), args, &mut |_| {})
}

fn bytes(bytes: &[u8]) -> Value {
    Value::Bytes(Arc::new(bytes.to_vec()))
}
/// A text that ends in a zero
fn text(value: &Value) -> String {
    let Value::Bytes(bytes) = value else { panic!("{value:?}") };
    String::from_utf8(bytes.iter().copied().take_while(|b| *b != 0).collect()).unwrap()
}

#[test]
fn every_argument_at_its_place() {
    let params =
        [Out, I8, F32, U8, F64, I16, F32, U16, F64, I32, F32, U32, F64, I64, F32, U64, F64, Bool, F32, Cstr, F64, F32, I8, F64, Bool];
    let (int, float) = (Value::Int, Value::Float);
    let mut args = [
        bytes(&[0; 1000]),
        int(-128),
        float(1.5),
        int(255),
        float(-2.25),
        int(-32768),
        float(3.5),
        int(65535),
        float(4.75),
        int(i32::MIN.into()),
        float(-5.5),
        int(u32::MAX.into()),
        float(1e30),
        int(i64::MIN),
        float(6.5),
        int(i64::MAX),
        float(-0.0),
        Value::Bool(true),
        float(f64::NEG_INFINITY),
        Value::str("añ€"),
        float(7.125),
        float(f64::NAN),
        int(-1),
        float(9.0),
        Value::Bool(false),
    ];
    let len = own("mixed", &params, Some(I32), &mut args).unwrap();
    let want = format!(
        "-128 1.5 255 -2.25 -32768 3.5 65535 4.75 -2147483648 -5.5 4294967295 {} -9223372036854775808 6.5 9223372036854775807 -0 true -inf añ€ 7.125 NaN -1 9 false",
        1e30
    );
    assert_eq!((text(&args[0]), len), (want.clone(), Value::Int(want.len() as i64)));
}

/// The C library writes numbers in any order and any amount, which nothing else here can check as well.
#[test]
fn any_number_of_arguments_in_any_order() {
    let (lib, name) = if cfg!(windows) { ("msvcrt", "_snprintf") } else { ("libc.so.6", "snprintf") };
    let mut random = 0x9E37_79B9_7F4A_7C15_u64;
    let mut next = |n: u64| {
        random ^= random << 13;
        random ^= random >> 7;
        random ^= random << 17;
        (random >> 11) % n
    };
    for round in 0..600 {
        let count = round % 60;
        let mut params = vec![Out, U64, Cstr];
        let (mut format, mut want, mut rest) = (String::new(), String::new(), vec![]);
        for _ in 0..count {
            if next(2) == 0 {
                let n = next(1 << 40) as i64 - (1 << 39);
                format += "%lld ";
                want += &format!("{n} ");
                params.push(I64);
                rest.push(Value::Int(n));
            } else {
                let x = next(1 << 20) as f64 / 8.0 - 1000.0;
                format += "%.3f ";
                want += &format!("{x:.3} ");
                params.push(F64);
                rest.push(Value::Float(x));
            }
        }
        let mut args = vec![bytes(&[0; 4000]), Value::Int(4000), Value::str(&format)];
        args.extend(rest);
        let len = system(lib, name, &params, Some(I32), &mut args).unwrap();
        assert_eq!((text(&args[0]), len), (want.clone(), Value::Int(want.len() as i64)), "{format}");
    }
}

#[test]
fn the_stack_is_where_it_should_be() {
    for count in 0..40 {
        for ty in [I64, F64] {
            let value = if ty == I64 { Value::Int(1) } else { Value::Float(1.0) };
            let at = own("stack", &vec![ty; count], Some(I64), &mut vec![value; count]).unwrap();
            assert_eq!(at, Value::Int(8), "{count} arguments");
        }
    }
}

#[test]
fn floats_of_32_bits() {
    assert_eq!(own("half", &[F32], Some(F32), &mut [Value::Float(3.0)]).unwrap(), Value::Float(1.5));
    assert_eq!(own("half", &[F32], Some(F32), &mut [Value::Float(0.1)]).unwrap(), Value::Float((0.1_f32 / 2.0).into()));
    let mut args: Vec<Value> = (1..=10).map(|x| Value::Float(x.into())).collect();
    assert_eq!(own("small_floats", &[F32; 10], Some(F32), &mut args).unwrap(), Value::Float(385.0));
    assert_eq!(own("half", &[F32], Some(F32), &mut [Value::Float(f64::INFINITY)]).unwrap(), Value::Float(f64::INFINITY));
    let e = own("half", &[F32], Some(F32), &mut [Value::Float(1e39)]).unwrap_err();
    assert_eq!((e.code, e.msg.contains("does not fit in f32")), ("R001", true), "{e}");
}

/// The upper part of a register means nothing.
#[test]
fn results_have_the_declared_type() {
    let same = |x: i64, ty: CType| own("same", &[I64], Some(ty), &mut [Value::Int(x)]);
    let dirty = 0x1234_5678_9abc_def0_u64 as i64;
    for (x, ty, want) in [
        (dirty, I8, -16),
        (dirty, U8, 0xf0),
        (dirty, I16, 0xdef0_u16 as i16 as i64),
        (dirty, U16, 0xdef0),
        (dirty, I32, 0x9abc_def0_u32 as i32 as i64),
        (dirty, U32, 0x9abc_def0),
        (dirty, I64, dirty),
        (dirty, U64, dirty),
        (-1, I64, -1),
        (0x7f, I8, 127),
    ] {
        assert_eq!(same(x, ty).unwrap(), Value::Int(want), "{ty:?}");
    }
    assert_eq!(same(0x100, Bool).unwrap(), Value::Bool(false));
    assert_eq!(same(0x102, Bool).unwrap(), Value::Bool(true));
    let e = same(-1, U64).unwrap_err();
    assert_eq!((e.code, e.msg.contains("18446744073709551615")), ("R001", true), "{e}");
    assert_eq!(same(77, Ptr).unwrap(), Value::Ptr(77));
    assert_eq!(own("same", &[Ptr], Some(Ptr), &mut [Value::Ptr(u64::MAX)]).unwrap(), Value::Ptr(u64::MAX));
    assert_eq!(own("nothing", &[], None, &mut []).unwrap(), Value::Unit);
}

#[test]
fn numbers_that_do_not_fit() {
    for (ty, low, high) in [
        (I8, -128, 127),
        (U8, 0, 255),
        (I16, -32768, 32767),
        (U16, 0, 65535),
        (I32, i32::MIN.into(), i32::MAX.into()),
        (U32, 0, u32::MAX.into()),
    ] {
        for x in [low, high] {
            assert_eq!(own("same", &[ty], Some(ty), &mut [Value::Int(x)]).unwrap(), Value::Int(x));
        }
        for x in [low - 1, high + 1, i64::MIN, i64::MAX] {
            let e = own("same", &[ty], Some(ty), &mut [Value::Int(x)]).unwrap_err();
            assert_eq!((e.code, &*e.msg), ("R001", &*format!("argument 1 of same: {x} does not fit in {}", ty.word())));
        }
    }
    assert_eq!(own("same", &[U64], Some(U64), &mut [Value::Int(-1)]).unwrap_err().code, "R001");
}

#[test]
fn texts() {
    let give = |name: &str, ty, which| own(name, &[I32], Some(ty), &mut [Value::Int(which)]);
    let some = |s: &str| Value::some(Value::str(s));
    assert_eq!(give("narrow", Cstr, 0).unwrap(), Value::None);
    assert_eq!(give("narrow", Cstr, 1).unwrap(), some("añ€"));
    assert_eq!(give("narrow", Cstr, 2).unwrap_err().code, "R004");
    assert_eq!(give("narrow", Cstr, 3).unwrap(), some(""));
    assert_eq!(give("wide", Wstr, 0).unwrap(), Value::None);
    assert_eq!(give("wide", Wstr, 1).unwrap(), some("añ😀"));
    assert_eq!(give("wide", Wstr, 2).unwrap_err().code, "R004");
    assert_eq!(give("wide", Wstr, 3).unwrap(), some(""));
    assert_eq!(give("wide", Wstr, 4).unwrap(), some("a"));
    for (text, want) in [("", 0), ("añ😀", 4)] {
        assert_eq!(own("units", &[Wstr], Some(I32), &mut [Value::str(text)]).unwrap(), Value::Int(want));
    }
    for ty in [Cstr, Wstr] {
        let e = own("units", &[ty], Some(I32), &mut [Value::str("a\0b")]).unwrap_err();
        assert_eq!((e.code, e.msg.contains("zero character at 1")), ("R004", true), "{e}");
    }
}

#[test]
fn only_the_lent_bytes_change() {
    let fill = |args: &mut [Value]| own("fill", &[Out, U64, U8], None, args);
    let old = bytes(b"abc");
    let mut args = [old.clone(), Value::Int(2), Value::Int(120)];
    fill(&mut args).unwrap();
    assert_eq!((&args[0], &old), (&bytes(b"xxc"), &bytes(b"abc")));
    // The same bytes twice, read and written
    let (lib, name) = if cfg!(windows) { ("msvcrt", "memcpy") } else { ("libc.so.6", "memcpy") };
    let mut args = [old.clone(), bytes(b"xyz"), Value::Int(3)];
    system(lib, name, &[Out, In, U64], Some(Ptr), &mut args).unwrap();
    assert_eq!((&args[0], &old), (&bytes(b"xyz"), &bytes(b"abc")));
    let mut args = [bytes(b""), Value::Int(0), Value::Int(1)];
    fill(&mut args).unwrap();
    assert_eq!(args[0], bytes(b""));
    // How the memory behind a Ptr is read
    let at = own("narrow", &[I32], Some(Ptr), &mut [Value::Int(1)]).unwrap();
    let mut args = [bytes(&[0; 6]), at, Value::Int(6)];
    system(lib, name, &[Out, Ptr, U64], Some(Ptr), &mut args).unwrap();
    assert_eq!(text(&args[0]), "añ€");
}

#[test]
fn a_result_may_lie_inside_of_an_argument() {
    let some = |s: &str| Value::some(Value::str(s));
    // As `strstr` and `strchr` do it: what was lent has to live until the result is copied.
    for text in ["añ€".to_string(), "x".repeat(40), "ñ".repeat(100_000)] {
        for ty in [Cstr, Wstr] {
            assert_eq!(own("same", &[ty], Some(ty), &mut [Value::str(&text)]).unwrap(), some(&text));
        }
        let with_end = format!("{text}\0");
        assert_eq!(own("same", &[In], Some(Cstr), &mut [bytes(with_end.as_bytes())]).unwrap(), some(&text));
    }
}

#[test]
fn what_is_not_there() {
    let lib = if cfg!(windows) { "kernel32" } else { "libc.so.6" };
    let e = system(lib, "no_such_function", &[], None, &mut []).unwrap_err();
    assert_eq!((e.code, &*e.msg), ("R012", &*format!("{lib} has no function \"no_such_function\"")));
    for name in ["no_such_library", "", "a\0b", "."] {
        let e = system(name, "f", &[], None, &mut []).unwrap_err();
        assert_eq!(e.code, "R012", "{e}");
    }
    let missing = library().with_file_name("other.so");
    let e = tanda_ffi::call(Library::File(&missing), &declared("./other.so", "f", &[], None), &mut [], &mut |_| panic!()).unwrap_err();
    assert_eq!((e.code, e.msg.contains("./other.so")), ("R012", true), "{e}");
    let e = own("nothing", &[I32; 1001], None, &mut vec![Value::Int(0); 1001]).unwrap_err();
    assert_eq!(e.code, "R012", "{e}");
    // A library is never looked for where the program is.
    let here = library().file_name().unwrap().to_str().unwrap();
    assert_eq!(system(here, "nothing", &[], None, &mut []).unwrap_err().code, "R012");
    // It is there, and is no library.
    let text = library().with_file_name("text.so");
    std::fs::write(&text, "hello").unwrap();
    let mut told = vec![];
    let e =
        tanda_ffi::call(Library::File(&text), &declared("./text.so", "f", &[], None), &mut [], &mut |runs| told.push(runs)).unwrap_err();
    assert_eq!((e.code, told), ("R012", vec![true, false]), "{e}");
}

#[test]
fn from_several_threads() {
    std::thread::scope(|s| {
        for n in 0..8 {
            s.spawn(move || {
                for i in 0..500 {
                    let x = Value::Int(n * 1000 + i);
                    assert_eq!(own("same", &[I64], Some(I64), &mut [x.clone()]).unwrap(), x);
                }
            });
        }
    });
}

#[cfg(target_os = "linux")]
#[test]
fn functions_of_linux() {
    let (int, float) = (Value::Int, Value::Float);
    assert_eq!(system("libm.so.6", "pow", &[F64, F64], Some(F64), &mut [float(2.0), float(10.0)]).unwrap(), float(1024.0));
    assert_eq!(system("libm.so.6", "sqrtf", &[F32], Some(F32), &mut [float(2.25)]).unwrap(), float(1.5));
    assert_eq!(system("libm.so.6", "ldexp", &[F64, I32], Some(F64), &mut [float(1.5), int(3)]).unwrap(), float(12.0));
    assert_eq!(system("libc.so.6", "abs", &[I32], Some(I32), &mut [int(-5)]).unwrap(), int(5));
    assert_eq!(system("libc.so.6", "strlen", &[Cstr], Some(U64), &mut [Value::str("añ")]).unwrap(), int(3));
    let order = system("libc.so.6", "strcmp", &[Cstr, Cstr], Some(I32), &mut [Value::str("a"), Value::str("b")]).unwrap();
    assert!(matches!(order, Value::Int(n) if n < 0), "{order:?}");
    assert_eq!(
        system("libc.so.6", "strerror", &[I32], Some(Cstr), &mut [int(2)]).unwrap(),
        Value::some(Value::str("No such file or directory"))
    );
    assert_eq!(system("libc.so.6", "getenv", &[Cstr], Some(Cstr), &mut [Value::str("NO_SUCH_VARIABLE_")]).unwrap(), Value::None);
    let e = system("m", "pow", &[F64, F64], Some(F64), &mut [float(2.0), float(10.0)]).unwrap_err();
    assert!(e.code == "R012" && e.msg.contains("libm.so.6"), "{e}");
}

/// They show no window and change nothing.
#[cfg(windows)]
#[test]
fn functions_of_windows() {
    let (int, text) = (Value::Int, |s: &str| Value::str(s));
    for name in ["user32", "USER32", "user32.dll"] {
        assert!(matches!(system(name, "GetSystemMetrics", &[I32], Some(I32), &mut [int(0)]).unwrap(), Value::Int(n) if n >= 0));
    }
    assert_eq!(system("kernel32", "MulDiv", &[I32, I32, I32], Some(I32), &mut [int(-7), int(6), int(2)]).unwrap(), int(-21));
    assert_eq!(system("kernel32", "lstrlenW", &[Wstr], Some(I32), &mut [text("añ😀")]).unwrap(), int(4));
    assert_eq!(system("kernel32", "lstrlenA", &[Cstr], Some(I32), &mut [text("añ")]).unwrap(), int(3));
    let own_id = int(std::process::id().into());
    assert_eq!(system("kernel32", "GetCurrentProcessId", &[], Some(U32), &mut []).unwrap(), own_id);
    assert_eq!(system("kernel32", "GetCurrentProcess", &[], Some(Ptr), &mut []).unwrap(), Value::Ptr(u64::MAX));
    // Four of its eight arguments are on the stack.
    let params = [U32, U32, Wstr, I32, Out, I32, Ptr, Ptr];
    let mut args = [int(65001), int(0), text("añ😀"), int(-1), bytes(&[1; 10]), int(10), Value::Ptr(0), Value::Ptr(0)];
    assert_eq!(system("kernel32", "WideCharToMultiByte", &params, Some(I32), &mut args).unwrap(), int(8));
    assert_eq!(args[4], bytes("añ😀\0\u{1}\u{1}".as_bytes()));
    let mut args = [bytes(&[0; 520]), int(260)];
    let len = system("kernel32", "GetSystemDirectoryW", &[Out, U32], Some(U32), &mut args).unwrap();
    assert!(matches!(len, Value::Int(n) if n > 3 && n < 260), "{len:?}");
    let line = system("kernel32", "GetCommandLineW", &[], Some(Wstr), &mut []).unwrap();
    assert!(matches!(line, Value::Some(_)), "{line:?}");
    assert_eq!(system("ntdll", "sqrt", &[F64], Some(F64), &mut [Value::Float(2.25)]).unwrap(), Value::Float(1.5));
    // The name of an API set, which is no file
    assert_eq!(system("api-ms-win-core-processthreads-l1-1-0", "GetCurrentProcessId", &[], Some(U32), &mut []).unwrap(), own_id);
    // The error of the last call is still there for the next one.
    let missing = system("kernel32", "GetModuleHandleW", &[Wstr], Some(Ptr), &mut [text("no such module")]).unwrap();
    std::fs::metadata("another file that is not there").unwrap_err();
    assert_eq!((missing, system("kernel32", "GetLastError", &[], Some(U32), &mut []).unwrap()), (Value::Ptr(0), int(126)));
}

/// The mark is set when a function is entered, and not before.
#[test]
fn a_library_is_owed_when_it_was_entered() {
    use tanda_core::foreign::Closing;
    let lib = library().to_str().unwrap();
    let closing = Arc::new(Closing::new(lib, "nothing", Default::default()));
    let with = |f: Extern, closing: &Arc<Closing>| Extern { closing: Some(closing.clone()), ..f };
    let call = |f: &Extern, args: &mut [Value]| tanda_ffi::call(Library::File(library()), f, args, &mut |_| {});
    let same = with(declared(lib, "same", &[I8], Some(I8)), &closing);
    assert_eq!(call(&same, &mut [Value::Int(300)]).unwrap_err().code, "R001");
    assert_eq!(call(&with(declared(lib, "not_there", &[], None), &closing), &mut []).unwrap_err().code, "R012");
    assert!(!closing.is_owed());
    assert_eq!(call(&same, &mut [Value::Int(3)]).unwrap(), Value::Int(3));
    assert!(closing.is_owed());
    assert_eq!(call(&closing.function(), &mut []).unwrap(), Value::Unit);
    assert!(!closing.is_owed());
    // An error of ours comes after the function: it was entered all the same.
    assert_eq!(call(&with(declared(lib, "narrow", &[I32], Some(Cstr)), &closing), &mut [Value::Int(2)]).unwrap_err().code, "R004");
    assert!(closing.is_owed());
    // Without the function that closes it, no other one is called.
    let missing = Arc::new(Closing::new(lib, "not_there", Default::default()));
    let e = call(&with(declared(lib, "crash", &[], None), &missing), &mut []).unwrap_err();
    assert!(e.code == "R012" && e.msg.contains("has no function \"not_there\"") && e.msg.contains("closes it"), "{e}");
    assert!(!missing.is_owed());
}
