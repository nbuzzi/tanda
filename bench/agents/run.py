"""Runs an agent on every task, with and without the language, and writes down what each run used.

Without --go it only shows what it would do. With --go it spends the quota or the money of whoever is signed in to the agent.
Start it again with the same options and it goes on where it stopped. README.md says how to read the result."""
import argparse
import contextlib
import hashlib
import json
import os
import queue
import random
import shutil
import signal
import stat
import subprocess
import sys
import tempfile
import threading
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

HERE = Path(__file__).resolve().parent
TASKS = HERE / "tasks"
ARMS = ["normal", "tanda", "tanda-only"]
SERVER = "tanda"

# What the agent may use without asking. Nobody is there to answer, so all the rest is refused. The same in each arm.
ALLOWED = "Bash,PowerShell,Read,Edit,Write,Glob,Grep,NotebookEdit,TodoWrite,Agent,Task,ToolSearch"
# The tasks need no network, and an answer from there would be luck.
REFUSED = "WebFetch,WebSearch"
# Of the variables with these beginnings only the ones for signing in go to the agent. The others come from the session that starts this.
DROPPED = ("CLAUDECODE", "CLAUDE_CODE_", "CLAUDE_EFFORT", "CLAUDE_PROJECT", "ANTHROPIC_MODEL", "ANTHROPIC_DEFAULT_", "ANTHROPIC_SMALL_",
           "MAX_THINKING_TOKENS")
KEPT = ("CLAUDE_CODE_OAUTH_TOKEN", "CLAUDE_CODE_USE_", "CLAUDE_CODE_SKIP_", "CLAUDE_CODE_GIT_BASH_PATH")
SETTINGS = {
    "CLAUDE_CODE_DISABLE_AUTO_MEMORY": "1",  # what other sessions remembered
    "CLAUDE_CODE_DISABLE_CLAUDE_MDS": "1",  # instructions in folders above the work folder
    "ENABLE_CLAUDEAI_MCP_SERVERS": "false",  # connectors of the account
    "MCP_CONNECTION_NONBLOCKING": "false",  # the first turn waits for the server
    "DISABLE_AUTOUPDATER": "1",  # one version from the first to the last run
}


class Stop(Exception):
    """The measurement cannot start or go on. The text says why."""


def program(path):
    """The start of a command line. A .py file runs with this Python, so that tests can stand in for the real programs."""
    if path.endswith(".py"):
        return [sys.executable, str(Path(path).resolve())]
    found = shutil.which(path)
    if not found:
        raise Stop(f"{path} is not a program that can be started")
    return [str(Path(found).resolve())]


# The plan

def plan(tasks, arms, reps, seed):
    """Whole rounds, so that a measurement that stops early is still balanced. The arms of one task run close to each other, in a
    random order, so that neither gets the better hours or the warmer cache."""
    rng = random.Random(seed)
    runs = []
    for rep in range(1, reps + 1):
        for task in rng.sample(tasks, len(tasks)):
            runs += [(task, arm, rep) for arm in rng.sample(arms, len(arms))]
    return runs


def fingerprint(paths):
    total = hashlib.sha256()
    for path in paths:
        total.update(path.relative_to(HERE).as_posix().encode() + path.read_bytes().replace(b"\r\n", b"\n"))
    return total.hexdigest()[:16]


def read_results(file):
    """The configuration and the rows of a results file. A last line that was cut off by an interruption is dropped, also in the file."""
    if not file.exists():
        return None, []
    data = file.read_bytes()
    whole = data[:data.rfind(b"\n") + 1]
    if whole != data:
        file.write_bytes(whole)
    lines = [json.loads(line) for line in whole.decode("utf-8").splitlines()]
    if not lines:
        return None, []
    return lines[0]["config"], lines[1:]


# The server

def ask_server(command):
    """Talks to the MCP server as an agent does and gives back its version and the names of its tools. Costs nothing."""
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as folder:
        process = subprocess.Popen(command, cwd=folder, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL)
        lines = queue.Queue()

        def listen():
            with contextlib.suppress(ValueError):  # closed below
                for line in process.stdout:
                    lines.put(line)
            lines.put(b"")

        threading.Thread(target=listen, daemon=True).start()

        def ask(number, method, params):
            message = {"jsonrpc": "2.0", "method": method, "params": params, **({"id": number} if number else {})}
            process.stdin.write(json.dumps(message).encode() + b"\n")
            process.stdin.flush()
            while number:
                line = lines.get(timeout=20)
                if not line:
                    raise Stop("the MCP server ended without an answer")
                answer = json.loads(line)
                if answer.get("id") == number:
                    if "result" not in answer:
                        raise Stop(f"the MCP server refused {method}: {answer.get('error')}")
                    return answer["result"]

        try:
            hello = ask(1, "initialize", {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "bench", "version": "1"}})
            ask(None, "notifications/initialized", {})
            tools = [tool["name"] for tool in ask(2, "tools/list", {})["tools"]]
        except (queue.Empty, OSError, ValueError, KeyError) as error:
            raise Stop(f"the MCP server does not answer as it should: {type(error).__name__} {error}") from None
        finally:
            process.kill()
            process.wait()
            process.stdout.close()
            with contextlib.suppress(OSError):  # it may have ended before it read everything
                process.stdin.close()
    if not tools:
        raise Stop("the MCP server has no tools")
    return str(hello.get("serverInfo", {}).get("version", "?")), tools


# One run

def command_line(options, arm, servers_file):
    """The arms differ in the servers, and `tanda-only` in having no other tools. In nothing else."""
    allowed = ALLOWED if arm == "normal" else f"{ALLOWED},mcp__{SERVER}"
    return [
        *program(options.agent), "-p",
        "--output-format", "stream-json", "--verbose",
        "--model", options.model,
        *(["--effort", options.effort] if options.effort else []),
        "--setting-sources", "project",  # the project is new and has none
        "--strict-mcp-config", "--mcp-config", str(servers_file),
        "--disable-slash-commands", "--no-chrome", "--no-session-persistence",
        "--exclude-dynamic-system-prompt-sections",
        "--permission-mode", "dontAsk", "--allowedTools", allowed, "--disallowedTools", REFUSED,
        "--max-turns", str(options.max_turns), "--max-budget-usd", str(options.max_usd),
        *(["--tools", ""] if arm == "tanda-only" else []),
    ]


def environment():
    kept = {name: value for name, value in os.environ.items() if not name.startswith(DROPPED) or name.startswith(KEPT)}
    return {**kept, **SETTINGS}


def kill(process):
    """Ends a program and everything it started. On Windows what it started can only be found while it runs."""
    if os.name != "nt":
        try:
            os.killpg(process.pid, signal.SIGKILL)
        except (ProcessLookupError, PermissionError):
            pass  # nothing is left of it
    elif process.poll() is None:
        subprocess.run(["taskkill", "/F", "/T", "/PID", str(process.pid)], capture_output=True)
    process.wait()


def read_events(file):
    """The events of an agent, one JSON object per line. Other lines are not events."""
    events = []
    for line in file.read_text(encoding="utf-8", errors="replace").splitlines():
        try:
            event = json.loads(line)
        except ValueError:
            continue
        if isinstance(event, dict):
            events.append(event)
    return events


def tokens_of(result, events):
    """Tokens of every model that worked on it, subagents too. Without a final result, the sum over the messages that arrived, which
    is less than what was used."""
    models = (result or {}).get("modelUsage") or {}
    if models:
        names = {"input": "inputTokens", "cache_write": "cacheCreationInputTokens", "cache_read": "cacheReadInputTokens", "output": "outputTokens"}
        return {ours: sum(use.get(theirs) or 0 for use in models.values()) for ours, theirs in names.items()}, "models"
    names = {"input": "input_tokens", "cache_write": "cache_creation_input_tokens", "cache_read": "cache_read_input_tokens", "output": "output_tokens"}
    if result and result.get("usage"):
        uses, source = [result["usage"]], "main"
    else:
        # One message arrives in several events with the same id. The last one counts.
        uses, source = {event["message"].get("id"): event["message"].get("usage") or {}
                        for event in events if event.get("type") == "assistant"}.values(), "events"
    return {ours: sum(use.get(theirs) or 0 for use in uses) for ours, theirs in names.items()}, source


def leaks(init, arm):
    """Why this run is not the arm that it should be, or nothing."""
    servers = {server["name"]: server.get("status") for server in init.get("mcp_servers", [])}
    wanted = set() if arm == "normal" else {SERVER}
    if servers.keys() - wanted:
        return f"other MCP servers were there: {', '.join(sorted(servers.keys() - wanted))}"
    if wanted - servers.keys() or any(status not in ("connected", "pending") for status in servers.values()):
        return f"the MCP server was not connected: {servers.get(SERVER, 'missing')}"
    plugins = [plugin.get("name", "?") for plugin in init.get("plugins", []) if not str(plugin.get("source", "")).endswith("@builtin")]
    if plugins:
        return f"plugins were there: {', '.join(plugins)}"
    return None


def content(event):
    """The blocks of a message."""
    blocks = (event.get("message") or {}).get("content")
    return [block for block in blocks if isinstance(block, dict)] if isinstance(blocks, list) else []


def judge(events, arm, ended, stderr):
    """What the events say about a run. `ended` is an exit code, or None after a timeout. A row with `broken` says nothing about the
    language or the agent: it is left out of the report, and done again the next time."""
    init = next((event for event in events if event.get("type") == "system" and event.get("subtype") == "init"), None)
    result = next((event for event in reversed(events) if event.get("type") == "result"), None)
    calls = {block.get("id"): block.get("name") for event in events if event.get("type") == "assistant"
             for block in content(event) if block.get("type") == "tool_use"}
    tools = {}
    for name in calls.values():
        tools[name] = tools.get(name, 0) + 1
    tokens, source = tokens_of(result, events)
    row = {
        "tokens": tokens, "tokens_from": source,
        "cost": (result or {}).get("total_cost_usd"),
        "turns": (result or {}).get("num_turns"),
        "tools": tools,
        "tool_errors": sum(1 for event in events if event.get("type") == "user" for block in content(event) if block.get("is_error")),
        "refused": len((result or {}).get("permission_denials") or []),
        "models": sorted((result or {}).get("modelUsage") or {}),
        "agent_version": (init or {}).get("claude_code_version"),
        "server": next((server.get("status") for server in (init or {}).get("mcp_servers", []) if server["name"] == SERVER), None),
    }
    kind = (result or {}).get("subtype")
    if not init:
        row["broken"] = f"the agent did not start: {stderr.strip()[-300:] or f'exit {ended}'}"
    elif leaks(init, arm):
        row["broken"] = leaks(init, arm)
    elif ended is None and not result:
        row["error"] = "timeout"
    elif not result:
        row["broken"] = f"the agent ended without a result: {stderr.strip()[-300:] or f'exit {ended}'}"
    elif kind in ("error_max_turns", "error_max_budget_usd"):
        row["error"] = kind
    elif kind != "success" or result.get("is_error"):
        row["broken"] = f"the agent reported an error: {kind}, {str(result.get('result') or result.get('errors') or '')[:300]}"
    row["answer"] = str((result or {}).get("result") or "")
    return row


def remove(folder):
    """Deletes a folder. Git makes its files read-only, which stops Windows."""
    def again(action, path, _):
        try:
            os.chmod(path, stat.S_IWRITE)
            action(path)
        except OSError:
            pass  # a program of the agent may still hold it, and the system clears its temporary folder

    shutil.rmtree(folder, **({"onexc": again} if sys.version_info >= (3, 12) else {"onerror": again}))


class Bench:
    def __init__(self, options, server, file):
        self.options, self.server, self.file = options, server, file
        self.lock = threading.Lock()
        self.running = set()
        self.stopped = None
        self.broken_in_a_row = 0
        self.done = 0

    def halt(self, reason):
        with self.lock:
            self.stopped = self.stopped or reason
            running = list(self.running)
        for process in running:
            kill(process)

    def start(self, task, arm, work, transcript):
        """Runs the agent in a new copy of the task. Gives back the exit code, or None after a timeout, and the seconds."""
        project, servers = work / "project", work / "servers.json"
        subprocess.run([sys.executable, "-B", str(TASKS / task / "make.py"), str(project)], check=True, capture_output=True, timeout=120)
        config = {} if arm == "normal" else {SERVER: {"type": "stdio", "command": self.server[0], "args": self.server[1:]}}
        servers.write_text(json.dumps({"mcpServers": config}), encoding="utf-8")
        with open(TASKS / task / "prompt.txt", "rb") as prompt, open(transcript, "wb") as out, open(work / "stderr.txt", "wb") as err:
            begin = time.monotonic()
            with self.lock:
                if self.stopped:
                    raise Stop(self.stopped)
                process = subprocess.Popen(command_line(self.options, arm, servers), cwd=project, env=environment(),
                                           stdin=prompt, stdout=out, stderr=err, start_new_session=os.name != "nt")
                self.running.add(process)
            try:
                code = process.wait(self.options.timeout)
            except subprocess.TimeoutExpired:
                code = None
            finally:
                seconds = time.monotonic() - begin
                kill(process)  # also what it left running
                with self.lock:
                    self.running.discard(process)
        return code, seconds

    def check(self, task, work, row):
        """Says in the row if the task was solved."""
        answer = work / "answer.txt"
        answer.write_text(row["answer"], encoding="utf-8")
        try:
            done = subprocess.run([sys.executable, "-B", str(TASKS / task / "check.py"), str(work / "project"), str(answer)],
                                  capture_output=True, timeout=300)
            code, said = done.returncode, (done.stdout + done.stderr).decode("utf-8", "replace").strip()
        except subprocess.TimeoutExpired:
            code, said = 2, "it took too long"
        if code not in (0, 1):
            row["broken"] = f"the check broke: {said[-300:]}"
        row["success"] = code == 0 and "error" not in row
        row["reason"] = row.get("error") or said[:300]

    def one(self, run):
        task, arm, rep = run
        if self.stopped:
            return
        # The name of the folder must not tell the agent what is measured.
        work = Path(tempfile.mkdtemp(prefix="work-", dir=self.options.work))
        transcript = self.file.parent / f"{self.file.stem}-runs" / f"{task}-{arm}-{rep}.jsonl"
        try:
            code, seconds = self.start(task, arm, work, transcript)
            if self.stopped:
                return  # killed, not ended
            row = judge(read_events(transcript), arm, code, (work / "stderr.txt").read_text(encoding="utf-8", errors="replace"))
            if "broken" not in row:
                self.check(task, work, row)
        except Stop:
            return
        finally:
            if not self.options.keep:
                remove(work)
        row = {"task": task, "arm": arm, "rep": rep, "when": int(time.time()), "seconds": round(seconds, 1), **row, "answer": row["answer"][:2000]}
        self.write(row)

    def write(self, row):
        with self.lock:
            with open(self.file, "a", encoding="utf-8", newline="\n") as out:
                out.write(json.dumps(row, ensure_ascii=False) + "\n")
            self.done += 1
            self.broken_in_a_row = self.broken_in_a_row + 1 if "broken" in row else 0
            too_many = self.broken_in_a_row >= self.options.stop_after
        state = "BROKEN" if "broken" in row else "solved" if row["success"] else "failed"
        print(f"{self.done:4} {state} {row['task']} {row['arm']} {row['rep']}: {sum(row['tokens'].values())} tokens, "
              f"{row['seconds']:.0f} s {row.get('broken') or row.get('reason', '')}"[:200], flush=True)
        if too_many:
            self.halt(f"{self.broken_in_a_row} runs in a row were broken, the last one: {row['broken']}")


# The command

def arguments(argv):
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--go", action="store_true", help="start; without it nothing is spent")
    parser.add_argument("--model", required=True, help="full name of the model, the same for every arm")
    parser.add_argument("--effort", help="effort level of the agent")
    parser.add_argument("--name", default="results", help="results go to bench/out/NAME.jsonl")
    parser.add_argument("--arms", default="normal,tanda", help="some of " + ",".join(ARMS))
    parser.add_argument("--tasks", default="", help="beginnings of names, such as 01,08; all when not given")
    parser.add_argument("--reps", type=int, default=3, help="runs per task and arm")
    parser.add_argument("--parallel", type=int, default=2, metavar="N")
    parser.add_argument("--seed", type=int, default=1, help="of the order")
    parser.add_argument("--tanda", default="tanda", help="the program that has the MCP server")
    parser.add_argument("--tanda-args", default="mcp --allow-exec=git,python3,python",
                        help="its arguments; some tasks need Git and Python")
    parser.add_argument("--agent", default="claude", help="the agent's program")
    parser.add_argument("--timeout", type=float, default=900, help="seconds per run")
    parser.add_argument("--max-turns", type=int, default=80)
    parser.add_argument("--max-usd", type=float, default=3, help="per run")
    parser.add_argument("--stop-after", type=int, default=3, help="broken runs in a row, for example without quota")
    parser.add_argument("--work", default=tempfile.gettempdir(), help="where the copies are made, outside of any repository")
    parser.add_argument("--out", default=str(HERE / "out"))
    parser.add_argument("--keep", action="store_true", help="keep the folders that the agents worked in")
    options = parser.parse_args(argv)
    options.arms = options.arms.split(",")
    names = sorted(task.name for task in TASKS.iterdir() if (task / "make.py").is_file())
    wanted = [part for part in options.tasks.split(",") if part]
    options.tasks = [name for name in names if not wanted or name.startswith(tuple(wanted))]
    if set(options.arms) - set(ARMS) or len(set(options.arms)) != len(options.arms):
        parser.error(f"--arms has to be some of {','.join(ARMS)}")
    if not options.tasks or min(options.reps, options.parallel, options.stop_after) < 1:
        parser.error("there is nothing to run")
    return options


def work_is_apart(work):
    """An agent looks at the folders above its own. None of them may be a repository."""
    work = Path(work).resolve()
    if not work.is_dir():
        raise Stop(f"{work} is not a folder")
    for folder in [work, *work.parents]:
        if (folder / ".git").exists():
            raise Stop(f"{work} is inside of the repository {folder}: choose another folder with --work")


def main(argv=None):
    options = arguments(argv)
    work_is_apart(options.work)
    config = {
        "model": options.model, "effort": options.effort, "timeout": options.timeout, "max_turns": options.max_turns, "max_usd": options.max_usd,
        "tasks": fingerprint([HERE / "taskkit.py", *sorted(path for path in TASKS.rglob("*") if path.is_file() and path.suffix != ".pyc")]),
        "agent": subprocess.run([*program(options.agent), "--version"], capture_output=True, text=True, timeout=60).stdout.strip(),
        "system": sys.platform,
    }
    server = None
    if options.arms != ["normal"]:
        binary = program(options.tanda)
        server = [*binary, *options.tanda_args.split()]
        version, tools = ask_server(server)
        config["tanda"] = {"version": version, "sha256": hashlib.sha256(Path(binary[-1]).read_bytes()).hexdigest()[:16],
                         "args": options.tanda_args}
        print(f"the server answers, version {version}, tools: {', '.join(tools)}")

    file = Path(options.out) / f"{options.name}.jsonl"
    before, rows = read_results(file)
    if before and server is None and "tanda" in before:
        config["tanda"] = before["tanda"]  # more runs of the normal arm alone
    if before and before != config:
        changed = [key for key in sorted(before.keys() | config.keys()) if before.get(key) != config.get(key)]
        raise Stop(f"{file.name} was measured with another {', '.join(changed)}: take another --name, results may not be mixed")
    done = {(row["task"], row["arm"], row["rep"]) for row in rows if "broken" not in row}
    runs = [run for run in plan(options.tasks, options.arms, options.reps, options.seed) if run not in done]
    print(f"{len(options.tasks)} tasks, arms {' and '.join(options.arms)}, {options.reps} runs each: {len(done)} done, {len(runs)} to go, "
          f"{options.parallel} at once, at most {len(runs) * options.max_usd:.0f} USD")
    if not options.go:
        for task, arm, rep in runs[:10]:
            print(f"  {task} {arm} {rep}")
        print("  ..." if len(runs) > 10 else "", "nothing was started; add --go to spend this", sep="\n")
        return 0

    (file.parent / f"{file.stem}-runs").mkdir(parents=True, exist_ok=True)
    if not before:
        file.write_text(json.dumps({"config": config}) + "\n", encoding="utf-8", newline="\n")
    bench = Bench(options, server, file)
    with ThreadPoolExecutor(options.parallel) as pool:
        waiting = [pool.submit(bench.one, run) for run in runs]
        try:
            for each in waiting:
                each.result()
        except BaseException as error:
            bench.halt(f"stopped by {type(error).__name__}")
            raise
    if bench.stopped:
        raise Stop(f"{bench.stopped}\nstart it again with the same options to go on")
    print(f"finished; now: python3 bench/agents/report.py {options.name}")
    return 0


if __name__ == "__main__":
    try:
        sys.exit(main())
    except Stop as reason:
        sys.exit(f"stopped: {reason}")
    except KeyboardInterrupt:
        sys.exit("stopped by hand; start it again with the same options to go on")
