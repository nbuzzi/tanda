# 030: Generics, interfaces and classes

**Status: accepted and built: generics, methods and interfaces, classes and inheritance.** The owner chose how a class feels as part 3 describes it.

**Question.** The roadmap said that generics and traits are not planned, because short programs do not need them. Tanda now also has to carry web backends: services, repositories, middlewares, pages with models. There, the same code works on many types, and one service stands for another.
The owner asked for generics, inheritance and object-oriented programming. How do they fit into a language where values are copied, nothing is null, and everything is checked before it runs?

This page is the plan for all parts, so that others can build on the syntax early. What is not in `main` yet is marked with its part.

## What stays as it is

- **Values are copied.** Also objects. Two variables are never the same object by accident.
- **There is no null.** A field is always there, or it is an `Option`.
- **A program without generics or classes means what it meant,** and costs what it cost. No new word is reserved: `interface`, `class`, `private` and `override` are special only where a declaration can begin.
- **Nothing below the checker learns about them.** The checker makes plain functions, records and enums out of them. So the machine, native code, `tanda build`, WebAssembly and the step count need no new case, and an error in one of them cannot come from here.

## Part 1: generics

```rust
struct Page<T> { items: [T], total: Int }

enum Found<T> { One(T), Many([T]), Nothing }

fn page<T>(items: [T], number: Int, size: Int = 20) -> Page<T> {
  Page { items: items.skip((number - 1) * size).take(size), total: items.len() }
}

fn largest<T: Ordered>(items: [T]) -> Option<T> {
  let mut best = None;
  for x in items {
    best = match best { Some(b) if b >= x => Some(b), _ => Some(x) };
  }
  best
}

let first = page(["a", "b", "c"], 1, 2);      // Page<Str>
let all: Page<Int> = page([], 1);
[3, 9, 2].largest()                           // Some(9)
```

1. **Type parameters stand after the name:** `fn f<T, U>`, `struct S<T>`, `enum E<T>`. Types are used as `Page<Int>`.
2. **Types are found, and may be written:** `f(x)`, `f::<Int>(x)`, as in `text.json::<Row>()`. The arguments say it first, then the place of the result. A type that nobody can know is C024, with the call to write.
3. **A generic function is checked once, where it is written,** with `T` as a type of its own that fits nothing else. An error in it is reported there, and never at a call as in C++. What passes works for every type that the bounds allow.
4. **Without a bound,** a `T` can be kept, copied, given on, put in lists, options and records, compared with `==` and shown in a text. Whoever calls with a function as `T`, and the body compares it, gets C023 at the call.
5. **Bounds say what else it can do.** They are few, and each one is a rule that the checker already had for builtins:

   | Bound | Which types | What it allows |
   |---|---|---|
   | `Ordered` | Int, Float, Str, Bool, and tuples and lists of these | `<`, `sort`, `min`, `max`, `sort_by` with it as the key |
   | `Number` | Int, Float | `+ - * / %`, `sum`, whole numbers as literals, and all that `Ordered` allows |
   | `Key` | Bool, Int, Str, and tuples of these | `{T: V}`, `group_by`, `to_map` |
   | `Data` | what JSON can hold and give back | `to_json`, `json::<T>()`, and where Json is expected |
   | `Row` | a record or struct with simple fields | `csv::<T>()`, `rows.csv()` and `db.query::<T>(sql)` |

   Several are joined with `+`: `T: Key + Data`. An interface (part 2) is a bound too. When a bound is missing, the message says which one, and the fix writes it.
   What programs in other languages write is accepted: `Ord` and `PartialOrd` for `Ordered`, `Hash` for `Key`, `Serialize` and `Deserialize` for `Data`; `Clone`, `Copy`, `Debug`, `Display`, `Eq` and `PartialEq` say nothing here. So are `where` and `extends`.
6. **Each use with other types becomes a function of its own,** as in Rust. So generic code is as fast as code written by hand, and typed JSON and CSV work inside of it. A function that calls itself with a larger type each time would have no end, and is C023.
7. **`T` is not converted.** `pair(1, 2.5)` with two `T` is an error, as a list with two types is. Write `1.0`.

Not in part 1: type parameters with a value of their own (`<T = Int>`), numbers as parameters, and lambdas with type parameters.

## Part 2: methods and interfaces

```rust
interface Store {
  fn find(self, id: Int) -> Option<Str>;
  fn has(self, id: Int) -> Bool { self.find(id).is_some() }      // may have a body
}

struct Memory: Store {
  rows: {Int: Str}

  fn find(self, id: Int) -> Option<Str> { self.rows.get(id) }
  fn add(mut self, id: Int, text: Str) { self.rows[id] = text; }
}

fn title<S: Store>(store: S, id: Int) -> Str { store.find(id).or("untitled") }     // one type, known here
let stores: [Store] = [Memory { rows: {1: "a"} }, Disk { path: "data" }];           // several types in one list

let mut m = Memory { rows: {:} };
m.add(1, "one");
```

1. **Methods stand inside of the type,** after its fields. The first parameter is `self`. Two types may have a method with the same name, which functions of the program cannot. `x.f(y)` looks for a method of the type first, then for a builtin, then for a function `f(x, y)`, as today.
2. **`mut self`** changes the variable that it is called on, as `xs.push(1)` does: it has to be a `let mut`. Without `mut`, a method cannot change `self`.
3. **An interface is a list of methods.** A type says which ones it has, `struct Memory: Store`, and the checker says which methods are missing, with their heads as the fix. Having the methods by chance is not enough.
4. **An interface is a bound and a type.** As a bound, the type is known and the call is direct. As a type, `[Store]` holds values of several types, and the call looks which one it is. The program is known as a whole, so such a value is an enum that the checker makes, with one case for each type that has the interface.
   That is why the effects of a call are known too: they are those of all types that it may reach.
5. **`impl` is accepted** as another way to write it: `impl Store for Memory { }` and `impl Memory { }`, also for an `enum`.
6. A function without `self` belongs to the type and is called as `Memory::open("data")`.

What building it has shown:

- **`mut self` is a function that gives back two values,** its result and the changed `self`, and the call puts the second one where it came from. So a method that fails has changed nothing, and nothing below the checker had to learn about references.
- **That must not copy.** The first version kept the old value while the method changed the new one, so each `m.add(k, v)` copied the whole map: 20,000 of them took 23 seconds in a debug build. Now the call moves the value out of its place (`Take` in the checked tree), and the same loop takes 0.04. A copy stays only where an error can come back to the old value: a `try` that is younger than the variable.
- **An interface is an enum with one case for each type,** and a call on it is a function with one `match`. A step more than a direct call, and no table of addresses.
- **A type that keeps its own interface inside** (a decorator, a tree of nodes) contains itself, which no type can yet. The way out is a type parameter, `struct Logged<S: Store>: Store { inner: S }`, which costs nothing when it runs and covers what services need. The message says so. Types that contain themselves are a piece of their own.

## Part 3: classes and inheritance

```rust
class Product(name: Str, cents: Int): Priced {
  fn price(self) -> Int { self.cents }
  fn label(self) -> Str { f"{self.name}: {self.price()}" }
}

class Discounted(name: Str, cents: Int, percent: Int): Product(name, cents)
  requires percent <= 100
{
  override fn price(self) -> Int { super.price() * (100 - self.percent) / 100 }
}

let cart: [Product] = [Product("Mate", 500), Discounted("Yerba", 1000, 20)];
cart.map(|p| p.label())                       // ["Mate: 500", "Yerba: 800"]
```

1. **A class is a struct that is made with a call, can hide fields, and can be extended.** Who only needs data writes a `struct`.
2. **The constructor is the head of the class,** as in Kotlin, C# 12 and Scala. Its parameters are the fields. `requires` checks them, and further fields have a value: `private visits: Int = 0`. So no object is ever half made, which is where null comes from in other languages. Another way to make one is a function: `Account::from_json(text)`. `new Product(...)` is accepted.
3. **`private`** is for the class and those that extend it. Everything else can be seen. There is no `protected` and no `public` to choose from.
4. **One class can extend one other,** and have any number of interfaces. `override` is needed, and a method that overrides nothing is an error, with the closest name. `super.price()` calls the one above. `abstract class` may have methods without a body, and cannot be made.
5. **A `Discounted` fits where a `Product` is expected,** and stays a `Discounted`: nothing is cut off, as in C++. `match` finds out which it is, and has to cover all of them.
6. **Objects are values too.** `let b = a;` gives a copy, and `mut self` changes the variable. This is the largest difference to C#, Java and TypeScript, and the reason is the rest of the language: a function that gets an object cannot change it behind the back of its caller, `try` can take changes back, and `par_map` needs no locks.
   State that has to be shared, such as a cache of a server, needs a name of its own, as `Tcp` has: something that the host keeps, where a copy refers to the same thing. That is for the decision about services and state.

What building it has shown:

- **A class is made of what was there.** Each one becomes a struct with all of its fields, a function that makes it and its own copy of every method that it has. A class that others extend also gives an interface that stands for all of them, so a call on it is the `match` of part 2. Nothing below the checker changed.
- **Copies cost size, not time.** `super` and a method that is not replaced call directly. The limits are 32 classes on top of each other and 10,000 methods with those that are inherited.

Where this page did not say, the stricter way was taken. Each of these can be opened later without breaking a program:

1. A class with type parameters neither extends, is extended nor is abstract.
2. No class is read from data (`json::<T>`, CSV, rows, forms, bodies, values from a program in Rust), and one with private fields is not written as data, and not shown as text either, so `print` does not give away what `to_json` keeps. The same holds for the result of the program and the body of `http_json`.
3. Only the constructor makes a class: no literal, `..base` or record stands for one.
4. `requires` is checked again after every method with `mut self`, so a method that breaks what it says fails. Between two steps of a method it need not hold, as with the invariants of Eiffel. A class with `requires`, its own or inherited, has fields that are changed only through `self`, in such a method.
5. A value that may be of several classes has fields that are read, and changed only by a method with `mut self`.
6. An `override` has the same head, gives no values to parameters and adds no `requires`. It keeps `requires` and `ensures` of what it replaces. Methods of interfaces need no `override`.
7. A private method satisfies no interface, also not one that only a class below declares. An `override` of a private method is private.
8. No `impl` adds to a class, and there is no `protected`.
9. A name for a class that others extend (`Product(p)`) stands only at the top of a pattern, and an arm that the ones above already take is an error.
10. `self.f()` in a text of a class cannot mean what only a subclass has.
11. A method without a body has no contracts.
12. A class as a bound gives methods and no fields, and a class that nothing extends is no bound.
13. A function without `self` is not inherited.
14. `Self` is the class where the text stands. So an interface whose methods say `Self` is not for classes that extend or are extended.
15. Values that come together take the type of the class among theirs that is above the others. Two classes next to each other need the type written, and so do lists, options and tuples of classes: a `[Discounted]` is not a `[Product]`.
16. In a class that extends or is extended, a method cannot put another object in the place of `self`.

## How others do it

| | C# | TypeScript | Kotlin | Rust | Tanda |
|---|---|---|---|---|---|
| Generic code | one for references, one for each value type | types are erased | types are erased | one for each type | one for each type |
| `T` when it runs (`json<T>()`) | yes | no | only `inline reified` | yes | yes |
| Bounds | `where T : I` | `extends I` | `T : I` | `T: Trait` | `T: I`, and five for builtins |
| Checked | where it is written | where it is written | where it is written | where it is written | where it is written |
| Objects | shared | shared | shared | owned, borrowed | copied |
| Missing values | `null`, with warnings | `null` and `undefined` | `T?` | `Option` | `Option` |
| Extending | all but `sealed`; `virtual` and `override` | all; `override` if turned on | only `open`; `override` | no inheritance | all; `override` |
| Constructor | body or head | body | head | function | head |

## What it costs

- **The description of the MCP tool** (at most 2,900 characters, paid for in every conversation) got 41 characters: `fn f<T: Ordered>(x: [T]), struct P<T>.` Classes got 6 more, `struct/class P<T>`: the rest is in the guide, because the limit was reached. When the limit is reached its text becomes shorter elsewhere; the limit stays.
- **`GUIDE.md`** (at most 9,000 characters) lost the words that there are no generics, and got one point about them.
- **Time to check:** a program without generics does nothing new. With them, each use with other types is one more function to make, not to check again.
- **Below the checker:** nothing. `crates/check/src/mono.rs` makes the functions, and the second checker of the tests looks at every one of them. The tests that compare the machine with native code run the same programs with type parameters.
- **Size:** a function used with ten types is ten functions in the program that runs. That is the price for its speed, and it is limited: more than 10,000 are refused.

## The order

1. Generics, alone, merged first. Built.
2. Methods and interfaces. Built.
3. Classes, after the owner has chosen. Built.
4. Types that contain themselves. Planned as the second step, and moved: a type parameter covers what a decorator needs, and services do not wait for trees.
