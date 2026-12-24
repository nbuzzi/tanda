# Steps, in detail

For whoever counts steps in another implementation, or wants to know why a program took so many. [SPEC.md](../SPEC.md) has the rules in section 7. This page says the same for each node of the checked tree (`crates/core/src/hir.rs`), and the examples at its end
are counted by a test (`crates/vm/tests/steps.rs`).

## What the checker writes in a longer form

The count belongs to the longer form. In the tree nothing else is left.

| Written | In the tree |
|---|---|
| `xs.map(str)`, `let f = Some`, `xs.map(E::A)` | `\|x\| str(x)`, `\|x\| Some(x)`, `\|x\| E::A(x)`. Written as the argument, it is the body of the loop, like any lambda |
| `xs.map(g)`, where `g` takes a Float and `xs` has Ints | `\|x\| g(x)`, with the conversion inside |
| `t[a..]`, `t[..b]`, `t[..]` | `t[a..t.len()]`, `t[0..b]`, `t[0..t.len()]`. `t` is evaluated once. `len` costs what it always costs: the weight of a Str, nothing for a list or Bytes |
| `f"text"`, `"text".to_string()` | The literal `"text"` |
| `x.to_string()`, `format!("{}", x)` | `f"{x}"` |
| `println!("{}", x)` | `print(f"{x}")` |
| `for x in &mut xs { ... }`, where the body changes `x` | A `For` over the positions of `xs`, with a `Within` for `xs[i]` as its body. The range of the positions does not become a list. For a map, a `For` over `m.keys()` |
| `a + b`, `-a`, for a struct or enum | A `Call` of its `add` or `neg`, at the place of the operator |
| `x[i] += b`, for a struct or enum | `{ let k = i; let r = b; x[k] = x[k].add(r); }`, where a constant needs no `let`: only the call counts |
| A function with type parameters | One function for each set of types. A call costs what each call costs |
| `m.iter()`, for a map | `m.pairs()`, also after `for ... in` |
| `x.iter()` for everything else, `x.clone()`, `x.into()` | `x` |
| `xs.collect()`, where a Str or a map is expected | `xs.join("")`, `xs.to_map()` |
| `while let P = e { body }` | `loop { match e { P => { body }, _ => break } }`, and `loop` is `while true` |
| `f(a)`, where `f` has more parameters with a value | `f(a, v)`. `v` is a `Const` |
| `[x; n]` | `(0..n).map(\|_\| x)`. When `x` is not a literal, it is evaluated once, before |
| `(e)`, `{ e }` | `e` |
| `fn main() { ... }` without other statements | The call `main()`, at the place of the function |

## What each node costs

"Weight" is that of SPEC.md. The place is that of the node, when nothing else is said.

| Node | Steps |
|---|---|
| `Call`, `CallValue` | 1, after the function and the arguments were evaluated, and before the first `requires`. Then the depth is looked at |
| `Lend` | 1, like `Call`: after the arguments and indexes were evaluated and the values were read from the places. When a place is not there, nothing is counted. Giving the values back costs nothing |
| `Within` | 0. What is in its body counts |
| `Extern` | 1 and the weights of all arguments, also of the Bytes that it writes into, as they are before the call. After the arguments and the indexes were evaluated and the places were found, and before the function begins, so a call that fails has counted. When a place is not there, or inside of `par_map`, nothing is counted: it does not begin. The result costs nothing, and it is no level of depth |
| `For` | 1 for each item, when it was taken and before the body |
| `While` | 1 each time that it goes back to the condition, by the end of the body or by a `Continue` that means this loop. The place is the whole loop, from its label on when it has one |
| `RangeToList` | The weight of the list. 0 when the node stands itself where `For` or a builtin with a function goes over it, and not when it is inside of an `If` or `Block` there |
| `ToJson(a)` | The weight of the result. 0 when `a` is a `Const` |
| `Binary(Add)` of Str, Bytes or lists | The weights of all parts but the first. The parts are what is left when every `Binary(Add)` directly inside of it is opened, on both sides. All are evaluated, then all are counted together, then they are joined. So a text that gets too long has counted all of its parts |
| `Assign` with `Add`, of Str, Bytes or a list | The same with the value, and here the first part counts too. After the indexes of the place and the parts were evaluated, and before the place is looked for |
| `Binary` with a comparison | The smaller weight of the two. Also in the condition of `If`, `While` and `Assert` |
| `Slice`, `Interp` | The weight of the result |
| `Builtin` that is not given a function | `builtins::cost` says which. `Free`: 0. `Data`: the weights of all `args` and of the result. `Place`: the same, and the weight that the changed place had before. A place that is changed is never counted otherwise |
| `Builtin` that is given a function | See below |
| Everything else, and patterns | 0 |

`use "file.tanda"` costs nothing, and neither does reading and checking the files. They become one program: a function, a constant or a call in another file costs what it costs in the first one, and its place is in its own file. The time of
`--seconds` begins when all of them were checked.

An `Extern` as a value, as in `xs.map(f)`, is `|x| f(x)` like a builtin.

The body of the program, a test, and a function that a host calls are entered without a step, and are no level of depth.

A builtin that is given a function evaluates its arguments, and then:

- When the function is a `Lambda` node, its body is evaluated for each item. When it is anything else, the function is called for each item: 1 step at the place of the builtin, and one level of depth. For `list.par_map` it is a call in both cases.
- `list.*` count 1 for each item that they take, before the function runs. `any`, `all`, `find` and `position` stop at the item that decides. `option.*` and `result.*` count nothing for the item.
- `list.flat_map` counts the weight of each list right after the function gave it. `sort_by`, `min_by`, `max_by`, `group_by` and `partition` count the weight of the whole list after the last item, and a range weighs what its list would weigh.
- What they give back is not counted.

## What is a constant

Only `ToJson` asks for this. A `Const` node is a literal, a number with `-` in front, the name of a `const`, the value of a parameter that a call left out, and a list, tuple, record, struct or variant whose parts are all `Const`. A map with pairs, an operator, a range and a call never are. What
became Json by `ToJson` is none either; Bool, Int, Float and Str become Json without that node.

## Examples

Each line stands after these:

```rust data
needs lib("a")
extern "a" {
    fn seen(text: cstr) -> cstr;
    fn mix(n: i32, a: in bytes, b: out bytes) -> i64;    // fails when n is over 3
}
fn same(n: Int) -> Int { n }
enum E { A(Int), B }
let xs = (0..100).sort();                         // weight 3
let t = "x".repeat(5000);                         // weight 4
let m = xs[..40].map(|x| (x, x)).to_map();        // weight 2
let j: Json = xs;                                 // weight 3
```

The number behind the line is what the line costs.

```rust counted
// Functions
let r = xs.map(str);                              // 100: is |x| str(x), written there
let r = xs.map(Some);                             // 100
let r = xs.map(E::A);                             // 100
let r = xs.map(same);                             // 200: a turn and a call for each
let f = str; let r = xs.map(f);                   // 200: a variable is called
let f = str; f(1);                                // 1
let f = str; f(t);                                // 9: the call, then the argument and the result of str
let r = Some(1).map(str);                         // 0
let r = Some(1).map(same);                        // 1
let r = xs.par_map(str);                          // 200
let r = xs.map({ |x| x });                        // 100: a block with nothing else is what is in it
let r = xs.map({ let y = 1; |x| x + y });         // 200
let r = xs.map(if true { |x| x } else { |x| 0 }); // 200
let r = xs.map(match 1 { _ => |x| x });           // 200
fn half(x: Float) -> Float { x / 2.0 } xs.map(half); // 200: is |x| half(x), so there is one call for each

// Loops with a label or a value, and what a call leaves out
'a: for x in xs { loop { continue 'a; } }         // 100: the inner loop is left before its turn ends
let v = 'a: loop { loop { break 'a t; } };        // 0
let mut ys = xs; while let Some(y) = ys.pop() { } // 100
fn f(a: Int, b: Str = "b", c: [Int] = [1]) -> Int { a } f(1); // 1
fn f(j: Json = [0,1,2,3,4,5,6,7,8,9,0,1,2,3,4,5,6,7,8,9,0,1,2,3,4,5,6,7,8,9,0,1,1 + 1]) -> Int { 1 } f(); // 1: worked out before the program runs

// What is short for something else
let u = t[2000..];                                // 6: 4 for t.len(), 2 for the result
let u = t[..];                                    // 8
let u = t[..3000];                                // 2
let ys = xs[36..];                                // 2: the len of a list costs nothing
let b = t.bytes(); let c = b[1000..];             // 11: 8 for t.bytes(), 3 for the result
for (k, v) in m { }                               // 40
for (k, v) in m.iter() { }                        // 43: is m.pairs(), 2 for the map and 1 for the list
for x in xs.iter() { }                            // 100
let u = t.clone();                                // 0
let u = t.to_string();                            // 4: is f"{t}"
let u = str(t);                                   // 8: a builtin, so the argument counts too
let u = f"{t}{1}";                                // 4
println!("{}", t);                                // 8: 4 for the f-string, 4 for print
let z = [0; 100];                                 // 100
let z = [str(t); 100];                            // 108: str(t) runs once
let s: Str = xs.map(|x| str(x)).collect();        // 103: is join(""), where the text of 190 bytes weighs nothing

// Places that are changed, and functions with type parameters
fn up(n: &mut Int) { n += 1; } let mut ys = xs; up(&mut ys[0]); // 1
fn up(n: &mut Int) { n += 1; } let mut ys = xs; let r = try { up(&mut ys[500]) }; // 0: the place is not there
let mut ys = xs; for y in &mut ys { y += 1; }     // 100
let mut ys = xs; for (i, y) in ys.iter_mut().enumerate() { y += i; } // 100
let mut n = m; for (k, v) in &mut n { v += k; }   // 43: 40 turns, 3 for m.keys()
let mut o = Some(1); if let Some(v) = &mut o { v += 1; } // 0
fn id<T>(x: T) -> T { x } id(t); id(1);           // 2

// Operators of own types
struct N { n: Int } impl N { fn add(self, o: N) -> N { N { n: self.n + o.n } } } let a = N { n: 1 }; let b = a + a + a; // 2
struct N { n: Int } impl N { fn neg(self) -> N { N { n: -self.n } } } let b = -N { n: 1 }; // 1
struct N { n: Int } impl N { fn add(self, n: Int) -> N { N { n: self.n + n } } } let mut a = [N { n: 1 }]; a[0] += 2; // 1

// Functions of a library
seen(t);                                          // 5: the call and the argument. The text that comes back costs nothing
let r = [t, t].map(seen);                         // 12: is |x| seen(x), so a turn and the call for each
let f = seen; f(t);                               // 6: the call of f, and the one inside of it
let mut b = t.bytes(); mix(1, "".bytes(), b);     // 13: 8 for t.bytes(), then 1 and 4 for what it writes into
let mut b = t.bytes(); let r = try { mix(9, "".bytes(), b) }; // 13: also when it fails
let mut l = [t.bytes()]; let r = try { mix(1, "".bytes(), l[3]) }; // 8: the place is not there, so it does not begin

// Bytes, bits and the clock
let b = t.bytes(); let c = b + b;                 // 12: 8 for t.bytes(), 4 for the second part
let mut b = "".bytes(); b += t.bytes();           // 12
let r = t.bytes() == t.bytes();                   // 20: 8 for each, and 4 to compare
let b = t.bytes(); b.int_le(0, 4);                // 8: looks at one place
7.shl(3).bit_xor(1).bytes_le(8);                  // 0
clock();                                          // 0

// Ranges
for x in 0..100 { }                               // 100
let r = (0..100).map(|x| x);                      // 100
let r = (0..100).sum();                           // 6: 3 to become a list, 3 for sum
let ys: [Int] = 0..100; let r = ys.map(|x| x);    // 103
let q = 0..100; let r = q.map(|x| x);             // 100: it is still a range
let r = (if true { 0..100 } else { xs }).map(|x| x); // 103: it becomes a list in its branch
for x in (if true { 0..100 } else { xs }) { }     // 103
let r = (if true { 0..100 } else { 0..9 }).map(|x| x); // 100: both are ranges, and so is the whole
let r = (0..100).sort_by(|x| -x);                 // 103
let r = [0, 1].flat_map(|x| 0..100);              // 14: 2 turns, and for each 3 to become a list and 3 as what was given

// Parts that are joined
let u = "a" + t + (t + "b");                      // 8
let mut u = "a"; u = "z" + u + t;                 // 4
let mut u = t; u += u + u;                        // 8: u + u + u
let mut r = {a: "a"}; r.a += t;                   // 4
let mut o: {Str: Str} = {:}; let r = try { o["x"] += t }; // 4: counted before the place is looked for
let u = "é".repeat(1024) + "";                    // 2: bytes and not characters. This is the result of repeat
let u = "" + "é".repeat(1024);                    // 4

// What becomes Json
let k: Json = t;                                  // 4
let k: Json = [t, t];                             // 0: becomes Json as a whole, a list of 2
let k: Json = [t, 1];                             // 4: items of different types, so t becomes Json on its own
let k: Json = {a: t, b: 1};                       // 0: a record becomes Json as a whole
let k: Json = {"a": t, "b": 1};                   // 4: a map with items of different types
let k: Json = Some(t);                            // 4: the result is the text
let k: Json = 0..100;                             // 3: the result is a list
let b = j == xs;                                  // 6: 3 for xs to become Json, 3 to compare
let k: Json = [0,1,2,3,4,5,6,7,8,9,0,1,2,3,4,5,6,7,8,9,0,1,2,3,4,5,6,7,8,9,0,1,-2]; // 0: a constant
let k: Json = [0,1,2,3,4,5,6,7,8,9,0,1,2,3,4,5,6,7,8,9,0,1,2,3,4,5,6,7,8,9,0,1,1 + 1]; // 1: the operator makes it none
const C: [Int] = [0,1,2,3,4,5,6,7,8,9,0,1,2,3,4,5,6,7,8,9,0,1,2,3,4,5,6,7,8,9,0,1]; let k: Json = C; // 0

// What fails
let r = try { t.int() };                          // 0
let r = try { same(1); xs[500] };                 // 1
let r = try { for x in xs { 1 / (x - 9); } };     // 10
```
