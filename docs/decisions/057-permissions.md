# 057: Who may do what

**Status: accepted.** Adds to `@guard` of [027](027-handlers-with-types.md). For roles in a token see [056](056-tokens.md).

**Question.** `@guard("signed_in")` asks one function. An API with ten permissions would need ten functions that differ in one word. Other frameworks have `@Roles("admin")`, `[Authorize(Policy = "...")]` or a file of rules. What does Tanda have?

**Decision.** A guard takes more texts behind its name, and the function gets them behind the request:

```tanda
fn may(req: HttpRequest, what: Str) -> Option<HttpResponse> { ... }

@delete("/orders/:id")
@guard("may", "orders:write")
fn remove_order(id: Int) { ... }
```

- The checker wants as many parameters of type `Str` as there are texts, so a forgotten one is C023 and not an open door.
- Tanda has no idea of a role. The program says in `may` what its roles are, where they come from, and which permissions they have. That is a `match` of five lines, which can be read and tested, and nobody has to learn a second language for rules.
- A handler without a guard is open. A program could forget one. Asking for a guard on all handlers of a file, and naming the open ones, belongs to the middlewares of the backend (035 to 039).
- Whether *this* order belongs to *this* visitor is for the handler, because only it has the order. The guide says so where it shows guards.

**Tried:** the checker refuses a wrong number of texts and a wrong type, and `examples/web_tokens.tanda` runs with two roles.

**Since [035](035-the-way-of-a-request.md)** `@guard` goes with `@ws` too, and on a `struct` with `@controller` for all handlers below its path.

**Since [036](036-services-and-state.md)** a handler gets what the guard found out as a parameter: a `@scoped` service is made once for each request.
