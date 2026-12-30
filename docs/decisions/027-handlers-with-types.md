# 027: Handlers with types, guards and forms

**Status: proposed.** Builds on [023](023-imports-annotations-and-services.md) and [025](025-wasm-and-ssr-framework.md).

**Question.** A handler took an `HttpRequest` and gave an `HttpResponse`. Each one read its texts, turned them into numbers, checked the body and wrote the answers for what was wrong. People who come from NestJS expect that an annotation does this. How much of it fits into a language that makes no guesses?

## Decisions

1. **The type and the name of a parameter say where it comes from.** There is no `@Param()`, `@Query()` or `@Body()`: the path names its parts, simple types are single values of an address, and everything else is the body. The checker decides it once, before the server starts, and keeps the result in `hir::Route`.
2. **A slip is an error of the checker.** A handler that takes some parts of its path has to take all of them. So `idd` for `:id` is C023 and not a query that nobody sends.
3. **JSON stays strict, forms do not.** In JSON `"3"` is not a number. A form and the `data-` attributes of a button can only hold texts, so there the type of the field decides. This holds for the body of a form and for what the script of a page sends to an `@action`.
4. **None is 404**, because a handler that looks something up has nothing better to say. Everything else that is not 200 is said by `@status` or by an `HttpResponse`.
5. **A guard is a function with a name.** `@guard("signed_in")` is a text, as all arguments of annotations are, and the checker looks up the function, its type and its effects. A guard runs before the body is read.
6. **An `@action` belongs to the pages of its server.** Browsers say where a request comes from, and one from another site is refused. There is no token to carry around. Who builds an API for others writes `@post`.
7. **A body that is no text is never made into one.** `HttpRequest.body` is a `Str`, so a body that is not UTF-8 is refused with 400, and a handler that wants it takes a `Bytes`. The text of such a route is empty for all who see the request, also when the bytes are text, so that nothing depends on what a visitor sends. A guard that reads it would pass without checking, so the checker refuses every function of the route that reads it or hands the request where the checker cannot follow. A second field of `HttpRequest` would have broken programs that make one.
8. **Without JavaScript an action leads back to its page** (303), which shows what has changed. The address comes from `Referer`, only when its host is this server.

No builtin is new, so the description of the MCP tool stays as long as it was.

## Not decided

- One place for the prefix of many functions, as a class with `@Controller()` is. `@controller` on a `struct` has no meaning yet. It could be the beginning of a file.
- Rules for values, such as a least length. `requires` on a function that makes the struct is close to it.
- Something around a handler, before and after it: times, logs, headers for all answers.
- A description of the API in OpenAPI. The checker knows all types now, so it can be written out.
- Sessions and cookies. `tanda-web` can read and write cookies, and no builtin does.
