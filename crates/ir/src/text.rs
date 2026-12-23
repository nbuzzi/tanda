//! The IR as text: `print` writes it and `parse` reads it. `docs/ir.md` has the form of each instruction.
//!
//! `parse` numbers values and blocks again, in the order in which they are written, so names can be words and nothing has to be counted by
//! hand. What `print` gives is read as the same program, and printing that gives the same text again.
use crate::*;
use std::collections::HashMap;
use std::fmt::Write;

/// What a line `; run @fib(10) = 55 in 176 steps` of an example asks for.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Run {
    pub func: String,
    /// One word for each, as `interp::run` takes them
    pub args: Vec<u64>,
    /// Steps that it may take. None: as many as it wants.
    pub limit: Option<u64>,
    /// None when it has to fail
    pub gives: Option<Vec<u64>>,
    /// The code of the error, when the line says it
    pub code: Option<String>,
    pub place: Option<Place>,
    /// Steps that it has to take, when the line says it
    pub steps: Option<u64>,
}

// Words. The parser and the printer read the same lists.

const TYPES: &[(&str, Type)] = &[("i64", Type::I64), ("f64", Type::F64), ("bool", Type::Bool), ("ptr", Type::Ptr)];
const MEMS: &[(&str, Mem)] =
    &[("i64", Mem::I64), ("f64", Mem::F64), ("bool", Mem::Bool), ("ptr", Mem::Ptr), ("u8", Mem::U8), ("u32", Mem::U32)];
const BINS: &[(&str, Bin)] = &[
    ("iadd", Bin::Add),
    ("isub", Bin::Sub),
    ("imul", Bin::Mul),
    ("imulh", Bin::MulHigh),
    ("idiv", Bin::Div),
    ("irem", Bin::Rem),
    ("iand", Bin::And),
    ("ior", Bin::Or),
    ("ixor", Bin::Xor),
    ("ishl", Bin::Shl),
    ("ishr", Bin::Shr),
    ("ushr", Bin::ShrZero),
];
const CHECKED: &[(&str, Checked)] =
    &[("iadd.o", Checked::Add), ("isub.o", Checked::Sub), ("imul.o", Checked::Mul), ("idiv.o", Checked::Div), ("irem.o", Checked::Rem)];
const LOGIC: &[(&str, Logic)] = &[("band", Logic::And), ("bor", Logic::Or), ("bxor", Logic::Xor)];
const CMPS: &[(&str, Cmp)] = &[
    ("eq", Cmp::Eq),
    ("ne", Cmp::Ne),
    ("lt", Cmp::Lt),
    ("le", Cmp::Le),
    ("gt", Cmp::Gt),
    ("ge", Cmp::Ge),
    ("ult", Cmp::Below),
    ("ule", Cmp::BelowEq),
    ("ugt", Cmp::Above),
    ("uge", Cmp::AboveEq),
];
const FLOAT_BINS: &[(&str, FloatBin)] =
    &[("fadd", FloatBin::Add), ("fsub", FloatBin::Sub), ("fmul", FloatBin::Mul), ("fdiv", FloatBin::Div)];
const FLOAT_UNS: &[(&str, FloatUn)] = &[("fneg", FloatUn::Neg), ("fabs", FloatUn::Abs), ("fsqrt", FloatUn::Sqrt)];
const CONVERTS: &[(&str, Convert)] =
    &[("i2f", Convert::IntToFloat), ("b2i", Convert::BoolToInt), ("f2bits", Convert::FloatBits), ("bits2f", Convert::BitsFloat)];

fn word<T: PartialEq>(list: &[(&'static str, T)], what: &T) -> &'static str {
    list.iter().find(|(_, x)| x == what).map_or("?", |(name, _)| name)
}

fn find<T: Copy>(list: &[(&str, T)], name: &str) -> Option<T> {
    list.iter().find(|(n, _)| *n == name).map(|(_, x)| *x)
}

// Printing

pub fn print(module: &Module) -> String {
    let mut out = String::new();
    for door in &module.doors {
        let _ = writeln!(out, "door @{}", func_name(module, *door));
    }
    for r in &module.runtime {
        let _ = write!(out, "rt @{}{}", r.name, sig(&r.sig));
        out.push_str(if r.limits { " limits" } else { "" });
        out.push_str(if r.pure { " pure\n" } else { "\n" });
    }
    for d in &module.data {
        let _ = write!(out, "data @{} {{", d.name);
        for (i, item) in d.items.iter().enumerate() {
            out.push_str(if i > 0 { ", " } else { " " });
            let _ = match item {
                Item::I64(x) => write!(out, "i64 {x}"),
                Item::F64(bits) => write!(out, "f64 {}", float(*bits)),
                Item::Bytes(bytes) => write!(out, "bytes {}", quoted(bytes)),
                Item::Code(f) => write!(out, "code @{}", func_name(module, *f)),
                Item::Data(d) => write!(out, "data @{}", data_name(module, *d)),
            };
        }
        out.push_str(" }\n");
    }
    for f in &module.funcs {
        out.push('\n');
        print_func(module, f, &mut out);
    }
    out
}

/// One function, for messages and for looking at what a pass did.
pub fn print_func(module: &Module, f: &Func, out: &mut String) {
    let params = |params: &[Val]| {
        let one = |v: &Val| format!("%{v}: {}", f.values.get(*v as usize).map_or("?", |ty| word(TYPES, ty)));
        params.iter().map(one).collect::<Vec<_>>().join(", ")
    };
    let _ = write!(out, "func @{}({})", f.name, params(f.params()));
    if !f.results.is_empty() {
        let _ = write!(out, " -> ({})", types(&f.results));
    }
    out.push_str(if f.fails { " fails {\n" } else { " {\n" });
    for (i, size) in f.slots.iter().enumerate() {
        let _ = writeln!(out, "  slot ${i}: {size}");
    }
    for (i, block) in f.blocks.iter().enumerate() {
        let _ = write!(out, "^{i}");
        if i > 0 && !block.params.is_empty() {
            let _ = write!(out, "({})", params(&block.params));
        }
        out.push_str(if block.cold { " cold:\n" } else { ":\n" });
        for inst in &block.insts {
            out.push_str("  ");
            print_inst(module, inst, out);
            out.push('\n');
        }
        out.push_str("  ");
        print_end(&block.end, out);
        out.push('\n');
    }
    out.push_str("}\n");
}

/// One instruction, without a line break.
pub fn print_inst(m: &Module, inst: &Inst, out: &mut String) {
    if inst.outs > 0 {
        let _ = write!(out, "{} = ", values(&inst.results().collect::<Vec<_>>()));
    }
    let maybe = |maybe: &bool| if *maybe { "?" } else { "" };
    let _ = match &inst.op {
        Op::Int(x) => write!(out, "iconst {x}"),
        Op::Float(bits) => write!(out, "fconst {}", float(*bits)),
        Op::Bool(b) => write!(out, "bconst {b}"),
        Op::Null => write!(out, "null"),
        Op::Data(d, at) => write!(out, "data @{}{}", data_name(m, *d), plus(*at)),
        Op::Code(f) => write!(out, "code @{}", func_name(m, *f)),
        Op::Slot(s) => write!(out, "slot ${s}"),
        Op::Bin(op, a, b) => write!(out, "{} %{a}, %{b}", word(BINS, op)),
        Op::Checked(op, a, b) => write!(out, "{} %{a}, %{b}", word(CHECKED, op)),
        Op::Logic(op, a, b) => write!(out, "{} %{a}, %{b}", word(LOGIC, op)),
        Op::Compare(op, a, b) => write!(out, "cmp.{} %{a}, %{b}", word(CMPS, op)),
        Op::FloatBin(op, a, b) => write!(out, "{} %{a}, %{b}", word(FLOAT_BINS, op)),
        Op::FloatUn(op, a) => write!(out, "{} %{a}", word(FLOAT_UNS, op)),
        Op::FloatCompare(op, a, b) => write!(out, "fcmp.{} %{a}, %{b}", word(CMPS, op)),
        Op::Select(ty, c, a, b) => write!(out, "select.{} %{c}, %{a}, %{b}", word(TYPES, ty)),
        Op::Convert(op, a) => write!(out, "{} %{a}", word(CONVERTS, op)),
        Op::FloatToInt(a) => write!(out, "f2i.o %{a}"),
        Op::Address { base, index: None, at, .. } => write!(out, "addr %{base}{}", plus(*at)),
        Op::Address { base, index: Some(index), scale, at } => write!(out, "addr %{base} + %{index} * {scale}{}", plus(*at)),
        Op::Load { mem, base, at } => write!(out, "load.{} %{base}{}", word(MEMS, mem), plus(*at)),
        Op::Store { mem, base, at, value } => write!(out, "store.{} %{base}{}, %{value}", word(MEMS, mem), plus(*at)),
        Op::Call(f, args) => write!(out, "call @{}({})", func_name(m, *f), values(args)),
        Op::CallIndirect(code, s, args) => {
            let text = m.sigs.get(*s as usize).map_or("(?)".to_string(), sig);
            write!(out, "calli %{code}({}): {text}", values(args))
        }
        Op::CallRuntime(f, args) => write!(out, "callrt @{}({})", m.runtime.get(*f as usize).map_or("?", |r| &r.name), values(args)),
        Op::Retain { object, maybe: m } => write!(out, "retain{} %{object}", maybe(m)),
        Op::Release { object, ty, maybe: m } => write!(out, "release{} %{object}, {ty}", maybe(m)),
        Op::Unique(a) => write!(out, "unique %{a}"),
        Op::Step(a) => write!(out, "step %{a}"),
        Op::Enter => write!(out, "enter"),
        Op::Leave => write!(out, "leave"),
        Op::Place(Place { start, end }) => write!(out, "place {start}..{end}"),
    };
}

fn print_end(end: &End, out: &mut String) {
    let to = |t: &Target| if t.args.is_empty() { format!("^{}", t.block) } else { format!("^{}({})", t.block, values(&t.args)) };
    let _ = match end {
        End::Jump(t) => write!(out, "jump {}", to(t)),
        End::Branch { cond, yes, no } => write!(out, "br %{cond}, {}, {}", to(yes), to(no)),
        End::Switch { value, cases, other } => {
            let cases: String = cases.iter().map(|(x, t)| format!("{x}: {}, ", to(t))).collect();
            write!(out, "switch %{value} [{cases}else: {}]", to(other))
        }
        End::Return(vals) if vals.is_empty() => write!(out, "ret"),
        End::Return(vals) => write!(out, "ret {}", values(vals)),
        End::Fail => write!(out, "fail"),
        End::Unreachable => write!(out, "unreachable"),
    };
}

fn func_name(m: &Module, f: u32) -> &str {
    m.funcs.get(f as usize).map_or("?", |f| &f.name)
}
fn data_name(m: &Module, d: u32) -> &str {
    m.data.get(d as usize).map_or("?", |d| &d.name)
}
fn types(list: &[Type]) -> String {
    list.iter().map(|ty| word(TYPES, ty)).collect::<Vec<_>>().join(", ")
}
fn sig(s: &Sig) -> String {
    let mut out = format!("({})", types(&s.params));
    if !s.results.is_empty() {
        let _ = write!(out, " -> ({})", types(&s.results));
    }
    out + if s.fails { " fails" } else { "" }
}
fn values(list: &[Val]) -> String {
    list.iter().map(|v| format!("%{v}")).collect::<Vec<_>>().join(", ")
}
fn plus(at: i32) -> String {
    match at {
        0 => String::new(),
        1.. => format!(" + {at}"),
        _ => format!(" - {}", at.unsigned_abs()),
    }
}
/// The shortest text that is read as the same number, or the bits when it is no number.
fn float(bits: u64) -> String {
    let x = f64::from_bits(bits);
    if x.is_finite() {
        format!("{x:?}")
    } else {
        format!("0x{bits:016x}")
    }
}
fn quoted(bytes: &[u8]) -> String {
    let mut out = String::from("\"");
    for b in bytes {
        match b {
            b'"' | b'\\' => {
                out.push('\\');
                out.push(*b as char);
            }
            b' '..=b'~' => out.push(*b as char),
            _ => {
                let _ = write!(out, "\\x{b:02x}");
            }
        }
    }
    out.push('"');
    out
}

// Reading

#[derive(Debug, Clone, PartialEq)]
enum Token {
    /// Letters, digits, `_`, `.` and `?`, beginning with a letter
    Word(String),
    /// With its sign, as it is written
    Number(String),
    /// `%x`, `^x`, `@x`, `$x`
    Name(char, String),
    Bytes(Vec<u8>),
    Sign(char),
    /// `->`
    Arrow,
    /// `..`
    Dots,
    End,
}

type Res<T> = Result<T, String>;

/// Reads a module. The error is one line that begins with the number of the line.
pub fn parse(text: &str) -> Result<Module, String> {
    let tokens = lex(text)?;
    let mut p = Parser { tokens, at: 0, module: Module::default(), funcs: HashMap::new(), data: HashMap::new() };
    p.names()?;
    p.module().map_err(|msg| format!("line {}: {msg}", p.line()))?;
    Ok(p.module)
}

/// What names of functions, data, values, blocks and slots are made of
pub fn name_part(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.')
}

fn lex(text: &str) -> Res<Vec<(Token, u32)>> {
    let bytes = text.as_bytes();
    let mut tokens = vec![];
    let (mut i, mut line) = (0, 1);
    let name = |from: usize| from + bytes[from..].iter().take_while(|b| name_part(**b)).count();
    while i < bytes.len() {
        let c = bytes[i];
        let bad = |what: &str| format!("line {line}: {what}");
        match c {
            b'\n' => {
                line += 1;
                i += 1;
            }
            b' ' | b'\t' | b'\r' => i += 1,
            b';' => i += bytes[i..].iter().take_while(|b| **b != b'\n').count(),
            b'%' | b'^' | b'@' | b'$' => {
                let end = name(i + 1);
                if end == i + 1 {
                    return Err(bad("a name is missing"));
                }
                tokens.push((Token::Name(c as char, text[i + 1..end].to_string()), line));
                i = end;
            }
            b'"' => {
                let mut out = vec![];
                i += 1;
                loop {
                    match bytes.get(i) {
                        None | Some(b'\n') => return Err(bad("a text is not closed")),
                        Some(b'"') => break,
                        Some(b'\\') => match bytes.get(i + 1) {
                            Some(b'x') => {
                                let hex = text.get(i + 2..i + 4).and_then(|h| u8::from_str_radix(h, 16).ok());
                                out.push(hex.ok_or_else(|| bad("\\x needs two digits"))?);
                                i += 4;
                            }
                            Some(b @ (b'"' | b'\\')) => {
                                out.push(*b);
                                i += 2;
                            }
                            _ => return Err(bad("unknown sign after \\")),
                        },
                        Some(b) => {
                            out.push(*b);
                            i += 1;
                        }
                    }
                }
                i += 1;
                tokens.push((Token::Bytes(out), line));
            }
            b'-' if bytes.get(i + 1) == Some(&b'>') => {
                tokens.push((Token::Arrow, line));
                i += 2;
            }
            b'.' if bytes.get(i + 1) == Some(&b'.') => {
                tokens.push((Token::Dots, line));
                i += 2;
            }
            b'0'..=b'9' => {
                let from = i;
                // `1.5e-3`, and `10..18` is two numbers.
                while i < bytes.len() {
                    let digit = bytes[i].is_ascii_alphanumeric();
                    let point = bytes[i] == b'.' && bytes.get(i + 1) != Some(&b'.');
                    let sign = matches!(bytes[i], b'-' | b'+') && matches!(bytes[i - 1], b'e' | b'E') && !text[from..i].starts_with("0x");
                    if !(digit || point || sign) {
                        break;
                    }
                    i += 1;
                }
                tokens.push((Token::Number(text[from..i].to_string()), line));
            }
            b'a'..=b'z' | b'A'..=b'Z' | b'_' => {
                let part = |b: &u8| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'?');
                let end = i + bytes[i..].iter().take_while(|b| part(b)).count();
                tokens.push((Token::Word(text[i..end].to_string()), line));
                i = end;
            }
            b'(' | b')' | b'{' | b'}' | b'[' | b']' | b',' | b':' | b'=' | b'+' | b'-' | b'*' => {
                tokens.push((Token::Sign(c as char), line));
                i += 1;
            }
            _ => return Err(bad(&format!("unknown sign {:?}", text[i..].chars().next().unwrap_or('?')))),
        }
    }
    tokens.push((Token::End, line));
    Ok(tokens)
}

struct Parser {
    tokens: Vec<(Token, u32)>,
    at: usize,
    module: Module,
    funcs: HashMap<String, u32>,
    data: HashMap<String, u32>,
}

/// Numbers for the names of one function, in the order in which they come
#[derive(Default)]
struct Names {
    ids: HashMap<String, u32>,
    names: Vec<String>,
}

impl Names {
    fn id(&mut self, name: &str) -> u32 {
        if let Some(id) = self.ids.get(name) {
            return *id;
        }
        let id = self.names.len() as u32;
        self.ids.insert(name.to_string(), id);
        self.names.push(name.to_string());
        id
    }
}

#[derive(Default)]
struct Body {
    vals: Names,
    blocks: Names,
    slots: Names,
    /// The names of the results of each instruction, in the order of the text
    outs: Vec<Vec<Val>>,
}

impl Parser {
    /// A function and data can be used before they are written, so their names are collected first.
    fn names(&mut self) -> Res<()> {
        for i in 0..self.tokens.len().saturating_sub(2) {
            let (Token::Word(word), line) = &self.tokens[i] else { continue };
            let (Token::Name('@', name), open) = (&self.tokens[i + 1].0, &self.tokens[i + 2].0) else { continue };
            // `data @x` is also an instruction and a part of data.
            let list = match (word.as_str(), open) {
                ("func", _) => &mut self.funcs,
                ("data", Token::Sign('{')) => &mut self.data,
                _ => continue,
            };
            let id = list.len() as u32;
            if list.insert(name.clone(), id).is_some() {
                return Err(format!("line {line}: @{name} is there twice"));
            }
        }
        Ok(())
    }

    fn line(&self) -> u32 {
        self.tokens[self.at.saturating_sub(1)].1
    }
    fn peek(&self) -> &Token {
        &self.tokens[self.at].0
    }
    fn next(&mut self) -> Token {
        let token = self.tokens[self.at].0.clone();
        if self.at + 1 < self.tokens.len() {
            self.at += 1;
        }
        token
    }
    fn took(&mut self, sign: char) -> bool {
        self.took_token(&Token::Sign(sign))
    }
    fn took_word(&mut self, word: &str) -> bool {
        let yes = matches!(self.peek(), Token::Word(w) if w == word);
        if yes {
            self.next();
        }
        yes
    }
    fn took_token(&mut self, token: &Token) -> bool {
        let yes = self.peek() == token;
        if yes {
            self.next();
        }
        yes
    }
    fn need(&mut self, sign: char) -> Res<()> {
        match self.next() {
            Token::Sign(s) if s == sign => Ok(()),
            other => Err(format!("expected {sign}, found {other:?}")),
        }
    }
    fn word(&mut self) -> Res<String> {
        match self.next() {
            Token::Word(word) => Ok(word),
            other => Err(format!("expected a word, found {other:?}")),
        }
    }
    fn name(&mut self, kind: char) -> Res<String> {
        match self.next() {
            Token::Name(k, name) if k == kind => Ok(name),
            other => Err(format!("expected a name with {kind}, found {other:?}")),
        }
    }
    fn int(&mut self) -> Res<i64> {
        let sign = if self.took('-') { "-" } else { "" };
        match self.next() {
            Token::Number(n) => format!("{sign}{n}").parse().map_err(|_| format!("{sign}{n} is not a whole number with 64 bits")),
            other => Err(format!("expected a number, found {other:?}")),
        }
    }
    fn small<T: TryFrom<i64>>(&mut self) -> Res<T> {
        let x = self.int()?;
        T::try_from(x).map_err(|_| format!("{x} does not fit here"))
    }
    fn float(&mut self) -> Res<u64> {
        let minus = self.took('-');
        let Token::Number(n) = self.next() else { return Err("expected a number".into()) };
        let bits = match n.strip_prefix("0x") {
            Some(hex) => u64::from_str_radix(hex, 16).ok(),
            None => n.parse::<f64>().ok().map(f64::to_bits),
        };
        Ok(bits.ok_or_else(|| format!("{n} is not a number"))? ^ if minus { 1 << 63 } else { 0 })
    }
    fn ty(&mut self) -> Res<Type> {
        let word = self.word()?;
        find(TYPES, &word).ok_or_else(|| format!("unknown type {word}"))
    }
    /// `(a, b)`, also empty
    fn list<T>(&mut self, mut one: impl FnMut(&mut Self) -> Res<T>) -> Res<Vec<T>> {
        self.need('(')?;
        let mut out = vec![];
        while !self.took(')') {
            if !out.is_empty() {
                self.need(',')?;
            }
            out.push(one(self)?);
        }
        Ok(out)
    }
    fn results(&mut self) -> Res<Vec<Type>> {
        if self.took_token(&Token::Arrow) {
            return self.list(Self::ty);
        }
        Ok(vec![])
    }
    fn sig(&mut self) -> Res<Sig> {
        Ok(Sig { params: self.list(Self::ty)?, results: self.results()?, fails: self.took_word("fails") })
    }

    fn func_id(&mut self) -> Res<u32> {
        let name = self.name('@')?;
        self.funcs.get(&name).copied().ok_or_else(|| format!("there is no function @{name}"))
    }
    fn data_id(&mut self) -> Res<u32> {
        let name = self.name('@')?;
        self.data.get(&name).copied().ok_or_else(|| format!("there is no data @{name}"))
    }

    fn module(&mut self) -> Res<()> {
        loop {
            if self.took_token(&Token::End) {
                break;
            }
            match self.word()?.as_str() {
                "door" => {
                    let func = self.func_id()?;
                    self.module.doors.push(func);
                }
                "rt" => {
                    let name = self.name('@')?;
                    if self.module.runtime(&name).is_some() {
                        return Err(format!("rt @{name} is there twice"));
                    }
                    let sig = self.sig()?;
                    let (limits, pure) = (self.took_word("limits"), self.took_word("pure"));
                    self.module.runtime.push(Runtime { name, sig, pure, limits });
                }
                "data" => {
                    let name = self.name('@')?;
                    self.need('{')?;
                    let mut items = vec![];
                    while !self.took('}') {
                        if !items.is_empty() {
                            self.need(',')?;
                        }
                        items.push(match self.word()?.as_str() {
                            "i64" => Item::I64(self.int()?),
                            "f64" => Item::F64(self.float()?),
                            "code" => Item::Code(self.func_id()?),
                            "data" => Item::Data(self.data_id()?),
                            "bytes" => match self.next() {
                                Token::Bytes(bytes) => Item::Bytes(bytes),
                                other => return Err(format!("expected a text, found {other:?}")),
                            },
                            other => return Err(format!("unknown kind of data {other}")),
                        });
                    }
                    self.module.data.push(Data { name, items });
                }
                "func" => {
                    let func = self.func()?;
                    self.module.funcs.push(func);
                }
                other => return Err(format!("expected door, rt, data or func, found {other}")),
            }
        }
        // Now every function is known, and so are the results of calls.
        for f in 0..self.module.funcs.len() {
            let mut func = std::mem::take(&mut self.module.funcs[f]);
            let sig = Sig { params: vec![], results: func.results.clone(), fails: func.fails };
            self.module.funcs[f] = Func { name: func.name.clone(), results: sig.results, fails: sig.fails, ..Func::default() };
            for inst in func.blocks.iter().flat_map(|b| &b.insts) {
                let outs = self.module.outs(&inst.op).unwrap_or_default();
                if outs.len() != inst.outs as usize {
                    let mut text = String::new();
                    print_inst(&self.module, inst, &mut text);
                    return Err(format!("in @{}: {} results and not {}: {text}", func.name, outs.len(), inst.outs));
                }
                for (v, ty) in inst.results().zip(outs) {
                    func.values[v as usize] = ty;
                }
            }
            self.module.funcs[f] = func;
        }
        Ok(())
    }

    fn func(&mut self) -> Res<Func> {
        let mut body = Body::default();
        let name = self.name('@')?;
        let params = self.params(&mut body)?;
        let results = self.results()?;
        let fails = self.took_word("fails");
        let mut f = Func { name, results, fails, ..Func::default() };
        self.need('{')?;
        while self.took_word("slot") {
            let slot = self.name('$')?;
            if body.slots.ids.contains_key(&slot) {
                return Err(format!("${slot} is there twice"));
            }
            body.slots.id(&slot);
            self.need(':')?;
            f.slots.push(self.small()?);
        }
        // Blocks with the numbers that their names got, and values too. Both are put in order at the end.
        let mut blocks: Vec<(u32, BlockData)> = vec![];
        let mut types: Vec<(Val, Type)> = params.clone();
        while !self.took('}') {
            let label = self.name('^')?;
            let id = body.blocks.id(&label);
            if blocks.iter().any(|(b, _)| *b == id) {
                return Err(format!("^{label} is there twice"));
            }
            let mut block = BlockData::default();
            if blocks.is_empty() {
                block.params = params.iter().map(|(v, _)| *v).collect();
            } else if *self.peek() == Token::Sign('(') {
                let own = self.params(&mut body)?;
                block.params = own.iter().map(|(v, _)| *v).collect();
                types.extend(own);
            }
            block.cold = self.took_word("cold");
            self.need(':')?;
            loop {
                if let Some(end) = self.end(&mut body)? {
                    block.end = end;
                    break;
                }
                block.insts.push(self.inst(&mut body)?);
            }
            blocks.push((id, block));
        }
        self.order(&mut f, body, blocks, types)?;
        Ok(f)
    }

    /// Gives the final numbers, in the order in which blocks are written and values are made. While reading, a value is a position in the
    /// list of names, and `Body::outs` has the results, because a name can be used in the text before the instruction that makes it.
    fn order(&mut self, f: &mut Func, body: Body, blocks: Vec<(u32, BlockData)>, types: Vec<(Val, Type)>) -> Res<()> {
        let mut block_at = vec![NONE; body.blocks.names.len()];
        blocks.iter().enumerate().for_each(|(i, (id, _))| block_at[*id as usize] = i as u32);
        if let Some(i) = block_at.iter().position(|b| *b == NONE) {
            return Err(format!("there is no block ^{} in @{}", body.blocks.names[i], f.name));
        }
        let mut new = vec![NONE; body.vals.names.len()];
        let mut count = 0;
        let mut made = |old: Val| {
            if new[old as usize] != NONE {
                return Err(format!("%{} is made twice in @{}", body.vals.names[old as usize], f.name));
            }
            new[old as usize] = count;
            count += 1;
            Ok(count - 1)
        };
        let mut blocks: Vec<BlockData> = blocks.into_iter().map(|(_, b)| b).collect();
        let mut outs = body.outs.iter();
        for block in &mut blocks {
            for param in &mut block.params {
                *param = made(*param)?;
            }
            for inst in &mut block.insts {
                for (i, name) in outs.next().into_iter().flatten().enumerate() {
                    let v = made(*name)?;
                    if i == 0 {
                        inst.out = v;
                    }
                }
            }
        }
        f.values = vec![Type::I64; count as usize];
        types.into_iter().for_each(|(v, ty)| f.values[new[v as usize] as usize] = ty);
        let mut missing = None;
        let mut rename = |v: &mut Val| {
            if new[*v as usize] == NONE {
                missing = Some(*v);
            }
            *v = new[*v as usize];
        };
        for block in &mut blocks {
            block.insts.iter_mut().for_each(|inst| uses_mut(&mut inst.op, &mut rename));
            end_uses_mut(&mut block.end, &mut rename);
            targets_mut(&mut block.end).into_iter().for_each(|t| t.block = block_at[t.block as usize]);
        }
        if let Some(v) = missing {
            return Err(format!("%{} is not made anywhere in @{}", body.vals.names[v as usize], f.name));
        }
        f.blocks = blocks;
        Ok(())
    }

    fn params(&mut self, body: &mut Body) -> Res<Vec<(Val, Type)>> {
        self.list(|p| {
            let name = p.name('%')?;
            p.need(':')?;
            Ok((body.vals.id(&name), p.ty()?))
        })
    }

    fn val(&mut self, body: &mut Body) -> Res<Val> {
        self.name('%').map(|name| body.vals.id(&name))
    }
    fn after(&mut self, body: &mut Body) -> Res<Val> {
        self.need(',')?;
        self.val(body)
    }
    fn vals(&mut self, body: &mut Body) -> Res<Vec<Val>> {
        self.list(|p| p.val(body))
    }
    fn target(&mut self, body: &mut Body) -> Res<Target> {
        let block = self.name('^')?;
        let block = body.blocks.id(&block);
        let args = if *self.peek() == Token::Sign('(') { self.vals(body)? } else { vec![] };
        Ok(Target { block, args })
    }
    /// ` + 8`, ` - 8` or nothing
    fn offset(&mut self) -> Res<i32> {
        match self.peek() {
            Token::Sign('-') => self.small(),
            Token::Sign('+') => {
                self.next();
                self.small()
            }
            _ => Ok(0),
        }
    }

    fn end(&mut self, body: &mut Body) -> Res<Option<End>> {
        let Token::Word(word) = self.peek().clone() else { return Ok(None) };
        let end = match word.as_str() {
            "jump" => {
                self.next();
                End::Jump(self.target(body)?)
            }
            "br" => {
                self.next();
                let cond = self.val(body)?;
                self.need(',')?;
                let yes = self.target(body)?;
                self.need(',')?;
                End::Branch { cond, yes, no: self.target(body)? }
            }
            "switch" => {
                self.next();
                let value = self.val(body)?;
                self.need('[')?;
                let mut cases = vec![];
                while !self.took_word("else") {
                    let x = self.int()?;
                    self.need(':')?;
                    cases.push((x, self.target(body)?));
                    self.need(',')?;
                }
                self.need(':')?;
                let other = self.target(body)?;
                self.need(']')?;
                End::Switch { value, cases, other }
            }
            "ret" => {
                self.next();
                let mut values = vec![];
                if matches!(self.peek(), Token::Name('%', _)) {
                    values.push(self.val(body)?);
                    while self.took(',') {
                        values.push(self.val(body)?);
                    }
                }
                End::Return(values)
            }
            "fail" => {
                self.next();
                End::Fail
            }
            "unreachable" => {
                self.next();
                End::Unreachable
            }
            _ => return Ok(None),
        };
        Ok(Some(end))
    }

    fn inst(&mut self, body: &mut Body) -> Res<Inst> {
        let mut outs = vec![];
        while matches!(self.peek(), Token::Name('%', _)) {
            outs.push(self.val(body)?);
            if !self.took(',') {
                break;
            }
        }
        if !outs.is_empty() {
            self.need('=')?;
        }
        let word = self.word()?;
        let op = self.op(&word, body)?;
        let inst = Inst { op, out: NONE, outs: outs.len() as u32 };
        body.outs.push(outs);
        Ok(inst)
    }

    fn op(&mut self, word: &str, b: &mut Body) -> Res<Op> {
        if let Some(op) = find(BINS, word) {
            return Ok(Op::Bin(op, self.val(b)?, self.after(b)?));
        }
        if let Some(op) = find(CHECKED, word) {
            return Ok(Op::Checked(op, self.val(b)?, self.after(b)?));
        }
        if let Some(op) = find(LOGIC, word) {
            return Ok(Op::Logic(op, self.val(b)?, self.after(b)?));
        }
        if let Some(op) = find(FLOAT_BINS, word) {
            return Ok(Op::FloatBin(op, self.val(b)?, self.after(b)?));
        }
        if let Some(op) = find(FLOAT_UNS, word) {
            return Ok(Op::FloatUn(op, self.val(b)?));
        }
        if let Some(op) = find(CONVERTS, word) {
            return Ok(Op::Convert(op, self.val(b)?));
        }
        let unknown = || format!("unknown instruction {word}");
        let (first, rest) = word.split_once('.').unwrap_or((word, ""));
        Ok(match (first, rest) {
            ("iconst", "") => Op::Int(self.int()?),
            ("fconst", "") => Op::Float(self.float()?),
            ("bconst", "") => match self.word()?.as_str() {
                "true" => Op::Bool(true),
                "false" => Op::Bool(false),
                other => return Err(format!("expected true or false, found {other}")),
            },
            ("null", "") => Op::Null,
            ("data", "") => Op::Data(self.data_id()?, self.offset()?),
            ("code", "") => Op::Code(self.func_id()?),
            ("slot", "") => {
                let name = self.name('$')?;
                Op::Slot(*b.slots.ids.get(&name).ok_or_else(|| format!("there is no slot ${name}"))?)
            }
            ("cmp", _) => Op::Compare(find(CMPS, rest).ok_or_else(unknown)?, self.val(b)?, self.after(b)?),
            ("fcmp", _) => Op::FloatCompare(find(CMPS, rest).ok_or_else(unknown)?, self.val(b)?, self.after(b)?),
            ("select", _) => Op::Select(find(TYPES, rest).ok_or_else(unknown)?, self.val(b)?, self.after(b)?, self.after(b)?),
            ("f2i", "o") => Op::FloatToInt(self.val(b)?),
            ("addr", "") => {
                let base = self.val(b)?;
                let indexed = *self.peek() == Token::Sign('+') && matches!(self.tokens[self.at + 1].0, Token::Name('%', _));
                if !indexed {
                    return Ok(Op::Address { base, index: None, scale: 1, at: self.offset()? });
                }
                self.need('+')?;
                let index = Some(self.val(b)?);
                self.need('*')?;
                Op::Address { base, index, scale: self.small()?, at: self.offset()? }
            }
            ("load", _) => Op::Load { mem: find(MEMS, rest).ok_or_else(unknown)?, base: self.val(b)?, at: self.offset()? },
            ("store", _) => {
                let mem = find(MEMS, rest).ok_or_else(unknown)?;
                Op::Store { mem, base: self.val(b)?, at: self.offset()?, value: self.after(b)? }
            }
            ("call", "") => Op::Call(self.func_id()?, self.vals(b)?),
            ("calli", "") => {
                let (code, args) = (self.val(b)?, self.vals(b)?);
                self.need(':')?;
                let sig = self.sig()?;
                Op::CallIndirect(code, self.module.sig(sig), args)
            }
            ("callrt", "") => {
                let name = self.name('@')?;
                let f = self.module.runtime(&name).ok_or_else(|| format!("rt @{name} has to be declared before it is called"))?;
                Op::CallRuntime(f, self.vals(b)?)
            }
            ("retain" | "retain?", "") => Op::Retain { object: self.val(b)?, maybe: word.ends_with('?') },
            ("release" | "release?", "") => {
                let object = self.val(b)?;
                self.need(',')?;
                Op::Release { object, ty: self.small()?, maybe: word.ends_with('?') }
            }
            ("unique", "") => Op::Unique(self.val(b)?),
            ("step", "") => Op::Step(self.val(b)?),
            ("enter", "") => Op::Enter,
            ("leave", "") => Op::Leave,
            ("place", "") => {
                let start = self.small()?;
                if !self.took_token(&Token::Dots) {
                    return Err("expected .. between two numbers".into());
                }
                Op::Place(Place { start, end: self.small()? })
            }
            _ => return Err(unknown()),
        })
    }
}

/// The lines of an example that say what has to come out: `; run @name(1, 2.5) = 3`, `; run @name() = 3 in 12 steps`,
/// `; run @name() fails`, `; run @name() fails R001 at 10..18` and `; run @name() with 5 steps fails R009`.
/// A number with a point is a Float, everything else a whole number; true and false are 1 and 0.
pub fn runs(text: &str) -> Result<Vec<Run>, String> {
    text.lines().filter_map(|line| line.trim().strip_prefix("; run ").map(run)).collect()
}

fn run(line: &str) -> Res<Run> {
    // `-` and the number behind it are two words here.
    let tokens = lex(line)?;
    let mut p = Parser { tokens, at: 0, module: Module::default(), funcs: HashMap::new(), data: HashMap::new() };
    let value = |p: &mut Parser| -> Res<u64> {
        if p.took_word("true") {
            return Ok(1);
        }
        if p.took_word("false") {
            return Ok(0);
        }
        let digits = p.at + usize::from(*p.peek() == Token::Sign('-'));
        match p.tokens.get(digits) {
            Some((Token::Number(n), _)) if n.contains('.') || n.starts_with("0x") => p.float(),
            _ => p.int().map(|x| x as u64),
        }
    };
    let steps = |p: &mut Parser| -> Res<u64> {
        let n = p.int()?;
        if p.took_word("steps") && n >= 0 {
            Ok(n as u64)
        } else {
            Err("expected a number of steps".into())
        }
    };
    let mut read = || -> Res<Run> {
        let mut run = Run { func: p.name('@')?, args: p.list(value)?, ..Run::default() };
        if p.took_word("with") {
            run.limit = Some(steps(&mut p)?);
        }
        if p.took_word("fails") {
            if let Token::Word(word) = p.peek().clone() {
                if word != "at" && word != "in" {
                    p.next();
                    run.code = Some(word);
                }
            }
            if p.took_word("at") {
                let start = p.small()?;
                if !p.took_token(&Token::Dots) {
                    return Err("expected .. between two numbers".into());
                }
                run.place = Some(Place { start, end: p.small()? });
            }
        } else {
            p.need('=')?;
            let mut gives = vec![];
            // `=` alone is a function without results.
            if !matches!(p.peek(), Token::End | Token::Word(_)) || matches!(p.peek(), Token::Word(w) if w == "true" || w == "false") {
                gives.push(value(&mut p)?);
                while p.took(',') {
                    gives.push(value(&mut p)?);
                }
            }
            run.gives = Some(gives);
        }
        if p.took_word("in") {
            run.steps = Some(steps(&mut p)?);
        }
        if *p.peek() != Token::End {
            return Err(format!("unexpected {:?}", p.peek()));
        }
        Ok(run)
    };
    read().map_err(|msg| format!("; run {line}: {msg}"))
}
