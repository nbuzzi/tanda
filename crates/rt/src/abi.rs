//! The one table of functions that native code calls, and what is handed to them. docs/ir.md says how the IR calls them; this says what
//! they are. Each entry can be replaced by one written in Tanda, and nothing else notices.
//!
//! # Convention
//!
//! `extern "C"` of the system. Every function has the type `extern "C" fn(*mut Context, u64, ...) -> u64`, with 0 to 5 words behind the
//! context, so there is one way to call them all, and nothing goes through registers for Floats.
//!
//! | | Windows | Linux and others (System V) |
//! |---|---|---|
//! | context, then words | rcx, rdx, r8, r9, then `[rsp + 32]`, `[rsp + 40]`, ... | rdi, rsi, rdx, rcx, r8, r9, then `[rsp]`, `[rsp + 8]`, ... |
//! | room above the return address | 32 bytes always, which belong to the called function | none |
//! | result | rax | rax |
//! | stay the same | rbx rbp rdi rsi r12 to r15, xmm6 to xmm15 | rbx rbp r12 to r15, no xmm |
//! | may be changed | all others, also the upper halves of ymm6 to ymm15 | all others |
//!
//! On both: `rsp` is a multiple of 16 at the `call` instruction, the direction flag is clear, and nothing below `rsp` is safe on Windows
//! (128 bytes are on System V; do not use them). On Windows a frame of 4096 bytes or more touches each page in order, from the top, before
//! it uses any of it: the guard page is found that way.
//!
//! A Bool is 0 or 1 in the whole word, in both directions. `i64` and `bool` words and addresses are all `u64` in the Rust functions.
//!
//! # Results and errors
//!
//! Without `fails` the word is the result, and means nothing when there is none. With `fails` it is 0 for good and 1 for failed, and the
//! result is in `Context::out`, written only when it was good. A function that failed has put the error into the context with `raise`.
//! The functions called `fail_...` only do that: they do not `fail` themselves, and the program goes on to `place` and to its way out.
//!
//! No panic leaves a function: `extern "C"` ends the process, because generated code has no tables for unwinding. What calls `crates/std`
//! or the host catches panics and makes them R009.
//!
//! # Who owns what
//!
//! Each argument in the table has one of these words in front of its type:
//!
//! | Word | Is | Afterwards |
//! |---|---|---|
//! | | a number or a Bool | |
//! | `lend` | an object | still belongs to the caller, with as many owners as before |
//! | `give` | an object with one owner less for the caller | belongs to the function, **also when it fails** |
//! | `at` | the address of a value in memory, laid out as `layout` says | nothing in it has changed, the caller still owns what is in it |
//! | `take` | the same | the function owns what was in it, also when it fails. The memory means nothing any more |
//! | `change` | the address of a value that a variable has | there is a value there, perhaps another one, also when it failed. The caller has no copy of it in registers over the call |
//! | `to` | the address of room for a value | there is a value there that the caller owns, or, after a failure, nothing that means anything |
//!
//! and each result: nothing for a number, `own` for an object that the caller owns, `inside` for an address inside of an object, which is
//! right until that object changes or is freed. `?` behind `ptr` says that it can be null, and then there is nothing.
//!
//! # Steps
//!
//! `more` counts the steps that it is given, and `builtin`, `builtin_change` and `print` count what SPEC.md says for the whole operation,
//! after it went well. **No other function counts anything**: the lowered code does, with `step`. `limits` stands at all that use the
//! fuel, also those that only bring the next look at the clock closer because they did much work that does not count (`hurry`).
use crate::context::Context;
use crate::*;
use tanda_ir::{Runtime, Sig, Type};

type F0 = unsafe extern "C" fn(*mut Context) -> u64;
type F1 = unsafe extern "C" fn(*mut Context, u64) -> u64;
type F2 = unsafe extern "C" fn(*mut Context, u64, u64) -> u64;
type F3 = unsafe extern "C" fn(*mut Context, u64, u64, u64) -> u64;
type F4 = unsafe extern "C" fn(*mut Context, u64, u64, u64, u64) -> u64;
type F5 = unsafe extern "C" fn(*mut Context, u64, u64, u64, u64, u64) -> u64;

/// The function, by how many words it gets behind the context.
#[derive(Debug, Clone, Copy)]
pub enum Code {
    W0(F0),
    W1(F1),
    W2(F2),
    W3(F3),
    W4(F4),
    W5(F5),
}

#[derive(Debug, Clone, Copy)]
pub struct Entry {
    pub name: &'static str,
    /// Read by `signature`
    pub sig: &'static str,
    pub code: Code,
    pub about: &'static str,
}

const fn e(name: &'static str, sig: &'static str, code: Code, about: &'static str) -> Entry {
    Entry { name, sig, code, about }
}

use Code::*;

/// `type` is always a number of `layout::Types`: of the list, map or object itself, or of the value that an address leads to.
pub const ALL: &[Entry] = &[
    // Steps
    e("more", "(steps: i64) fails limits", W1(limits::more), "counts these steps when `step` said true; looks at the clock. R009"),
    // Memory
    e("new", "(body: i64) -> own ptr fails", W1(memory::new), "an object with one owner, length, room and information 0, and a body of so many bytes with undefined contents: boxes and closures"),
    e("drop", "(object: give ptr, type: i64)", W2(memory::drop), "what `release` calls when the last owner is gone; the count means nothing any more. Frees the object and releases what is in it, however deep, without using the stack for it"),
    e("free", "(object: give ptr)", W1(memory::free), "only the memory of an object with one owner, whose contents were moved out of it"),
    // Lists. The items begin at `BODY`.
    e("list_new", "(type: i64, room: i64) -> own ptr fails", W2(lists::list_new), "an empty list with room for at least so many items. R009 when that is more than the limit"),
    e("list_room", "(list: give ptr, type: i64, more: i64) -> own ptr fails limits", W3(lists::list_room), "the same items in a list with one owner and room for more: the same object if it can be. Push is: `unique` and `LEN` below `CAP`, else this; then store the item at `LEN` and add 1. The room is never larger than the limit of items, so nobody else looks at that limit. R009"),
    e("list_push", "(place: change ptr, type: i64, item: take ptr) fails limits", W3(lists::list_push), "all of push at once, for a list that is in memory"),
    e("list_at", "(list: lend ptr, type: i64, at: i64) -> inside ptr fails", W3(lists::list_at), "the address of an item; -1 is the last one. R002. In the quick way, compare the position without sign with `LEN`"),
    e("list_change", "(place: change ptr, type: i64, at: i64) -> inside ptr fails limits", W3(lists::list_change), "the same, to write there: the list has one owner afterwards. R002, looked at before anything is copied"),
    e("list_concat", "(a: give ptr, b: lend ptr, type: i64) -> own ptr fails limits", W3(lists::list_concat), "`a + b`, in the memory of `a` when it has one owner and room. R009"),
    e("list_range", "(from: i64, to: i64) -> own ptr fails limits", W2(lists::list_range), "a range as a list of Int. R009"),
    e("combine", "(how: i64, list: lend ptr, keys: lend ptr, call: i64, result: to ptr) fails limits", W5(lists::combine), "the end of sort_by (0), min_by (1), max_by (2), group_by (3) and partition (4), when the function gave a key for each item. `call` says the types: its arguments are the list and the list of keys"),
    // Text and bytes
    e("str_concat", "(a: give ptr, b: lend ptr) -> own ptr fails limits", W2(text::str_concat), "`a + b`, in the memory of `a` when it has one owner and room. R009"),
    e("str_join", "(texts: at ptr, count: i64) -> own ptr fails", W2(text::str_join), "so many Str that lie side by side, as one: `a + b + c` and f-strings. R009"),
    e("str_int", "(x: i64) -> own ptr fails", W1(text::str_int), "a whole number as text"),
    e("str_of", "(value: at ptr, type: i64) -> own ptr fails", W2(text::str_of), "any value as text, as `{x}` in an f-string and as `str` give it"),
    e("str_format", "(value: at ptr, type: i64, format: lend ptr) -> own ptr fails", W3(text::str_format), "`{x:format}`"),
    e("str_len", "(text: lend ptr) -> i64 pure", W1(text::str_len), "characters. Writes them into `INFO`, so ask there first"),
    e("str_compare", "(a: lend ptr, b: lend ptr) -> i64 pure", W2(text::str_compare), "-1, 0 or 1"),
    e("str_equal", "(a: lend ptr, b: lend ptr) -> bool pure", W2(text::str_equal), "the same bytes. In the quick way, compare the addresses and `LEN` first"),
    e("str_char", "(text: lend ptr, at: i64) -> own ptr fails", W2(text::str_char), "the character that begins at this byte, as a Str; its `LEN` leads to the next one"),
    e("slice", "(value: lend ptr, type: i64, from: i64, to: i64) -> own ptr fails", W4(text::slice), "`x[from..to]` of a Str (characters), Bytes or list. R002"),
    // Any two values of one type
    e("equal", "(a: at ptr, b: at ptr, type: i64) -> bool pure", W3(values::equal), "`==`"),
    e("compare", "(a: at ptr, b: at ptr, type: i64) -> i64 pure", W3(values::compare), "for `<` and the like: -1, 0, 1, or 2 when they have no order, because something is not a number"),
    e("float_rem", "(a: i64, b: i64) -> i64 pure", W2(values::float_rem), "`a % b` of two Floats, given and returned as bits"),
    // Maps. `BODY` has the address of the entries.
    e("map_new", "(type: i64) -> own ptr fails", W1(maps::map_new), "an empty map"),
    e("map_find", "(map: lend ptr, type: i64, key: at ptr) -> i64 pure", W3(maps::map_find), "the position of the entry, or -1"),
    e("map_at", "(map: lend ptr, type: i64, key: at ptr) -> inside ptr fails", W3(maps::map_at), "the address of the entry, `m[k]`. R002"),
    e("map_change", "(place: change ptr, type: i64, key: at ptr) -> inside ptr fails limits", W3(maps::map_change), "the same, to write to its value: the map has one owner afterwards. R002, looked at before anything is copied"),
    e("map_put", "(place: change ptr, type: i64, key: take ptr, value: take ptr) fails limits", W4(maps::map_put), "`m[k] = v`: a new entry goes to the end, an old one keeps its place and its key. R009"),
    // Json
    e("json_of", "(value: take ptr, type: i64) -> own ptr fails", W2(json::json_of), "any value that JSON can hold, as Json. R004, R009"),
    e("json_field", "(json: lend ptr, name: lend ptr) -> own ptr fails", W2(json::json_field), "`j.name`. R003"),
    e("json_index", "(json: lend ptr, key: at ptr, type: i64) -> own ptr fails", W3(json::json_index), "`j[key]`, by Int or Str. R002"),
    e("json_walk", "(json: lend ptr, keys: at ptr, count: i64) -> own ptr fails", W3(json::json_walk), "what so many keys, Json side by side, lead to when the place is going to change: the words of R002 are others than in json_index"),
    e("json_set", "(place: change ptr, keys: at ptr, count: i64, value: give ptr) fails limits", W4(json::json_set), "`j[a][b] = value`. R002, R009"),
    e("json_items", "(json: lend ptr, type: i64) -> own ptr fails", W2(json::json_items), "the list in it, for a loop. `type` is `[Json]`. R004 `expected a list, found ...` in the words of `crates/vm`, which are others than those of `json.list`"),
    e("json_between", "(json: lend ptr, from: i64, to: i64) -> bool pure", W3(json::json_between), "whether it is a whole number from here to there, both included, for the pattern `1..=9`. `1.0` is none"),
    e("json_weight", "(json: lend ptr) -> i64 pure", W1(json::json_weight), "the weight of the text, list or map in it, as SPEC.md counts steps"),
    // Everything else in `builtins::ALL`
    e("builtin", "(call: i64, args: at ptr, result: to ptr) fails limits", W3(builtins::builtin), "any builtin with `Run::Pure` or `Run::Host` that changes no argument, with values converted on the way in and out. `call` is a position in `Tables::calls`. Counts its steps"),
    e("builtin_change", "(call: i64, place: change ptr, args: at ptr, result: to ptr) fails limits", W4(builtins::builtin_change), "one that changes its first argument, which is at `place` and not in the arguments. Counts its steps"),
    e("print", "(value: at ptr, type: i64) fails limits", W2(builtins::print), "one line. Counts its steps"),
    // Errors: each makes one, and the program goes on to `place` and out
    e("fail_int", "(op: i64, a: i64, b: i64)", W3(errors::fail_int), "R001 of + (0), - (1), * (2), / (3), % (4)"),
    e("fail_index", "(at: i64, length: i64)", W2(errors::fail_index), "R002, no such item in a list"),
    e("fail_deep", "()", W0(errors::fail_deep), "R009, `enter` said true"),
    e("fail_text", "(text: lend ptr)", W1(errors::fail_text), "R008 of `fail(text)` and `option.expect`"),
    e("fail_none", "()", W0(errors::fail_none), "R008 of `x?` on None"),
    e("fail_err", "(value: at ptr, type: i64)", W2(errors::fail_err), "R008 of `x?` on Err, with what is in it"),
    e("fail_check", "(check: i64, left: at ptr?, right: at ptr?, words: lend ptr?)", W4(errors::fail_check), "R005, R006, R007. `check` is a position in `Tables::checks`, `left` and `right` are the sides of a comparison, `words` the Str of `assert c, words`"),
    // `try`
    e("try_begin", "() -> i64", W0(errors::try_begin), "a savepoint of the host"),
    e("try_caught", "(savepoint: i64) -> own ptr fails", W1(errors::try_caught), "the body of `try` failed: takes back the changes of files and gives the words of the error, for Err. Fails with the same error when it is R009, which goes through, or with a worse one when the files cannot be taken back"),
];

/// How an argument or a result is owned. The table above says what each one means.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum How {
    Plain,
    Lend,
    Give,
    At,
    Take,
    Change,
    To,
    Own,
    Inside,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Param {
    pub name: String,
    pub how: How,
    pub ty: Type,
    pub null: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Signature {
    pub params: Vec<Param>,
    pub result: Option<Param>,
    pub fails: bool,
    pub limits: bool,
    pub pure: bool,
}

pub fn find(name: &str) -> Option<&'static Entry> {
    ALL.iter().find(|e| e.name == name)
}

/// How a module of the IR declares this function.
pub fn declare(name: &str) -> Option<Runtime> {
    let s = signature(find(name)?.sig);
    let sig = Sig { params: s.params.iter().map(|p| p.ty).collect(), results: s.result.iter().map(|r| r.ty).collect(), fails: s.fails };
    Some(Runtime { name: name.to_string(), sig, pure: s.pure, limits: s.limits })
}

/// Where the function is, for the linker and for the interpreter of the IR.
pub fn address(name: &str) -> Option<usize> {
    Some(match find(name)?.code {
        W0(f) => f as *const () as usize,
        W1(f) => f as *const () as usize,
        W2(f) => f as *const () as usize,
        W3(f) => f as *const () as usize,
        W4(f) => f as *const () as usize,
        W5(f) => f as *const () as usize,
    })
}

impl Code {
    /// Words behind the context
    pub fn words(self) -> usize {
        match self {
            W0(_) => 0,
            W1(_) => 1,
            W2(_) => 2,
            W3(_) => 3,
            W4(_) => 4,
            W5(_) => 5,
        }
    }
}

/// Reads a signature of the table. It only gets text from this file, so it panics on a mistake, and a test reads them all.
pub fn signature(text: &str) -> Signature {
    let (params, rest) = text.strip_prefix('(').and_then(|t| t.split_once(')')).expect("(params)");
    let params = params.split(',').map(str::trim).filter(|p| !p.is_empty());
    let params = params.map(|p| {
        let (name, what) = p.split_once(": ").expect("name: type");
        param(name, what)
    });
    let mut out = Signature { params: params.collect(), result: None, fails: false, limits: false, pure: false };
    let mut rest = rest.trim();
    if let Some(result) = rest.strip_prefix("-> ") {
        let words = if result.starts_with("own ") || result.starts_with("inside ") { 2 } else { 1 };
        let end = result.match_indices(' ').nth(words - 1).map_or(result.len(), |(i, _)| i);
        out.result = Some(param("", &result[..end]));
        rest = &result[end..];
    }
    for word in rest.split_whitespace() {
        match word {
            "fails" => out.fails = true,
            "limits" => out.limits = true,
            "pure" => out.pure = true,
            other => panic!("unknown word {other} in {text}"),
        }
    }
    out
}

fn param(name: &str, what: &str) -> Param {
    let (how, ty) = what.split_once(' ').unwrap_or(("", what));
    let how = match how {
        "" => How::Plain,
        "lend" => How::Lend,
        "give" => How::Give,
        "at" => How::At,
        "take" => How::Take,
        "change" => How::Change,
        "to" => How::To,
        "own" => How::Own,
        "inside" => How::Inside,
        other => panic!("unknown word {other}"),
    };
    let ty = match ty.trim_end_matches('?') {
        "i64" => Type::I64,
        "bool" => Type::Bool,
        "ptr" => Type::Ptr,
        other => panic!("unknown type {other}"),
    };
    Param { name: name.to_string(), how, ty, null: what.ends_with('?') }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn table_is_sound() {
        let mut seen = HashSet::new();
        for e in ALL {
            assert!(seen.insert(e.name), "{} is there twice", e.name);
            let s = signature(e.sig);
            assert_eq!(s.params.len(), e.code.words(), "{}", e.name);
            for p in s.params.iter().chain(&s.result) {
                assert_eq!(p.how == How::Plain, p.ty != Type::Ptr, "{}: say who owns {}", e.name, p.name);
            }
            assert!(address(e.name).is_some_and(|a| a != 0));
        }
    }

    /// The IR accepts every declaration, and so does a module that has them all.
    #[test]
    fn the_ir_can_declare_them() {
        let runtime = ALL.iter().map(|e| declare(e.name).unwrap()).collect();
        let module = tanda_ir::Module { runtime, ..Default::default() };
        tanda_ir::verify::verify(&module).unwrap();
        assert_eq!(tanda_ir::text::parse(&tanda_ir::text::print(&module)).unwrap(), module);
    }
}
