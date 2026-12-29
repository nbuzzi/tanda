# How long does a page take on the server?

The same two pages, made by Tanda, React, Preact, Vue, Svelte, Solid and Angular, and by a program for Node.js that joins texts by hand.

`results.json` has the last measurement, and `report.mjs` makes tables from it. The page [Pages from the server](../../site/src/content/docs/ssr.mdx) shows the same numbers.

## Repeat it

Linux with Node.js 24 or newer, npm and Cargo. `npm ci` downloads the frameworks, with the versions of `package-lock.json`.

```sh
cargo build --release
cd bench/ssr
npm ci
npm run build                  # each framework with its own compiler, into dist/
node run.mjs --check           # does everybody make the same page?
node run.mjs                   # measures for some 10 minutes, and writes results.json
node report.mjs                # as tables; with --site, for the website
```

| Option of `run.mjs` | |
| :-- | :-- |
| `--tanda PATH` | another binary |
| `--only tanda,react` | a part of it |
| `--runs 5`, `--serves 3` | processes for each page and framework: those that only make it, and those that serve it |
| `--warm 1.5`, `--seconds 2` | how long each process works before it counts, and how long it counts |
| `--allow-busy` | measures although other programs use more than 10% of the processors, and marks the result |
| `--out FILE` | instead of `results.json` |

## The pages

- `shop`: a shop with 24 cards. Each has a link, a text, a price, a badge with three states, a list of tags and a button.
- `table`: a table with 1,000 rows of four cells, with a link and the same badge.

`data.mjs` makes what they show, always the same, with `&`, `<` and quotes in the names. Each page is built from the same components: page, top, card, row and badge.

`same.mjs` compares the pages as a browser would read them. Only what a framework writes for itself is left out: comments, and attributes with which its script finds things again. If one page differs, nothing is measured.

## How it is measured

- **Making the page.** One process makes the page again and again from data in memory. After the warm-up it counts batches of about 20 ms, and the median of the batches is the result of the process. Of all processes, the report shows the median and the range.
- **Serving it.** The page comes from a server with the data read from a JSON file and parsed for each request. Node.js uses `node:http`, and Tanda its own server. The client is in `run.mjs`, on the same computer, with connections that stay open: first one, then eight.
- **The first page.** From the start of the process to the last byte of the first answer.
- **Memory.** The most that the server had in use, after all requests.
- The order is random in each round, so that a slow minute hits all of them.

## What is not equal

- **Each framework runs in its fastest way that its makers offer for this:** for production, with templates compiled before. React and Preact with `renderToStaticMarkup`, Solid without marks for hydration, Angular without hydration. A site that hydrates needs more: marks in the page, and the data a second time.
- **Tanda is an interpreter** and reads the source at each start. Node.js compiles while it runs, so it needs the warm-up, and Tanda gets the same.
- **Angular makes whole documents** and starts an application for each. The others make a piece of a page. The document around it is a few bytes.
- **Solid is version 1.9,** because the compiler for version 2 was not released when this was written.
- `strings` is no framework. It is there to show what Node.js can do at best.
- **One process each.** Node.js and Tanda can both be started several times behind a proxy.

## What the numbers do not show

- **The browser.** React, Vue, Angular and the others also run there, and Tanda does not: it sends each change as HTML. That is another way to build a page, and not a faster one of the same kind.
- **Frameworks around them.** Next.js, Nuxt and Angular's own server add routes, caches and streaming, and take time for it.
- **Databases,** which take longer than all of this in most applications.
- **Your machine.** One computer, one system.
