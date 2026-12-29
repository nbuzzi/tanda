# 048: Parts of a page that come later, and parts that are kept

**Status: accepted.** Builds on [045](045-views.md) and [047](047-a-page-that-follows.md).

**Question.** A page is as slow as its slowest part, and a part that is the same for all visitors is made again for each of them. What is the least that helps with both, in a server that runs one handler at a time?

## What others do

| | A part later | A part kept |
|---|---|---|
| React, Next.js | `<Suspense fallback>`: the part follows in the same answer, and a script moves it | Caches with tags for data and for components |
| SvelteKit | A promise in the data of a page, and `{#await}` in the markup | By hand |
| Blazor | `[StreamRendering]` on a component | Output cache |
| Razor | `FlushAsync` sends what is there, in order | `<cache expires-after vary-by>` |
| Go | `Flush`, in order | By hand |

## Decisions

1. **`@later` holds a function back.** A part is a function without parameters, so nothing new was needed in the language: no promise, no `async`. The handler ends first, then the page is sent, then the functions run.
2. **Out of order, behind the page.** Sending in order, as `FlushAsync`, only helps when the slow part is the last one.
3. **Two comments mark the place.** An element would not be allowed in a table or a list. No visitor can write a comment, because `<` is escaped. A `<template>` carries the part, because a table row survives in it.
4. **Without JavaScript the page comes whole.** The server cannot know it, so the page says to such a browser where the whole one is. Then nobody sees "One moment..." for ever.
5. **Other visitors are served between two parts,** and not while one is made. More than that needs handlers that run at the same time, which is a matter of the server and not of pages.
6. **Outside of a page `later` does its work at once.** So a test, an action and a program that writes a page to a file need no other code.
7. **The key of a cache is written by hand.** Next.js kept what `fetch` gave without being asked until version 15, and stopped doing so. Here everything that is kept has a line in the source that says so, and for how long.
8. **Only HTML is kept.** With any type, the same key could give a value of another type. A cache for data belongs to the services of an app.

## What it costs

- The status and the headers are sent before a part is made, so a part cannot become a 404 or a redirect.
- `@cache` with a key that forgets something shows one visitor what belongs to another. No checker finds that, and the page of the site warns about it.

## Not decided here

A cache that several servers share, and one for whole answers.
