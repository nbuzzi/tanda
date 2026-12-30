//! From the IR to the text form of LLVM, for `clang` to make a shared library of it. docs/ir.md says what each operation means, and the
//! text says exactly that: nothing is left to what LLVM may choose.
//!
//! - Whole numbers wrap, and no operation carries `nsw`, `nuw` or a flag for fast math.
//! - LLVM does not promise which bits a NaN has, and may change the order of the sides of `+` and `*`. Whether a result is a NaN does not
//!   depend on that, and neither does anything else of a result that is none. So arithmetic is left to LLVM, and where the bits of a
//!   result can be seen (it is stored, handed on or looked at bit by bit) a NaN is made again from what it was computed from, with the
//!   bits that docs/ir.md names.
//! - Calls inside of each other are counted in a number that goes along, and every `enter` also looks at the stack, whose frames LLVM
//!   makes as large as it wants.
//!
//! The functions of the program call each other with `fastcc`: the context, how many calls are still allowed, what is left of the steps,
//! and the arguments. They give the steps back after their results, and put them into the context only around a call of the runtime. The
//! runtime is reached through the table of the context. For each of `Module::exports` there is a `tanda_export_N` with the form that
//! docs/ir.md describes under "From outside to inside".
//!
//! Nothing of the program goes into the text as it is: functions have numbers instead of names, and every byte of a constant is written
//! as its two hexadecimal digits.
use std::collections::HashMap;
use std::fmt::Write;
use tanda_ir::{abi, Block, Cmp, End, FloatCmp, FloatOp, Func, IntOp, Kind, Mem, Module, One, Op, OverOp, Static, To, Val, ASCII};

/// The count of a constant block. It is never changed, and adding or taking a few would leave it below 0.
const CONSTANT: i64 = i64::MIN / 2;
/// The bit that makes a NaN quiet, and the NaN that a processor of x86 makes itself
const QUIET: i64 = 1 << 51;
const NEW_NAN: i64 = 0xfff8_0000_0000_0000_u64 as i64;

/// What the text is for
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct How {
    /// Windows and not Linux, both on x86-64
    pub windows: bool,
    /// Without counting steps, and with whatever bits a NaN has. Nothing else differs: see SPEC.md.
    pub release: bool,
}

const LINUX: &str = "\
target datalayout = \"e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128\"
target triple = \"x86_64-unknown-linux-gnu\"
attributes #0 = { nounwind \"no-builtins\" \"probe-stack\"=\"inline-asm\" \"inline-max-stacksize\"=\"4096\" }
";

/// The functions that the runtime calls and is called by keep the convention of Linux (`x86_64_sysvcc`), under which there is room below
/// the stack that Windows does not leave alone: `noredzone`. Without the library of C, the two names that code for Windows expects are
/// made here: `__chkstk` touches each page of a large frame in order, as the stack grows only that way, and `_fltused` says nothing.
const WINDOWS: &str = "\
target datalayout = \"e-m:w-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128\"
target triple = \"x86_64-pc-windows-msvc\"
attributes #0 = { nounwind noredzone \"no-builtins\" \"inline-max-stacksize\"=\"4096\" }

module asm \".text\"
module asm \".globl __chkstk\"
module asm \"__chkstk:\"
module asm \"  pushq %rcx\"
module asm \"  pushq %rax\"
module asm \"  cmpq $0x1000, %rax\"
module asm \"  leaq 24(%rsp), %rcx\"
module asm \"  jb 2f\"
module asm \"1:\"
module asm \"  subq $0x1000, %rcx\"
module asm \"  testq %rcx, (%rcx)\"
module asm \"  subq $0x1000, %rax\"
module asm \"  cmpq $0x1000, %rax\"
module asm \"  ja 1b\"
module asm \"2:\"
module asm \"  subq %rax, %rcx\"
module asm \"  testq %rcx, (%rcx)\"
module asm \"  popq %rax\"
module asm \"  popq %rcx\"
module asm \"  retq\"
module asm \".globl _fltused\"
module asm \"_fltused:\"
module asm \"  .long 0x9875\"
";

const HEADER: &str = "\
declare { i64, i1 } @llvm.sadd.with.overflow.i64(i64, i64)
declare { i64, i1 } @llvm.ssub.with.overflow.i64(i64, i64)
declare { i64, i1 } @llvm.smul.with.overflow.i64(i64, i64)
declare double @llvm.sqrt.f64(double)
declare double @llvm.fabs.f64(double)
declare ptr @llvm.stacksave.p0()
declare void @llvm.trap()

!0 = !{}
!1 = !{!\"branch_weights\", i32 1, i32 4000}
!2 = !{!\"branch_weights\", i32 4000, i32 1}
";

/// `module` has to be one that `ir::verify` accepts. The same module always gives the same text.
pub fn emit(module: &Module, how: How) -> String {
    let mut out = String::from(if how.windows { WINDOWS } else { LINUX });
    out.push_str(HEADER);
    statics(module, &mut out);
    for (i, func) in module.funcs.iter().enumerate() {
        Writer::new(module, func, how).function(i, &mut out);
    }
    for (i, f) in module.exports.iter().enumerate() {
        export(i, *f, &module.funcs[*f as usize], how, &mut out);
    }
    out
}

fn statics(module: &Module, out: &mut String) {
    for (i, Static::Text(block, text)) in module.statics.iter().enumerate() {
        let (n, marks) = (text.len(), if text.is_ascii() { ASCII } else { 0 });
        let kind = format!("<{{ i64, i32, i32, i64, i64, [{n} x i8] }}>");
        let bytes = if text.is_empty() {
            "zeroinitializer".to_string()
        } else {
            let mut all = String::from("c\"");
            text.iter().for_each(|byte| write!(all, "\\{byte:02X}").unwrap());
            all + "\""
        };
        writeln!(
            out,
            "@s{i} = internal constant {kind} <{{ i64 {CONSTANT}, i32 {}, i32 {}, i64 {n}, i64 {n}, [{n} x i8] {bytes} }}>, align 16",
            *block as i32, marks as i32
        )
        .unwrap();
    }
}

fn ty(kind: Kind) -> &'static str {
    match kind {
        Kind::Int => "i64",
        Kind::Bool => "i1",
        Kind::Float => "double",
        Kind::Ptr | Kind::Addr => "ptr",
    }
}

/// The results of a function, and last what is left of the steps
fn returns(kinds: &[Kind]) -> String {
    let all: Vec<&str> = kinds.iter().map(|k| ty(*k)).chain(["i64"]).collect();
    format!("{{ {} }}", all.join(", "))
}

/// The type in memory, and how it lies there
fn stored(mem: Mem) -> (&'static str, u32) {
    match mem {
        Mem::Int => ("i64", 8),
        Mem::Tag => ("i32", 4),
        Mem::Bool => ("i8", 1),
        Mem::Float => ("double", 8),
        Mem::Ptr | Mem::Addr => ("ptr", 8),
    }
}

/// Which blocks can be reached, and how many `enter` are open where each begins. That never depends on the way that led there.
fn open(func: &Func) -> Vec<Option<i64>> {
    let mut open = vec![None; func.blocks.len()];
    open[0] = Some(0);
    let mut todo: Vec<Block> = vec![0];
    while let Some(b) = todo.pop() {
        let code = &func.blocks[b as usize];
        let now = open[b as usize].unwrap_or(0) + code.insts.iter().map(|inst| change(&inst.op)).sum::<i64>();
        code.end.ways(&mut |to| {
            if open[to.block as usize].is_none() {
                open[to.block as usize] = Some(now);
                todo.push(to.block);
            }
        });
    }
    open
}

fn change(op: &Op) -> i64 {
    i64::from(*op == Op::Enter) - i64::from(*op == Op::Leave)
}

/// A way into a block: where it comes from, and what the parameters get
struct Way {
    from: String,
    args: Vec<String>,
}

struct Writer<'m> {
    module: &'m Module,
    func: &'m Func,
    /// How each value is written: a name, or the constant that it is
    names: Vec<String>,
    /// The results of arithmetic on floats, whose NaN may have other bits than docs/ir.md names, with their sides
    raw: HashMap<Val, Vec<Val>>,
    /// Those of them that have their right bits in the block of the IR that is written now, under these names
    exact: HashMap<Val, String>,
    /// The lines of the block of the IR that is written now
    body: String,
    /// The label of the block of LLVM that is written now
    here: String,
    /// Numbers for names that the IR has no value for
    count: u32,
    open: i64,
    how: How,
}

impl<'m> Writer<'m> {
    fn new(module: &'m Module, func: &'m Func, how: How) -> Writer<'m> {
        let mut names: Vec<String> = (0..func.kinds.len()).map(|v| format!("%v{v}")).collect();
        for inst in func.blocks.iter().flat_map(|b| &b.insts) {
            let constant = match inst.op {
                Op::Int(n) => n.to_string(),
                Op::Bool(b) => b.to_string(),
                Op::Float(bits) => format!("bitcast (i64 {} to double)", bits as i64),
                Op::Null => "null".into(),
                Op::Static(s) => format!("@s{s}"),
                Op::Func(f) => format!("@f{f}"),
                Op::Context => "%ctx".into(),
                _ => continue,
            };
            names[inst.out[0] as usize] = constant;
        }
        for (i, param) in func.blocks[0].params.iter().enumerate() {
            names[*param as usize] = format!("%a{i}");
        }
        let raw = func.blocks.iter().flat_map(|b| &b.insts).filter_map(|inst| match inst.op {
            Op::Float2(_, a, b) => Some((inst.out[0], vec![a, b])),
            Op::One(One::Sqrt, a) => Some((inst.out[0], vec![a])),
            _ => None,
        });
        // In release mode a NaN keeps the bits that LLVM gives it.
        let raw = if how.release { HashMap::new() } else { raw.collect() };
        Writer { module, func, names, raw, exact: HashMap::new(), body: String::new(), here: String::new(), count: 0, open: 0, how }
    }

    fn function(mut self, at: usize, out: &mut String) {
        let func = self.func;
        let open = open(func);
        let mut bodies: Vec<String> = vec![String::new(); func.blocks.len()];
        let mut ways: Vec<Vec<Way>> = func.blocks.iter().map(|_| Vec::new()).collect();
        for (b, code) in func.blocks.iter().enumerate() {
            let Some(here) = open[b] else { continue };
            self.open = here;
            self.here = format!("b{b}");
            self.exact.clear();
            for inst in &code.insts {
                self.inst(&inst.op, &inst.out);
                self.open += change(&inst.op);
            }
            self.end(b, &code.end, &mut ways);
            bodies[b] = std::mem::take(&mut self.body);
        }
        let params: String = func.params.iter().enumerate().map(|(i, k)| format!(", {} %a{i}", ty(*k))).collect();
        let results = returns(&func.results);
        writeln!(out, "define internal fastcc {results} @f{at}(ptr %ctx, i64 %depth, i64 %steps{params}) #0 {{").unwrap();
        for (b, code) in func.blocks.iter().enumerate() {
            if open[b].is_none() {
                continue;
            }
            writeln!(out, "b{b}:").unwrap();
            // The parameters of the first block are those of the function, and nobody goes back to it.
            if b > 0 {
                for (i, param) in code.params.iter().enumerate() {
                    let from: Vec<String> = ways[b].iter().map(|w| format!("[ {}, %{} ]", w.args[i], w.from)).collect();
                    let kind = ty(func.kinds[*param as usize]);
                    writeln!(out, "  {} = phi {kind} {}", self.names[*param as usize], from.join(", ")).unwrap();
                }
            }
            // Nobody goes back to the first block. `clang` keeps what is here in registers.
            if b == 0 {
                out.push_str("  %left = alloca i64\n  store i64 %steps, ptr %left\n");
            }
            out.push_str(&bodies[b]);
        }
        out.push_str("}\n");
    }

    // Lines

    fn line(&mut self, text: std::fmt::Arguments) {
        self.body.push_str("  ");
        self.body.write_fmt(text).unwrap();
        self.body.push('\n');
    }
    /// A new name for a value on the way
    fn name(&mut self) -> String {
        self.count += 1;
        format!("%t{}", self.count)
    }
    /// A new label
    fn label(&mut self) -> String {
        self.count += 1;
        format!("x{}", self.count)
    }
    fn begin(&mut self, label: &str) {
        writeln!(self.body, "{label}:").unwrap();
        self.here = label.to_string();
    }
    /// Makes a line with a result, and gives its name.
    fn give(&mut self, text: std::fmt::Arguments) -> String {
        let name = self.name();
        self.line(format_args!("{name} = {text}"));
        name
    }

    fn v(&self, v: Val) -> String {
        self.names[v as usize].clone()
    }
    fn kind(&self, v: Val) -> Kind {
        self.func.kinds[v as usize]
    }

    /// The address so many bytes further
    fn further(&mut self, from: &str, bytes: i64) -> String {
        if bytes == 0 {
            return from.to_string();
        }
        self.give(format_args!("getelementptr i8, ptr {from}, i64 {bytes}"))
    }

    /// Where a load or a store goes. The steps of the context are kept in `%left` while this code runs, also for `ir::steps`, which gives
    /// some of them back with a load and a store of its own.
    fn place(&mut self, from: &str, bytes: i32) -> String {
        if from == "%ctx" && bytes == abi::LEFT {
            return "%left".to_string();
        }
        self.further(from, i64::from(bytes))
    }

    /// A value as a word of 64 bits, as the runtime takes it
    fn word(&mut self, v: Val) -> String {
        let name = self.seen(v);
        match self.kind(v) {
            Kind::Int => name,
            Kind::Bool => self.give(format_args!("zext i1 {name} to i64")),
            Kind::Float => self.give(format_args!("bitcast double {name} to i64")),
            Kind::Ptr | Kind::Addr => self.give(format_args!("ptrtoint ptr {name} to i64")),
        }
    }

    /// Makes `out` of a word.
    fn set_word(&mut self, out: Val, word: &str) {
        let name = self.v(out);
        match self.kind(out) {
            Kind::Int => self.line(format_args!("{name} = or i64 {word}, 0")),
            Kind::Bool => self.line(format_args!("{name} = trunc i64 {word} to i1")),
            Kind::Float => self.line(format_args!("{name} = bitcast i64 {word} to double")),
            Kind::Ptr | Kind::Addr => self.line(format_args!("{name} = inttoptr i64 {word} to ptr")),
        }
    }

    /// An entry of the table of the runtime
    fn runtime(&mut self, n: usize) -> String {
        let at = self.further("%ctx", i64::from(abi::FUNCTIONS));
        let table = self.give(format_args!("load ptr, ptr {at}, align 8, !invariant.load !0"));
        let entry = self.further(&table, 8 * n as i64);
        self.give(format_args!("load ptr, ptr {entry}, align 8, !invariant.load !0"))
    }

    fn call_runtime(&mut self, n: usize, words: [String; abi::RT_ARGS]) -> String {
        let function = self.runtime(n);
        let args: String = words.iter().map(|w| format!(", i64 {w}")).collect();
        // The runtime reads and changes the steps where they lie in the context.
        let at = self.further("%ctx", i64::from(abi::LEFT));
        let left = self.give(format_args!("load i64, ptr %left"));
        self.line(format_args!("store i64 {left}, ptr {at}, align 8"));
        let result = self.give(format_args!("call x86_64_sysvcc {{ i64, i64 }} {function}(ptr %ctx{args}) nounwind"));
        let left = self.give(format_args!("load i64, ptr {at}, align 8"));
        self.line(format_args!("store i64 {left}, ptr %left"));
        result
    }

    // Numbers

    /// The name of a value where all of its bits can be seen
    fn seen(&mut self, v: Val) -> String {
        if !self.raw.contains_key(&v) {
            return self.v(v);
        }
        if let Some(name) = self.exact.get(&v) {
            return name.clone();
        }
        let value = self.v(v);
        let (rare, done) = (self.label(), self.label());
        let is = self.give(format_args!("fcmp uno double {value}, {value}"));
        let from = self.here.clone();
        self.line(format_args!("br i1 {is}, label %{rare}, label %{done}, !prof !1"));
        self.begin(&rare);
        let fixed = self.again(v, &mut HashMap::new());
        self.line(format_args!("br label %{done}"));
        self.begin(&done);
        let name = self.give(format_args!("phi double [ {value}, %{from} ], [ {fixed}, %{rare} ]"));
        self.exact.insert(v, name.clone());
        name
    }

    /// Makes the NaN of `v` again: its bits are those of the first side that is one, made quiet, or those of a new one. The sides that
    /// are results of arithmetic are made again the same way, each of them once and not when that was done in this block already. It does
    /// not call itself, however long the way is.
    fn again(&mut self, v: Val, made: &mut HashMap<Val, String>) -> String {
        let mut todo = vec![v];
        while let Some(&next) = todo.last() {
            if made.contains_key(&next) {
                todo.pop();
                continue;
            }
            let sides = self.raw[&next].clone();
            let waiting = todo.len();
            todo.extend(
                sides.iter().filter(|side| self.raw.contains_key(side) && !made.contains_key(side) && !self.exact.contains_key(side)),
            );
            if todo.len() > waiting {
                continue;
            }
            todo.pop();
            let mut bits = NEW_NAN.to_string();
            for side in sides.iter().rev() {
                let side = made.get(side).or_else(|| self.exact.get(side)).cloned().unwrap_or_else(|| self.v(*side));
                let word = self.give(format_args!("bitcast double {side} to i64"));
                let quiet = self.give(format_args!("or i64 {word}, {QUIET}"));
                let is = self.give(format_args!("fcmp uno double {side}, {side}"));
                bits = self.give(format_args!("select i1 {is}, i64 {quiet}, i64 {bits}"));
            }
            let nan = self.give(format_args!("bitcast i64 {bits} to double"));
            // Its sides say again whether it is a NaN at all.
            let value = self.v(next);
            let is = self.give(format_args!("fcmp uno double {value}, {value}"));
            let fixed = self.give(format_args!("select i1 {is}, double {nan}, double {value}"));
            made.insert(next, fixed);
        }
        made[&v].clone()
    }

    // Instructions

    fn inst(&mut self, op: &Op, out: &[Val]) {
        let first = out.first().map(|v| self.v(*v)).unwrap_or_default();
        match op {
            // Written where they are used
            Op::Int(_) | Op::Bool(_) | Op::Float(_) | Op::Null | Op::Static(_) | Op::Func(_) | Op::Context | Op::Leave => {}
            Op::Bin(op, a, b) => {
                let (a, mut b) = (self.v(*a), self.v(*b));
                let op = match op {
                    IntOp::Add => "add",
                    IntOp::Sub => "sub",
                    IntOp::Mul => "mul",
                    // The module never divides by 0, nor the smallest number by -1.
                    IntOp::Div => "sdiv",
                    IntOp::Rem => "srem",
                    IntOp::And => "and",
                    IntOp::Or => "or",
                    IntOp::Xor => "xor",
                    IntOp::Shl => "shl",
                    IntOp::Shr => "lshr",
                    IntOp::Sar => "ashr",
                };
                if matches!(op, "shl" | "lshr" | "ashr") {
                    // As the processor does it, and LLVM has no result for more.
                    b = self.give(format_args!("and i64 {b}, 63"));
                }
                self.line(format_args!("{first} = {op} i64 {a}, {b}"));
            }
            Op::Over(op, a, b) => {
                let op = match op {
                    OverOp::Add => "sadd",
                    OverOp::Sub => "ssub",
                    OverOp::Mul => "smul",
                };
                let (a, b) = (self.v(*a), self.v(*b));
                let both = self.give(format_args!("call {{ i64, i1 }} @llvm.{op}.with.overflow.i64(i64 {a}, i64 {b})"));
                let over = self.v(out[1]);
                self.line(format_args!("{first} = extractvalue {{ i64, i1 }} {both}, 0"));
                self.line(format_args!("{over} = extractvalue {{ i64, i1 }} {both}, 1"));
            }
            Op::Cmp(op, a, b) => {
                let kind = ty(self.kind(*a));
                let op = match op {
                    Cmp::Eq => "eq",
                    Cmp::Ne => "ne",
                    Cmp::Lt => "slt",
                    Cmp::Le => "sle",
                    Cmp::Gt => "sgt",
                    Cmp::Ge => "sge",
                    Cmp::Ult => "ult",
                };
                let (a, b) = (self.v(*a), self.v(*b));
                self.line(format_args!("{first} = icmp {op} {kind} {a}, {b}"));
            }
            Op::Float2(op, a, b) => {
                let op = match op {
                    FloatOp::Add => "fadd",
                    FloatOp::Sub => "fsub",
                    FloatOp::Mul => "fmul",
                    FloatOp::Div => "fdiv",
                };
                let (a, b) = (self.v(*a), self.v(*b));
                self.line(format_args!("{first} = {op} double {a}, {b}"));
            }
            Op::FloatCmp(op, a, b) => {
                let op = match op {
                    FloatCmp::Eq => "oeq",
                    FloatCmp::Ne => "une",
                    FloatCmp::Lt => "olt",
                    FloatCmp::Le => "ole",
                    FloatCmp::Gt => "ogt",
                    FloatCmp::Ge => "oge",
                };
                let (a, b) = (self.v(*a), self.v(*b));
                self.line(format_args!("{first} = fcmp {op} double {a}, {b}"));
            }
            Op::One(op, a) => {
                let a = match op {
                    One::FloatNeg | One::FloatAbs | One::Bits => self.seen(*a),
                    _ => self.v(*a),
                };
                match op {
                    One::FloatNeg => self.line(format_args!("{first} = fneg double {a}")),
                    One::FloatAbs => self.line(format_args!("{first} = call double @llvm.fabs.f64(double {a})")),
                    One::Sqrt => self.line(format_args!("{first} = call double @llvm.sqrt.f64(double {a})")),
                    One::ToFloat => self.line(format_args!("{first} = sitofp i64 {a} to double")),
                    One::ToInt => self.line(format_args!("{first} = fptosi double {a} to i64")),
                    One::Bits => self.line(format_args!("{first} = bitcast double {a} to i64")),
                    One::Unbits => self.line(format_args!("{first} = bitcast i64 {a} to double")),
                    One::Not => self.line(format_args!("{first} = xor i1 {a}, true")),
                    One::Word => self.line(format_args!("{first} = zext i1 {a} to i64")),
                }
            }
            Op::Select(c, a, b) => {
                let kind = ty(self.kind(*a));
                let (c, a, b) = (self.v(*c), self.seen(*a), self.seen(*b));
                self.line(format_args!("{first} = select i1 {c}, {kind} {a}, {kind} {b}"));
            }
            Op::Load(mem, p, n) => {
                let p = self.v(*p);
                let at = self.place(&p, *n);
                let (kind, align) = stored(*mem);
                match mem {
                    Mem::Tag | Mem::Bool => {
                        let narrow = self.give(format_args!("load {kind}, ptr {at}, align {align}"));
                        let how = if *mem == Mem::Tag { "zext i32" } else { "trunc i8" };
                        let wide = if *mem == Mem::Tag { "i64" } else { "i1" };
                        self.line(format_args!("{first} = {how} {narrow} to {wide}"));
                    }
                    _ => self.line(format_args!("{first} = load {kind}, ptr {at}, align {align}")),
                }
            }
            Op::Store(mem, p, n, a) => {
                let p = self.v(*p);
                let at = self.place(&p, *n);
                let (kind, align) = stored(*mem);
                let mut a = self.seen(*a);
                match mem {
                    Mem::Tag => a = self.give(format_args!("trunc i64 {a} to i32")),
                    Mem::Bool => a = self.give(format_args!("zext i1 {a} to i8")),
                    _ => {}
                }
                self.line(format_args!("store {kind} {a}, ptr {at}, align {align}"));
            }
            Op::Offset(p, by) => {
                let (p, by) = (self.v(*p), self.v(*by));
                self.line(format_args!("{first} = getelementptr i8, ptr {p}, i64 {by}"));
            }
            Op::Item { base, index, size, more } => {
                let (base, index) = (self.v(*base), self.v(*index));
                let far = self.give(format_args!("mul i64 {index}, {size}"));
                let far = self.give(format_args!("add i64 {far}, {more}"));
                self.line(format_args!("{first} = getelementptr i8, ptr {base}, i64 {far}"));
            }
            Op::Retain(p) => self.count(*p, false),
            Op::Release(p) => self.count(*p, true),
            Op::Step(n) => {
                let n = n.to_string();
                self.step(&first, &n);
            }
            Op::StepBy(n) => {
                let n = self.v(*n);
                self.step(&first, &n);
            }
            Op::Enter => {
                let deep = self.give(format_args!("icmp slt i64 %depth, {}", self.open + 1));
                let stack = self.give(format_args!("call ptr @llvm.stacksave.p0()"));
                let stack = self.give(format_args!("ptrtoint ptr {stack} to i64"));
                let at = self.further("%ctx", i64::from(abi::STACK_END));
                let end = self.give(format_args!("load i64, ptr {at}, align 8"));
                let low = self.give(format_args!("icmp ult i64 {stack}, {end}"));
                self.line(format_args!("{first} = or i1 {deep}, {low}"));
            }
            Op::Call(f, args) => {
                let to = &self.module.funcs[*f as usize];
                self.call(format!("@f{f}"), args, &to.results, out);
            }
            Op::CallPtr(code, args, results) => {
                let code = self.v(*code);
                self.call(code, args, results, out);
            }
            Op::Rt(n, args) => self.rt(usize::from(*n), args, out),
        }
    }

    /// One more or one less for a block that is not null and not a constant. A block whose count becomes 0 is freed.
    fn count(&mut self, p: Val, less: bool) {
        let p = self.v(p);
        if p == "null" || p.starts_with('@') {
            return;
        }
        let (there, ours, done) = (self.label(), self.label(), self.label());
        let null = self.give(format_args!("icmp eq ptr {p}, null"));
        self.line(format_args!("br i1 {null}, label %{done}, label %{there}"));
        self.begin(&there);
        let count = self.give(format_args!("load i64, ptr {p}, align 8"));
        let constant = self.give(format_args!("icmp slt i64 {count}, 0"));
        self.line(format_args!("br i1 {constant}, label %{done}, label %{ours}"));
        self.begin(&ours);
        let new = self.give(format_args!("{} i64 {count}, 1", if less { "sub" } else { "add" }));
        self.line(format_args!("store i64 {new}, ptr {p}, align 8"));
        if less {
            let free = self.label();
            let last = self.give(format_args!("icmp eq i64 {new}, 0"));
            self.line(format_args!("br i1 {last}, label %{free}, label %{done}, !prof !1"));
            self.begin(&free);
            let word = self.give(format_args!("ptrtoint ptr {p} to i64"));
            let zero = || "0".to_string();
            let n = usize::from(abi::find("free").expect("the table has `free`"));
            self.call_runtime(n, [word, zero(), zero(), zero(), zero()]);
        }
        self.line(format_args!("br label %{done}"));
        self.begin(&done);
    }

    fn step(&mut self, out: &str, n: &str) {
        if self.how.release {
            self.line(format_args!("{out} = or i1 false, false"));
            return;
        }
        let left = self.give(format_args!("load i64, ptr %left"));
        let now = self.give(format_args!("sub i64 {left}, {n}"));
        self.line(format_args!("store i64 {now}, ptr %left"));
        self.line(format_args!("{out} = icmp slt i64 {now}, 0"));
    }

    fn call(&mut self, code: String, args: &[Val], results: &[Kind], out: &[Val]) {
        let depth = match self.open {
            0 => "%depth".to_string(),
            open => self.give(format_args!("sub i64 %depth, {open}")),
        };
        let args: String = args.iter().map(|a| format!(", {} {}", ty(self.kind(*a)), self.seen(*a))).collect();
        let returns = returns(results);
        let steps = self.give(format_args!("load i64, ptr %left"));
        let all = self.give(format_args!("call fastcc {returns} {code}(ptr %ctx, i64 {depth}, i64 {steps}{args}) nounwind"));
        for (i, v) in out.iter().enumerate() {
            let name = self.v(*v);
            self.line(format_args!("{name} = extractvalue {returns} {all}, {i}"));
        }
        let left = self.give(format_args!("extractvalue {returns} {all}, {}", results.len()));
        self.line(format_args!("store i64 {left}, ptr %left"));
    }

    fn rt(&mut self, n: usize, args: &[Val], out: &[Val]) {
        let about = &abi::TABLE[n];
        let (fixed, more) = args.split_at(about.args.len());
        let area = i64::from(abi::AREA);
        for (i, v) in more.iter().enumerate() {
            let word = self.word(*v);
            let at = self.further("%ctx", area + 8 * i as i64);
            self.line(format_args!("store i64 {word}, ptr {at}, align 8"));
        }
        let mut words: [String; abi::RT_ARGS] = std::array::from_fn(|_| "0".to_string());
        for (word, v) in words.iter_mut().zip(fixed) {
            *word = self.word(*v);
        }
        let pair = self.call_runtime(n, words);
        for (i, v) in out.iter().enumerate() {
            let word = if i < about.results.len() {
                self.give(format_args!("extractvalue {{ i64, i64 }} {pair}, {i}"))
            } else {
                let at = self.further("%ctx", area + 8 * (i - about.results.len()) as i64);
                self.give(format_args!("load i64, ptr {at}, align 8"))
            };
            self.set_word(*v, &word);
        }
    }

    // Ways out of a block

    /// What the parameters of the block at the end of a way get. It is written before the jump.
    fn given(&mut self, to: &To) -> Vec<String> {
        to.args.iter().map(|v| self.seen(*v)).collect()
    }

    fn end(&mut self, b: usize, end: &End, ways: &mut [Vec<Way>]) {
        match end {
            End::Jump(to) => {
                let args = self.given(to);
                self.line(format_args!("br label %b{}", to.block));
                ways[to.block as usize].push(Way { from: self.here.clone(), args });
            }
            End::Branch(c, a, b_to) => {
                let c = self.v(*c);
                let func = self.func;
                let cold = |to: &To| func.blocks[to.block as usize].cold;
                let weights = match (cold(a), cold(b_to)) {
                    (true, false) => ", !prof !1",
                    (false, true) => ", !prof !2",
                    _ => "",
                };
                let (yes_args, no_args) = (self.given(a), self.given(b_to));
                if a.block == b_to.block {
                    // Two ways into the same block need a block of their own each, which gives the parameters.
                    let (yes, no) = (self.label(), self.label());
                    self.line(format_args!("br i1 {c}, label %{yes}, label %{no}"));
                    for (label, to, args) in [(yes, a, yes_args), (no, b_to, no_args)] {
                        self.begin(&label);
                        self.line(format_args!("br label %b{}", to.block));
                        ways[to.block as usize].push(Way { from: label, args });
                    }
                } else {
                    self.line(format_args!("br i1 {c}, label %b{}, label %b{}{weights}", a.block, b_to.block));
                    ways[a.block as usize].push(Way { from: self.here.clone(), args: yes_args });
                    ways[b_to.block as usize].push(Way { from: self.here.clone(), args: no_args });
                }
            }
            End::Switch(v, cases, other) => {
                let v = self.v(*v);
                let mut seen: Vec<(i64, &To, String)> = Vec::new();
                for (n, to) in cases {
                    // The first of two cases with the same number counts.
                    if !seen.iter().any(|(m, ..)| m == n) {
                        seen.push((*n, to, format!("e{b}_{}", seen.len())));
                    }
                }
                let rest = format!("e{b}_rest");
                let ends: Vec<(&To, String)> =
                    seen.iter().map(|(_, to, label)| (*to, label.clone())).chain([(other, rest.clone())]).collect();
                let args: Vec<Vec<String>> = ends.iter().map(|(to, _)| self.given(to)).collect();
                let list: String = seen.iter().map(|(n, _, label)| format!(" i64 {n}, label %{label}")).collect();
                self.line(format_args!("switch i64 {v}, label %{rest} [{list} ]"));
                for ((to, label), args) in ends.into_iter().zip(args) {
                    self.begin(&label);
                    self.line(format_args!("br label %b{}", to.block));
                    ways[to.block as usize].push(Way { from: label, args });
                }
            }
            End::Ret(values) => {
                let returns = returns(&self.func.results);
                let mut all = "poison".to_string();
                for (i, v) in values.iter().enumerate() {
                    let (kind, value) = (ty(self.kind(*v)), self.seen(*v));
                    all = self.give(format_args!("insertvalue {returns} {all}, {kind} {value}, {i}"));
                }
                let left = self.give(format_args!("load i64, ptr %left"));
                all = self.give(format_args!("insertvalue {returns} {all}, i64 {left}, {}", values.len()));
                self.line(format_args!("ret {returns} {all}"));
            }
            End::Trap => {
                self.line(format_args!("call void @llvm.trap()"));
                self.line(format_args!("unreachable"));
            }
        }
    }
}

/// So that a function of the program can be called from outside: takes the arguments out of `area` and puts the results there.
fn export(position: usize, f: u32, func: &Func, how: How, out: &mut String) {
    let area = i64::from(abi::AREA);
    let seen = if how.windows { "dllexport " } else { "" };
    writeln!(out, "define {seen}x86_64_sysvcc i64 @tanda_export_{position}(ptr %ctx) #0 {{").unwrap();
    writeln!(out, "  %da = getelementptr i8, ptr %ctx, i64 {}\n  %depth = load i64, ptr %da, align 8", abi::DEPTH).unwrap();
    let mut args = String::new();
    for (i, kind) in func.params.iter().enumerate() {
        writeln!(out, "  %p{i} = getelementptr i8, ptr %ctx, i64 {}\n  %w{i} = load i64, ptr %p{i}, align 8", area + 8 * i as i64).unwrap();
        let value = match kind {
            Kind::Int => format!("%w{i}"),
            Kind::Bool => {
                writeln!(out, "  %a{i} = trunc i64 %w{i} to i1").unwrap();
                format!("%a{i}")
            }
            Kind::Float => {
                writeln!(out, "  %a{i} = bitcast i64 %w{i} to double").unwrap();
                format!("%a{i}")
            }
            Kind::Ptr | Kind::Addr => {
                writeln!(out, "  %a{i} = inttoptr i64 %w{i} to ptr").unwrap();
                format!("%a{i}")
            }
        };
        write!(args, ", {} {value}", ty(*kind)).unwrap();
    }
    let returns = returns(&func.results);
    writeln!(out, "  %la = getelementptr i8, ptr %ctx, i64 {}\n  %steps = load i64, ptr %la, align 8", abi::LEFT).unwrap();
    writeln!(out, "  %all = call fastcc {returns} @f{f}(ptr %ctx, i64 %depth, i64 %steps{args})").unwrap();
    writeln!(out, "  %left = extractvalue {returns} %all, {}\n  store i64 %left, ptr %la, align 8", func.results.len()).unwrap();
    writeln!(out, "  %status = extractvalue {returns} %all, 0").unwrap();
    for (i, kind) in func.results.iter().enumerate().skip(1) {
        writeln!(out, "  %r{i} = extractvalue {returns} %all, {i}").unwrap();
        let word = match kind {
            Kind::Int => format!("%r{i}"),
            _ => {
                let how = match kind {
                    Kind::Bool => "zext i1",
                    Kind::Float => "bitcast double",
                    _ => "ptrtoint ptr",
                };
                writeln!(out, "  %x{i} = {how} %r{i} to i64").unwrap();
                format!("%x{i}")
            }
        };
        writeln!(out, "  %q{i} = getelementptr i8, ptr %ctx, i64 {}\n  store i64 {word}, ptr %q{i}, align 8", area + 8 * (i as i64 - 1))
            .unwrap();
    }
    writeln!(out, "  ret i64 %status\n}}").unwrap();
}
