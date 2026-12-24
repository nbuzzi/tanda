import sys,re
root,which=sys.argv[1:]
def sub(f,a,b):
    p=f'{root}/crates/vm/src/{f}'; t=open(p,encoding='utf-8').read(); assert t.count(a)==1,(f,a,t.count(a)); open(p,'w',encoding='utf-8',newline='\n').write(t.replace(a,b))
if which=='nodiv': sub('code.rs','        if by < 2 {','        if by < i64::MAX {')
if which in('small','both'):   # 16 bytes, no bounds check
    sub('code.rs','    pub by: i64,\n    times: u64,\n    shift: u32,','    times: u64,\n    pub by: i32,\n    shift: u32,')
    sub('code.rs','Some(Divisor { by, times','Some(Divisor { by: i32::try_from(by).ok()?, times')
    sub('code.rs','.wrapping_mul(self.by)','.wrapping_mul(self.by as i64)')
    sub('code.rs','            let highest = match op {','            if matches!(op, DivIntBy(_, _, k) | RemIntBy(_, _, k) if k as usize >= self.divisors.len()) {\n                return false;\n            }\n            let highest = match op {')
    for o in('Div','Rem'):
        sub('exec.rs',f'Op::{o}IntBy(d, a, k) => match code.divisors[k as usize].divide',f'Op::{o}IntBy(d, a, k) => match unsafe {{ code.divisors.get_unchecked(k as usize) }}.divide')
        sub('exec.rs',f'ok!(whole(BinOp::{o}, int!(a), code.divisors[k as usize].by))',f'ok!(whole(BinOp::{o}, int!(a), code.divisors[k as usize].by as i64))')
if which=='mask':              # only powers of two, everything else divides
    sub('code.rs','        if by < 2 {','        if by < i64::MAX {')
if which in('mask','both'):
    sub('code.rs','    RemIntBy(R, R, u32),','    RemIntBy(R, R, u32),\n    DivIntPow(R, R, u32),\n    RemIntPow(R, R, u32),')
    sub('code.rs','                DivIntBy(a, b, _) | RemIntBy(a, b, _) =>','                DivIntBy(a, b, _) | RemIntBy(a, b, _) | DivIntPow(a, b, _) | RemIntPow(a, b, _) =>')
    sub('compile.rs','                    let by = if matches!(op, BinOp::Div | BinOp::Rem) {','                    if matches!(op, BinOp::Div | BinOp::Rem) && k >= 2 && k & (k - 1) == 0 {\n                        let bits = k.trailing_zeros();\n                        self.emit(if op == BinOp::Div { Op::DivIntPow(d, a, bits) } else { Op::RemIntPow(d, a, bits) });\n                        return;\n                    }\n                    let by = if matches!(op, BinOp::Div | BinOp::Rem) {')
    sub('exec.rs','                            Op::DivIntBy(d, a, k) => match','''                            Op::DivIntPow(d, a, bits) => {
                                let n = int!(a);
                                put!(d, Int, (n + ((n >> 63) & ((1i64 << (bits & 63)) - 1))) >> (bits & 63))
                            }
                            Op::RemIntPow(d, a, bits) => {
                                let (n, mask) = (int!(a), (1i64 << (bits & 63)) - 1);
                                let up = (n >> 63) & mask;
                                put!(d, Int, ((n + up) & mask) - up)
                            }
                            Op::DivIntBy(d, a, k) => match''')
    # `put!` leaves when the register owns memory: the loop below does it then
    sub('exec.rs','                        | Op::RemIntK(d, ..)','                        | Op::RemIntK(d, ..)\n                        | Op::DivIntPow(d, ..)\n                        | Op::RemIntPow(d, ..)')
