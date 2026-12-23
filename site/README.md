# The website

Astro with Starlight. Static files, no server. English at the root, Spanish under `es/`, the same page names in both.

```sh
npm ci
npm run dev        # http://localhost:4321
npm run build      # writes dist/ and checks every link
npm run examples -- PATH_TO_AIL   # runs every program of the pages
```

## Write a page

Pages are in `src/content/docs/` and `src/content/docs/es/`. The order is in `src/sidebar.mjs`; a page that is not there yet is left out with a warning.
Links start at the root, `/types/` in English and `/es/types/` in Spanish. The build puts a base path in front.

The name of the language comes from `src/brand.mjs`. In texts it is always written `AI Lang`, and `node tools/rename.mjs "New Name" [command]` changes all of them.

| Block | Meaning | `npm run examples` |
|---|---|---|
| ` ```ail ` | a complete program | runs it, and has to end well |
| ` ```ail fragment ` | a piece that does not stand alone | does not run it |
| ` ```ail error=C020 ` | a program that is refused, or stops with `R...` | has to end with this code. Several: `error=C020,C023` |
| ` ```ail check ` | needs something that is not here, such as a host | only checks it |
| ` ```ail test ` | has `test` declarations | runs `ail test`; with `error=R005` too |
| ` ```ail plan ` | is shown with its diffs | runs `ail plan` |
| ` ```text output ` right after a program | what it prints | has to be equal |
| ` ```csv title="sales.csv" ` | a file that the programs of the page read | is written before the programs that follow |

- Programs with `exec`, `net` or `env` are only checked, unless `--run-exec` allows programs. The summary says how many.
- A file block and an `output` block after a program run that program again with the new file.
- Files that a page needs and does not show go to `tools/fixtures/PAGE/`. Each page starts with a clean folder, and each program too.
- `del="text"` marks the wrong part of a program.

## What is made by a program

- `src/content/docs/builtins.md` and `es/builtins.md`: `tools/builtins.mjs`, from `lang/crates/core/src` and `src/data/builtins.*.json`. Runs before each build.
- `/llms.txt`, `/llms-full.txt` and `/PAGE.md`: from the pages, during the build.
- `src/data/benchmarks.json`: `python3 tools/benchmarks.py RESULTS.jsonl`, from results of `lang/bench/run.py`. **Never write a number into it by hand.** While `runs` is empty
  the site says that nothing was measured.
- `public/social-*.png`: from `tools/social.html`, a picture of 1200 × 630.

## Host it

`SITE_URL` is the address (`https://example.org`), `BASE_PATH` the folder (`/ailang`), when there is one.

- **Vercel**: root directory `site`, and allow files outside of it, because the builtins come from `lang/`. The address is found without `SITE_URL`.
- **GitHub Pages**: `SITE_URL=https://NAME.github.io BASE_PATH=/REPO npm run build`, then publish `dist/`.
