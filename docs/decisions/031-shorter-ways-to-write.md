# 031: Shorter ways to write

**Status: accepted.** Builds on [030](030-generics-interfaces-and-classes.md).

**Question.** The owner asked for better syntax. Which forms are missing, and which of them make a program easier to read and not only shorter?

## How they were found

All programs in `examples/`, the sample of the site and the views were read, and what C#, TypeScript, Kotlin, Swift and Rust write for the same thing was tried in Tanda. What was refused, and what took three lines for one thought, went on a list. A form was taken when all of these hold:

1. It has one meaning, which somebody who knows one of those languages guesses right.
2. It is made of what is there already. The machine, native code, `tanda build` and WebAssembly learn nothing new, so none of them can get it wrong.
3. No program that worked means something else.

## Decisions

1. **`a ?? b`** is the value of an Option or Result, or another one. `.or(b)` works out `b` always; `??` only when it is needed, so `b` can be `return`, `continue` or `fail("...")`. That takes the place of a `match` with two arms, the most frequent one in the examples.
   It binds weaker than `||`, as in C# and Swift, so `m.get(w) ?? 0 + 1` is `m.get(w) ?? (0 + 1)`. That is a trap, but another order here than everywhere else would be a worse one. On an Int, which always has a value, it is refused, because then something else was meant. `x??.len()` took out two values before and still does.
2. **Arguments with names,** `box(3, unit: "cm")`. The checker compares them with the parameters and puts them in order, and they are evaluated as they are written. Only for functions and methods of the program: a builtin has one or two arguments that its name explains, and a lambda in a variable has forgotten the names of its parameters. A name is not part of the type of a function.
   So the name of a parameter is now something that callers may use, and changing it can break them. The checker finds all of them.
3. **Fields with a value,** `times: Int = 3`. What a `const` may be, as for parameters: no code runs that nobody sees. It also holds for data that is read, which is where it is worth most: a file of settings from last year does not have the new field. It holds for CSV and for the body of a request.
   A database is the exception. There the SQL says which columns there are, and one that is missing is a mistake in the SQL and no older version of anything. In a form of a page, a box without a tick is not sent at all. If its default were `true`, nobody could ever send `false`, so Bool and lists have no default there.
4. **`type Id = Int;`** is another name and no new type. A type of its own is a `struct` with one field. Calling both the same would make people believe that an `Id` cannot be mixed up with an amount.
5. **Conditions after `let`:** `if let Some(a) = x && a > 2 && let Some(b) = f(a)`. Rust took ten years for it, Swift has it with commas. `||` is refused, because after it nobody knows whether `a` has a value.
6. **`Int?`** for `Option<Int>`, as in C#, Kotlin, Swift and TypeScript. Messages and `tanda builtins` go on saying `Option<Int>`, so there is one name to search for.
7. **A case without its enum,** `Open` for `State::Open`, when the place or the program leaves only one. Patterns had it already. A variable, constant or function of that name goes first, so a new case never changes what a line means that worked before.
8. **`[..xs, 1, ..ys]`** is `xs + [1] + ys`. Records had `..` already.
9. **`x => x + 1` and `(a, b) => a + b`** beside `|x| x + 1`. Two ways for one thing are a cost. It is paid because people who come from TypeScript and C# write it first, and the message that corrected them said exactly what was meant. The documentation goes on with `|x|`.
10. **`fn double(x: Int) -> Int => x * 2;`** for a body with one expression. The type of the result still has to be written, because it is what callers read.
11. **`print(a, b)`,** and `print()` for an empty line. It took one value, and everybody tries two.

## What was not taken

- **`c ? a : b`.** `if c { a } else { b }` has a value, and `?` has two meanings already. The message says what to write.
- **Leaving out the types of parameters.** They are what a reader and the checker begin with.
- **A value that becomes `Some` by itself** where an `Option` is expected. It would be shorter for `f(8)`, but with `Option<Option<Int>>` and with type parameters nobody knows how often. The message has the fix.
- **`null`.** There is none, and `None` says the same.
- **Operators for own types,** `a + b` for two vectors, and patterns for lists. Both are worth it for games and for parsers. They need rules of their own and come as a decision of their own.

## Tried

Each form runs in the machine and in native code with the same output (`crates/cli/tests/binary/cases/shorter.txt`), and the tree that the checker makes is looked at by the second checker (`crates/check/tests/shorter.rs`). The editor knows them: it goes from the name before an argument to the parameter, and renames both.
