//! The text form of a module: `print` writes it and `parse` reads it. Reading what was printed gives the same module, also when the module
//! is wrong, so that a wrong one can be shown and kept. docs/ir.md has one example of everything.
//!
//! Each line stands for itself: a declaration, the head of a function or block, an operation, or the end of a block.
use crate::abi::TABLE;
use crate::*;
use std::fmt::Write;

const KINDS: [(&str, Kind); 5] =
    [("int", Kind::Int), ("bool", Kind::Bool), ("float", Kind::Float), ("ptr", Kind::Ptr), ("addr", Kind::Addr)];
const MEMS: [(&str, Mem); 6] =
    [("int", Mem::Int), ("tag", Mem::Tag), ("bool", Mem::Bool), ("float", Mem::Float), ("ptr", Mem::Ptr), ("addr", Mem::Addr)];
const INT_OPS: [(&str, IntOp); 11] = [
    ("add", IntOp::Add),
    ("sub", IntOp::Sub),
    ("mul", IntOp::Mul),
    ("div", IntOp::Div),
    ("rem", IntOp::Rem),
    ("and", IntOp::And),
    ("or", IntOp::Or),
    ("xor", IntOp::Xor),
    ("shl", IntOp::Shl),
    ("shr", IntOp::Shr),
    ("sar", IntOp::Sar),
];
const OVER_OPS: [(&str, OverOp); 3] = [("add.over", OverOp::Add), ("sub.over", OverOp::Sub), ("mul.over", OverOp::Mul)];
const CMPS: [(&str, Cmp); 7] =
    [("eq", Cmp::Eq), ("ne", Cmp::Ne), ("lt", Cmp::Lt), ("le", Cmp::Le), ("gt", Cmp::Gt), ("ge", Cmp::Ge), ("ult", Cmp::Ult)];
const FLOAT_OPS: [(&str, FloatOp); 4] = [("fadd", FloatOp::Add), ("fsub", FloatOp::Sub), ("fmul", FloatOp::Mul), ("fdiv", FloatOp::Div)];
const FLOAT_CMPS: [(&str, FloatCmp); 6] = [
    ("feq", FloatCmp::Eq),
    ("fne", FloatCmp::Ne),
    ("flt", FloatCmp::Lt),
    ("fle", FloatCmp::Le),
    ("fgt", FloatCmp::Gt),
    ("fge", FloatCmp::Ge),
];
const ONES: [(&str, One); 9] = [
    ("fneg", One::FloatNeg),
    ("fabs", One::FloatAbs),
    ("fsqrt", One::Sqrt),
    ("tofloat", One::ToFloat),
    ("toint", One::ToInt),
    ("bits", One::Bits),
    ("unbits", One::Unbits),
    ("not", One::Not),
    ("word", One::Word),
];

fn name<T: PartialEq + Copy>(list: &[(&'static str, T)], what: T) -> &'static str {
    list.iter().find(|(_, x)| *x == what).map_or("?", |(name, _)| name)
}
fn by_name<T: Copy>(list: &[(&'static str, T)], word: &str) -> Option<T> {
    list.iter().find(|(name, _)| *name == word).map(|(_, x)| *x)
}
pub(crate) fn kind_name(kind: Kind) -> &'static str {
    name(&KINDS, kind)
}

// Writing

pub fn print(module: &Module) -> String {
    let mut out = String::new();
    for (i, layout) in module.layouts.iter().enumerate() {
        let _ = write!(out, "layout l{i} {} {{", layout.size);
        for part in &layout.parts {
            let _ = write!(out, " {}{} @{}", name(&MEMS, part.mem), if part.nullable { "?" } else { "" }, part.at);
        }
        out.push_str(" }\n");
    }
    for (i, block) in module.blocks.iter().enumerate() {
        let _ = match block {
            BlockKind::Text => writeln!(out, "block k{i} text"),
            BlockKind::List(l) => writeln!(out, "block k{i} list l{l}"),
            BlockKind::Box(l) => writeln!(out, "block k{i} box l{l}"),
            BlockKind::Func(l) => writeln!(out, "block k{i} func l{l}"),
            BlockKind::Value => writeln!(out, "block k{i} value"),
            BlockKind::Map(k, v) => writeln!(out, "block k{i} map l{k} l{v}"),
        };
    }
    for (i, Static::Text(block, bytes)) in module.statics.iter().enumerate() {
        let _ = writeln!(out, "static s{i} text k{block} {}", quoted(bytes));
    }
    for (i, site) in module.sites.iter().enumerate() {
        let _ = writeln!(out, "site {i} {} {} f{}", site.start, site.end, site.func);
    }
    if !module.exports.is_empty() {
        let _ = writeln!(out, "export {}", list(module.exports.iter().map(|f| format!("f{f}"))));
    }
    for (i, func) in module.funcs.iter().enumerate() {
        if !out.is_empty() {
            out.push('\n');
        }
        print_func(module, i as u32, func, &mut out);
    }
    out
}

/// One function as it stands in the text of its module, for messages and for looking at a pass
pub fn print_func(module: &Module, at: u32, func: &Func, out: &mut String) {
    let _ = writeln!(out, "func f{at} {} {} -> {} {{", quoted(func.name.as_bytes()), kinds(&func.params), kinds(&func.results));
    // A value that is read further up than it is made: only `select` has to know a kind that stands elsewhere.
    let mut known: Vec<Option<Kind>> = vec![None; func.kinds.len()];
    let mut made = vec![false; func.kinds.len()];
    for v in func.blocks.iter().flat_map(|b| b.params.iter().chain(b.insts.iter().flat_map(|i| &i.out))) {
        if let Some(made) = made.get_mut(*v as usize) {
            *made = true;
        }
    }
    let gone = (0..made.len()).filter(|v| !made[*v]);
    let gone = list(gone.map(|v| format!("v{v}: {}", kind_name(func.kinds[v]))));
    if !gone.is_empty() {
        let _ = writeln!(out, "  gone {gone}");
    }
    let typed = |v: &Val| format!("v{v}: {}", func.kinds.get(*v as usize).map_or("?", |k| kind_name(*k)));
    for (i, block) in func.blocks.iter().enumerate() {
        let _ = write!(out, "b{i}");
        if !block.params.is_empty() {
            let _ = write!(out, "({})", list(block.params.iter().map(typed)));
        }
        out.push_str(if block.cold { " cold:\n" } else { ":\n" });
        learn(func, &block.params, &mut known);
        for inst in &block.insts {
            let _ = writeln!(out, "  {}", print_inst(module, func, inst, &known));
            learn(func, &inst.out, &mut known);
        }
        let _ = writeln!(out, "  {}", print_end(&block.end));
    }
    out.push_str("}\n");
}

fn learn(func: &Func, made: &[Val], known: &mut [Option<Kind>]) {
    for v in made {
        if let Some(known) = known.get_mut(*v as usize) {
            *known = func.kinds.get(*v as usize).copied();
        }
    }
}

/// The line of an operation. `known` has the kinds of the values that stand above.
pub(crate) fn print_inst(module: &Module, func: &Func, inst: &Inst, known: &[Option<Kind>]) -> String {
    let mut out = String::new();
    let kind = |v: Val| func.kinds.get(v as usize).copied();
    let gives = gives(&inst.op, &|f| module.funcs.get(f as usize).map(|f| &f.results[..]), &|v| *known.get(v as usize).unwrap_or(&None));
    let arrow = matches!(&inst.op, Op::Rt(at, _) if TABLE.get(*at as usize).is_none_or(|r| r.more_results));
    if !inst.out.is_empty() {
        let values = inst.out.iter().enumerate().map(|(i, v)| match kind(*v) {
            Some(k) if !arrow && gives.get(i) != Some(&Some(k)) => format!("v{v}: {}", kind_name(k)),
            _ => format!("v{v}"),
        });
        let _ = write!(out, "{} = ", list(values));
    }
    let _ = write!(out, "{}", print_op(&inst.op));
    if arrow {
        let _ = write!(out, " -> {}", kinds(&inst.out.iter().filter_map(|v| kind(*v)).collect::<Vec<_>>()));
    }
    out
}

fn print_op(op: &Op) -> String {
    let more = |n: i64| if n < 0 { format!("- {}", -n) } else { format!("+ {n}") };
    match op {
        Op::Int(n) => format!("int {n}"),
        Op::Bool(x) => format!("bool {}", *x as u8),
        Op::Float(bits) => format!("float {bits:#018x} ; {:?}", f64::from_bits(*bits)),
        Op::Null => "null".into(),
        Op::Static(s) => format!("static s{s}"),
        Op::Func(f) => format!("func f{f}"),
        Op::Context => "context".into(),
        Op::Bin(o, a, b) => format!("{} v{a}, v{b}", name(&INT_OPS, *o)),
        Op::Over(o, a, b) => format!("{} v{a}, v{b}", name(&OVER_OPS, *o)),
        Op::Cmp(o, a, b) => format!("{} v{a}, v{b}", name(&CMPS, *o)),
        Op::Float2(o, a, b) => format!("{} v{a}, v{b}", name(&FLOAT_OPS, *o)),
        Op::FloatCmp(o, a, b) => format!("{} v{a}, v{b}", name(&FLOAT_CMPS, *o)),
        Op::One(o, a) => format!("{} v{a}", name(&ONES, *o)),
        Op::Select(c, a, b) => format!("select v{c}, v{a}, v{b}"),
        Op::Load(mem, p, n) => format!("load.{} v{p} {}", name(&MEMS, *mem), more(*n as i64)),
        Op::Store(mem, p, n, a) => format!("store.{} v{p} {}, v{a}", name(&MEMS, *mem), more(*n as i64)),
        Op::Offset(p, a) => format!("offset v{p}, v{a}"),
        Op::Item { base, index, size, more: n } => format!("item v{base}, v{index}, {size} {}", more(*n as i64)),
        Op::Retain(p) => format!("retain v{p}"),
        Op::Release(p) => format!("release v{p}"),
        Op::Step(n) => format!("step {n}"),
        Op::StepBy(a) => format!("stepby v{a}"),
        Op::Enter => "enter".into(),
        Op::Leave => "leave".into(),
        Op::Call(f, args) => format!("call f{f}({})", values(args)),
        Op::CallPtr(p, args, results) => format!("callptr v{p}({}) -> {}", values(args), kinds(results)),
        Op::Rt(at, args) => match TABLE.get(*at as usize) {
            Some(r) => format!("rt {}({})", r.name, values(args)),
            None => format!("rt ?{at}({})", values(args)),
        },
    }
}

pub(crate) fn print_end(end: &End) -> String {
    match end {
        End::Jump(to) => format!("jump {}", print_to(to)),
        End::Branch(c, a, b) => format!("br v{c}, {}, {}", print_to(a), print_to(b)),
        End::Switch(v, cases, other) => {
            let cases = cases.iter().map(|(n, to)| format!("{n}: {}", print_to(to)));
            format!("switch v{v} {{ {} }}", list(cases.chain([format!("else: {}", print_to(other))])))
        }
        End::Ret(all) if all.is_empty() => "ret".into(),
        End::Ret(all) => format!("ret {}", values(all)),
        End::Trap => "trap".into(),
    }
}

fn print_to(to: &To) -> String {
    if to.args.is_empty() {
        format!("b{}", to.block)
    } else {
        format!("b{}({})", to.block, values(&to.args))
    }
}

fn values(all: &[Val]) -> String {
    list(all.iter().map(|v| format!("v{v}")))
}
fn kinds(all: &[Kind]) -> String {
    format!("({})", list(all.iter().map(|k| kind_name(*k).to_string())))
}
fn list(all: impl Iterator<Item = String>) -> String {
    all.collect::<Vec<_>>().join(", ")
}

/// Only signs that everybody can see: everything else is an escape.
fn quoted(bytes: &[u8]) -> String {
    let mut out = String::from("\"");
    for b in bytes {
        match b {
            b'"' => out.push_str("\\\""),
            b'\\' => out.push_str("\\\\"),
            b'\n' => out.push_str("\\n"),
            b'\r' => out.push_str("\\r"),
            b'\t' => out.push_str("\\t"),
            32..=126 => out.push(*b as char),
            _ => {
                let _ = write!(out, "\\x{b:02x}");
            }
        }
    }
    out.push('"');
    out
}

/// The kinds of the values that an operation makes, as far as it says them. `results` gives those of a function, `kind` that of a value.
pub(crate) fn gives<'a>(op: &Op, results: &dyn Fn(u32) -> Option<&'a [Kind]>, kind: &dyn Fn(Val) -> Option<Kind>) -> Vec<Option<Kind>> {
    let one = |k| vec![Some(k)];
    match op {
        Op::Int(_) | Op::Bin(..) => one(Kind::Int),
        Op::Bool(_) | Op::Cmp(..) | Op::FloatCmp(..) | Op::Step(_) | Op::StepBy(_) | Op::Enter => one(Kind::Bool),
        Op::Float(_) | Op::Float2(..) => one(Kind::Float),
        Op::Null | Op::Static(_) => one(Kind::Ptr),
        Op::Func(_) | Op::Context | Op::Offset(..) | Op::Item { .. } => one(Kind::Addr),
        Op::Over(..) => vec![Some(Kind::Int), Some(Kind::Bool)],
        Op::One(o, _) => one(match o {
            One::FloatNeg | One::FloatAbs | One::Sqrt | One::ToFloat | One::Unbits => Kind::Float,
            One::ToInt | One::Bits | One::Word => Kind::Int,
            One::Not => Kind::Bool,
        }),
        Op::Select(_, a, _) => vec![kind(*a)],
        Op::Load(mem, ..) => one(mem.kind()),
        Op::Store(..) | Op::Retain(_) | Op::Release(_) | Op::Leave => vec![],
        Op::Call(f, _) => results(*f).unwrap_or(&[]).iter().map(|k| Some(*k)).collect(),
        Op::CallPtr(_, _, results) => results.iter().map(|k| Some(*k)).collect(),
        Op::Rt(at, _) => TABLE.get(*at as usize).map_or(vec![], |r| r.results.iter().map(|k| Some(*k)).collect()),
    }
}

// Reading

#[derive(Debug, Clone, PartialEq)]
enum Token {
    /// Letters, digits, `_` and `.`
    Word(String),
    /// Without a sign, which stands before it on its own
    Number(u64),
    Text(Vec<u8>),
    Arrow,
    Sign(char),
}

/// One line, and how far it was read
struct Line {
    number: usize,
    tokens: Vec<Token>,
    at: usize,
}
type Res<T> = Result<T, String>;

pub fn parse(text: &str) -> Res<Module> {
    let mut lines = vec![];
    for (i, line) in text.lines().enumerate() {
        let tokens = tokens(line).map_err(|e| format!("line {}: {e}", i + 1))?;
        if !tokens.is_empty() {
            lines.push(Line { number: i + 1, tokens, at: 0 });
        }
    }
    // What a call gives stands in the head of a function, which may come later.
    let mut heads = vec![];
    for line in lines.iter_mut().filter(|l| l.tokens[0] == Token::Word("func".into())) {
        heads.push(head(line, heads.len())?);
        line.at = 0;
    }
    let mut module = Module::default();
    let mut rest = lines.iter_mut();
    while let Some(line) = rest.next() {
        let word = line.word()?;
        match word.as_str() {
            "layout" => {
                line.position('l', module.layouts.len())?;
                let mut layout = Layout { size: line.number()?, parts: vec![] };
                line.sign('{')?;
                while !line.eat('}') {
                    let mem = line.word()?;
                    let mem = by_name(&MEMS, &mem).ok_or_else(|| line.error(&format!("no kind of part `{mem}`")))?;
                    let nullable = line.eat('?');
                    line.sign('@')?;
                    layout.parts.push(PartAt { mem, at: line.number()?, nullable });
                }
                module.layouts.push(layout);
            }
            "block" => {
                line.position('k', module.blocks.len())?;
                let word = line.word()?;
                module.blocks.push(match word.as_str() {
                    "text" => BlockKind::Text,
                    "list" => BlockKind::List(line.name('l')?),
                    "box" => BlockKind::Box(line.name('l')?),
                    "func" => BlockKind::Func(line.name('l')?),
                    "value" => BlockKind::Value,
                    "map" => BlockKind::Map(line.name('l')?, line.name('l')?),
                    _ => return Err(line.error(&format!("no kind of block `{word}`"))),
                });
            }
            "static" => {
                line.position('s', module.statics.len())?;
                line.the_word("text")?;
                let block = line.name('k')?;
                module.statics.push(Static::Text(block, line.text()?));
            }
            "site" => {
                let at: usize = line.number()?;
                if at != module.sites.len() {
                    return Err(line.error(&format!("this has to be site {}", module.sites.len())));
                }
                module.sites.push(Site { start: line.number()?, end: line.number()?, func: line.name('f')? });
            }
            "export" => {
                module.exports.push(line.name('f')?);
                while line.eat(',') {
                    module.exports.push(line.name('f')?);
                }
            }
            "func" => {
                line.at = line.tokens.len();
                let at = module.funcs.len();
                let mut func = heads[at].clone();
                body(&mut func, &heads, line.number, &mut rest)?;
                module.funcs.push(func);
                continue;
            }
            _ => return Err(line.error(&format!("`{word}` begins no declaration"))),
        }
        line.done()?;
    }
    Ok(module)
}

/// `func f0 "name" (int, ptr) -> (int) {`
fn head(line: &mut Line, at: usize) -> Res<Func> {
    line.the_word("func")?;
    line.position('f', at)?;
    let name = String::from_utf8(line.text()?).map_err(|_| line.error("the name is not UTF-8"))?;
    let params = line.kinds()?;
    line.arrow()?;
    let results = line.kinds()?;
    line.sign('{')?;
    line.done()?;
    Ok(Func { name, params, results, ..Default::default() })
}

fn body<'a>(func: &mut Func, heads: &[Func], first: usize, lines: &mut impl Iterator<Item = &'a mut Line>) -> Res<()> {
    let mut kinds: Vec<Option<Kind>> = vec![];
    // The block that is being read. It gets its end last.
    let mut open: Option<Code> = None;
    let mut last = first;
    for line in lines {
        last = line.number;
        if line.eat('}') {
            line.done()?;
            if open.is_some() {
                return Err(line.error("the block before has no end: jump, br, switch, ret or trap"));
            }
            func.kinds = vec![];
            for (v, kind) in kinds.iter().enumerate() {
                func.kinds.push(kind.ok_or_else(|| line.error(&format!("v{v} is made nowhere. If that is meant: `gone v{v}: int`")))?);
            }
            return Ok(());
        }
        let Some(Token::Word(word)) = line.tokens.first().cloned() else { return Err(line.wanted("an operation or a block")) };
        if word.strip_prefix('b').is_some_and(|n| n.parse::<u32>().is_ok()) {
            if open.is_some() {
                return Err(line.error("the block before has no end: jump, br, switch, ret or trap"));
            }
            line.position('b', func.blocks.len())?;
            let mut params = vec![];
            if line.eat('(') && !line.eat(')') {
                loop {
                    params.push(line.made(&mut kinds, None, true)?);
                    if !line.eat(',') {
                        line.sign(')')?;
                        break;
                    }
                }
            }
            let cold = line.tokens.get(line.at) == Some(&Token::Word("cold".into()));
            line.at += cold as usize;
            line.sign(':')?;
            line.done()?;
            open = Some(Code { params, insts: vec![], end: End::Trap, cold });
            continue;
        }
        if word == "gone" && func.blocks.is_empty() && open.is_none() {
            line.at = 1;
            loop {
                line.made(&mut kinds, None, true)?;
                if !line.eat(',') {
                    break;
                }
            }
            line.done()?;
            continue;
        }
        let Some(block) = &mut open else { return Err(line.error("this stands in no block")) };
        if let Some(end) = line.end()? {
            block.end = end;
            line.done()?;
            func.blocks.extend(open.take());
            continue;
        }
        // The operation comes first, because it says the kinds of what stands before it.
        let equals = line.tokens.iter().position(|t| *t == Token::Sign('='));
        line.at = equals.map_or(0, |at| at + 1);
        let op = line.op()?;
        let results = |f: u32| heads.get(f as usize).map(|f| &f.results[..]);
        let mut gives = gives(&op, &results, &|v| *kinds.get(v as usize).unwrap_or(&None));
        let arrow = matches!(&op, Op::Rt(at, _) if TABLE.get(*at as usize).is_none_or(|r| r.more_results));
        if arrow {
            line.arrow()?;
            gives = line.kinds()?.into_iter().map(Some).collect();
        }
        line.done()?;
        line.at = 0;
        let mut out = vec![];
        while equals.is_some() {
            out.push(line.made(&mut kinds, gives.get(out.len()).copied().flatten(), false)?);
            if !line.eat(',') {
                line.sign('=')?;
                break;
            }
        }
        if arrow && out.len() != gives.len() {
            return Err(line.error(&format!("{} values and {} kinds", out.len(), gives.len())));
        }
        block.insts.push(Inst { op, out });
    }
    Err(format!("line {last}: the function has no `}}`"))
}

impl Line {
    fn error(&self, text: &str) -> String {
        format!("line {}: {text}", self.number)
    }
    fn wanted(&self, what: &str) -> String {
        let found = match self.tokens.get(self.at) {
            None => "the end of the line".into(),
            Some(Token::Word(w)) => format!("`{w}`"),
            Some(Token::Number(n)) => format!("`{n}`"),
            Some(Token::Text(_)) => "a text".into(),
            Some(Token::Arrow) => "`->`".into(),
            Some(Token::Sign(c)) => format!("`{c}`"),
        };
        self.error(&format!("wanted {what}, found {found}"))
    }
    fn done(&self) -> Res<()> {
        if self.at < self.tokens.len() {
            return Err(self.wanted("the end of the line"));
        }
        Ok(())
    }
    fn eat(&mut self, sign: char) -> bool {
        let found = self.tokens.get(self.at) == Some(&Token::Sign(sign));
        self.at += found as usize;
        found
    }
    fn sign(&mut self, sign: char) -> Res<()> {
        if self.eat(sign) {
            return Ok(());
        }
        Err(self.wanted(&format!("`{sign}`")))
    }
    fn arrow(&mut self) -> Res<()> {
        if self.tokens.get(self.at) != Some(&Token::Arrow) {
            return Err(self.wanted("`->`"));
        }
        self.at += 1;
        Ok(())
    }
    fn word(&mut self) -> Res<String> {
        let Some(Token::Word(word)) = self.tokens.get(self.at) else { return Err(self.wanted("a word")) };
        self.at += 1;
        Ok(word.clone())
    }
    fn the_word(&mut self, word: &str) -> Res<()> {
        if self.tokens.get(self.at) != Some(&Token::Word(word.into())) {
            return Err(self.wanted(&format!("`{word}`")));
        }
        self.at += 1;
        Ok(())
    }
    fn text(&mut self) -> Res<Vec<u8>> {
        let Some(Token::Text(text)) = self.tokens.get(self.at) else { return Err(self.wanted("a text")) };
        self.at += 1;
        Ok(text.clone())
    }
    /// A number, with `-` before it when it is negative
    fn whole(&mut self) -> Res<i128> {
        let negative = self.eat('-');
        let Some(Token::Number(n)) = self.tokens.get(self.at) else { return Err(self.wanted("a number")) };
        self.at += 1;
        Ok(if negative { -(*n as i128) } else { *n as i128 })
    }
    fn number<T: TryFrom<i128>>(&mut self) -> Res<T> {
        let n = self.whole()?;
        T::try_from(n).map_err(|_| self.error(&format!("{n} does not fit here")))
    }
    /// `+ 8`, `- 8`, or nothing for 0
    fn more(&mut self) -> Res<i32> {
        if self.tokens.get(self.at) != Some(&Token::Sign('-')) && !self.eat('+') {
            return Ok(0);
        }
        self.number()
    }
    /// The position in a name such as `v12`
    fn name(&mut self, letter: char) -> Res<u32> {
        if let Some(Token::Word(word)) = self.tokens.get(self.at) {
            if let Some(n) = word.strip_prefix(letter).filter(|n| n.starts_with(|c: char| c.is_ascii_digit())).and_then(|n| n.parse().ok())
            {
                self.at += 1;
                return Ok(n);
            }
        }
        Err(self.wanted(&format!("`{letter}` with a number")))
    }
    /// The same for what comes in order
    fn position(&mut self, letter: char, want: usize) -> Res<()> {
        let n = self.name(letter)?;
        if n as usize != want {
            return Err(self.error(&format!("this has to be {letter}{want}")));
        }
        Ok(())
    }
    fn kind(&mut self) -> Res<Kind> {
        let word = self.word()?;
        by_name(&KINDS, &word).ok_or_else(|| self.error(&format!("no kind `{word}`")))
    }
    fn kinds(&mut self) -> Res<Vec<Kind>> {
        let mut all = vec![];
        self.sign('(')?;
        while !self.eat(')') {
            if !all.is_empty() {
                self.sign(',')?;
            }
            all.push(self.kind()?);
        }
        Ok(all)
    }
    fn values(&mut self) -> Res<Vec<Val>> {
        let mut all = vec![];
        self.sign('(')?;
        while !self.eat(')') {
            if !all.is_empty() {
                self.sign(',')?;
            }
            all.push(self.name('v')?);
        }
        Ok(all)
    }
    /// A value where it is made, with its kind behind it unless the operation says it
    fn made(&mut self, kinds: &mut Vec<Option<Kind>>, given: Option<Kind>, must: bool) -> Res<Val> {
        let v = self.name('v')?;
        let kind = match given {
            _ if must || self.tokens.get(self.at) == Some(&Token::Sign(':')) => {
                self.sign(':')?;
                self.kind()?
            }
            Some(kind) => kind,
            None => return Err(self.error(&format!("nothing says the kind of v{v}: write `v{v}: int`"))),
        };
        // Numbers with holes are allowed, but not a list of kinds with a size that some typing error chose.
        if v as usize > kinds.len() + 1_000_000 {
            return Err(self.error(&format!("v{v} is far away from all other values")));
        }
        if kinds.len() <= v as usize {
            kinds.resize(v as usize + 1, None);
        }
        if kinds[v as usize].replace(kind).is_some() {
            return Err(self.error(&format!("v{v} is made twice")));
        }
        Ok(v)
    }
    fn to(&mut self) -> Res<To> {
        let block = self.name('b')?;
        let args = if self.tokens.get(self.at) == Some(&Token::Sign('(')) { self.values()? } else { vec![] };
        Ok(To { block, args })
    }

    fn end(&mut self) -> Res<Option<End>> {
        self.at = 0;
        let Ok(word) = self.word() else { return Ok(None) };
        Ok(Some(match word.as_str() {
            "jump" => End::Jump(self.to()?),
            "br" => {
                let c = self.name('v')?;
                self.sign(',')?;
                let a = self.to()?;
                self.sign(',')?;
                End::Branch(c, a, self.to()?)
            }
            "switch" => {
                let v = self.name('v')?;
                self.sign('{')?;
                let mut cases = vec![];
                while self.tokens.get(self.at) != Some(&Token::Word("else".into())) {
                    let n = self.number()?;
                    self.sign(':')?;
                    cases.push((n, self.to()?));
                    self.sign(',')?;
                }
                self.the_word("else")?;
                self.sign(':')?;
                let other = self.to()?;
                self.sign('}')?;
                End::Switch(v, cases, other)
            }
            "ret" => {
                let mut all = vec![];
                while self.at < self.tokens.len() {
                    if !all.is_empty() {
                        self.sign(',')?;
                    }
                    all.push(self.name('v')?);
                }
                End::Ret(all)
            }
            "trap" => End::Trap,
            _ => return Ok(None),
        }))
    }

    fn two(&mut self) -> Res<(Val, Val)> {
        let a = self.name('v')?;
        self.sign(',')?;
        Ok((a, self.name('v')?))
    }

    fn op(&mut self) -> Res<Op> {
        let word = self.word()?;
        if let Some(o) = by_name(&INT_OPS, &word) {
            return self.two().map(|(a, b)| Op::Bin(o, a, b));
        }
        if let Some(o) = by_name(&OVER_OPS, &word) {
            return self.two().map(|(a, b)| Op::Over(o, a, b));
        }
        if let Some(o) = by_name(&CMPS, &word) {
            return self.two().map(|(a, b)| Op::Cmp(o, a, b));
        }
        if let Some(o) = by_name(&FLOAT_OPS, &word) {
            return self.two().map(|(a, b)| Op::Float2(o, a, b));
        }
        if let Some(o) = by_name(&FLOAT_CMPS, &word) {
            return self.two().map(|(a, b)| Op::FloatCmp(o, a, b));
        }
        if let Some(o) = by_name(&ONES, &word) {
            return self.name('v').map(|a| Op::One(o, a));
        }
        if let Some(mem) = word.strip_prefix("load.").and_then(|m| by_name(&MEMS, m)) {
            let p = self.name('v')?;
            return Ok(Op::Load(mem, p, self.more()?));
        }
        if let Some(mem) = word.strip_prefix("store.").and_then(|m| by_name(&MEMS, m)) {
            let (p, n) = (self.name('v')?, self.more()?);
            self.sign(',')?;
            return Ok(Op::Store(mem, p, n, self.name('v')?));
        }
        Ok(match word.as_str() {
            "int" => Op::Int(self.number()?),
            "bool" => match self.whole()? {
                0 => Op::Bool(false),
                1 => Op::Bool(true),
                n => return Err(self.error(&format!("a bool is 0 or 1 and not {n}"))),
            },
            "float" => Op::Float(self.number()?),
            "null" => Op::Null,
            "static" => Op::Static(self.name('s')?),
            "func" => Op::Func(self.name('f')?),
            "context" => Op::Context,
            "select" => {
                let c = self.name('v')?;
                self.sign(',')?;
                self.two().map(|(a, b)| Op::Select(c, a, b))?
            }
            "offset" => self.two().map(|(p, a)| Op::Offset(p, a))?,
            "item" => {
                let (base, index) = self.two()?;
                self.sign(',')?;
                Op::Item { base, index, size: self.number()?, more: self.more()? }
            }
            "retain" => Op::Retain(self.name('v')?),
            "release" => Op::Release(self.name('v')?),
            "step" => Op::Step(self.number()?),
            "stepby" => Op::StepBy(self.name('v')?),
            "enter" => Op::Enter,
            "leave" => Op::Leave,
            "call" => {
                let f = self.name('f')?;
                Op::Call(f, self.values()?)
            }
            "callptr" => {
                let (p, args) = (self.name('v')?, self.values()?);
                self.arrow()?;
                Op::CallPtr(p, args, self.kinds()?)
            }
            "rt" => {
                let at = if self.eat('?') {
                    self.number()?
                } else {
                    let name = self.word()?;
                    abi::find(&name).ok_or_else(|| self.error(&format!("the runtime has no `{name}`")))?
                };
                Op::Rt(at, self.values()?)
            }
            _ => return Err(self.error(&format!("no operation `{word}`"))),
        })
    }
}

fn tokens(line: &str) -> Res<Vec<Token>> {
    let bytes = line.as_bytes();
    let mut out = vec![];
    let mut at = 0;
    while at < bytes.len() {
        let start = at;
        let b = bytes[at];
        at += 1;
        match b {
            b' ' | b'\t' | b'\r' => {}
            b';' => break,
            b'-' if bytes.get(at) == Some(&b'>') => {
                at += 1;
                out.push(Token::Arrow);
            }
            b'"' => {
                let mut text = vec![];
                loop {
                    let Some(b) = bytes.get(at) else { return Err("the text has no end".into()) };
                    at += 1;
                    match b {
                        b'"' => break,
                        b'\\' => {
                            let sign = bytes.get(at).copied().unwrap_or(b' ');
                            at += 1;
                            text.push(match sign {
                                b'n' => b'\n',
                                b'r' => b'\r',
                                b't' => b'\t',
                                b'"' | b'\\' => sign,
                                b'x' => {
                                    let hex = bytes.get(at..at + 2).filter(|h| h.iter().all(u8::is_ascii_hexdigit));
                                    let hex = hex.and_then(|h| std::str::from_utf8(h).ok()).ok_or("`\\x` wants two digits")?;
                                    at += 2;
                                    u8::from_str_radix(hex, 16).map_err(|e| e.to_string())?
                                }
                                _ => return Err("an escape is one of \\n \\r \\t \\\" \\\\ \\x00".into()),
                            });
                        }
                        b => text.push(*b),
                    }
                }
                out.push(Token::Text(text));
            }
            b'0'..=b'9' => {
                while bytes.get(at).is_some_and(|b| b.is_ascii_alphanumeric()) {
                    at += 1;
                }
                let word = &line[start..at];
                let n = match word.strip_prefix("0x") {
                    Some(hex) if !hex.is_empty() => u64::from_str_radix(hex, 16),
                    _ => word.parse(),
                };
                out.push(Token::Number(n.map_err(|_| format!("`{word}` is no number with 64 bits"))?));
            }
            b if b.is_ascii_alphabetic() || b == b'_' => {
                while bytes.get(at).is_some_and(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.')) {
                    at += 1;
                }
                out.push(Token::Word(line[start..at].into()));
            }
            b if b.is_ascii_graphic() => out.push(Token::Sign(b as char)),
            _ => return Err(format!("a sign that means nothing: {}", line[start..].chars().next().unwrap_or('?').escape_default())),
        }
    }
    Ok(out)
}
