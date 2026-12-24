export const meta = {
  name: 'tanda-website',
  description: 'A much better tandalang.dev: front page, charts against other languages, IDE and VS Code, apps, APIs and games, light and dark',
  phases: [
    { title: 'Base', detail: 'front page, look, charts; programs in more languages' },
    { title: 'Pages', detail: 'pages for apps, APIs, games, IDE, VS Code' },
    { title: 'Critique', detail: 'a stranger uses the site and repairs it' },
  ],
}
const ROOT = '~/tanda-lang'
const COMMON = `
PROJECT. Tanda is a small typed language written in Rust. The website is site/ (Astro, Starlight; English at the root, Spanish in es/; the Spanish is the one of Argentina with "vos"), live at tandalang.dev. Read AGENTS.md, site/README.md, README.md, ROADMAP.md first.
THE OWNER ASKS, in his words: "actualizando la página con más cosas, benchmark, gráficos y comparación contra otros lenguajes, fotos del IDE, decir que es compatible con VS Code, mostrar ejemplos de Windows apps, de API, etc., más pro todo, soportar dark y light mode y tener playground; tiene que quedar mucho mejor todo". New improvements arrive all the time, so what changes must come from data files, not from text in many places.
WHAT IS TRUE TODAY. Say this and nothing better:
- In main and usable: the interpreter, checker, files that change together with undo, HTTP client, programs of several files, extern (libraries of the system), clock, bits and bytes, tests, MCP server.
- Written, being checked, not in main: programs that stay open (save, wait), sockets, windows with input and 2D drawing (no program can use them yet), native code (tanda --native, experimental), "tanda build" (.exe), the IDE for Windows and Linux, the VS Code extension with its language server.
- Just begun: sound, methods and types of one's own, recursive types, more loops. Planned: HTTP server, WebSocket, 3D.
- The repository is private and there is no download yet. No page may send a visitor to a dead link or to a command that cannot work for them; there is one switch in site/src/brand.mjs or beside it for the day when that changes.
So every feature has a state that a visitor sees at once: "works today", "being tested", "planned". Keep these states in ONE data file that all pages read.
HONESTY. Numbers only from files made by tools, with machine, date, versions and conditions beside the chart. Where Tanda loses, the chart shows it as clearly as where it wins. Every program shown as working is run by site/tools/check-examples.mjs. A program for a part that is not in main is marked as such and was run on its branch, or is not shown. No invented users, quotes, logos or stars. Pictures of programs are real pictures.
RULES
- Work only in the worktree named in your task. Small local commits in plain English like the log, each ending with the line "Co-Authored-By: Claude Opus 5.6 <noreply@anthropic.com>". NEVER push, deploy, comment or open a pull request. No local paths, machine names, accounts or private projects in files, commits or pictures.
- Node 22.23.4 or later: npx -y -p node@22.23.4 -- npm run build. At most one headless browser at a time, always closed again; memory here is short. Never use the browser or the mouse of the owner.
- Nothing of Rust compiles on this computer without its turn: python ~/tanda-lang/win.py WORKTREE 'cargo ...' (in the background, at most 10 minutes of work), or on the Linux laboratory: bash ~/tanda-lang/lab.sh WORKTREE 'COMMAND' (code 75: busy, try later; lab.sh --get WORKTREE PATH DEST brings files back). cargo by itself refuses with HOLD; do not work around that. ${ROOT}/tanda/target/release/tanda.exe is a finished build of an older main, good for examples that it knows. No Docker on this computer.
- No rust-looking projects as examples: TypeScript, JSON, CSV, games, APIs. ANIMATION respects reduced motion.
- Your final text is read by a program: say exactly what was run, with what result, what is not finished.
`
const REPORT = { type: 'object', properties: {
  branch: { type: 'string' }, commit: { type: 'string' }, done: { type: 'array', items: { type: 'string' } }, notDone: { type: 'array', items: { type: 'string' } },
  checks: { type: 'array', items: { type: 'object', properties: { command: { type: 'string' }, result: { type: 'string' } }, required: ['command', 'result'] } },
  pictures: { type: 'array', items: { type: 'string' }, description: 'absolute paths of pictures of the finished pages' }, notes: { type: 'string' },
}, required: ['branch', 'commit', 'done', 'notDone', 'checks', 'pictures', 'notes'] }

phase('Base')
const languages = agent(`${COMMON}
YOUR TASK, in ${ROOT}/tanda-bench (branch bench-languages, on main): bench/speed compares Tanda with Python, Node.js and Rust in 14 programs. Add C, Go, C#, Java and Lua (LuaJIT too if it is simple), because people who write games and APIs ask for them. The same work with the same result, written the way a good programmer of that language would, with the usual release options, no tricks that the others do not have; comments say what is special. If JSON or CSV has no usual library in a language, say which one is used, or leave that program out for that language, visibly.
run.py finds which languages are installed and leaves out the others with a word about it, builds in front, never counts building, checks that every output is equal, keeps versions and options in the result. Today it works on Linux only: make it work on Windows 10 and 11 too, because the quiet computer is there (time, processor time and peak memory of the whole process through the system, and the check whether the machine is quiet). report.py and the README follow. Also a longer version of the short computing programs (fib, int_loop, mandelbrot, nbody), so that starting the process does not hide the difference; keep the short ones. And an option that measures "tanda --native" as an entry of its own when the binary has it.
Test everything on the laboratory with the official images (docker run --rm there, at most 2 cpus and 4 GB) and run.py on Windows here with the languages that are installed; install nothing. Both machines are busy, so publish NO times from them: only that outputs agree. Write at the end the exact commands with which another computer can measure.`, { label: 'more languages', phase: 'Base', schema: REPORT })

const base = await agent(`${COMMON}
YOUR TASK, in ${ROOT}/tanda-web (branch web): the base of the new site. A merge of platform-play (the finished playground) into main has been started there and has conflicts in AGENTS.md, CHANGELOG.md, Cargo.toml, site/src/content/docs/status.mdx, site/tools/check-examples.mjs: resolve it, keeping both sides, and commit.
Then:
1. FRONT PAGE, new. Today it speaks only of AI agents that save calls. In five seconds a visitor should get: a small language with types that is quick to write, made for tools, APIs, desktop apps and games, that people and AI agents both write well, where everything is checked before it runs and files change together or not at all. Keep the look that exists (big headings, ledger stripes, the brace that gathers many lines into one, green): it has character. Make it richer: the playground right there with several real examples in tabs, one strong chart of speed, what one can build (tools, APIs, Windows and Linux apps, games) with their states, the IDE and VS Code, safety, the comparison with other languages, a clear next step that works for a visitor today.
2. CHARTS as components, drawn at build time as SVG or HTML without a library, readable by screen readers, in both themes, on a phone: time and memory for each program, and an overview. Data: ${ROOT}/web-data/before-native.json (Linux, quiet, interpreter before native code) and ${ROOT}/web-data/windows.md (Windows, interpreter and experimental native code). Bring both into site/src/data in the form that bench/speed makes, with conditions; more languages (C, Go, C#, Java, Lua) will arrive in the same form, so the components take any number of languages. Say on which program and why Tanda is slower. Whole-process times of a few milliseconds are mostly the start: say so. Load the skill "dataviz" before you draw.
3. The page of benchmarks built from that, instead of a page that says that nothing was measured; tokens stay marked as not measured. A page "Tanda beside other languages": a fair table of what each has and lacks (types, start time, one file, permissions, undo, GUI, threads, libraries), checked fact by fact, also where Tanda is worse.
4. The data file of states and a component for it, the navigation for all pages to come (Build: tools, APIs, desktop apps, games; Tools: IDE, VS Code, playground, command), and light and dark as equals: every component, picture and chart in both, no flash when loading, the choice kept.
Look at pictures of each page in light and dark, on 390, 768 and 1440 px, both languages, and improve them several times. Colors with enough contrast (axe). All checks of the site pass. Leave the paths of the pictures in the report.`, { label: 'front page and charts', phase: 'Base', schema: REPORT })

phase('Pages')
const pages = base && await agent(`${COMMON}
YOUR TASK, in ${ROOT}/tanda-web (branch web), on top of this work: ${JSON.stringify(base)}
Write the pages that are missing, in English and Spanish, with the components, states and look that exist now:
1. APIs and network: calling APIs works today (real examples with the HTTP client, JSON into records, errors, a test with a small local server); a server of one's own on sockets is being tested: branch origin/sockets has the syntax, its programs were run there or are not shown; HTTP server and WebSocket planned.
2. Desktop apps for Windows and Linux: calling the system with extern works today (real examples); windows: origin/window and docs/decisions/011 there, being tested; .exe: branch build-program in ${ROOT}/tanda-build, being tested (read it, do not change it).
3. Games: what exists, what is measured (nbody and the others in native code), what is missing, the way there.
4. Tools and automation: what Tanda is best at today, with several strong programs.
5. IDE: what it does, with real pictures in light and dark. The screen is in ${ROOT}/tanda-platform/editors/ide/ui (dev/ and test/pictures.mjs run it with a prepared project in a headless browser): take good pictures from there, say in the caption that they show the screen of the version in development, and make replacing them one command, because pictures of the finished program follow. Also a picture each for the front page.
6. VS Code: what the extension does (${ROOT}/tanda-platform-vscode/editors/vscode), being tested, not yet in the marketplace. Real pictures of VS Code only if that agent has made some (look, do not start VS Code yourself).
7. Roadmap from the data file of states, and a gallery of examples with a search or filter, where each one that can run in the page opens in the playground.
Then read every existing page as a newcomer: old statements (the language has grown), things said twice, and links between the new and the old pages. Update llms.txt sources. All checks pass, pictures looked at in both themes and on a phone.`, { label: 'pages', phase: 'Pages', schema: REPORT })

phase('Critique')
const final = pages && await agent(`${COMMON}
You did not make this site. Look at it in ${ROOT}/tanda-web (branch web) as three strangers do: a game programmer who is sceptical, an owner of a small company who needs an API and reads Spanish on a phone, and a designer who compares it with the sites of the best known languages. Reports: ${JSON.stringify({ base, pages })}
Go through every page in light and dark, 390 / 768 / 1440 px, by mouse and by keyboard, in both languages, with a slow connection, and with scripts off. Judge: is it clear at once, is it beautiful, is everything true (check each claim, each number against its data file, each state against the branches), does every program run, does the playground survive endless loops and wrong programs, is anything dull, empty, crowded, repeated, or badly translated?
Then repair all of it yourself, the greatest things first, until you would be proud to show it. Lighthouse (or equal measurements) for phone and desktop, axe on every kind of page, size of scripts, broken links, same pages in both languages, headers in vercel.json that let the playground work and nothing more. All checks pass and everything is committed; the last commit says that the site is finished. Pictures of the front page (light, dark, phone), benchmarks, IDE, desktop apps go into the report.`, { label: 'critique', phase: 'Critique', schema: REPORT })
return { base, pages, final, languages: await languages }