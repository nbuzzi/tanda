#!/usr/bin/env python3
"""fix.py FOLDER ints: more of try.py, in a throw-away copy only. ints: a list of Int or Float is written into its block without a Vec for each item."""
import sys, pathlib
root = pathlib.Path(sys.argv[1]); assert "target-verify-x64" in str(root.resolve())
def change(file, old, new):
    p = root / file; t = p.read_text(); assert t.count(old) == 1, (file, old, t.count(old)); p.write_text(t.replace(old, new))
if "ints" in sys.argv[2:]:
    change("crates/rt/src/convert.rs", "                for (i, item) in items.iter().enumerate() {\n                    match self.words_of(id, item) {", """                if matches!(self.entry(id).ty, Type::Int | Type::Float) {
                    let to = self.heap.item(p, 0).cast::<u64>();
                    for (i, item) in items.iter().enumerate() {
                        to.add(i).write(match item {
                            Value::Int(x) => *x as u64,
                            Value::Float(x) => x.to_bits(),
                            _ => {
                                self.heap.release(p);
                                return Err(self.other(entry));
                            }
                        });
                    }
                    heap::write(p, LEN, items.len() as u64);
                    return Ok(p as u64);
                }
                for (i, item) in items.iter().enumerate() {
                    match self.words_of(id, item) {""")
