# 036: Services and state

**Status: accepted.** Builds on [027](027-handlers-with-types.md), [035](035-the-way-of-a-request.md) and [040](040-databases.md). Waits for interfaces, [030](030-generics-interfaces-and-classes.md), to grow.

**Question.** A handler of a real server needs more than the request: the database, the settings, who the visitor is, a cache. Statements of the program make their variables before `web_serve`, but a handler is a function and does not see them. And because every value in Tanda is copied, two requests could not count together even if it did. What makes such things, how long do they live, and how do requests share a value?

## What others do

| | How a service is made and asked for | When a mistake is found |
|---|---|---|
| NestJS | `@Injectable()` on a class, in the `providers` of a module, asked for in the constructor by its type or a token. Lifetimes: default, `REQUEST`, `TRANSIENT` | when the server starts |
| ASP.NET Core | `builder.Services.AddSingleton/AddScoped/AddTransient`, asked for in the constructor or as a parameter of an endpoint | at the first request that needs it, or at the start in the environment for development. A scoped service inside of a singleton too |
| FastAPI | `Depends(function)` at the parameter. Once for each request | when it runs; the function is named, so there is not much to find |
| Go | no container: `main` makes the values and hands them on | the compiler |

## Decisions

1. **A service is what a function gives.** `@singleton fn db() -> Db { sqlite("shop.db") }` says how it is made, and the parameters of the function are the services that it is made from. There is no container to fill and no module to list it in, and it is a function that a test can call. It works with `struct` as it is today, and with classes when they come.
2. **It is asked for by its type.** A parameter of a handler, a guard, a middleware, an interceptor or a filter whose type a service gives is that service. The name of the parameter says nothing. So the type has to say what it is: a `struct` or `enum` of the program, a `Shared`, or something open such as `Db`. An `Int` or a `Str` is C023: put it into a struct with a name.
3. **Two lifetimes, `@singleton` and `@scoped`.** Once for the server, and once for each request that needs it, whoever asks for it on the way: the guard and the handler get the same one. For a new one each time there is a function already, and it is called. A `@ws` handler gets those that were made when its connection opened.
4. **The checker finds what containers find late.** No service of this type, two of the same type, a circle, and a `@singleton` that is made from something of one request are errors before the program runs: C011 and C023. The last one is the classic bug of ASP.NET Core, where the first visitor stays signed in for everybody.
5. **All singletons are made before the server listens,** in the order that they need each other. One that gives an `Err` ends the program with R007, so a server with a wrong address of its database does not begin to answer with 500. With `web_ask` only those that the request needs are made, so a test of one handler does not open what it does not touch.
6. **A `@scoped` service can refuse the request.** With `Result<User, HttpError>` whoever takes a `User` runs only when there is one, and the `Err` goes the way of all errors in 035. This is the answer to the question that 057 left open: how a handler gets what the guard found out. A handler that takes a `User` needs no guard for it, and cannot forget one.
7. **Services are made before the body is read.** Who may not come in does not hear what is wrong with the body.
8. **A filter takes no service that can fail.** It is asked when something went wrong already.
9. **`Shared<T>` is the one value that is not copied.** `shared(0)` makes a place, and all who have it read and change the same one. The type says so where it stands, in a struct as in a parameter. What `get` gives is a copy as every value, so nobody changes it by accident.
10. **Changing it is one step.** `n.update(|n| n + 1)` reads and writes with nobody between. While the function runs, another change of the same `Shared` is R010, because one of the two would be lost. Whoever writes `s.set(s.get() + 1)` gets what is written there. Today one request runs at a time, so it is right too; the page shows `update`, which stays right when that changes.
11. **For lists and maps there are changes of one item:** `push`, `put`, `find`, `remove`, `update_at`. `update` on a map of 100,000 keys copies it, these do not.
12. **A program with threads gives the same each time.** A `par_map` whose function uses a `Shared` takes one item after the other. A counter that many threads change is faster than nothing, and a list that they fill has another order each time. Tanda prefers the second kind of cheap: one thread, and the same answer.
13. **An error takes nothing back from a `Shared`.** A failed login has to be counted also when the handler fails after it. It is the opposite of files, where a half written change is taken back, and it is why what must be right together belongs into a transaction of the database.

## What it does not do, and what to look at

- **It is memory of one process.** It is empty after a restart, and two servers have two. For more than that there is the database.
- **Whoever chooses the key fills the map.** Counting by address or by name grows with the visitors. A map ends at the limit for values of the program and the change is an error then, but the memory is used. `rate_limit` forgets by itself.
- **Taking `@scoped` away changes what a parameter means.** `fn pay(user: User, order: Order)` without a service for `User` has two bodies and is C023. `fn pay(user: User)` alone would read `User` from the body, which the visitor writes. A type for who is signed in should hold something that JSON cannot, or its service should be in the same file. A stricter rule was looked at: a mark on each parameter, as `[FromServices]`. It costs a word in every handler and is forgotten in the same way.
- **No service by a name,** and none by an interface yet. When interfaces are there, a service that gives a type with the interface `Mail` will be what `Mail` asks for, and two of them will be C011 as two of one type are now.
- **No replacement for tests yet.** `web_ask` uses the services of the program. Putting another one in its place in a `test` belongs to 037.

## Tried

Counted in tests: a singleton is made once and a scoped one once for each request, also with a middleware that changes the request and with an answer from a guard. Refused: circles of one and two, a singleton from a request, two of one type, types without a name, a filter with a service that fails. A server whose service gives an `Err` ends before it opens its port. 5,000 changes from a `par_map` give the same sum and the same order.
