# Is the language worth it?

The claim: with this language an agent finishes real work with **a third of the tokens** that it needs with its normal tools. This folder
measures that, and is made so that the answer can be no.

An agent gets 20 tasks as a person would write them. In the arm `normal` it has its usual tools. In the arm `tanda` it has the same ones and the MCP
server of the language, and nothing tells it to use it. A program looks at the folder and the answer it leaves and says solved or not.

## Run it

Python 3.11 or newer and Git, and nothing else.

```sh
python3 bench/agents/selftest.py                      # the tasks themselves, 10 seconds
python3 bench/agents/selftest.py --tanda PATH           # and their solutions in the language, where there is a solve.tanda
python3 -m unittest discover bench/agents/test        # run.py and report.py with a false agent, 30 seconds
python3 bench/agents/run.py --model NAME --tanda PATH --name first                  # shows the plan, starts nothing
python3 bench/agents/run.py --model NAME --tanda PATH --name smoke --tasks 01 --reps 1 --go   # one task: does everything connect?
python3 bench/agents/run.py --model NAME --tanda PATH --name first --go             # all of it: 120 runs
python3 bench/agents/report.py first
```

**`--go` spends the quota or the money of the account that is signed in.** `--max-usd` and `--max-turns` limit each run. The plan says the most it can cost.

- It can be stopped at any time. The same command goes on where it stopped, and `--reps 5` later adds two rounds to three. It stops by itself after three
  broken runs in a row, for example when there is no quota left.
- Results may not be mixed: another model, agent, limit, task or build of the language needs another `--name`.
- `--tanda-args` has the arguments of the server, `mcp --allow-exec=git,python3,python` when not given, because tasks 18 to 20 need these programs.
- `--arms normal,tanda,tanda-only` adds an arm with no other tools than the language.
- To try a new build against old runs of the normal tools, measure `--arms normal` and `--arms tanda` under two names, and give both to report.py. It is
  cheaper and weaker: the two did not run at the same time.
- `bench/agents/out/` stays out of Git. It has the results, and in `NAME-runs/` all that each agent did.

## The tasks

| | Kind | Trap |
|---|---|---|
| 01 one setting * | look | the same name in another section |
| 02 open notes | look | code of others, names that look like notes |
| 03 missing texts | look | empty texts, texts that only the translation has |
| 04 open routes | look | marks in comments, marks before and after the route |
| 05 one rule * | look | |
| 06 one line * | edit | the same number elsewhere |
| 07 next version * | edit | a dependency with the same version |
| 08 rename function | edit | longer names, an event of the same name, a folder that stays |
| 09 web services | edit | comments, quotes, requests next to limits |
| 10 old files | edit | CRLF, BOM, UTF-16, Windows-1252, no last line end |
| 11 swap arguments | edit | commas in text, calls over several lines, other functions `log` |
| 12 move module | edit | seven ways to import it |
| 13 price update | data | codes such as 00123 and 1E5, names with line breaks |
| 14 sales by country | data | customers 0042 and 42, discounts, unknown customers |
| 15 big numbers | data | beyond 2^53, bookings sent twice |
| 16 log summary | data | 50,000 lines, `840ms` and `1.25s`, 500 that is no status |
| 17 inventory | data | version 1.10, region no, two ports |
| 18 who changed it | run | the same change in another file, author and committer |
| 19 commits in March | run | first and last day, merges, two addresses per person |
| 20 failing tests | run | more cases than the tests show |

In the four with * the normal tools should win. They are there because daily work has many of them.

Each folder has `prompt.txt`, `make.py` (always the same folder), `check.py`, and `solve.py` with a right solution and wrong ones, which agents never see. A new
task needs these and `task.json`; `selftest.py` then tells if its check is any good.

## What is fair about it

- Both arms get the same command line but for the server. Settings of the user, plugins, skills, memories, instruction files and other servers are off, and the
  first event of each run is looked at to be sure. A run where something else was there, or where the server was not, is broken: left out, and done again.
- The arms of a task run one after the other in random order, and whole rounds come first.
- The number that counts is **tokens per solved task**: everything that was spent, also by failed runs, over what was solved. When the agent solves clearly less with
  the language, the verdict is no, however cheap it was.
- All tokens count alike: input, cache writes, cache reads and output, subagents included. As a cache read is cheap and output is not, the report has the same comparison by
  price, and says yes only when both hold.
- The interval comes from drawing tasks and runs again 4,000 times. Yes needs all of it below a third, no needs all of it above. Under 10 tasks with 3 runs there is no verdict.

## What it does not show

- **Other work.** These are 20 made-up tasks in small, clean projects. The interval speaks of tasks like these, not of yours. No task takes hours, needs the web or has a
  person who answers.
- **Long sessions.** Each run starts empty. The guide of the language is paid again in each one, which is hard on it. Output that stays in the context for a long time is
  not seen, which is kind to the normal tools.
- **Other agents and models.** One agent, one model, one version, one system. On Windows the normal tools are others than on Linux.
- **Whether the result is good code.** The check knows right and wrong, not nice.
- **Tokens of runs that hit the time limit** are counted from the messages that arrived, which is too low. The report lists them under "stopped".
- **Price by the clock.** The cache makes a run cheaper when another came just before. The order spreads that over the arms, and does not remove it.
- **Isolation.** The agent may run any command in its copy, as in daily work, and nothing holds it inside. Run this on a machine where that is fine.
