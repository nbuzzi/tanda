# 045: Views, files of HTML with values and logic

**Status: accepted, first part done.** Builds on [025](025-wasm-and-ssr-framework.md) and [027](027-handlers-with-types.md).

**Question.** Pages are built by hand with `el(tag, attrs, children)`. That is checked, but a page of a real site is mostly markup, and nobody who knows HTML can read or change it there. Razor, Vue, Svelte, Astro and Go have files of HTML with logic in them. Which form fits Tanda, and what does the checker know about it?

## What others do

The same list of orders, shortened:

| | A value | A condition and a loop | Types |
|---|---|---|---|
| Razor | `@order.Total` | `@if (x) { <b>..</b> } @foreach (var o in Model.Orders) { }` | `@model`, checked by C# when it is compiled |
| JSX | `{order.total}` | `{x && <b>..</b>}{orders.map(o => <li key={o.id}>..</li>)}` | with TypeScript |
| Svelte | `{order.total}` | `{#if x}..{/if} {#each orders as o}..{/each}` | with TypeScript, by a tool of its own |
| Vue | `{{ order.total }}`, `:href="url"` | `<b v-if="x">`, `<li v-for="o in orders" :key="o.id">` | with TypeScript, by a tool of its own |
| Astro | `{order.total}` | as JSX, over a block of code between `---` | with TypeScript, by a tool of its own |
| Go | `{{.Total}}` | `{{if .X}}..{{end}} {{range .Orders}}..{{end}}` | none: a wrong name fails while the page is made |

What they do with a value that an attacker wrote is where they differ most:

- All of them escape text and attributes.
- **Addresses.** Go replaces `javascript:` in an `href` by `#ZgotmplZ` ([html/template](https://pkg.go.dev/html/template)). Vue escapes the text and leaves the address to the program: its guide says that addresses of users have to be cleaned before they are saved. The page about cross-site scripting of ASP.NET Core does not speak of `javascript:` addresses.
- **Scripts.** Go looks at the JavaScript around the value. Razor writes HTML there, and [its documentation](https://learn.microsoft.com/aspnet/core/security/cross-site-scripting) calls it safest to put the value into a data attribute and read it from there.

## Decisions

1. **The file is `x.tanda.html`, and `use` brings it.** Editors show it as HTML without a plugin, and the ending says that it is no plain HTML.
2. **Values are `{expr}`, logic is `@`.** `{total:.2}` is what an f-string has, and `@if x { }` is Razor's form without its parentheses. The words inside are Tanda: no second language for conditions, as Go and Vue have. JSX was the other candidate. It is an expression inside of the program, so it would have changed the grammar of
   every file, and a condition in it is a trick with `&&`. Svelte's `{#if}{/if}` says the same as `@if` with one more thing to close.
3. **The model is the parameters:** `@view invoice_page(invoice: Invoice, page: Int = 1)`. Razor has one model for each page, and a `ViewBag` without types for the rest. Several parameters need neither.
4. **A view is a function, and nothing after the parser knows more.** `crates/syntax/src/html` turns the file into the tree of a `fn` that appends to a text. So names, types, `match` without a missing case, limits, `tanda test` and `tanda build` hold for it from the first day, and a message has the line and column in the HTML. The
   file is read once, when the program is checked. Making a page only appends texts.
5. **The place of a value decides how it is escaped,** and the parser knows the place. There are ten inner builtins, `html.value` and its relatives, whose names no program can write.
6. **Where no way of writing is safe, no value is accepted:** `onclick`, `srcdoc`, code in `<script>`. Go guesses where a JavaScript string begins, and its rules for template literals changed more than once. JSON in a `<script type="application/json">` does the same work without a guess.
7. **A list of good schemes** for addresses, because a list of bad ones is cheated with `java\nscript:`. A bad address becomes `about:invalid#blocked` and no error: otherwise one visitor could make a page fail for all others.
8. **Components are functions too.** `<Card title="x">` is `card("x", ...)`, whether `card` is a view or a `@component fn`. A layout is a component whose `children` is the whole view, and a section is one more parameter. That is one idea instead of Razor's five (layouts, sections, partial views, view components, tag helpers).
9. **Markup has to be whole.** Every tag is closed in the block where it was opened. HTML allows less, and a `</div>` that is missing is then found by looking at the page.
10. **An `HtmlNode` is no longer read from JSON.** It has markup that is sent as it stands, so a body `{"node": "<script>"}` could have been one.

## What it costs

- Names of parameters are a contract now, for whoever uses a component by its tag.
- `{` and `}` in the text have to be written as values. In exchange, `{{ name }}` from other languages works, because it is a block with a value.
- A string is copied once for each component around it.

## Not decided here

Forms, forged requests, files of a site and the state of a page come next. Streaming, caches and what the browser does with a new part come after that. A component that takes markup with a value (`row: fn(Item) -> HtmlNode`) works with a lambda, `row={|item| item_row(item)}`, and has no form of its own yet.
