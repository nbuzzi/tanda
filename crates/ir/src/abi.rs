//! The hinge between compiled code and the runtime: the context, and the table of functions. crates/rt has their code, one entry for each
//! line here, in the same order. docs/ir.md says how they are called.
use crate::Kind::{self, *};

// Places in the context
pub const LEFT: i32 = 0;
pub const DEPTH: i32 = 8;
pub const STACK_END: i32 = 16;
pub const FUNCTIONS: i32 = 24;
pub const RUNTIME: i32 = 32;
pub const AREA: i32 = 40;

/// Registers for the arguments of a function of the runtime, besides the context
pub const RT_ARGS: usize = 5;
/// And for its results
pub const RT_RESULTS: usize = 2;
/// Between functions of the program
pub const WHOLE_ARGS: usize = 6;
pub const WHOLE_RESULTS: usize = 7;
pub const FLOAT_REGS: usize = 8;
/// A value with more components is a box.
pub const MOST_PARTS: usize = 16;
/// What `enter` leaves free on the stack for the frame of a function and for the runtime
pub const STACK_ROOM: usize = 1 << 20;

/// The two results of a function of the runtime, in rax and rdx
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Pair {
    pub a: u64,
    pub b: u64,
}

/// What stands in the table: the context, then the arguments. It unwinds only into who called it from Rust, such as an interpreter of the IR,
/// and leaves compiled code in its own way (docs/ir.md, "When it cannot go on").
#[cfg(target_arch = "x86_64")]
pub type Function = unsafe extern "sysv64-unwind" fn(*mut u8, u64, u64, u64, u64, u64) -> Pair;
#[cfg(not(target_arch = "x86_64"))]
pub type Function = unsafe extern "C-unwind" fn(*mut u8, u64, u64, u64, u64, u64) -> Pair;

pub struct Rt {
    pub name: &'static str,
    /// The fixed ones
    pub args: &'static [Kind],
    pub results: &'static [Kind],
    /// More arguments follow, all of them through `area`.
    pub more_args: bool,
    /// More results follow, all of them through `area`.
    pub more_results: bool,
    /// The first result is a status, and with 1 the error is in the context.
    pub fails: bool,
    /// Positions of arguments that it takes, with status 1 too. All others are borrowed.
    pub takes: &'static [u8],
    /// It depends on nothing but its arguments and what they point to, and changes nothing that can be seen.
    pub plain: bool,
    pub about: &'static str,
}

const fn rt(name: &'static str, args: &'static [Kind], results: &'static [Kind], about: &'static str) -> Rt {
    Rt { name, args, results, more_args: false, more_results: false, fails: false, takes: &[], plain: false, about }
}
const fn more(r: Rt) -> Rt {
    Rt { more_args: true, ..r }
}
const fn gives_more(r: Rt) -> Rt {
    Rt { more_results: true, ..r }
}
const fn fails(r: Rt) -> Rt {
    Rt { fails: true, ..r }
}
const fn takes(r: Rt, takes: &'static [u8]) -> Rt {
    Rt { takes, ..r }
}
const fn plain(r: Rt) -> Rt {
    Rt { plain: true, ..r }
}

/// `site`, `type`, `call`, `check`, `constant` and `block` are positions: in `Module::sites`, in the tables that `lower` gives beside the
/// module, and in `Module::blocks`.
pub const TABLE: &[Rt] = &[
    // Blocks
    rt("free", &[Ptr], &[], "a block whose count became 0, with everything that only it refers to"),
    rt("block_new", &[Int], &[Ptr], "(block) a box or function with count 1, whose contents are all 0"),
    takes(rt("block_own", &[Ptr], &[Ptr], "a box that nobody else has: the same one, or a copy"), &[0]),
    gives_more(rt("constant", &[Int], &[], "(constant) one that is no number and no text, owned")),
    // Limits
    fails(rt("look", &[Int, Int], &[Int], "(n, site) after `step n` went below 0: the budget and the clock")),
    fails(rt("too_deep", &[Int], &[Int], "(site) always 1")),
    // Errors. All give 1.
    fails(rt("fail_int", &[Int, Int, Int, Int], &[Int], "(0 + 1 - 2 * 3 / 4 %, a, b, site) R001")),
    fails(rt("fail_text", &[Ptr, Int], &[Int], "(message, site) R008, of fail()")),
    fails(rt("fail_none", &[Int], &[Int], "(site) R008, `x?` of None")),
    more(fails(rt("fail_err", &[Int, Int], &[Int], "(type, site, the value in Err) R008, `x?` of Err"))),
    fails(rt("fail_index", &[Int, Int, Int], &[Int], "(position, length, site) R002 of a list")),
    more(fails(rt("fail_check", &[Int, Int], &[Int], "(check, site, both sides if it has them, the message if it has one) R005 to R007"))),
    // try
    rt("savepoint", &[], &[Int], "of the host"),
    fails(rt("catch", &[Int], &[Int, Ptr], "(savepoint) takes back the files. 0 and the message, or 1 when the error goes on: R009")),
    // Lists
    rt("list_new", &[Int, Int], &[Ptr], "(block, room) without items"),
    takes(rt("list_own", &[Ptr], &[Ptr], "a list that nobody else has: the same one, or a copy"), &[0]),
    takes(
        fails(rt(
            "list_room",
            &[Ptr, Int, Int],
            &[Int, Ptr],
            "(list, more, site) one that nobody else has, with room for more items, and never for more than the limit allows. R009",
        )),
        &[0],
    ),
    takes(fails(rt("list_extend", &[Ptr, Ptr, Int], &[Int, Ptr], "(list, other, site) adds the items. R009")), &[0]),
    fails(rt(
        "list_range",
        &[Int, Int, Int, Int, Int],
        &[Int, Ptr],
        "(block, from, to, site, costs) of Int. Costs the result, or 0: nothing",
    )),
    // Texts. Bytes are texts too, whose marks say nothing.
    takes(fails(rt("text_add", &[Ptr, Ptr, Int], &[Int, Ptr], "(text, other, site) in place when it can. R009")), &[0]),
    more(fails(rt(
        "text_join",
        &[Int, Int, Int],
        &[Int, Ptr],
        "(how many, costs, site, texts) 0: costs all but the first, also when the text gets too long, 1: costs the result, 2: costs all, like 0, 3: nothing",
    ))),
    plain(rt("text_equal", &[Ptr, Ptr], &[Bool], "without cost, for patterns")),
    rt("next_char", &[Ptr, Int], &[Ptr, Int], "(text, position in bytes) a text of one character and the next position, or null"),
    // Any type. Its components follow.
    more(fails(rt("equal", &[Int, Int], &[Int, Bool], "(type, site, a, b) `==`. Costs the lighter one"))),
    more(fails(rt(
        "order",
        &[Int, Int],
        &[Int, Int],
        "(type, site, a, b) for `<` and the like: 0 less, 1 equal, 2 greater, 3 none. Costs the lighter one",
    ))),
    more(rt("same", &[Int], &[Bool], "(type, a, b) `==` without cost, for patterns")),
    more(rt("show", &[Int], &[Ptr], "(type, value) the text in an f-string, without cost")),
    more(fails(rt("format", &[Int, Ptr, Int], &[Int, Ptr], "(type, format, site, value) with what stands after `:`"))),
    more(fails(rt("print", &[Int, Int], &[Int], "(type, site, value) one line. Costs the value"))),
    plain(rt("float_rem", &[Int, Int], &[Int], "(bits, bits) `%` of Float")),
    // Everything that works on values of the interpreter until it has code of its own
    gives_more(more(fails(rt("call", &[Int, Int], &[Int], "(call, site, arguments) gives the result. Costs what SPEC.md says")))),
    gives_more(more(fails(rt(
        "change",
        &[Int, Int, Int],
        &[Int],
        "(call, site, how many components the place has, the place, which it takes, then arguments) gives the place, also with status 1, \
         then the result, which is 0 then",
    )))),
    // Texts with numbers in them. Two bits of `marks` for each of the first 32 parts: a text, or one of the `SHOWN_`s below.
    more(fails(rt(
        "text_build",
        &[Int, Int, Int, Int],
        &[Int, Ptr],
        "(how many, marks, costs, site, parts) one text of them, as an f-string shows them. Costs as `text_join`",
    ))),
    takes(
        more(fails(rt(
            "text_grow",
            &[Ptr, Int, Int, Int, Int],
            &[Int, Ptr],
            "(text, how many, marks, site of the f-string of all parts or -1, site, parts) in place when it can. Costs all of them, and an \
             f-string twice. R009",
        ))),
        &[0],
    ),
    // Maps. The address is that of the value, inside of the map: it is good until the map changes or goes away. A key is borrowed, and kept
    // when it is new. The first two of each kind are for keys with one component, and the third for any other key.
    rt("map_new", &[Int, Int], &[Ptr], "(block, how many entries will come) without entries"),
    plain(rt("map_int", &[Ptr, Int], &[Bool, Addr], "(map, key) whether it is there, and its value")),
    plain(rt("map_text", &[Ptr, Ptr], &[Bool, Addr], "(map, key) the same")),
    plain(more(rt("map_find", &[Ptr], &[Bool, Addr], "(map, key) the same"))),
    fails(rt(
        "map_put_int",
        &[Ptr, Int, Int, Int],
        &[Int, Addr],
        "(map that nobody else has, key, most, site) the place for its value, which is all 0 when the key is new. R009 for more entries than \
         `most` or the limit",
    )),
    fails(rt("map_put_text", &[Ptr, Ptr, Int, Int], &[Int, Addr], "(map, key, most, site) the same")),
    more(fails(rt("map_put", &[Ptr, Int, Int], &[Int, Addr], "(map, most, site, key) the same"))),
    more(fails(rt("fail_key", &[Int, Ptr, Int], &[Int], "(type, map, site, key) R002, the key is not there"))),
];

/// What a part of `text_build` is, when it is no text. A Float goes as its bits.
pub const SHOWN_INT: u64 = 1;
pub const SHOWN_BOOL: u64 = 2;
pub const SHOWN_FLOAT: u64 = 3;
/// The most parts that have a mark. Those behind them are texts.
pub const MARKED: usize = 32;

/// The position of a function in the table
pub fn find(name: &str) -> Option<u16> {
    TABLE.iter().position(|r| r.name == name).map(|i| i as u16)
}

impl crate::Module {
    /// How many words `area` needs: the most that any call, result or parameter of the module puts there, and never less than what the
    /// functions of the runtime may use for themselves.
    pub fn area(&self) -> usize {
        let mut most = LEAST_AREA;
        for f in &self.funcs {
            most = most.max(f.params.len()).max(f.results.len());
            for inst in f.blocks.iter().flat_map(|b| &b.insts) {
                let mut args = 0;
                inst.op.uses(&mut |_| args += 1);
                most = most.max(args).max(inst.out.len());
            }
        }
        most
    }
}

/// Room for the results of any function of the runtime: a place and a result
pub const LEAST_AREA: usize = 4 * MOST_PARTS;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_table_holds_together() {
        for (i, r) in TABLE.iter().enumerate() {
            assert_eq!(find(r.name), Some(i as u16), "{} is there twice", r.name);
            assert!(!r.fails || r.results.first() == Some(&Int), "{}", r.name);
            assert!(r.takes.iter().all(|t| r.args[*t as usize] == Ptr), "{}", r.name);
            assert!(!r.args.contains(&Float) && !r.results.contains(&Float), "{}: floats go as their bits", r.name);
            assert!(r.args.len() <= RT_ARGS && r.results.len() <= RT_RESULTS, "{}", r.name);
        }
    }
}
