# 046: Forms that come back, requests of other sites, files of a site, and where state lives

**Status: accepted.** Builds on [027](027-handlers-with-types.md) and [045](045-views.md).

**Question.** A struct as a parameter reads a form, and what does not fit is answered with 400 and JSON. That is right for programs. A person who typed "two" into a field of a form wants the form back, with the other fields as they were and a word beside the wrong one. How does a handler get at that, what keeps other sites from sending forms in the name of a visitor, and what does Tanda say about the state of a page?

## What others do

| | A form that is wrong | Requests of other sites |
|---|---|---|
| Razor Pages | `[BindProperty]` fills a model, `ModelState` has the errors, `asp-validation-for` shows them. The handler has to ask `ModelState.IsValid` itself | A token in each form, compared with a cookie |
| Next.js | An action gets `FormData` and reads it by hand or with a library. `useActionState` brings its answer back into the form | `Origin` compared with `Host` |
| SvelteKit | An action gives `fail(422, {...})`, and the page reads `form` | `Origin` compared with the own address |
| Go | `r.FormValue`, all by hand | `http.CrossOriginProtection`: `Sec-Fetch-Site`, and `Origin` for older browsers |

## Decisions

1. **`Result<New, Form>` as a parameter.** It is what the language has already for "this, or why not", and `match` does not let a handler forget the second case. Razor's `ModelState.IsValid` can be forgotten, and then a half filled model is saved.
2. **`Form` has texts,** not a type for each struct. What was typed may be no number at all, so it cannot be kept in the struct. Two maps are enough for each form, and one component `<Field name="..." form={form}/>` serves all of them. The names of the fields are texts there, and a wrong one shows an empty field: the checker does not see that.
3. **Rules are lines in a function** that adds to `form.errors`. Annotations for fields are a matter of the language and may fill the same `errors` later.
4. **422 and 303, as on every site.** The same handler works without JavaScript. The script of the page accepts 422 as an answer to show, and takes the form out of the whole page by its `id`. A second way to answer, only for the script, would be a second thing to test. It costs some bytes, because the whole page is sent.
5. **No token against forged requests.** `Sec-Fetch-Site` is set by the browser and cannot be changed by a page. All large browsers send it since 2023, and older ones send `Origin` with a POST. A token needs a secret, a session or a cookie, and a line in each form that somebody forgets. Only `same-origin` and `none` are accepted, and not `same-site`: who has one subdomain does not have the others. This is on for `@action` only, because `@post` is for programs of others.
6. **`http_file(folder, path)` is a function and not a setting of the server.** So a guard can stand before it and it has the rights of `read`. It gives the name of the file, and the server reads it as bytes, because a body in Tanda is a text. The name goes in a header with a random mark of the process, so a header that comes from elsewhere can never name a file.
7. **State has no mechanism of its own.** What is true is on the server, what a page shows is in its address, and what is not sent yet is in the fields. An action gives the part again, made from the data. That is what Razor with htmx or Rails with Turbo do. The other way, a copy of the data in the browser as in React, needs code that keeps both the same. For a part that has to react without the server there is WebAssembly.

## What it costs

- An `@action` behind a proxy needs the `Host` of the visitor, for older browsers.
- `Form` is a name that programs cannot use for their own types any more.
- `http_file` reads the file for each request, also when the answer is 304.

## Not decided here

Sessions, files that are sent with a form, and rules as annotations.
