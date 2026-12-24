# The website

Astro with Starlight. Static files, no server. English at the root, Spanish under `es/`, the same page names in both.

```sh
npm ci
npm run dev        # http://localhost:4321
npm run build      # writes dist/ and checks every link
npm run examples -- PATH_TO_TANDA   # runs every program of the pages
npm test           # the tools themselves
```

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
| ` ```tanda plan ` | is shown with its diffs | runs `tanda plan` |
| ` ```text output ` right after a program | what it prints | has to be equal |
| ` ```tanda test title="lib/a.tanda" ` | a file with a folder in its title | does what the rest says, and is written before the programs that follow, for `use` |
| ` ```csv title="sales.csv" ` | a file that the programs of the page read | is written before the programs that follow |

- Programs with `exec`, `net` or `env` are only checked, unless `--run-exec` allows programs. The summary says how many.
- A file block and an `output` block after a program run that program again with the new file.
- Files that a page needs and does not show go to `tools/fixtures/PAGE/`. Each page starts with a clean folder, and each program too.
- `del="text"` marks the wrong part of a program.

## What is made by a program

- `src/content/docs/builtins.md` and `es/builtins.md`: `tools/builtins.mjs`, from `crates/core/src` and `src/data/builtins.*.json`. Runs before each build.
- `/llms.txt`, `/llms-full.txt` and `/PAGE.md`: from the pages, during the build.
- `src/data/benchmarks.json`: `python3 tools/benchmarks.py RESULTS.jsonl`, from results of `bench/agents/run.py`. While `runs` is empty the site says that nothing was measured.
- `src/data/speed.json`: `node tools/speed.mjs`, from `bench/speed/results.json`. The state is `none`, `preliminary` or `measured`, and only the last one has numbers and charts. When the English text of a program changes in `run.py`, the tool stops until its Spanish text is there too.
- **Never write a number into these two by hand.**
- `public/social-*.png`: from `tools/social.html`, a picture of 1200 × 630.

## Host it

`SITE_URL` is the address, `https://tandalang.dev` when it is not given, and `BASE_PATH` the folder (`/tanda`), when there is one.

- **Vercel**: root directory `site`, and allow files outside of it, because the builtins come from `crates/`.
- **GitHub Pages**: `SITE_URL=https://NAME.github.io BASE_PATH=/REPO npm run build`, then publish `dist/`.
