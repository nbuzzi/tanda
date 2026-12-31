# The website

Astro with Starlight. Static files, no server. English at the root, Spanish under `es/`, the same page names in both.

```sh
npm ci
npm run dev        # http://localhost:4321
npm run build      # writes dist/ and checks every link
npm run examples -- PATH_TO_TANDA   # runs every program of the pages
npm test           # the tools themselves. Needs tanda.wasm (npm run build) and the command (cargo build -p tanda-cli)
npm run test:page  # the playground in a browser. Needs dist/ and npx playwright-core install chromium-headless-shell
```

`dev` and `build` need Rust too, for the playground: `rustup target add wasm32-unknown-unknown`. Without Rust, see [The playground](#the-playground).

## What is true today

- **`src/brand.mjs` has the switch `open`.** While it is `false` nobody can download Tanda or see the source, so no page sends a visitor there. In a page, `<When open>...</When>` and `<When closed>...</When>` hold what is said in each case, and `<Repo path="tree/main/bench">text</Repo>` is a link only when it is open. On the day that this changes, turn the switch and read the pages again.
- **The showcase of the front page** (`<Proofs>` with a `<Proof>` for each thing) has its programs in the two `index.mdx`, the same in both languages, so that `npm run examples` runs or checks them; `tools/tests/showcase.test.mjs` holds it to that. `<Speeds />` computes its bars from `src/data` while it builds (every file of `src/data/speed`, and every mode of Tanda that a file has), and `<Evidence />` has the list of what is not there yet. Long parts of the front page share their room in `<Tabs>`.
- **The site is dark until a visitor picks another theme** (`components/ThemeProvider.astro`). Colors, glass and glow are variables at the top of `styles/theme.css`.
- **`src/data/features.json` has the state of each part**: `works` (in the main version), `testing` (written, not there yet) or `planned`. Every page takes it from there: `<Features />` with all of them or with `only` some, and `<Builds />`; `<State of="sockets" lang="en" />` shows the sign of one. `<When before="sockets">...</When>` holds what is only true until that part works, and `<When after="sockets">` what is true from then on. Change a state there and nowhere else: a test looks for pages that say one on their own.
- **`src/data/languages.json` has the comparison** with other languages, with the pages it was checked against and the day. Look at them again when a row changes.

The charts are `<Versus of="linux" />` (Tanda beside one language) and `<Speed of="linux" />` (each program). They are drawn by the build, without a library, and have a table for whoever cannot see them.

- **The roadmap** (`<Roadmap state="testing" />`) comes from the same `features.json`. There, `after` names the parts that have to be there first.
- **The gallery** (`/examples/`) has its texts and topics in `src/data/gallery.json`. The programs are those of the pages: ` ```tanda gallery="NAME" ` marks one, in both languages. The build stops when a mark has no text, or a text no mark.
- **The pictures of the IDE** are taken with one command, from the real screen, engine and language server, with an example project. It uses a browser without a window and refuses a picture with a path of your computer in it. What they show is in `src/data/shots.json`:

  ```sh
  IDE=../editors/ide/ui TANDA=PATH_TO_TANDA CHROMIUM=PATH_TO_CHROME npm run pictures
  ```

- **`src/assets/apps`** has pictures of what programs of the pages made. `tools/dialog-picture.py` starts a program on a desktop of Windows that nobody sees, takes the picture of its dialog and presses a button.

## Write a page

Pages are in `src/content/docs/` and `src/content/docs/es/`. The order is in `src/sidebar.mjs`; a page that is not there yet is left out with a warning.
Links start at the root, `/types/` in English and `/es/types/` in Spanish. The build puts a base path in front.

Examples of a project are in TypeScript or in formats such as JSON and CSV, never in Rust, so that nobody takes Tanda for Rust. A program of the landing page has its name, `rename.tanda`, over it.
What the layout says about the project, such as its version and address, is in `src/brand.mjs`.

| Block | Meaning | `npm run examples` |
|---|---|---|
| ` ```tanda ` | a complete program | runs it, and has to end well |
| ` ```tanda fragment ` | a piece that does not stand alone | does not run it |
| ` ```tanda error=C020 ` | a program that is refused, or stops with `R...` | has to end with this code. Several: `error=C020,C023` |
| ` ```tanda check ` | needs something that is not here, such as a host | only checks it |
| ` ```tanda test ` | has `test` declarations | runs `tanda test`; with `error=R005` too |
| ` ```tanda serve="server.mjs" ` | asks a server that the page shows, at `localhost:8787` | starts that file with Node.js at a free port in `PORT`, and runs the program with it |
| ` ```tanda on="windows" ` | calls a library of `windows` or `linux` | runs it with `--allow-lib` on that system, and only checks it on others |
| ` ```tanda branch="sockets" ` | needs a part that is not in the main version | leaves it out. `--branch sockets PATH` runs only these, with a `tanda` built from that branch |
| ` ```tanda gallery="NAME" ` | is in the gallery too | does what the rest says |
| ` ```tanda plan ` | is shown with its diffs | runs `tanda plan` |
| ` ```tanda listens ` | is a server | starts it, with `127.0.0.1:0` as its first argument and `API_TOKEN=demo` and a `TOKEN_KEY`, until the next one or the end of the page |
| ` ```tanda postgres ` | needs a PostgreSQL | runs it with `DATABASE_URL`, when `python3 tools/postgres.py node site/tools/check-examples.mjs ...` has started one; otherwise only checks it |
| ` ```http ask ` after it | a request: the line `POST /path`, headers, an empty line and the body | sends it to that server |
| ` ```http answer ` after that | the answer. Of the headers only those that matter, and `...` at the end when it goes on | status, these headers and the body have to be equal |
| ` ```text output ` right after a program | what it prints | has to be equal |
| ` ```tanda test title="lib/a.tanda" ` | a file with a folder in its title | does what the rest says, and is written before the programs that follow, for `use` |
| ` ```csv title="sales.csv" ` | a file that the programs of the page read | is written before the programs that follow |

- Other programs with `exec`, `net` or `env` are only checked, unless `--run-exec` allows programs. The summary says how many.
- A file block and an `output` block after a program run that program again with the new file.
- Files that a page needs and does not show go to `tools/fixtures/PAGE/`. Each page starts with a clean folder, and each program too.
- `del="text"` marks the wrong part of a program.

Under each complete program that a browser can run, the build puts the link "Try it", which opens it in the playground with the files of the page.

## The playground

`/playground/` runs the language in the browser. Nothing is loaded from another server, and no program goes to one.

| File | What it does |
|---|---|
| `crates/playground` | The language as WebAssembly: a request in JSON goes in, an answer comes out. Its files are in memory |
| `tools/wasm.mjs` | Builds it, and writes its size: raw, with gzip and with brotli |
| `src/playground/engine.mjs` | The door to it. The page, the tests and `tools/tanda-web.mjs` use the same one |
| `src/playground/worker.mjs`, `runner.mjs` | A worker runs the programs, and is ended and started again when one takes too long |
| `src/playground/page.mjs`, `editor.mjs`, `words.mjs`, `project.mjs` | The page, the text field, the texts in both languages, and projects inside of an address |
| `grammar/tanda-html.tmLanguage.json` | Colors of views, for the pages and VS Code |
| `src/playground/colors.mjs` | Colors from `grammar/tanda.tmLanguage.json`, the same as in the listings |
| `src/lib/examples.mjs` | The examples: programs of the pages, so that they are tested with them |

`tools/tests/wasm.test.mjs` runs every program of the pages, the cases of the command and random changes of files with WebAssembly and with the command, and compares. Then it tries to break it. To run the examples of the pages
with WebAssembly alone: `node tools/check-examples.mjs tools/tanda-web.mjs`. `PICTURES=FOLDER npm run test:page` leaves pictures of the page to look at, and `CHROMIUM` is the browser to use when Playwright has none.

**`tanda.wasm` is not in Git.** It would be megabytes of binary with each change of the language, and a conflict for everybody who works at the same time. It is built before the site, so it is always of the same version as the pages.
A host without Rust has three ways:

1. Build somewhere else and publish `dist/`. `site.yml` does this for GitHub Pages; for Vercel it is `vercel build` and `vercel deploy --prebuilt` in a place with Rust.
2. Install Rust in the build of the host: `curl -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal --target wasm32-unknown-unknown` before `npm ci`, and `. "$HOME/.cargo/env"` before `npm run build`. Not tried yet on Vercel.
3. Bring `src/playground/tanda.wasm` and `tanda.wasm.sources` from another computer. The second file says from which sources it was built, and the build stops when they are not the ones that are here.

### Content policy

The build writes a policy into each page (`src/lib/csp.mjs`): scripts only from the site itself or named by their hash. When a page gets an inline script, there is nothing to do. `wasm-unsafe-eval` is there for the search. The
playground needs it only in its worker, whose policy is the one that the host sends with that file. A host that sends a policy in its headers needs `script-src 'self' 'wasm-unsafe-eval'` and `connect-src 'self'` for `/_astro/worker-*.js`.
What cannot be written into a page, such as `frame-ancestors`, is in the headers of `vercel.json`, with the policy of the worker and how long files with a hash are kept. The tests of the pages send the same headers.

## What is made by a program

- `/playground/programs/PAGE.json`: the programs of each page with their files, for "Try it".

- `src/content/docs/builtins.md` and `es/builtins.md`: `tools/builtins.mjs`, from `crates/core/src` and `src/data/builtins.*.json`. Runs before each build.
- `/llms.txt`, `/llms-full.txt` and `/PAGE.md`: from the pages, during the build.
- `src/data/benchmarks.json`: `python3 tools/benchmarks.py RESULTS.jsonl`, from results of `bench/agents/run.py`. While `runs` is empty the site says that nothing was measured.
- `src/data/speed/NAME.json`: `node tools/speed.mjs RESULTS NAME`, from the `results.json` of `bench/speed/run.py`, or from a table in Markdown that was made by hand and says so. One file for each machine; `linux` and `windows` are there. It has any number of languages. The tool stops when the date, the machine, a version or a text in one of the languages is missing.
- **Never write a number into these by hand.** What people write is beside them: `src/data/programs.json` has the text of each program in both languages, and why Tanda is slower where it is.
- `public/social-*.png`: from `tools/social.html`, a picture of 1200 × 630.

## Host it

`SITE_URL` is the address, `https://tandalang.dev` when it is not given, and `BASE_PATH` the folder (`/tanda`), when there is one.

- **Vercel**: root directory `site`, and allow files outside of it, because the builtins and the playground come from `crates/`. Its computers may have no Rust: see [The playground](#the-playground).
- **GitHub Pages**: `SITE_URL=https://NAME.github.io BASE_PATH=/REPO npm run build`, then publish `dist/`.
