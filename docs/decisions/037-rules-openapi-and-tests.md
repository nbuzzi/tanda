# 037: Rules, OpenAPI and tests of an API

**Status: accepted.** Builds on [027](027-handlers-with-types.md), [035](035-the-way-of-a-request.md), [036](036-services-and-state.md) and [046](046-forms-and-state.md).

**Question.** A type says that `units` is a whole number, and not that somebody has to order at least one. Whoever writes a client wants to know both without reading the program. And a test of a handler wants another database than the real one. NestJS has `class-validator`, `@nestjs/swagger` and `overrideProvider` for this, and ASP.NET Core has data annotations, `AddOpenApi` and `ConfigureTestServices`. What does Tanda need?

## Decisions

1. **A rule stands beside its field,** as an annotation: `@min(1) @max(100) units: Int`. There are six, `@min`, `@max`, `@pattern`, `@filled`, `@email` and `@url`. More are a function away, and each word that is there has to be learned.
2. **The checker knows them.** `@email` before an Int, a pattern that is no regex, a `@min` above the `@max` and a wrong name are errors before the program runs. In both others they show when a request comes, or never.
3. **The same word for a number, a text and a list.** `@min(1)` is a value, a length or a count. The type of the field says which, and JSON Schema gets the right one of its six words.
4. **`@check("dates")` is for what one field cannot say.** The function gets the whole value and gives a map from fields to texts. It runs only when the fields are right, so it may rely on them. It takes no services: whether a name is taken is a question for the database, and between the answer and the `insert` somebody else can take it. A `unique` in the table and a 409 answer it without a gap.
5. **All mistakes at once, with their places.** `{"errors": {"items[2].units": "it is less than 1"}}`. A form can show each beside its field, and a program can look for one. There are never more than 50, and keys of a map that the visitor sent are cut, so a small request does not get a big answer.
6. **422 for rules, 400 for types.** 400 says that nobody could read it, and 422 that it was read and does not fit. It is what `Result<T, Form>` of [046](046-forms-and-state.md) and FastAPI use.
7. **They are not a property of the type.** A program can make a struct that breaks its rules, and reading one from a database does not look at them. The other way, each `User { ... }` could fail, or a row from last year could not be read any more. `mistakes(value)` asks where it matters.
8. **The description is made from the handlers.** Paths, parameters, bodies, answers and rules are in the program already, so `openapi("Shop", "1.0")` writes nothing twice and cannot be out of date. It is a value and no page: the program decides on which path it is and who may see it. A server that shows its description without being asked tells strangers more than its owner knows.
9. **`web_use(value)` replaces a service in a test,** by its type, as everything about services. It is a statement, so a test can begin signed out and go on as somebody. In the program itself it is C023, because a service that changes under a running server is a bug that nobody finds.
10. **Functions that only tests call may use it.** A test of an API has a line or three that all tests begin with, and they belong in a function. The checker knows which functions the program reaches, so it tells them apart without a word for it.

## What it does not do

- **No guards in the description.** Who may ask for a route is in functions, and OpenAPI wants a scheme with a name. Say it in the text of the handler until there is an annotation for it.
- **An `HttpResponse` is only "what the handler gives".** A handler that gives its own type is described in full.
- **No page to try it out.** The tools for that read the JSON.
- **The usual words are English,** as every message of Tanda. A text of your own is one more argument, and a filter for `Form` can translate by the field.
- **`@email` does not say that somebody reads it.** Only a mail does.

## Tried

A list with 35,000 mistakes in 900 KB is answered with 4 KB. Places with keys of 200 KB, a list of 300,000 numbers and patterns that make other engines slow end as they should. The description of `examples/shop` and that of the page about it pass `openapi-spec-validator`, which is not ours. In a browser and with `--native` rules give the same.
