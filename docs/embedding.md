# Tanda inside of another program

The crate `tanda-embed` is for a program in Rust that calls functions written in Tanda, many times and with little time for each: a game server that asks what a bot does, a service with rules that change often. The program is checked and
compiled once. After that a call costs what the function does, and very little around it.

No crate is published yet, so take it from the repository:

```toml
[dependencies]
tanda-embed = { git = "https://github.com/nbuzzi/tanda" }
```

## An example

```rust
use tanda_embed::{field, Caller, Limits, Nothing, Program, Value};

let source = r#"
struct State { last: Float, turns: Int }

fn decide(input: [Float], state: State) -> ([Float], State)
  requires input.len() == 3
{
  let want = (input[0] - input[1]) * input[2];
  // Never more than 0.5 away from the last answer
  let next = max(state.last - 0.5, min(state.last + 0.5, want));
  ([next, -next], State { last: next, turns: state.turns + 1 })
}
"#;

// Once. What is wrong comes as a list, with a place in the text.
let program = Program::load(source).unwrap_or_else(|errors| panic!("{}", errors[0].render(source)));
let decide = program.function("decide", "fn([Float], State) -> ([Float], State)").unwrap();
let mut caller = Caller::new(&program, Limits { steps: 10_000, ..Limits::default() });
let mut state = program.record("State", [("last", Value::Float(0.0)), ("turns", Value::Int(0))]).unwrap();

// Many times
for _ in 0..3 {
    let input = Value::list([2.0, 1.0, 4.0].map(Value::Float).to_vec());
    let Value::Tuple(both) = caller.call(&decide, [input, state], &Nothing).unwrap() else { panic!("not a pair") };
    println!("{:?} in {} steps", both[0], caller.steps());
    state = both[1].clone();
}
assert_eq!(field(&state, "last"), Some(&Value::Float(1.5)));

// An error is a value, and the next call works.
let error = caller.call(&decide, [Value::list(vec![]), state.clone()], &Nothing).unwrap_err();
assert_eq!(error.to_string(), "R006 requires of decide does not hold: left is 0, right is 3");
assert_eq!(error.span.unwrap().place(source), (5, 12));
assert!(caller.call(&decide, [Value::list(vec![Value::Float(0.0); 3]), state], &Nothing).is_ok());
```

| | |
|---|---|
| `Program::load(source)` | Parses, checks and compiles. Nothing of the program runs. All errors come together, as `Diag`: `render(source)` makes one line of it, `span.place(source)` gives line and column |
| `Program::load_with(&mut sources, &mut files)` | The same for a program with [several files](#a-program-of-several-files) |
| `program.function(name, signature)` | Finds a function. The signature is written as in Tanda, and when it is another one, the error says which. Do this once, and keep the `Function` |
| `Caller::new(&program, limits)` | Calls functions, one after the other, and keeps the memory that they need. Each thread that calls at the same time has its own. All of them share the program |
| `caller.call(&function, args, host)` | One call. `caller.steps()` says afterwards how many steps it took |
| `caller.run(host)` | Runs the statements outside of functions, which `load` does not |
| `program.record`, `program.variant`, `field` | Make a struct or an enum of the program, and read a field of one |

Data is not copied on its way in or out: a `Value` is small, and what is large in it is shared. The host may keep a value that it gave, and it never changes. When a list, map or record goes from one call to the next, such as a state, hand it
over instead of keeping a copy: then the program can change it in place.

## A program of several files

`use "lib/rules.tanda";` takes in another file. Nothing here looks at a disk: you give a function from the path to the text. The path begins at the project, so `use "b.tanda";` inside of `lib/a.tanda` asks for `lib/b.tanda`.

```rust
use tanda_embed::{Program, Sources};

let mut sources = Sources::new("use \"lib/rules.tanda\";\nfn price(n: Int) -> Int { n * RATE }");
let mut files = |path: &str| (path == "lib/rules.tanda").then(|| "const RATE = 3;".to_string());
let program = Program::load_with(&mut sources, &mut files).unwrap_or_else(|errors| panic!("{}", sources.render(&errors[0])));
```

The places of all errors, also of those of a call, are places in `sources`: `sources.other(span)` is the name of the file, or `None` for the program itself, and `sources.place(span)` is line and column in it. The function sees only paths
without `..`, and has to decide itself what it opens. Whoever needs more, such as two names for one file or a reason why a file is refused, implements the trait `Files`. `Program::load` refuses every `use "..."` with P010.

## What the program may do

Nothing, unless the host gives it. `Nothing` refuses files, programs, the network and variables with R011, and drops what is printed. `Prints(|line| ...)` gets each line. For more, write your own `Host`, the trait that the command uses too:
`program.needs()` is what the program declared, `declare` and `commit` are yours to call, and after an error the call has taken back what the host still kept to itself, with `rollback`.
A `Host` also has to say what it does at the end of a run (`end`). A `Caller` never calls it, so one line is enough: `fn end(&self, _: &[Arc<Closing>], _: End) {}`. A host around another one passes it on, also after a stop.
Functions of libraries (`extern`) come to `Host::foreign`, which refuses them with R011 when a host does not have it. It gets the function as it was declared and the arguments, and writes into the Bytes of `out bytes` in their
place. Its answers are checked as those of `call`. The crate loads no library itself.
All callers share a library, because it is there once for the whole process. So `Program::load` refuses a program that has a `closing fn`,
also in a file that it uses, with R011: the first caller that ends would close the library for the others. Write that function without `closing`, and call it from your program when nobody uses the library any more.

A program that calls `save()` or `wait(1)` asks the host as well. A host that knows `save()` makes the changes final there, and a later `rollback` does not go behind it.

## Limits

`Limits` holds for each call. A program that passes one ends with R009, which it cannot catch.

- `steps` counts calls, turns of loops and work on big data, as [SPEC.md](../SPEC.md) says in section 7. The same call takes the same number on every computer, so take what a normal call needs (`caller.steps()`) and allow a few times as much. The
  default is no limit.
- `seconds` is looked at now and then, not at every step. It is the net below the other one, for a host that is slow and for data that is large. One operation on a lot of data, such as a sort,
  can end in the middle. For that the crate unwinds the stack inside of the call, without a message. A program with `panic = "abort"` in its profile cannot do that: there an operation ends before the time is looked at.
  `None` is no limit. At the same moments, but not inside of one operation, the host is asked with `going`, and its R009 ends the call.
- `items`, `bytes` and `depth` are for one list, one text, and calls inside of each other. Arguments have to keep to them too.

## The stack

A call runs on the thread that makes it, and no call starts another one: `par_map` does its items one after the other. The thread needs `tanda_embed::STACK` bytes of stack that are free: 1 MB, or 4 MB in a build with
`opt-level = 0`, whatever else its profile says. An ordinary call takes a small part of that. All of it is for data as deep as the limits allow: 256 levels of Json, inside of 64 levels of other types, inside of 8 `par_map` within each other. More than that is R009, in the call
or already when the program is loaded. A thread of Rust has 2 MB when nothing else is said, so in a build without optimizations give yours more with `std::thread::Builder::stack_size`.

`Program::load` starts a thread with a large stack for itself.

## What it guarantees

- A value reaches a function only when it fits the type of the parameter. A wrong one is error R004, with the place in it, and nothing runs. Every value that a function gave back fits again. Looking at the arguments takes no steps; it goes through each part once,
  and stops after `limits.seconds`.
- The same holds for what your `Host` answers: a value of another type than the builtin gives is R004, and the program does not see it.
- After any error the same `Caller` can be called again, and nothing of the failed call remains: no memory, no change in the host, no count. After a panic of the host too, except that the host itself has to know what it had begun.
- Many calls do not need more memory than a few. The tests call a function 200,000 times and look, and ten million times when somebody asks for it.
- The result, the errors with their places, and the steps are those of the command `tanda` for the same program. The only differences are the two limits that belong to the stack: on `par_map` inside of `par_map`, and on types inside of each other.

## What it does not

- **It is not a sandbox against the author of the program.** It has the limits above and no access of its own, and that stops mistakes. Nobody has yet tried hard to break it. For programs of strangers put a process with limits of the system around it.
- **All memory together has no limit yet.** A program can make many lists that are each below the limit.
- `now()` gives the time to every program, without asking the host. `clock()` does ask it: `Nothing` refuses it, and a game can give the time of the game.
- A function value (`fn(Int) -> Int`) cannot go in or out, and a function that has one in its signature cannot be called from outside.
- The functions of these crates change without notice until they are published.

To see what a call costs on your computer: `cargo run --release -p tanda-embed --example calls`.
