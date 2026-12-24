# 014: Methods for one's own types, and type parameters

**Question.** Games and libraries have many types, and today every function of a program shares one space of names: only one of `Player` and `Enemy` can have a `draw`. Nobody can write a list, a grid or a tree for any type either. What is the
smallest addition that solves both, that an agent who knows Rust writes right without reading about it, and that a short program does not notice?

The owner approved both on 2026-12-24. This replaces "traits, generics of one's own" under "Still not planned" in [010](010-libraries-and-the-system.md), and the same words in `docs/native.md` and `ROADMAP.md`. Classes with inheritance stay out, and traits do too: section 5.

## 1. Methods

```rust
struct Player { x: Float, life: Int }

impl Player {
  fn new() -> Self { Self { x: 0.0, life: 10 } }
  fn alive(self) -> Bool { self.life > 0 }
}
Player::new().alive()
```

- `impl` is a declaration for a `struct` or `enum` of the program. A type can have several, also in other files than its own. The same method twice is C011 and names both places. So is a function with the name of a case of the same enum.
- `x.f(y)` looks for: a method of the type of `x`, then what it finds today (a builtin of the type, then a function `f(x, y)`). So `impl` wins over `clone`, `get` or `to_json`, and over a function `draw(p: Player)`, which is still called as `draw(p)`. Builtins do not call one's own methods: `f"{p}"` and the JSON of a list stay as they are.
- `Player::alive(p)` is the same call, and `Player::alive` a value: `players.filter(Player::alive)`. A function without `self` is only called as `Player::new()`. `draw(p)` where only methods have the name gets the repair `p.draw()`.
- A field and a method may share a name: `p.life` and `p.life()`.
- A method belongs to the name of the type. `{x: 0.0, life: 3}` fits where a `Player` is expected, but has no methods before that: C021 names the type that has one, and says `let p: Player = ...`.

**Rejected.** `impl` for `Str`, lists or `File`: a new builtin could take the name later, and `fn shout(s: Str)` is called as `s.shout()` already. `impl` only in the file of its type: a game puts drawing in another file. Several functions `draw` chosen by the type of their first argument: no new word, but `draw` as a value means nothing then, there is no place for `new`, and no agent writes it.

## 2. Methods that change

```rust
impl Player { fn hit(&mut self, n: Int) { self.life -= n; } }
fn heal(p: &mut Player, n: Int) { p.life += n; }

let mut player = Player::new();
player.hit(3);
heal(&mut player, 1);
enemies[i].hit(3);
```

**The rule:** the place lends its value for the call. The function works on it as on a variable of its own, and when it returns, the place has the new value. There is no reference, so changing one variable still never changes another. Only the place that the call names changes.

- The place is a `let mut` variable, or `self` or a parameter with `&mut`, with fields and indexes behind it. Anything else is C030 or C031 as for `push`, with the same repairs. A type that would need a conversion, such as Int for a `&mut Float`, is C023.
- **Order.** The indexes of the place and the arguments are evaluated from left to right. Then the place is looked for, right before its value is taken, because an argument can change the list: after `xs[2].hit(xs.pop().or(0))` there may be no `xs[2]`, and that is R002 before the function begins. The same for the key of a map.
- **Twice in one call:** `xs[0].swap(&mut xs[1])` is C030, because two indexes can be the same. `self.at.move_by(&mut self.speed)` is fine: the two paths part at a field.
- **An error** in the function leaves the old value in the place. This can only be seen after a `try` around the call in the same function: everywhere else the variable is gone with the error. `return` and a `?` that leaves the function give the value back as it is then.
- **A lambda** that captured the variable has its copy from before, and cannot call such a method on it: C031. So inside of `par_map` a function can change its own variables and nothing outside.
- **Contracts.** `requires` sees the old value and `ensures` the new one. Neither may call something that changes: C030.
- **As a value,** `xs.map(Player::hit)` is C030, and the type `fn(&mut World)` is P007. A function value gets copies, and the change would be lost.

**What it costs.** One step, as any call. The value is moved out and back, so a list in it is not copied when nobody else has it. Inside of a `try` that began after the variable, the old value has to be kept, and the first change copies as after any other sharing. A copy counts no steps and has no place of its own in an error: the two engines share values differently. Only R009 for memory can come from it.

**What is promised** is the meaning: when the function fails, the place has the value from before. How that is done is not promised. Keeping the old value is the simplest way, and a list of what to undo can take its place later without any program noticing.

Tried with today's machine and `enemies[i] = hit(enemies[i], 3)`, 20,000 calls on 10 enemies that each have a list and change one item of it. The second row takes the value out by hand, with an empty enemy in its place meanwhile. Seconds of the
processor, the lowest and highest of three runs on a busy machine, so only the shape counts:

| Items in the list | 100 | 1,000 | 10,000 |
|---|---|---|---|
| As it is written today | 0.020 to 0.034 | 0.20 to 0.40 | 2.0 to 2.9 |
| Taken out and given back | 0.005 to 0.018 | 0.006 to 0.015 | 0.005 to 0.007 |

**What a `try` costs today.** `fn handle(w: &mut World, i: Int) { w.items[i] += 1; w.total += 1; }`, 300 calls with a list of Int in `w.items`. Microseconds for one call, the lowest and highest of three runs on a busy machine:

| Items in the list | 1,000 | 10,000 | 100,000 |
|---|---|---|---|
| `handle(&mut w, i)` | 0.12 to 0.15 | 0.12 to 0.16 | 0.13 to 0.14 |
| `try { handle(&mut w, i) }` | 7 to 9 | 85 to 312 | 1,150 to 1,700 |
| The loop inside of the `try` | 8 to 32 | 132 to 164 | 1,200 to 3,000 |
| `try { all(&mut w) }`, with the loop in the function `all` | | | 2 to 9 |

So a server with `loop { try { handle(&mut world, request) } }` pays about one copy of each large list that a request changes. A loop in the same function as the `try` pays that for every call, because any of them may be the one that fails. In a function
of its own there is one old value for the whole loop. The page about functions says so.

**Undoing by steps** would make the cost that of the changes. Not built; in this machine it takes: a list of (place, old part) for each open `try` that has something lent; an entry from every instruction that changes a value, which are assignments, `push`, `insert`, `extend`,
the changing builtins, texts that grow, and the values given back; the list run backwards when the `try` catches something; and a copy of the whole after all when the list gets larger than the value, so that a long loop does not fill the memory. A program without a `try` would
pay nothing, as those instructions would have a second form.

**Ordinary functions get the same,** because agents write `&mut` there as well. The call has to say `&mut` too, unless the argument is itself a `&mut` parameter: without it C030 with this repair. Before a dot it is not needed, for `&mut self` and for a first parameter with `&mut`. `mut self` and `mut n: Int` are a copy that the function can change, for `fn named(mut self, name: Str) -> Self`.

**Breaking,** and approved by the owner: `fn size(xs: &mut Vec<Int>)` that changes nothing is called today with any value, and then needs a place. The message has the repair.

**A trap that is there today** becomes an error in the same step. `let mut e = &mut xs[0]; e.life -= 3;` runs and leaves `xs` as it was, because the `&mut` is dropped, and for `let e = &mut xs[0]` the repair of C030 leads there. It will say: `e` is a copy, write `xs[0].life -= 3`.

**Rejected.** References: two names for one value, and with them either the rules of the borrow checker or changes at a distance, and cycles that counting never frees. Only methods that give back the new value, `p = p.hit(3)`: it is what works today, and whoever forgets the `p =` is not told. Dropping `&mut self` in silence: the change would be lost.

### Places in `for` and `match`

```rust
for e in &mut enemies { e.hit(3) }

impl Thing {
  fn hit(&mut self, n: Int) {
    match self { Thing::Hero(p) => p.hit(n), Thing::Foe(e) => e.hit(n), Thing::Wall => {} }
  }
}
```

The same rule for a part of a place: it is lent to the name for one turn or one arm, and goes back at the end. As with a call, nothing refers to anything.

- **Where.** `&mut` before a place in the head of `for`, `match`, `if let` and `while let`, where `while let` is as `loops` makes it. A place that is a `&mut` parameter as a whole, such as `self`, needs no mark. `xs.iter_mut()`, `m.values_mut()` and
  `xs.iter_mut().enumerate()` in a `for` mean this too, and nothing longer does: `.iter_mut().filter(...)` says to put an `if` in the loop. Without the mark, a change stays C030, and the repair puts it in.
- **Only what the body changes is lent.** When it changes no name of the pattern, all of them are copies as today, and the place can be read and assigned: `match self { State::Wait(n) => { if n == 0 { self = State::Done } } ... }`.
- **The place is not to be touched meanwhile.** In a turn or arm that has something lent, reading or changing the place, a part of it or something around it is C030, also through a lambda that captures it. Another field of the same variable is fine. The message says: take what you need before it, or
  `for i in 0..enemies.len()` and `enemies[i]`. So the list keeps its length, and nobody sees a hole in it. An arm that changes a name of its pattern and also wants another case gives it back: `self = match self { ... }`.
- **`break`, `continue`, `return` and a `?` that leaves** give back what is lent, the innermost first, and then leave. **An error** that a `try` in the same function catches gives back too, as it is at that moment. So a change through a name leaves the same as the change written out.
- **Maps:** `for (k, v) in &mut m` lends `v`. `k` is a copy, and changing it is C030: a new key could be one that is there. A Str, a range and Json have no parts that can be lent.
- **Patterns** are tested, and guards run, before anything is taken. A guard cannot change anything. Several names of one pattern are different parts, so all of them can be lent.
- **Nesting** needs nothing more: `row` in `for row in &mut grid` is a variable that can change, so `for cell in &mut row` works inside.

**Lent for a turn, or for the whole loop?** Lending the whole list once would mean one move instead of one for each item. Both leave the same, also after an error, and the body may touch the same. It stays a turn, because that is what one arm of a `match` does too.

**What it costs.** For each turn or arm one move out and one back, no step of its own, and no copy of the list when nobody else has it. A `try` around it costs nothing more, because the value goes back and no old one is kept. A call with `&mut` inside of that `try` does keep the old value, so a list that it changes is copied for each call, as with `enemies[i].hit(3)`.

**What does not hold.** A name in an `if let` that lends cannot leave its block, and there is no function that gives back a place: `enemies.get_mut(0)` and `.iter_mut().find(...)` say to find the position and write `enemies[i]`.

### A name for a place in a `let`

**Decided in its form, not built.** It gets a branch of its own after this one. Games in Rust are full of this, and here `e` is a copy, so every change of it is C030:

```rust
let e = &mut enemies[i];
e.life -= 3;
if e.life <= 0 { e.alive = false; }
```

The repair cannot always be made: with several uses each of them has to become `enemies[i]`, and `i` can change in between. So `e` stands for the place, as the names of `for` and `match` do.

**It is a `match` with one arm,** apart from condition 1 below. `match &mut enemies[i] { e => { ... } }` means this already and runs today, with a `return` inside, with `heal(e, 3)`, with `e = Enemy::new()`, and with a second name for another field of the same enemy. So the `let` would be another way to write it, where the arm is what follows the `let`:

- The indexes are evaluated once, at the `let`. `i += 1` after it changes nothing about `e`.
- While `e` lives, the place, a part of it and something around it are not to be touched, when `e` changes: C030. Another field is fine. When nothing changes `e`, it is a copy as today, and no program that is accepted now changes.
- `return`, `break` and `?` give the value back first.

**How long does `e` live?**

| | To the end of the block | **To the statement with its last use** |
|---|---|---|
| `e.hit(3); print(enemies[i].life);` | C030, and Rust accepts it | Accepted |
| Two enemies, one after the other in one block | C030 for the second | Accepted |
| To explain | One sentence | "until it is used for the last time", as in Rust |
| The checker has to know | Nothing new | The last use, before it reads the statements. `uses.rs` finds it for the repairs now, and would run for each such `let` |

The second is taken. With the first one, the message would come in programs that Rust accepts, and an agent would not know why. A use in a loop or in a lambda makes the whole statement around it count.

**What it costs.** In the tree nothing: it is a `Within` with one name around a block, so the two engines, `docs/steps.md` and both second opinions stay as they are, apart from tests. One move out and one back, and no step. In the checker: `block` cuts its statements at such a `let` and at the last use, and gives the part between them to what `match` uses (`head`, `lending`, `arm`, `lower`). What is declared between them has to be visible after it, which is new, because an arm ends its names. When the last use is in the value of the block, the `Within` has that value. Names that live at the same time nest, so they have to count for the limit of depth. The editor needs to know that the name has the type of the place, as today.

**What it would refuse,** each with C030 and what to write instead:

- Two places of one list at the same time, `let a = &mut xs[0]; let b = &mut xs[1];`. Rust refuses it as well.
- `e = &mut xs[1]` and every other plain `e = ...`, to go on to another place: condition 1.
- A place that is chosen or searched: `if c { &mut a } else { &mut b }`, `xs.iter_mut().find(...)`, `xs.get_mut(0)`. Write a position and `xs[i]`.
- A change of `e` in a lambda, C031 as today. A lambda that only reads `e`, and a result, get a copy. For what is changed there: condition 2.
- A function cannot give back a place, as before.

**Three conditions,** from an attack on this design by reading:

1. **`*` stays in the tree.** `*e = v` changes the value. `e = v` on such a name is C030, because in Rust a plain `e = ...` always means another place. `e += 1`, `e.life = 1` and `e.hit(3)` are clear without it. If the parser drops the `*`, as it does now, two programs do
   something else than in Rust and nobody is told: `let e = &mut xs[0]; let b = &mut ys[0]; e = b; e.n = 2;` makes `xs[0]` a copy of `ys[0]`, and the walk `while let Some(k) = &mut at.next { at = k; }` puts the child in the place of its parent.
2. **A second name is never a silent copy.** `let b = e` is a name of the same place, lent from `e` until its own last use, or C030. It never gets the repair `let mut b`, which would change a copy that nobody reads. When `e` is put into a record, a list or a closure and
   is changed there, the message says that it is a copy of the place, without a repair. In Rust all of these would be the reference.
3. **After an error that a `try` in the same function catches, what is lent goes back as it is at that moment,** in `match`, `for` and `if let` as well. `try { let e = &mut xs[0]; e.n = 1; risky()?; }` leaves 1, as in Rust, and as `xs[0].n = 1` written out does here.
   A `&mut` parameter keeps its rule, the value from before the call, because an error is the end of a call. So a call that got `e` lent on and fails takes back its own changes, and then `e` goes back with what it had before that call.
   This changed a rule of `for` and `match` above, before a release and not after. For these it is built.

**Against it.** One more thing that looks like a reference and is none. The message with all the lines may be enough: whether agents then write the right program was not measured, and `bench/agents` could tell before anything is built.

## 3. Type parameters

```rust
fn first<T>(xs: [T]) -> Option<T> { xs.get(0) }

struct Grid<T> { wide: Int, cells: [T] }
impl<T> Grid<T> {
  fn at(self, x: Int, y: Int) -> T { self.cells[y * self.wide + x] }
  fn map<U>(self, f: fn(T) -> U) -> Grid<U> { Grid { wide: self.wide, cells: self.cells.map(f) } }
}
enum Tree<T> { Leaf, Node(Tree<T>, T, Tree<T>) }
```

`T` is found out from the arguments and from the type that the place expects. Where that is not enough, C024 asks for `first::<Int>(...)` or `Grid::<Int>::new()`.

**What a body may do with a T.** Keep it, hand it on, and use it wherever a builtin takes any type. What needs more is allowed and *found out*: `==`, order, being a key, a number (`+ - * / %` with another T), text, JSON to write and to read. These are the conditions that the checker has for builtins today (`wants.rs`), on a T instead of an open type. The call has to fulfil them:

```text
C023 9:1 largest needs an order for T, because of `a > b` in line 3, and Enemy has none
```

| | Written bounds, body checked once | Checked for each use | **Found out, body checked once** |
|---|---|---|---|
| Message for a wrong call | At the call | Inside of a body that the caller may not have written, once for each use | At the call, with the reason |
| Message for a wrong body | At once | Only when somebody uses it | At once |
| Right the first time | Has to know our list, and that `Copy` and `Clone` are not on it | Yes | Yes, with bounds or without |
| The checker | A list of bounds, their names, and a repair for each one missing | Smallest: puts types in and checks again | The conditions exist. New: collect them for each function, and go round until nothing is added, because functions call each other. The list is finite, so this ends |
| The signature says everything | Yes | No | No. The editor and `tanda check --json` can show what was found |

The third row is judgment and not measured. The run of `bench/agents` that step 8 prepares can tell.

- **Bounds are accepted and do nothing**, after `:` and in `where`: `Clone Copy Debug Default Display Eq Hash Ord PartialEq PartialOrd Send Serialize Sync` and their like. Two mean something: `F: Fn(T) -> U` makes `F` that function type. Any other name is an error that says to take a function as a parameter.
- **Methods and fields of a T are not allowed**, not even when every use has them. C021 says: take a function, `draw: fn(T)`, and call `show(p, Player::draw)`. `T::new()` and `T::default()` get the same answer.
- Outside of its own `impl`, a type needs its arguments: `Grid<Int>`, or `Grid<_>` in a `let`. `impl Grid<T>` without `<T>` after `impl` gets it as a repair. `impl Grid<Float>` is refused: a method exists for every T or for none.

## 4. Operators

```rust
impl Vec2 {
  fn add(self, o: Vec2) -> Vec2 { Vec2 { x: self.x + o.x, y: self.y + o.y } }
  fn mul(self, k: Float) -> Vec2 { Vec2 { x: self.x * k, y: self.y * k } }
}
at += speed * dt;
```

`+ - * /` and the sign call `add sub mul div neg` of the type on the left. It is a plain call: left side, right side, one step. `a += b` gives `a` the value of `a + b`: the indexes of `a` first, then `b`, then `a` is read, as for numbers today. The method takes `self` and not `&mut self`, so `fn add(&mut self, item: Item)` of an inventory is no operator, and `bag + item` says so.

- `impl Add for Vec2 { type Output = Vec2; ... }` is accepted as `impl Vec2 { ... }`, also for `Sub Mul Div Neg`. It can only mean this.
- One type has one `mul`. For `2.0 * v` the repair is `v * 2.0`, when that fits.
- **`==` and `<` cannot be defined.** `==` compares contents already, which is what a Vec2 wants. `contains`, `unique` and keys of maps use the same equality and `sort`, `min` and `max` the same order, and one of one's own would differ from them or make each of them call the program. Records have no order: `sort_by` takes a key. `impl PartialEq for` and `impl PartialOrd for` say this. `fn eq(self, ...)` is a method like any other.
- `+` on a T in a generic function is for Int and Float only.

**Rejected.** No operators: `at.add(speed.mul(dt))` in every line of a game. Signs as names, `fn +(self, ...)`: nobody writes it. All of Rust's: `%`, `[]` and `+=` of one's own have not been asked for.

## 5. A list of things that can all be drawn

```rust
enum Thing { Hero(Player), Foe(Enemy) }
impl Thing {
  fn draw(self) { match self { Thing::Hero(p) => p.draw(), Thing::Foe(e) => e.draw() } }
}
for t in things { t.draw(); }
```

One line for each type and method, and C040 lists every `match` that a new type has to be added to. For one function at a time there is the parameter `draw: fn(T)`. A record of functions, `struct Drawn { draw: fn() }`, works for things that do not change: a lambda has a copy from when it was made, so it draws the old place of a player who moved.

Changing a value inside of the enum is a `match self` in a method with `&mut self`, as in section 2.

**Decision: later.** An interface needs a word, a table of functions in each value, rules for which file may add it, and a second answer to "what may I do with a T". It is worth it when types are open, so that a library calls code for types it does not know. No program has asked for it. `trait` and `impl Draw for Player` get a message that shows the enum. Nothing above has to change when it comes.

## 6. How it runs

- **One copy for each set of types in use,** and nothing of a T in HIR: `Param` never leaves the checker, as today. The interpreter could share one copy, because its values carry their kind, but then the two would get different trees and the comparison would be worth less. A body is checked once and then copied with the types put in, so ten uses do not say one mistake ten times. A function that nobody uses is checked and not copied.
- **In HIR** a method is a function named `Player::hit`, and calls and operators are `Call`. New are the parameters that a function gives back, the places for them in a call (`Arg::Place`, which `extern` has already), and whether the old value has to be kept because of a `try`. Native code gives them back as further results, next to the status of decision 002.
- **Own types** are entries in the table of definitions that `recursive-types` builds, one for each set of arguments. Whether a type lies on a circle, and is a pointer to a block, is asked of the entries and not of the declarations: `struct Node { next: Option<Wrap<Node>> }` goes round through `Wrap<Node>`.
- **Types without end.** Declarations that contain each other may do so only with their plain parameters or with types that have none in them: `Tree<T>` in `Tree<T>` and not `Tree<[T]>`. So the table is finite. For functions there are two limits, both C025, a new code: a type of more than 256 parts (`f calls itself with a larger type each time: Int, [Int], [[Int]] ...`), and copies of more than 200,000 expressions together (`the copies of generic functions are too many: pair is there 4,096 times`). The second one bounds the number of copies too. Both numbers are first values.
- **Errors while running** have the place in the source, whatever the types are. `embed` calls a method as `Player::alive`. It refuses functions with type parameters or `&mut` with a message.
- **`needs`, contracts, tests.** What a method touches counts for who calls it, as with functions. Contracts stand where they do in a `fn`. A `test` inside of an `impl` is P009: tests stand outside.
- **`use "file"`** brings the `impl` of that file with it, for the whole program. A file that adds methods to a type of another one has to `use` it, or it cannot be checked alone.
- **`tanda check --fix`** needs nothing new. **The editor** offers the methods of a type after the dot with their `///` text, also from other files, shows what was found out about a T, and renames `draw` only where the type is `Player`.

## 7. Order

Each step has its part of `SPEC.md`, the second checker and the second interpreter, and can be merged alone.

| Step | Part | Needs |
|---|---|---|
| 1 | `impl` with `self` and without, `Self`, the habits below. `&mut self` is a clear error until step 2 | nothing |
| 2 | `&mut self`, `&mut` and `mut` for parameters, the end of the trap | 1 |
| 3 | Places in `for`, `match` and `if let`, and in `while let` when `loops` is there | 2 |
| 4 | Functions with type parameters: conditions, copies, limits | nothing |
| 5 | `struct`, `enum` and `impl` with type parameters | 1, 4, `recursive-types` |
| 6 | Operators | 1, and 2 for `+=` |
| 7 | The editor beyond not being wrong: completion, what was found out, rename | 1, 5 |
| 8 | `GUIDE.md` and the description of the MCP tool. `bench/agents` with and without them is prepared, and the owner decides when it runs | 1 to 6 |

**A short program pays nothing.** Without `impl` and `<T>` it gives the same instructions and steps as before, which a test compares, and no pass runs for it. The description of the tool may not grow: "No traits, impl" makes room.

## Habits from Rust

| Accepted, and does nothing | Means something | A clear message |
|---|---|---|
| `&self`, `self: &Self`, `pub`, `#[derive(...)]`, known bounds and `where`, lifetimes `<'a>` and `&'a`, `Box<T>` | `Self`, `&mut self`, `mut self`, `F: Fn(A) -> B`, `impl Add for` with `type Output` | `trait`, every other `impl X for`, `dyn X`, `const N: usize` and `const` in an `impl` (write it outside), other `type X =`, `Rc`, `RefCell` (values are copied: keep the things in a list and their positions), `class` (shows a struct and an `impl`), `T::new()` |

A quote begins a lifetime only in a type, after `&` or between `<` and `>`, because `'text'` is a Str everywhere else.

## What would change this

- Programs that need the place while a part of it is lent, such as enemies that look at each other: then reading it could give the old value.
- A program whose copies pass the limit, or start slowly because of them: then the interpreter shares them.
- A library that has to call methods of types it does not know: section 5.
- Programs with thousands of generic functions that call each other in a chain. With 8,000 of them and the need at the end of the chain, checking took 13.6 s, and 0.6 s in the other order, measured once: what was found out goes round once for each step of the chain. Then the functions are looked at in the order of their calls.
- Loops over records in which a method is called on each one. The compiler of the machine leaves a record where it is when only its fields are read, and a method takes it as a whole. Then a method that only reads fields of `self` could be read field by field at the call.
- Programs that add to a large value in a field: `b.bag += n`, where `add` of `Bag` gives back `self` with one more item in its list. For a variable, `bag += n` hands the value over and copies nothing: a million of them on a list of 10,000 items took 0.6 s. For a field or an item, and for a variable inside of a `try`, `add` gets a second share and copies the list each time: 10,000 of them took 4.2 s for a field and 2.5 s in a `try`, measured once on a shared computer. A method with `&mut self` or a parameter with `&mut` does not copy. Then `b.bag += n` can take the value out of its place, as such a call does.
