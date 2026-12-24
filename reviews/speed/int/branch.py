import sys,re
root,which=sys.argv[1:]; V=root+'/crates/vm/'
def sub(f,a,b):
    p=V+f; t=open(p,encoding='utf-8',newline='').read(); assert t.count(a)==1,(f,a,t.count(a)); open(p,'w',encoding='utf-8',newline='').write(t.replace(a,b))
def cut(f,a,b):   # from a up to, not with, b
    p=V+f; t=open(p,encoding='utf-8',newline='').read(); assert t.count(a)==1,a; i=t.index(a); j=t.index(b,i); open(p,'w',encoding='utf-8',newline='').write(t[:i]+t[j:])
C,X,E,T='src/code.rs','src/compile.rs','src/exec.rs','tests/source.rs'
def drop_table():
    cut(C,"    /// By a number of `Code::divisors`","    NegInt(R, R),")
    cut(C,"/// A whole number to divide by, and what turns","#[derive(Debug, Clone, Copy, PartialEq, Eq)]\npub enum How {")
    sub(C,"    pub divisors: Vec<Divisor>,\n","")
    sub(C,"                DivIntBy(a, b, _) | RemIntBy(a, b, _) => a.max(b),\n","")
    cut(E,"                            Op::DivIntBy(d, a, k) => match","                            Op::NegInt(d, a) => {")
    cut(E,"                        // A negative number, which the processor divides itself.\n","                        Op::Copy(d, a) =>")
    cut(X,"                    let by = if matches!(op, BinOp::Div | BinOp::Rem) { Divisor","                    self.emit(match (op, by) {")
    sub(X,"""                    self.emit(match (op, by) {
                        (BinOp::Add | BinOp::Sub, _) => Op::AddIntK(d, a, k),
                        (BinOp::Mul, _) => Op::MulIntK(d, a, k),
                        (BinOp::Div, Some(by)) => Op::DivIntBy(d, a, by),
                        (BinOp::Div, None) => Op::DivIntK(d, a, k),
                        (_, Some(by)) => Op::RemIntBy(d, a, by),
                        (_, None) => Op::RemIntK(d, a, k),
""","""                    self.emit(match op {
                        BinOp::Add | BinOp::Sub => Op::AddIntK(d, a, k),
                        BinOp::Mul => Op::MulIntK(d, a, k),
                        BinOp::Div => Op::DivIntK(d, a, k),
                        _ => Op::RemIntK(d, a, k),
""")
def small():
    sub(C,'    pub by: i64,\n    times: u64,\n    shift: u32,','    times: u64,\n    pub by: i32,\n    shift: u32,')
    sub(C,'    pub fn new(by: i64) -> Option<Divisor> {','    pub fn new(by: i32) -> Option<Divisor> {')
    sub(C,'.wrapping_mul(self.by)','.wrapping_mul(self.by as i64)')
    sub(C,'            let highest = match op {','            if matches!(op, DivIntBy(_, _, k) | RemIntBy(_, _, k) if k as usize >= self.divisors.len()) {\n                return false;\n            }\n            let highest = match op {')
    sub(X,'Divisor::new(k as i64)','Divisor::new(k)')
    sub(E,'                            Op::DivIntBy(d, a, k) => match code.divisors[k as usize].divide','                            // SAFETY: `Code::verify` made sure that these two have a divisor.\n                            Op::DivIntBy(d, a, k) => match unsafe { code.divisors.get_unchecked(k as usize) }.divide')
    sub(E,'                            Op::RemIntBy(d, a, k) => match code.divisors[k as usize].divide','                            Op::RemIntBy(d, a, k) => match unsafe { code.divisors.get_unchecked(k as usize) }.divide')
    for o in('Div','Rem'):
        sub(E,f'                        Op::{o}IntBy(d, a, k) => r!(d) = Value::Int(ok!(whole(BinOp::{o}, int!(a), code.divisors[k as usize].by))),',
              f'                        Op::{o}IntBy(d, a, k) => {{\n                            r!(d) = Value::Int(ok!(whole(BinOp::{o}, int!(a), code.divisors[k as usize].by as i64)))\n                        }}')
def mask():
    sub(C,'    NegInt(R, R),','    /// By a power of two, from 2 on: how many bits it has below its one\n    DivIntPow(R, R, u32),\n    RemIntPow(R, R, u32),\n    NegInt(R, R),')
    sub(C,'                AddFloatK(a, b, _) | MulFloatK','                DivIntPow(a, b, _) | RemIntPow(a, b, _) => a.max(b),\n                AddFloatK(a, b, _) | MulFloatK')
    a='                if let Some(k) = k.and_then(|k| i32::try_from(k).ok()) {\n'
    sub(X,a,a+"""                    if matches!(op, BinOp::Div | BinOp::Rem) && k > 1 && k.count_ones() == 1 {
                        let bits = k.trailing_zeros();
                        self.emit(if op == BinOp::Div { Op::DivIntPow(d, a, bits) } else { Op::RemIntPow(d, a, bits) });
                        return;
                    }
""")
    sub(E,"                            Op::NegInt(d, a) => {","""                            // A shift goes down, and a division goes to zero: a negative number is first moved up by the most that can
                            // be left.
                            Op::DivIntPow(d, a, bits) => {
                                let (n, most) = (int!(a), (1i64 << (bits & 63)) - 1);
                                put!(d, Int, (n + ((n >> 63) & most)) >> (bits & 63))
                            }
                            Op::RemIntPow(d, a, bits) => {
                                let (n, most) = (int!(a), (1i64 << (bits & 63)) - 1);
                                let up = (n >> 63) & most;
                                put!(d, Int, ((n + up) & most) - up)
                            }
                            Op::NegInt(d, a) => {""")
    sub(E,'                        | Op::NegInt(d, _)','                        | Op::DivIntPow(d, ..)\n                        | Op::RemIntPow(d, ..)\n                        | Op::NegInt(d, _)')
    sub(T,"/// A division by a written number is","""/// A division by a power of two is a shift in the machine. It gives what the division of Rust gives, at the edges and for 3,000
/// numbers for each power.
#[test]
fn divisions_by_a_power_of_two() {
    let mut state = 0x9E37_79B9_7F4A_7C15u64;
    let mut random = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state as i64
    };
    for bits in 1..31 {
        let by = 1i64 << bits;
        let mut numbers = vec![0, 1, by - 1, by, by + 1, 2 * by - 1, 2 * by, 2 * by + 1, i64::MAX - by, i64::MAX - 1, i64::MAX];
        numbers.extend(numbers.clone().iter().map(|n| -n));
        numbers.extend([i64::MIN, i64::MIN + 1, i64::MIN + by - 1, i64::MIN + by, i64::MIN + by + 1]);
        numbers.extend((0..3000).map(|i| random() >> (i % 60)));
        // The smallest Int cannot be written.
        let write = |n: &i64| if *n == i64::MIN { "-9223372036854775807 - 1".into() } else { n.to_string() };
        let list = numbers.iter().map(write).collect::<Vec<_>>().join(", ");
        let whole = numbers.iter().map(|n| (n / by).to_string()).collect::<Vec<_>>().join(",");
        let rest = numbers.iter().map(|n| (n % by).to_string()).collect::<Vec<_>>().join(",");
        let source = format!("let ns = [{list}]; (ns.map(|n| n / {by}), ns.map(|n| n % {by}))");
        assert_eq!(show(&source), format!("[[{whole}],[{rest}]]"), "by {by}");
    }
    // The result goes to a register that had a text.
    let source = r#"let n = -17; let mut texts = ["a"]; texts[0] = f"{n / 4}{n % 4}"; let mut x = -100; x /= 8; x %= 8; (texts, x)"#;
    assert_eq!(show(source), r#"[["-4-1"],-4]"#);
}

/// A division by a written number is""")
if which=='none': drop_table()
if which=='small': small()
if which=='mask': drop_table(); mask()
if which=='both': small(); mask()
if which in('none','mask'):
    sub(T,'/// A division by a written number is a multiplication in the machine. It gives','/// A division by a written number has its own instruction. It gives')
