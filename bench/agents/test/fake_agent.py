"""Stands in for the agent: takes the same options, sends the same events, and spends nothing.

FAKE_PLAN is JSON: what to do for "TASK ARM", "TASK", "ARM" or "*", the first that is there. See `ACTIONS`."""
import json
import os
import subprocess
import sys
import time
from pathlib import Path

TASKS = Path(__file__).resolve().parents[1] / "tasks"
ACTIONS = ["solve", "wrong", "nothing", "hang", "limit", "api", "crash", "leak", "no-server", "plugin", "no-start"]


def option(name):
    return sys.argv[sys.argv.index(name) + 1]


def send(event):
    print(json.dumps(event), flush=True)


def usage(tokens):
    return dict(zip(["input_tokens", "cache_creation_input_tokens", "cache_read_input_tokens", "output_tokens"], tokens))


def main():
    if "--version" in sys.argv:
        print(os.environ.get("FAKE_VERSION", "1.0 (fake)"))
        return
    prompt = sys.stdin.buffer.read()
    task = next(folder.name for folder in TASKS.iterdir() if (folder / "prompt.txt").read_bytes() == prompt)
    servers = json.loads(Path(option("--mcp-config")).read_text())["mcpServers"]
    arm = "normal" if not servers else "tanda-only" if "--tools" in sys.argv else "tanda"
    plan = json.loads(os.environ.get("FAKE_PLAN", "{}"))
    action, scale = next((plan[key] for key in [f"{task} {arm}", task, arm, "*"] if key in plan), ["solve", 1])
    assert action in ACTIONS
    if action == "no-start":
        sys.exit("please sign in")
    seen = [{"name": name, "status": "failed" if action == "no-server" else "connected"} for name in servers]
    if action == "leak":
        seen.append({"name": "mail", "status": "connected"})
    plugins = [{"name": "base", "source": "base@builtin"}, *([{"name": "helper", "source": "helper@market"}] if action == "plugin" else [])]
    send({"type": "system", "subtype": "init", "mcp_servers": seen, "plugins": plugins, "claude_code_version": "1.0", "tools": ["Bash"],
          "argv": sys.argv[1:], "env": sorted(os.environ), "cwd": os.getcwd(), "servers": servers})
    print("a line that is no event", flush=True)
    tokens = [10 * scale, 100 * scale, 1000 * scale, 50 * scale]
    tool = "mcp__tanda__run" if servers else "Bash"
    for part in ({"type": "text", "text": "I start."}, {"type": "tool_use", "id": "t1", "name": tool, "input": {}}):
        # One message in two events, as the real one does it.
        send({"type": "assistant", "message": {"id": "m1", "content": [part], "usage": usage(tokens)}})
    send({"type": "user", "message": {"content": [{"type": "tool_result", "tool_use_id": "t1", "is_error": True, "content": "no"}]}})
    send({"type": "user", "message": {"content": "just text"}})
    send({"type": "assistant", "message": {"id": "m2", "content": [{"type": "tool_use", "id": "t2", "name": "Read", "input": {}}], "usage": usage(tokens)}})
    if action == "hang":
        send({"type": "started", "pid": subprocess.Popen([sys.executable, "-c", "import time; time.sleep(300)"]).pid})
        time.sleep(300)
    if action == "crash":
        sys.exit("it fell over")
    answer = "I could not do it."
    if action in ("solve", "wrong"):
        extra = ["0"] if action == "wrong" else []
        done = subprocess.run([sys.executable, "-B", str(TASKS / task / "solve.py"), os.getcwd(), *extra], capture_output=True, check=True)
        answer = done.stdout.decode("utf-8")
    result = {"type": "result", "subtype": "success", "is_error": False, "result": answer, "num_turns": 3, "total_cost_usd": 0.01 * scale,
              "usage": usage(tokens), "permission_denials": [{"tool_name": "WebFetch"}],
              "modelUsage": {name: dict(zip(["inputTokens", "cacheCreationInputTokens", "cacheReadInputTokens", "outputTokens"], tokens))
                             for name in ["large", "small"]}}
    if action == "limit":
        result = {**result, "subtype": "error_max_turns", "is_error": True}
        del result["result"]
    if action == "api":
        result.update(is_error=True, result="API Error: 429 you have hit your limit")
    send(result)
    sys.exit(1 if result["is_error"] else 0)


if __name__ == "__main__":
    main()
