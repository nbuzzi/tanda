# 035: The way of a request

**Status: accepted for the first checkpoint, which is built. The later ones are a plan.** Builds on [023](023-imports-annotations-and-services.md), [025](025-wasm-and-ssr-framework.md) and [027](027-handlers-with-types.md), and answers what 027 left open: something around a handler, one place for many handlers, and the form of an error.

**Question.** A real server does the same around many handlers: logs, headers, who may do this, one form for all errors, a limit of time. NestJS has middleware, guards, interceptors, pipes and exception filters for it, and ASP.NET Core has middleware and filters. What does Tanda need, in which order does it run, and how much can the checker know before the server starts?

## The way

```text
bytes ─> request                      limits of size and time: 400 413 414 431 501 505    
          │
          ├─ middleware ───────────┐  every request below its path, also one that no route takes
          │   route                │  404 405
          │   guard                │  its own answer
          │   parameters           │  400 415
          │   ├─ interceptor ───┐  │  around the handler
          │   │   handler       │  │
          │   ├─ interceptor <──┘  │  what the handler gave, before it is an answer
          │   filter               │  for whatever went wrong since the last middleware
          ├─ middleware <──────────┘  the answer, always, also after an error
          │
answer <──┘
```

| Part | Written as | It is a |
|---|---|---|
| Middleware | `@middleware("log")` | `fn(HttpRequest, fn(HttpRequest) -> HttpResponse) -> HttpResponse` |
| Guard | `@guard("signed_in")` | `fn(HttpRequest) -> Option<HttpResponse>`, and a `Str` for each text behind its name ([057](057-permissions.md)) |
| Interceptor of data | `@interceptor("envelope")` | `fn(HttpRequest, fn() -> Json) -> Json` |
| Interceptor of answers | `@interceptor("cached")` | `fn(HttpRequest, fn() -> HttpResponse) -> HttpResponse` |
| Filter for what went wrong | `@filter("problem")` | `fn(HttpError, HttpRequest) -> HttpResponse` |
| Filter for an error of the program | `@filter("shop_error")` | `fn(ShopError, HttpRequest) -> HttpResponse` |
| Limits | `@limit("body", "5 MB")`, `@limit("time", "2 s")` | |

```rust
@controller("/")
@middleware("log")
@filter("problem")
struct App {}

@controller("/api/orders")
@guard("signed_in")
@limit("time", "2 s")
struct Orders {}

fn log(req: HttpRequest, next: fn(HttpRequest) -> HttpResponse) -> HttpResponse {
  let start = clock();
  let res = next(req);
  print(f"{req.method} {req.path} {res.status} {clock() - start:.3} s");
  res
}
```

## Decisions

1. **Around is one function and not two.** A middleware gets `next` and gives an answer. What stands before `next(req)` runs before, and what stands after it runs after, with its variables still there. A middleware that does not call `next` has answered. In a language with types it cannot forget to answer, which is the most frequent bug with `next()` in Express: the checker wants an `HttpResponse` on every path.
2. **Everything is named in a text, as `@guard` is.** The checker looks up the function, its type and what it touches. A wrong name, a wrong type and a missing `needs` are found before the server listens.
3. **`@controller("/api")` on a struct is a place, and what stands there holds for every path below it.** `/api` covers `/api` and `/api/users`, and not `/apis`. `@controller("/")` is the whole server. It goes by path and not by which functions say that they belong to it, so a new route below `/admin` has its guard also when nobody thought of it. That is the safe way to be wrong.
4. **The order is written down in one place.** From the outside to the inside: the shortest prefix first, and on one place from top to bottom. The filters go the other way: the nearest one first.
5. **Middleware sees every request, the rest only those that a route takes.** So a log has the 404 too, and a middleware can answer for paths that are no route. It does not see what is no request, such as broken bytes.
6. **An error is an answer before a middleware sees it.** `next` always gives an `HttpResponse`. Middleware never has to think of `try`, and the log of a failed request is written.
7. **Two kinds of errors, and both have a type.** A handler can give `Result<T, E>`: `Ok` is sent as T would be, and `Err` goes to the filter that takes an E. Without one the program is refused: C023. Everything else, from a body that does not fit to a division by zero, is an `HttpError { status, code, message }`. There is no class of exceptions to throw, because `?` already carries a Result out.
8. **A visitor never sees the text of an error of the program.** It can have a path, a query or a piece of data in it. The server prints it, and the visitor gets `{"error": "internal error"}` with 500. A filter gets it in `message` and decides. **Breaking**, because the text was sent until now.
9. **An error takes back what was changed in files, and a value does not.** After an error of the program, the changes since the last `next` are taken back, as `try` does. `Err(e)` is a value, so what was written before it stays: whoever counts failed passwords has to keep the count.
10. **Interceptors of data get what the handler gave, as Json.** They are for the one shape around all answers. On a handler that gives an `HttpResponse` or a page there is no data, and `@interceptor` there is C023. On a place, such a handler is passed over, because a place has handlers of all kinds. The other kind of interceptor goes with every handler.
11. **Each request has limits without asking.** 1 MB of body, 32 KB of headers and 30 s in the program. `@limit` changes the first and the last for a place or a route. The nearest one wins. A program that is still calculating after its time ends with 503, and the next visitor is served.
12. **A guard goes with `@ws` too.** It is asked before the handshake. Middleware does not run around a WebSocket, because there is no answer to give back. A guard on a place protects both.
13. **The route is found before the middleware runs, and stays.** A middleware can pass on a request with other headers, another query or another body. With another method or path it is an error, because half of the way would belong to one address and half to another.

## Next to others

| Tanda | NestJS | ASP.NET Core |
|---|---|---|
| `@middleware` on a place | `consumer.apply(Log).forRoutes(...)`, `app.use` | `app.Use(async (ctx, next) => ...)`, `MapGroup` |
| `@middleware` on a route | not there: `forRoutes` with a path | `AddEndpointFilter` |
| `@guard` | `@UseGuards` | `[Authorize]`, `IAuthorizationFilter` |
| types of parameters | pipes, `ValidationPipe` | model binding, `[ApiController]` |
| `@interceptor` | `@UseInterceptors` | `IActionFilter`, `IResultFilter` |
| `@filter` | `@UseFilters`, `useGlobalFilters` | `IExceptionFilter`, `UseExceptionHandler` |
| `@controller` on a struct | `@Controller` on a class | `[Route]` on a controller, `MapGroup` |
| `HttpError` | `HttpException` | `ProblemDetails` |
| `@limit("time", ...)` | not built in | `AddRequestTimeouts` |
| `web_ask` in a `test` | `supertest` with an app | `WebApplicationFactory` |

What is different on purpose: in both of them these parts are classes that a container makes when the program starts, and a part that is missing or of the wrong kind is found then or at the first request. Here it is C010 or C023 before anything runs. What they have and Tanda does not: metadata that a program invents and reads, and parts that wait for something while other requests go on. One request is served at a time.

## Tests without a port

`web_ask("GET", "/api/orders/1", "", {:})` sends a request through the whole way and gives its `HttpResponse`, with everything but the bytes. No port is opened, so it needs no `needs listen`, works in `tanda test` and in the browser, and takes microseconds.

## Next checkpoints

- **[036](036-services-and-state.md), services and state:** functions that make what a handler asks for by type, once for the server (`@singleton`) or once for each request (`@scoped`), with circles and wrong lifetimes found by the checker. A value that requests share and change together. Cookies, sessions and other sites are in [055](055-protecting-a-web-app.md).
- **037, models:** rules for the values of a struct, OpenAPI from the routes, and a complete example.
- When interfaces come to the language, a service can be asked for by one.
