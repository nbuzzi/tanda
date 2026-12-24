"""The random programs of compare.rs with more of what lends: two places in one variable, more of them, deeper."""
s = open('crates/vm/tests/compare.rs').read()
def put(a, b, n=1):
    global s
    assert s.count(a) >= 1, a
    s = s.replace(a, b, n)
put("match self.random.below(26) {", "match self.random.below(36) {")
put("20..=22 => {", "20..=22 | 26..=29 => {")
put("23 => self.caught(depth)", "23 | 34 | 35 => self.caught(depth)")
put("18 | 19 if !self.quiet => self.lend", "18 | 19 | 30..=33 if !self.quiet => self.lend")
put("let (slot, path) = self.step(ty, depth).filter(|(slot, _)| !used.contains(slot))?;\n                used.push(slot);",
    "let (slot, path) = self.step(ty, depth)?;\n                let field = |p: &[Step]| p.first().and_then(|s| if let Step::Field(i) = s { Some(*i) } else { None });\n"
    "                if ways.iter().any(|(other, f): &(u32, Option<u32>)| *other == slot && !matches!((f, field(&path)), (Some(a), Some(b)) if *a != b)) { return None; }\n"
    "                ways.push((slot, field(&path)));\n                used.push(slot);")
put("let mut used = vec![];\n        for (i, ty) in", "let mut used = vec![];\n        let mut ways = vec![];\n        for (i, ty) in")
put("if types.len() == 1 { 2 } else { 3 }", "if types.len() == 1 { 2 } else { 4 }")
put("(vec![ints_(), Bytes, Int], vec![0, 2])]", "(vec![ints_(), Bytes, Int], vec![0, 2]), (vec![Int, Int], vec![0, 1]), (vec![point(), Int], vec![0]), (vec![table(), ints_()], vec![0, 1]), (vec![Int, option_of(ints_())], vec![1])]")
put("good > count / 4 && failed > count / 50 && long < count / 4", "good > count / 20")
open('crates/vm/tests/compare2.rs', 'w').write(s)
# The control: the simple interpreter with the rule of before. It has to differ.
a = "!matches!(value, Err(Stop::Limit(_) | Stop::Enough))"; assert s.count(a) == 1
open('crates/vm/tests/compare3.rs', 'w').write(s.replace(a, "!matches!(value, Err(Stop::Error(_) | Stop::Limit(_) | Stop::Enough))"))
