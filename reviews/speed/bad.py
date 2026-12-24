"""python3 bad.py FOLDER : puts faults into a copy of the sources, on purpose. FAULT=1.. chooses one when it runs, 0 is none.
python3 bad.py --proof FOLDER : puts the assertion about registers that nothing writes into a copy"""
import sys
def change(path, pairs):
    t = open(path, encoding='utf-8', newline='').read()
    for a, b in pairs:
        assert t.count(a) == 1, (t.count(a), a); t = t.replace(a, b)
    open(path, 'w', encoding='utf-8', newline='').write(t)
if sys.argv[1] == '--proof':
    change(sys.argv[2] + '/crates/vm/src/compile.rs', [("    fn reg(&self, slot: u32) -> R {\n", """    fn reg(&self, slot: u32) -> R {
        assert!(self.scope.split.get(slot as usize).is_none_or(Vec::is_empty), "nothing writes the register of slot {slot}");
        assert!(self.scope.place.is_none_or(|(place, ..)| place != slot), "slot {slot} is a position");
""")])
    sys.exit()
v = sys.argv[1] + '/crates/vm/src/'
change(v + 'code.rs', [("impl Test {\n", """pub fn put_in() -> u32 {
    static F: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *F.get_or_init(|| std::env::var("FAULT").ok().and_then(|n| n.parse().ok()).unwrap_or(0))
}
impl Test {
""")])
change(v + 'exec.rs', [
    # 1: a record that somebody else has too is changed in place
    ("let Some(record) = Arc::get_mut(record) else { break 'rest op };", "let Some(record) = (if put_in() == 1 { Some(unsafe { &mut *Arc::as_ptr(record).cast_mut() }) } else { Arc::get_mut(record) }) else { break 'rest op };"),
    # 2: with NaN `!(a < k)` is `a >= k`
    ("jump!(to, test.holds(float!(a).partial_cmp(&code.floats[k as usize])))", "let test = if put_in() == 2 && test == Test::NotLt { Test::Ge } else { test };\n                                jump!(to, test.holds(float!(a).partial_cmp(&code.floats[k as usize])))"),
    # 5: a call three deep costs nothing
    ("                                step!();\n                                frames.push(Frame { proto, next, base, d, plain });", "                                if put_in() != 5 || frames.len() != 3 { step!(); }\n                                frames.push(Frame { proto, next, base, d, plain });"),
    ])
change(v + 'compile.rs', [
    # 3: x - 0.0 as x + 0.0, which is another number for -0.0
    ("BinOp::Sub => Some(Op::AddFloatK(d, a, self.float(-k))),", "BinOp::Sub => Some(Op::AddFloatK(d, a, self.float(if put_in() == 3 && k == 0.0 { 0.0 } else { -k }))),"),
    ])
change(v + 'info.rs', [
    # 4: a lambda that catches the variable does not count as a read
    ("                self.reads[*slot as usize] += 1;\n            }),", "                self.reads[*slot as usize] += u32::from(crate::code::put_in() != 4);\n            }),"),
    # 6: a variable that is changed is held field by field too
    ("!self.changed[slot] &&", "(!self.changed[slot] || crate::code::put_in() == 6) &&"),
    ])
