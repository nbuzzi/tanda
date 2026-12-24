# Tanda 0.2: the language

A small, typed language in the style of Rust, for programs that an agent writes, runs once and throws away. One program replaces many
tool calls. Everything that can be wrong is reported before anything runs, and files change all together or not at all.

It is new, and shares no syntax with AI Lang 0.1, the experiment that it comes from. Files end in `.tanda`. The command is `tanda`.

Where this text and `crates/core` disagree, `crates/core` is right. Change neither one alone.

## 1. A program

```rust
needs write("reports"), exec("git")

struct Row { name: Str, size: Int }

fn big(rows: [Row], min: Int) -> [Row]
  requires min >= 0
  ensures result.all(|r| r.size >= min)
{
  rows.filter(|r| r.size >= min).sort_by(|r| -r.size)
}

let rows = read("sizes.csv").csv::<Row>();
write("reports/big.json", big(rows, 1000).to_json());
f"{rows.len()} rows"
```

`needs`, `extern`, `const`, `struct`, `enum`, `impl`, `fn` and `test` may stand anywhere at the top level, in any order. The rest are statements, which run
from top to bottom. The value of the last expression without `;` is the result of the program. Functions do not see the variables of
the top level, only constants. Functions may call themselves and each other. A `const` is a literal, or built from literals and other
constants. Two declarations with one name are an error; a later `let` with the same name hides the earlier one, as in Rust.

**Files that belong together.** `use "lib/vec.tanda";` at the top level brings the `fn`, `struct`, `enum`, `impl`, `const` and `extern` of another file, under their names.

- The path is a literal in quotes on the same line. It begins at the folder of the file that has the `use`, or at the project folder for a program without a file (`-e`, `-`, MCP). It is written with `/` and in the case of the
  letters on the disk, on every system. `..` is fine as long as it stays inside of the project; absolute paths, `:` and links that lead out are not. `--allow-read` does not widen this.
- All files of a program share one space of names: what one of them brings, all of them see. The same name from two files is C011 and says both places. A file is there once, whatever number of paths and links lead to it. Files that use
  each other in a circle are P010.
- A file that is used has declarations only: a statement or `fn main()` in it is P009. Its tests are left out. They run with `tanda test` of that file.
- Its `needs` gives nothing by itself. The program that is run has to declare the same or more, also when it calls nothing of it: C060 stands at its `use` and brings the line. Reading inside of the project is free here too.
- Everything is read and checked before anything runs. A message about another file begins with its name, and line and column are those in that file.

**What agents write by habit is accepted when it can only mean one thing:** `fn main() { }` (called when there are no other
statements), `pub`, `use std::fs;` and every other `use` without quotes (ignored), `let x: i64`, `i32 u32 u64 usize isize` as Int, `f32 f64` as Float, `String &str str string` as
Str, `bool int float`, `Vec<T>`, `Box<T>` (is T), lifetimes such as `<'a>` and `&'a`, `HashMap<K, V>` and `BTreeMap<K, V>`, `&x`, `*x` (the marks are dropped, and so is `&mut` where section 4 gives it no meaning), `println!(...)`,
`print!`, `format!`, `vec![]`, `assert!`, `assert_eq!(a, b)`, `panic!(...)` (is `fail`), `"x".to_string()`, `.into()`, `String::from("x")`, a comma or `;` too many, `and`, `or`, `not`, `True`, `False`, `null`-free code in single quotes
(`'text'` is a Str), and `#` as a comment. `println!("{} {x}", y)` and `format!` take the Rust form of holes. `x.unwrap()` is `x?`, `.expect("...")` works on
Result too, and `iter()`, `clone()` and `collect()` do nothing, except that `collect` makes the Str or map that the place asks for. `{}` is an empty map where a value is
needed. Nothing accepted this way gives a message.

## 2. Text of a program

- Comments: `// to the end of the line`, `/* nested /* ok */ */`.
- Names: `[A-Za-z_][A-Za-z0-9_]*`. Words of the language: `needs const struct enum fn test let mut if else match while for in loop break
  continue return try assert requires ensures true false`. `needs`, `extern`, `impl`, `test`, `requires`, `ensures` and `result` are only special where they are
  expected, and are names elsewhere. So are `self` and `Self`: they mean something in an `impl`.
- Int: `10`, `1_000`, `0xff`, `0b101`, 64 bits with sign. Float: `1.5`, `1e9`. `1.` is not a number, and `1.max(2)` is a method.
- Str: `"..."` with `\n \r \t \0 \\ \" \' \u{1F600}`; may span lines. `r"..."` and `r#"..."#` are raw. `"""..."""` is raw as well: a line break right after
  the opening is dropped, and so is the common indentation when the closing `"""` stands alone on its line, up to its column.
- `f"..."` has holes: `{expr}`, `{expr:>8}`, `{expr:.2}`, `{expr:05}`; `{{` and `}}` are braces. A format that does not exist or does not go with the type is C023. `f"""..."""` works too. A plain string with
  `{name}` is just text.
- `;` is needed between statements, except after a statement that ends in `}`. A line break where a `;` is missing between two statements that
  cannot be one is accepted. A `(` or `[` that begins a line begins a statement, unless a bracket around it is still open.

From weak to strong: `= += -= *= /= %=`, `..` `..=`, `||`, `&&`, `== != < <= > >=` (cannot be chained), `+ -`, `* / %`, `- !` in front, then `? . () []`.
`return`, `break` and lambdas reach as far right as they can. There is no `|>`; methods do that.

A `{` where an expression is expected: `{ stmts }` and `{name}` are blocks, `{name: value, ...}` and `{name, size}` are records, `{"key": value}` or `{(expr): value}` or `{1: value}` is a
map, `{:}` is the empty map. `{}` is one too after `=`, `==`, `!=`, `(`, `[`, `,` and `:`, and an empty block elsewhere. In the head of `if`, `while`, `for` and `match`, `Name {` begins the block and not a record, as in Rust.

## 3. Types

`Bool Int Float Str Bytes Json Range Ptr ()`, lists `[T]`, maps `{K: V}`, records `{a: T, b: U}`, tuples `(A, B)`, `Option<T>`, `Result<T, E>`, `fn(A) -> B`, and named
`struct` and `enum`. A `struct` fits where a record with the same fields in any order is expected, and the other way round; two structs with different names do
not. Records written in a list have the same fields.

- The types of parameters and results of `fn` are written. They may have type parameters: `fn first<T>(xs: [T]) -> Option<T>` (section 4). Everything else is found out, also for lambdas. `_` asks for it.
- The last parameters of a `fn` may have a value, for calls that leave them out from the end: `fn hi(name: Str, times: Int = 2)` is called as `hi("a")`, `hi("a", 3)` and `"a".hi()`. The value is only what a `const` may be: a literal, or built from
  literals and constants. The checker works it out once and puts it into the call. So it costs no steps, cannot fail while the program runs, does not see the other parameters, and there is no order to think about. As a value, a function has all
  of its parameters: `hi` is a `fn(Str, Int) -> Str`. A program in Rust that calls it gives all of them too. Arguments have no names. Lambdas and functions of `extern` have no such values.
  A parameter with `&mut` has none either, and stands before those that have one. In a function with type parameters the value fits every type: `[]` for a `[T]`, `None` for an `Option<T>`.
- **Nothing is converted silently**, except Int to Float where a Float is expected or the other side of an operator is Float, Range to `[Int]`, and any value
  that JSON can hold to Json where Json is expected. `1 == "1"` is an error of the checker.
- **There is no null.** What may be missing is an `Option`. Json data has null; `j.get("a")` gives None for it.
- Values are copied. Changing a list never changes another variable. (The machine copies only when it has to.)
- `let` cannot change, `let mut` can. Captured variables cannot, and parameters only with `mut` or `&mut` (section 4). A lambda captures values when it is made, and cannot change what it
  captured: C031 says to use `fold` or `for`.
- Keys of maps are Bool, Int, Str or tuples of them. Maps keep the order of insertion.
- Enums and structs may not contain themselves.
- `Ptr` is an address that a library gave, or `Ptr::NULL` (section 5). It can be kept, compared with `==`, and given back to a library. There is no arithmetic with it, no order, no JSON, and no way
  to read what is behind it. It is shown as `<ptr>` or `<null ptr>`, without the address.

`Json`: `j.a.b` and `j["a"]` and `j[0]` give Json, or error R003/R002 with the names that are there. Comparing Json with a Str, Int, Float or Bool converts that side to Json, where
`5` and `5.0` are the same number. A Json in an f-string or in `str()` shows text without quotes. To calculate, take it out: `j.a.int()`, `j.to::<Row>()`. `for` works over a Json list.

Typed reading, `text.json::<[Row]>()`: every field must be there unless its type is Option; fields that the type does not have are ignored; a wrong kind is error R004 with
the path, `[3].size: expected Int, found "12kb"`. CSV fields are read from text as the type of the field: `00123` is an error for Int only when it is not a number, and stays
`00123` as Str. An empty CSV field is None for an Option and "" for Str. Without a type, CSV gives `{Str: Str}` per row, and nothing is guessed. The
type may also come from the place: `let rows: [Row] = text.csv();`. `rows.csv()` writes records, and maps with Str keys, back.

As JSON, an enum is `"Name"`, `{"Name": v}` or `{"Name": [v, w]}`, a Result `{"Ok": v}` or `{"Err": e}`, a tuple a list, and `()` and None are null. Bytes and
functions are refused.

## 4. Expressions

- `if`, `match`, blocks and `try` have a value. `if` without `else` is `()`. `if let P = e { }` runs its block when the pattern fits.
- `while let P = e { }` works e out before every turn and ends when the pattern does not fit. It is `loop { match e { P => { }, _ => break } }`, also in steps. As in `if let`, e is one value and no condition with `&&` or `||`.
- `loop` has a value: that of the `break e` that ends it, also with a label, `break 'out e`. The values of all its `break` become one type by the rules for `if` and `match`, and a `break` without a value gives `()`. A `loop` that no `break` leaves has the type of `return`. `break` with a value out of `for`, `while` or `while let` is C050, because they may also end without it. The value begins on the line of the `break`. It costs no steps of its own.
- `for`, `while`, `while let` and `loop` may have a label, `'out: for x in xs { }`, which `break 'out` and `continue 'out` inside of it name. Without a label they mean the nearest loop, and of two loops with the same label the nearest is meant. A label that is not around is C010. A lambda is a function of its own, so nothing in it leaves a loop around the lambda (C050). The condition of a `while`, the value of a `while let` and what a `for` goes over are outside of their loop. Only the turn of a loop that goes on is counted, as if each loop inside of it were left with `break`.
- A label is not a text: `'name:` before `for`, `while` or `loop`, and `'name` after `break` or `continue`, are labels only where the rest of the line cannot be read with a text in single quotes that begins there. So every text in single quotes stays one.
- `match` must cover every case: C040 lists what is missing. Patterns: `_`, names, literals, `1..=9`, `(a, b)`, `Some(x)`, `None`, `Ok(x)`, `Err(e)`, `Shape::Circle(r)`,
  `Row { name, size: 0, .. }`, `a | b`, and `if` guards.
- `for x in e` over a list, range, map (`for (k, v) in m`), Json list or Str (its characters). `for x in &mut xs` can change the items, see below.
- `/` and `%` on Int cut toward zero. Overflow and division by zero are error R001. Float follows IEEE. `sin`, `cos`, `tan`, `atan2`, `pow`, `exp`, `ln`, `log2` and
  `log10` of Float give the same bits on every system, wrong by less than 1 unit in the last place, and what C99 (annex F) says for NaN, infinity and zero.
  There is no builtin constant: a program that needs pi writes `const PI = 3.141592653589793;`.
- Bits are methods of Int and not operators, on its 64 bits in two's complement: `bit_and bit_or bit_xor bit_not shl shr`. `x.shl(n)` is `x * 2^n`, and R001 when that does not fit, as for a product.
  `x.shr(n)` keeps the sign, so it is `x / 2^n` rounded down: `(-1).shr(1)` is `-1`. An n below 0 or above 63 is R001. Only `wrapping_add` and `wrapping_mul` drop what does not fit in 64 bits, so
  `x.wrapping_mul(1.shl(n))` is a shift that loses the upper bits.
- `+` joins two Str, two Bytes and two lists.
- `n.bytes_be(size)` and `bytes_le` write an Int in 1 to 8 bytes. What fits there without a sign, or as two's complement when it is negative, is written, and everything else is R001. `b.int_be(at, size)` and `int_le` read
  without a sign. A Float has 8 bytes, or 4, which hold the nearest number of 32 bits; one that is too large for them is R001. NaN is always written and read with the same bits.
- `xs[i]`: error R002 when it is not there; `xs[-1]` is the last. `s[1..3]` and `xs[1..3]` cut out a part; `xs[2..]` and `xs[..2]` too. The ends of a part
  do not count from the end: that is R002.
- `==` compares contents. `<` works on Int, Float, Str, Bool, and tuples and lists of these.
- `sort`, `min`, `max`, `sort_by`, `min_by` and `max_by` have to give every Float a place: NaN comes after all others, whatever its sign, all NaN are equal
  there, and -0.0 comes before 0.0. So `max` of NaN and a number is NaN, and `min` is the number. `==`, `<` and `unique` follow IEEE: NaN equals nothing, and -0.0 equals 0.0.
- `x.f(y)` calls the first of these that is there: `f` of an `impl` of the type of `x`, a builtin of that type, the function `f(x, y)` of the program. Fields that hold functions are called `(r.f)(x)`.

**Functions of a type.**

```rust
struct Player { x: Float, life: Int }

impl Player {
  fn new() -> Self { Self { x: 0.0, life: 10 } }
  fn alive(self) -> Bool { self.life > 0 }
}
Player::new().alive()
```

- An `impl` is for a `struct` or `enum` of the program, by its name: for a type of the language it is C023. A type can have several, in any file of the program. Inside of it, `Self` is the type.
- The first parameter may be `self`, written without a type; `&self` and `self: &Self` are the same. Then `p.alive()` calls it, and `Player::alive(p)` too. A function without `self` is only called as `Player::new()`. Both are values: `players.filter(Player::alive)`.
- These functions have names of their own. Two types may have a `draw`, and next to them there may be a function `draw(p)`. The same name twice for one type, also as a case of the enum, is C011. A field and a function may share a name: `p.life` and `p.life()`.
- `f"{p}"`, `==`, `sort`, JSON and the other builtins never call them.
- A record without a name has none, also where it would fit the struct: C021 says which type has it.
- An `impl` has functions only. `impl Trait for Type` is P007, as there are no traits, except for those of the operators, and a `test` in it is P009.

**Operators.** For a struct or enum of the program, `a + b`, `a - b`, `a * b`, `a / b` and `-a` are `a.add(b)`, `a.sub(b)`, `a.mul(b)`, `a.div(b)` and `a.neg()`.

```rust
impl Vec2 {
  fn add(self, o: Vec2) -> Vec2 { Vec2 { x: self.x + o.x, y: self.y + o.y } }
  fn mul(self, k: Float) -> Vec2 { Vec2 { x: self.x * k, y: self.y * k } }
}
at += speed * dt;
```

- It is a call like any other: the left side, the right side, then one step, at the place of the operator. The type on the left decides, so `2.0 * v` is C023 and the repair is `v * 2.0`. Only a product with a number is turned around like that: `"root/" + path` is not `path + "root/"`. The right side fits as an argument does.
- `a += b` is `a = a + b`, and the same for `-= *= /=`. The indexes of `a` are evaluated once and first, then `b`, and then `a` is read, as for numbers. The result has to have the type of `a`. After an error `a` has its old value. When `a` is a field or an item, its old value stays there until then, so a function that changes a long list in it copies the list.
- A function that changes a place, such as `fn add(&mut self, item: Item)`, or that has another number of parameters, also when they have a value to leave out, is no operator.
- An operator may give any type, also an Int or a Str: `v * w` can be a dot product. So where no type is written, as in `|a, b| a * b`, the result alone does not say what the two sides are when a type of the program has that operator.
- `==` and `<` cannot be defined: `==` compares contents, also for keys, `unique` and `contains`, and a struct or enum has no order. `%`, indexes and `+=` of their own cannot be defined either. On a T, the operators are for Int and Float only.
- `impl Add for Vec2 { type Output = Vec2; ... }` is accepted as `impl Vec2 { ... }`, also for `Sub Mul Div Neg` and as `impl Mul<Float> for Vec2`. `Self::Output` is the type written there. As a type has one `mul`, a second one is C011.

**Functions for many types.** A type parameter stands in the types of a function, and each call says what it is.

```rust
fn largest<T>(xs: [T]) -> Option<T> {
  let mut best = xs.first()?;
  for x in xs { if x > best { best = x; } }
  Some(best)
}
fn both<A, B, F: Fn(A) -> B>(a: A, f: F) -> (A, B) { (a, f(a)) }
```

- `T` is found out from the arguments and from the type that the place expects, in this order, wherever they stand: the places that the call changes, what is before the dot, the type that is expected, the other values, whole numbers written as `2` or `-2`, which
  become Float where T is Float by then, and functions. They run in the order in which they are written. Where that is not enough, C024 asks for `largest::<Int>(...)`. `_` can stand for one of several. A function of an `impl` may have type parameters too, and a `struct`, `enum` or `impl` may not: P007.
- The body is checked once, also when nobody calls it. In it, a T is only equal to the same T: it can be kept, given on and used where a builtin takes any type. It has no methods and no fields (C021, C020): take a function, `draw: fn(T)`.
- What a body does with a T may need more of it: a number for `+ - * / %`, the minus sign and `.sum()`, an order, a key of a map, `==`, text, JSON. That is found out, also through the functions that it calls, and every call has to fulfil it: otherwise C023 says at the call what is needed,
  which place in the body needs it, and which type does not have it. `+` on a T is for Int and Float only.
- Bounds after `:` and in `where` do nothing, as `T: Clone + PartialOrd`, except `F: Fn(A) -> B`, which makes F that type. A name that is not one of Rust's usual ones is P007. Lifetimes do nothing.
- The program that runs has a copy of the function for each set of types in use, so a T costs nothing. C025: the types of the copies grow without end, up to 256 parts for one type, or the copies together have more than 200,000 expressions, or more than 1,000,000 parts in the types of these.

**Functions that change a place.** `&mut` before the type of a parameter, or before `self`: the caller names a place, and when the function returns, the place has the value that the parameter has then.

```rust
impl Player { fn hit(&mut self, n: Int) -> Int { self.life -= n; self.life } }
fn heal(p: &mut Player, n: Int) { p.life += n; }

let mut team = [Player::new()];
team[0].hit(3);
heal(&mut team[0], 1);
```

- There are no references. The function works on a value of its own, and only the place that the call names changes. In `let e = &mut xs[0]`, `e` is a copy: changing it is C030, which names the place to write.
- A place is a variable that can change, with fields and indexes behind it, as for `push`. In the call it stands after `&mut`. This is not needed before a dot, nor for a parameter with `&mut` that is given on as a whole. Only a value: C030. Its type
  is exactly that of the parameter, without a conversion: C023. So a record without a name fits a struct only with its fields in the same order.
- Indexes of places and arguments are evaluated from left to right. Then the values are read from the places, and an item or key that is not there now is R002: in `xs[2].hit(xs.pop().or(0))` the argument comes first. Then the call begins.
- `return`, and a `?` that leaves the function, give the places the values of that moment. **After an error in the function every place has the value from before the call.** This is a promise about values. It does not say how the old value is kept, but it costs something: inside of a `try` in the same function, a list or text that the call changes is copied, once for each call.
- Two places in one call may not be able to overlap: they are in different variables, or their ways part at a field. `swap(&mut a.x, &mut a.y)` is accepted, `swap(&mut xs[i], &mut xs[j])` is C030.
- `requires` sees the value that came and `ensures` the one at the end. Neither can change anything: C030.
- A function that changes places is no value, `xs.map(Player::hit)` is C030, and `fn(&mut T)` is no type: P007.
- `mut n: T` and `mut self` are a copy that the function can change. The contract goes on seeing what came.

**Names for the parts of a place.** `&mut` before a place in the head of `for`, `match`, `if let` or `while let`: what the body changes in the names of the pattern goes back to the place at the end of the turn or arm. `while let` looks for the place again before every turn.

```rust
for e in &mut enemies { e.hit(3); }
for (name, e) in &mut by_name { e.life += name.len(); }
match &mut shape { Shape::Circle(r) => { r += 1; } _ => {} }
```

- A place that is a `&mut` parameter as a whole, such as `self`, needs no mark. In a `for`, `xs.iter_mut()`, `xs.iter_mut().enumerate()` and `m.values_mut()` are the same, and nothing longer is. Without the mark a change is C030, and the repair puts it in.
- A name whose value the body changes is *lent*, in any part of the body. The other names are copies. In a turn or arm with a name that is lent, using the place, a part of it or something around it is C030, also in a lambda. Fields part ways, and items do
  not: with `self.foes` lent, `self.log` is free, and with `xs[0]` lent, `xs[1]` is not. In an arm or loop where nothing is lent, the place can be read and changed, and a loop goes over the items that were there when it began.
- What can be lent: the items of a list, the values of a map, and in them the fields, the parts of tuples and the values of a case. A position, a key and a character are copies, and changing them is C030. Json, Str and ranges have no parts that a `for` lends.
- The steps to the place are evaluated once, before the first turn or test. An item or key that is not there is R002. Patterns are tested and guards run before anything is lent, and a guard cannot change a name of its pattern: C030.
- `break`, `continue`, `return` and a `?` that leaves give back what is lent, the innermost first, and then leave. With a label that is everything lent inside of the loop that it names, and the value of a `break` or `return` is read before. **After an error** that a `try` in the same function catches, they are given back as well, as they are then: `for x in &mut xs { x += 1; f(); }` leaves what `xs[i] += 1; f();` leaves. A function that got the name with `&mut` and failed has taken back its own changes before.
- Lending costs no steps. A loop that lends the values of a map costs its turns and those of `m.keys()`. With `.enumerate()` a loop that lends costs nothing more for the positions.

**Errors.** A builtin that fails stops the program, with its message and place, and no file changes. There is nothing to write for that. A `?` after such a call is accepted and
does nothing. To go on after an error: `try { read("a.txt") }` gives `Result<Str, Str>`, and takes back what the block changed in files. Variables that the block changed by itself keep the change. On an Option or Result, `x?` gives
the value, or returns the empty one when the function gives back the same kind, and otherwise stops the program with R008.

**Contracts.** `requires` is checked when a function is entered and `ensures` when it returns, where `result` is the returned value. They are checks while the program runs, not
proofs. They may only call functions without effects: C061.

**Tests.** `test "name" { assert big([], 0).is_empty() }` runs with `tanda test`. A failed `assert a == b` shows both sides.
`tanda test` takes several files, and folders: of a folder, every `.tanda` file in it and below it, without links and names that begin with a dot. All files are read before the first test runs. With several files a test
and its errors have the name of the file, and a file that is refused does not keep the others from being tested. The same error in a file that several of them use is shown once.

## 5. Effects

What a program touches is seen before it runs.

| Word | Covers | Scope |
|---|---|---|
| `read` | files | paths or folders. Inside the project no `needs` is needed |
| `write` | files | paths or folders |
| `exec` | programs | names, such as "git" |
| `net` | HTTP | hosts, such as "api.github.com" |
| `env` | variables | names |
| `lib` | libraries of the system | names, such as "user32", or paths |

A program that writes and has no `needs write` is refused with C060, and the message carries the line that repairs it, with the scope taken from literal arguments when every one is
literal. Without arguments a word covers everything of that kind that the host allows. What the user allowed is a second, outer limit that a program cannot
widen: `tanda` starts with the project folder for files, and no network, programs or libraries unless its options say so.

A program whose `needs` names something that the user has not allowed is R011 before it runs, also with `--plan` and in the MCP server. **`tanda test` is different in one thing:** the program may declare more than is allowed, and each
use is refused with R011 when a test comes to it, with the option that allows it. So functions that touch nothing are tested without any option. Nothing more is allowed by it. When what was refused is something that `needs` names, the
test fails also where a `try` catches the error: a run would not have started, so what the test finds out after that means nothing. Where `needs` names nothing, as in `needs exec`, a run starts too, and `try` works as there.

On Windows a path can lead to another computer: `//server/share/file`. Outside of the shares where the project and the allowed folders are, it is refused with R011 before anything is asked over the network.

`clock()` is the time in seconds on a clock that never goes back. Where it begins is not said: only the difference between two times means something. It comes from the host, which may give a time of its own, and needs no `needs`.

`args()` and `stdin()` are what the user gives to the program with the command, so they need no `needs`. Like reading and `clock()`, they cannot stand in a contract. The standard input is read once, whole, within the limit
of time and of the size of a file. It is error R010 where there is none: for a program that came from there itself, in tests and in the MCP server.

**HTTP.** For `get` and `post` a status of 400 or more is error R013. For `request(method, url, body, headers)` every status is an answer, and only no connection, no encryption, too much time, too large an answer or one that is
broken or not text are errors. The methods are GET, HEAD, POST, PUT, PATCH, DELETE and OPTIONS, in capitals. An empty body is no body, and HEAD takes none. At most 10 redirections are followed, and each host has to be declared and
allowed. A proxy of the environment (`http_proxy` and its relatives) has to be allowed too, with its host and port: otherwise nothing is sent, neither through it nor without it, and R011 names it. The first one that is set and can be used counts for http and https alike, in this order: `ALL_PROXY`, `HTTPS_PROXY`, `HTTP_PROXY`, each before its name in small letters. Hosts in `no_proxy` are reached without it: names, `.example.com`, `*.example.com`, `10.0.*` and `*`. A name there with a port, a range such as `10.0.0.0/8`, and `::1` without brackets fit no host, so such a request still needs the proxy. After 303 the method becomes GET, or stays HEAD, and after 301 and 302 a POST becomes GET, all without the body and its headers; everything else is sent again as it was. Another host or port gets no headers but the
`content-type` of a body, and https never goes on as http. With `--plan`, all but GET, HEAD and OPTIONS is R011. An address has a host after its two slashes: `http:///x` is R013.

**Files change together.** Changes are kept in memory, the program sees them as done, and they are written when it ends well, each file through a temporary one that takes its place. After an
error nothing has changed. Before `exec` runs, or a function of a library, pending changes are written so that the program sees them, with a journal that takes them back if the program fails later. What the
started program did itself stays done, and the output says so. A file that another program changed in the meantime is not overwritten: R010. `tanda undo` takes back the last run that
wrote, when the files are still as it left them. What a started program changes in files of the run belongs to the run. While the program runs, an edit by somebody else cannot be told apart from that; between
two programs it can, and `tanda undo` refuses such a file. That also holds for a program that goes on in the background after it has ended for Tanda, when it writes between two others.
When the run itself changes such a file again, after it has read it, `tanda undo` refuses too, and says where the text of the other one is. A run that has read only what was there before that change does not
overwrite it: R010.

Text files keep their BOM (UTF-8 or UTF-16) and their line ends. A file that is not valid text is refused by `read`, with the name of `read_bytes`, and never rewritten through a guess.

`edit(path, old, new)`: `old` must be there exactly once. Line ends do not matter. When it is not there, R014 shows the most similar lines with their numbers; when it is there several
times, the numbers of each.

### Libraries of the system

```rust
needs lib("user32")

extern "user32" {
  fn GetSystemMetrics(index: i32) -> i32;
}

GetSystemMetrics(0)
```

**Allowing a library is allowing everything.** `--allow-lib=user32` lets the program call every function of it, with any arguments, and such code can do all that the user can: no limit of this section holds for it. Nothing can
check that a declaration is right either. A wrong one can crash `tanda`, change memory of it or give nonsense, as in C. No library is loaded without the option, also not in the MCP server, whose process ends when a library crashes.

`extern "LIBRARY" { fn NAME(name: type, ...) -> type; }` declares functions of a library. They are called by their name like functions of the program, share their names with them, and need `lib("LIBRARY")`. One that has no
`out bytes` can also be a value: `xs.map(abs)`. The types are those of C, and exist only here:

| Type | In the program | |
|---|---|---|
| `i8 i16 i32 i64 u8 u16 u32 u64` | Int | A number that does not fit is error R001 and never cut. So is a result of `u64` over 2^63 - 1 |
| `f32 f64` | Float | For `f32` the nearest one is taken, as always with fractions. A number too large for it is R001 |
| `bool` | Bool | One byte, as in C. `BOOL` of Windows is `i32` |
| `ptr` | Ptr | `Ptr::NULL` is null |
| `cstr` `wstr` | Str | Text in UTF-8, or in UTF-16 as the functions of Windows with a `W` take it, with a zero at the end. A text with a zero character inside is R004 |
| `cstr` `wstr` as a result | Option<Str> | Copied at once, and None for null. Not valid text is R004, and more than 64 MB is R009. It is not freed: where the library asks for that, declare `ptr` |
| `in bytes` | Bytes | Only a parameter: the address of the first byte, to read |
| `out bytes` | Bytes | Only a parameter: the same, to write. The argument is a place that can change, a `let mut` variable or a part of one. No other variable changes with it |

- The library cannot see how long lent bytes are: give the length in another parameter, and make the buffer large enough, as in `let mut to = "\0".repeat(256).bytes();`. What a call writes past the end, or
  later through an address that it kept, breaks the program.
- To read what is behind a Ptr, declare a function that copies it: `fn memcpy(to: out bytes, from: ptr, len: u64) -> ptr;`. To give null where a function takes text, declare that parameter as `ptr`.
- A name is only looked for in the folders of the system: System32 on Windows, where `user32` and `USER32.dll` are the same, and the usual ones of Linux, where the name is that of the file, such as `"libm.so.6"`. It is never
  looked for in the project, the current folder or `PATH`. A name with a `/` is a path from the project folder, also in a file that is used, has to be allowed as it is written, and is never searched for.
- Pending changes go to the disk before a call, as with `exec`. What a library did stays done after an error, and the output says which ones were called. After a crash every file
  is whole, and `tanda undo` takes back what was written.
- The limit of time is looked at before a call. It cannot stop a function that does not come back.
- Many libraries belong to one thread, so they are refused inside of `par_map`: C062, or R011 where the checker cannot see it. With `--plan` a call is R011. There are no functions that a library calls back, and at most 1000 arguments.
- `GetLastError` of kernel32, right after another call, gives the error of that call.
- It works on x86-64, on Windows and Linux. Everywhere else a program with `extern` is checked, and a call is R012. So is a library or a function that is not there.

## 6. Output

Written for a reader that pays for every word.

- The result: Str as it is; numbers and Bool as such; `()` and None show nothing. When nothing at all would be shown, it is `ok`, or `None` or `""` when that was the result. A list of records is a table: a line with the names separated by tabs, and one line per
  record. A list of simple values is one per line. A map of simple values is `key<TAB>value`. Everything else is compact JSON. Tabs and line breaks inside a cell are written `\t` and `\n`.
- Then the changes, one line per file: `~ src/a.rs +3 -1`, `+ new.txt +10`, `- old.txt -4`, `> from.txt -> to.txt`. With `--plan`, the diffs, and nothing is written.
- More than 200 lines or 16 KB is cut, and the last line says how much is left and how to see it: `... 812 more lines (--all, or take/skip)`.
- An error is one line, `R003 7:12 no field "sise" in {name, size}`, then the line of the source, and nothing else. In a file that the program uses it begins with the name: `lib/vec.tanda: R003 7:12 ...`. Errors of the checker come all together, at most 10.
- `--json` gives `{"ok":true,"value":...,"printed":[...],"changes":[...]}` or `{"ok":false,"errors":[{"code","line","column","msg","fix"}]}`. An error in a file that the program uses has its name in `file`, and others have no such field.
- Exit code: 0 well, 1 error while running, 2 refused by the parser or checker.

## 7. Limits

Defaults, which options change: 60 s, 10 million values in one list, 1000 calls deep, 256 MB of text or data in one value, 100 MB per file read. All files of a program together are smaller than 2 GB. Going over is R009, which `try` does not catch.
Json data has at most 256 lists and maps inside of each other, an empty one too: R009 where deeper data would be made. A constant has at most 256 levels of any kind and a million values: C023.
A type has at most 2,000 parts, and the types of all expressions together 5,000,000: C023. In `let b = (a, a); let c = (b, b);` they double with each line. A struct or enum counts as one part.
YAML has at most 255 levels in brackets, and TOML 80 brackets in one value and 80 names in one key: more is R009 too.
There is no limit on steps unless one is given (`--steps N`). Where one operation passes two limits at once, either may be told.

**Steps.** The same program with the same data takes the same number of steps on every computer and in every implementation, however it works inside. A program that would take more than N ends with R009
`more than N steps`, at the place of what passed N. What an operation costs is counted when it has ended, so when it fails its own error comes first, and it costs nothing. The exceptions are said here.
[docs/steps.md](docs/steps.md) has the same rules for each node of the checked tree, and examples that a test counts.

- **A call** of a function of the program or of a function value: 1, at the place of the call. It is counted before the function begins, when the arguments have their values. So is the call of `fn main()` that nobody wrote, at the place
  of `main`. What starts the program, a test, or a function from outside is not a call.
- **A call of a function of a library**: 1, and the weight of its arguments, at the place of the call. It is counted before the function begins, when the arguments have their values and the variables that it writes into were found, so it
  counts also when the call fails. The result costs nothing. It is not a call inside of another.
- **A turn of a loop**: 1, at the place of the whole loop. `for` counts it when it has the next item, before the body. `while` and `loop` count it at its end, when they go back to the condition: after the last statement, or by
  `continue`. So a turn of `while` that is left with `break`, `return`, `?` or an error is not counted, and one of `for` is.
- **A builtin that is given a function** goes over its list like `for`: 1 for each item that it takes, at the place of the builtin. `any`, `all`, `find` and `position` take no more items than they need. A lambda that is written
  as the argument is the body of this loop and not a call. Everything else is called for each item, 1 more: a name of a function or of a variable, and an `if`, `match` or block with statements that gives a lambda. `par_map` always calls
  its function, also a lambda, so an item costs it 2, however many threads there are; when an item fails, the later ones do not count. `map` and `and_then` of Option and Result have no loop: only a call counts.
- **Data** costs its weight. The weight of a value is 1 for each full 1024 bytes of a Str (its UTF-8) or Bytes, 32 items of a list or 16 entries of a map, and 0 for everything else. Json data weighs what the text, list or map in it weighs.
  What is inside of the items is not weighed.

| Operation | Costs the weight of |
|---|---|
| `a + b` of texts, Bytes or lists | each part but the first. `a + b + c` is one operation with three parts, whatever its brackets are, and `x += a + b` is `x + a + b`. Counted whole when all parts have their values, before they are joined and before the place `x` is looked for, so also when that fails |
| `f"..."`, `x[a..b]` | the result |
| A range that becomes a list | the result, where it becomes one: in a `let`, an argument, or one branch of an `if`. Nothing when the range itself is what a `for` or a builtin with a function goes over |
| A value that becomes Json | the result. Nothing when it is a constant |
| `==` `!=` `<` `<=` `>` `>=` | the lighter side |
| `flat_map` | each list that the function gives, besides the turns |
| `sort_by` `min_by` `max_by` `group_by` `partition` | the list, besides the turns, when all of them are done. Also when it is a range |
| `list.insert` `list.remove` `map.remove` `json.remove` | the place before the change, the other arguments and the result |
| What looks at or changes one place: `len is_empty first last get push pop` of lists, `len is_empty get has insert` of maps, `get has set list str int float bool is_null` of Json, `str.is_empty`, `len get int_be int_le float_be float_le` of Bytes, and everything of Option and Result | nothing |
| Every other builtin, also of the host | the arguments and the result, without the place that it changes |

Nothing else costs anything: literals, fields, `x[i]`, `x[i] = v`, patterns, arithmetic.

**A constant** is a literal, a number with `-` in front, the name of a `const`, the value of a parameter that a call left out, and a list, tuple, record, struct or variant with only constants in it. A map and what an operator gives are none. **A value becomes Json** once, as a whole, where Json
is expected. Only in a list or map that is written there with items of different types, each item becomes Json on its own, and the list or map does not.

**What is short for something else costs what the longer form costs:** `t[a..]` is `t[a..t.len()]`, and `t[..b]` is `t[0..b]`. `str` and `Some` as functions are `|x| str(x)` and `|x| Some(x)`. `x.to_string()` is `f"{x}"`, and an f-string without
holes is a literal. `m.iter()` of a map is `m.pairs()`. `[x; n]` is `(0..n).map(|_| x)`, with `x` found out once.

The limit of **calls inside of each other** counts what is a call here, and nothing else. So `xs.map(|x| f(x))` is one call deep, and `xs.map(f)` as well.

## 8. Codes

`P0xx` parser: P001 something else was expected, P002 bracket not closed, P003 text or comment not closed, P004 unknown character or escape, P005 number too large, P006 nested too deep,
P007 something of another language, P008 cannot be assigned, P009 declaration or statement out of place, P010 a file of `use` that is not there or cannot be used. `C0xx` checker: C010 unknown name, C011 defined twice, C020 unknown field, C021 unknown method, C022 wrong number of arguments, C023 type does not fit, C024 type cannot be found out, C025 too many copies of a function with type parameters,
C030 cannot change, C031 change of a captured variable, C040 match not complete, C041 pattern does not fit, C050 `break` or `return` out of place, C060 missing `needs`, C061 effect in a contract, C062 a library inside of `par_map`. `R0xx` are in `core/src/host.rs`.
Unknown names, fields and methods say which one was probably meant.
