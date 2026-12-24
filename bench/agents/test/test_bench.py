"""Tests run.py and report.py with a false agent, so that nothing is spent. Run it with: python3 -m unittest discover bench/agents/test"""
import contextlib
import io
import json
import os
import random
import re
import signal
import subprocess
import sys
import tempfile
import time
import unittest
from pathlib import Path
from unittest import mock

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent))
sys.dont_write_bytecode = True
import report  # noqa: E402
import run  # noqa: E402


class Running(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory(ignore_cleanup_errors=True)
        self.addCleanup(folder.cleanup)
        self.out, self.work = Path(folder.name, "out"), Path(folder.name, "work")
        self.work.mkdir()

    def start(self, plan=None, *more, env=None, go=True):
        """Runs run.py and gives back what it printed, and why it stopped if it did."""
        args = ["--model", "fake-1", "--agent", str(HERE / "fake_agent.py"), "--tanda", str(HERE / "fake_server.py"), "--tasks", "01,06",
                "--reps", "2", "--parallel", "4", "--out", str(self.out), "--work", str(self.work), *(["--go"] if go else []), *more]
        printed, stopped = io.StringIO(), None
        with mock.patch.dict(os.environ, {"FAKE_PLAN": json.dumps(plan or {}), **(env or {})}), contextlib.redirect_stdout(printed):
            try:
                run.main(args)
            except run.Stop as reason:
                stopped = str(reason)
        return printed.getvalue(), stopped

    def rows(self):
        return run.read_results(self.out / "results.jsonl")[1]

    def events(self, name):
        return run.read_events(self.out / "results-runs" / f"{name}.jsonl")

    def test_nothing_starts_without_go(self):
        printed, stopped = self.start(go=False)
        self.assertIsNone(stopped)
        self.assertIn("8 to go", printed)
        self.assertIn("nothing was started", printed)
        self.assertFalse(self.out.exists())

    def test_records_a_run(self):
        self.start({"tanda": ["solve", 2], "06-one-line normal": ["wrong", 1]})
        rows = {(row["task"], row["arm"], row["rep"]): row for row in self.rows()}
        self.assertEqual(len(rows), 8)
        row = rows["01-one-setting", "tanda", 1]
        self.assertTrue(row["success"])
        # Two models with twice the tokens each
        self.assertEqual(row["tokens"], {"input": 40, "cache_write": 400, "cache_read": 4000, "output": 200})
        self.assertEqual((row["cost"], row["turns"], row["tokens_from"]), (0.02, 3, "models"))
        self.assertEqual(row["tools"], {"mcp__tanda__run": 1, "Read": 1})
        self.assertEqual((row["tool_errors"], row["refused"], row["server"]), (1, 1, "connected"))
        self.assertEqual(rows["01-one-setting", "normal", 1]["tools"], {"Bash": 1, "Read": 1})
        self.assertFalse(rows["06-one-line", "normal", 2]["success"])
        self.assertIn("ports.txt", rows["06-one-line", "normal", 2]["reason"])
        self.assertEqual(list(self.work.iterdir()), [])

    def test_arms_differ_only_in_the_language(self):
        secret = {"CLAUDE_CODE_SOMETHING": "1", "CLAUDECODE": "1", "ANTHROPIC_MODEL": "other", "CLAUDE_CODE_OAUTH_TOKEN": "x"}
        self.start({}, "--reps", "1", "--tasks", "01", "--arms", "normal,tanda,tanda-only", env=secret)
        starts = {arm: self.events(f"01-one-setting-{arm}-1")[0] for arm in run.ARMS}

        def without_paths(arm):
            words = list(starts[arm]["argv"])
            words[words.index("--mcp-config") + 1] = "FILE"
            return words

        self.assertEqual([word.replace(",mcp__tanda", "") for word in without_paths("tanda")], without_paths("normal"))
        self.assertEqual(without_paths("tanda") + ["--tools", ""], without_paths("tanda-only"))
        self.assertEqual(starts["normal"]["servers"], {})
        self.assertEqual(starts["tanda"]["servers"]["tanda"]["args"][-2:], ["mcp", "--allow-exec=git,python3,python"])
        self.assertEqual(starts["normal"]["env"], starts["tanda"]["env"])
        env = starts["normal"]["env"]
        self.assertIn("CLAUDE_CODE_OAUTH_TOKEN", env)
        self.assertFalse({"CLAUDE_CODE_SOMETHING", "CLAUDECODE", "ANTHROPIC_MODEL"} & set(env))
        for arm in run.ARMS:
            # The end of the name is random, so it can have a "01" of its own.
            folder = re.sub(r"work-\w{8}", "work-", starts[arm]["cwd"].removeprefix(str(self.work.resolve())))
            self.assertNotRegex(folder, "tanda|normal|01")
            self.assertIn("--strict-mcp-config", starts[arm]["argv"])

    def test_goes_on_where_it_stopped(self):
        self.start()
        file = self.out / "results.jsonl"
        first = file.read_bytes()
        printed, _ = self.start()
        self.assertIn("8 done, 0 to go", printed)
        self.assertEqual(file.read_bytes(), first)
        file.write_bytes(first[:-20])  # the last line was not written whole
        printed, _ = self.start()
        self.assertIn("7 done, 1 to go", printed)
        self.assertEqual(len({(row["task"], row["arm"], row["rep"]) for row in self.rows()}), 8)
        self.assertEqual(len(self.rows()), 8)
        printed, _ = self.start({}, "--reps", "3")
        self.assertIn("8 done, 4 to go", printed)

    def test_does_not_mix_measurements(self):
        self.start({}, "--reps", "1")
        for more, env, word in [(["--model", "fake-2"], None, "model"), (["--tanda-args", "mcp x"], None, "tanda"), ([], {"FAKE_VERSION": "2"}, "agent"),
                                (["--max-turns", "5"], None, "max_turns")]:
            _, stopped = self.start({}, "--reps", "1", *more, env=env)
            self.assertIn(f"another {word}:", stopped)

    def test_failures_of_the_agent_count(self):
        start = time.monotonic()
        self.start({"01-one-setting": ["hang", 1], "06-one-line normal": ["limit", 1], "06-one-line tanda": ["nothing", 1]}, "--reps", "1", "--timeout", "3")
        self.assertLess(time.monotonic() - start, 60)
        rows = {(row["task"], row["arm"]): row for row in self.rows()}
        self.assertEqual([row["success"] for row in rows.values()], [False] * 4)
        self.assertFalse(any("broken" in row for row in rows.values()))
        hung = rows["01-one-setting", "tanda"]
        # What was seen until then: two messages, the first of them in two events
        self.assertEqual((hung["error"], hung["tokens"]["output"], hung["tokens_from"]), ("timeout", 100, "events"))
        self.assert_ended("01-one-setting-tanda-1")
        self.assertEqual(rows["06-one-line", "normal"]["error"], "error_max_turns")
        self.assertIn("server.py", rows["06-one-line", "tanda"]["reason"])

    def assert_ended(self, name):
        """What the agent started is gone too."""
        pid = next(event["pid"] for event in self.events(name) if event["type"] == "started")
        if os.name != "nt":
            time.sleep(0.5)
            state = subprocess.run(["ps", "-o", "stat=", "-p", str(pid)], capture_output=True, text=True).stdout.strip()
            self.assertIn(state[:1], ("", "Z"))

    @unittest.skipIf(os.name == "nt", "sends the signal of Ctrl-C")
    def test_stops_by_hand(self):
        env = {**os.environ, "FAKE_PLAN": json.dumps({"06-one-line": ["hang", 1]})}
        args = ["--model", "m", "--agent", HERE / "fake_agent.py", "--tanda", HERE / "fake_server.py", "--tasks", "01,06", "--reps", "1", "--parallel", "4",
                "--out", self.out, "--work", self.work, "--go"]
        process = subprocess.Popen([sys.executable, "-B", HERE.parent / "run.py", *args], env=env, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
        transcripts = [self.out / "results-runs" / f"06-one-line-{arm}-1.jsonl" for arm in ("normal", "tanda")]
        end = time.monotonic() + 30
        while time.monotonic() < end and not all(file.exists() and '"pid"' in file.read_text() for file in transcripts):
            time.sleep(0.1)
        time.sleep(1)
        process.send_signal(signal.SIGINT)
        _, words = process.communicate(timeout=20)
        self.assertIn("stopped by hand", words)
        self.assertEqual({row["task"] for row in self.rows()}, {"01-one-setting"})
        self.assertEqual(list(self.work.iterdir()), [])
        for arm in ("normal", "tanda"):
            self.assert_ended(f"06-one-line-{arm}-1")

    def test_a_right_folder_after_a_limit_is_not_a_success(self):
        row = run.judge([{"type": "system", "subtype": "init"}, {"type": "result", "subtype": "error_max_budget_usd", "is_error": True}], "normal", 1, "")
        self.assertEqual(row["error"], "error_max_budget_usd")
        self.assertNotIn("broken", row)

    def test_broken_runs_are_done_again(self):
        for action, words in [("api", "429"), ("crash", "fell over"), ("leak", "other MCP servers were there: mail"), ("plugin", "helper"),
                              ("no-start", "please sign in")]:
            _, stopped = self.start({"*": [action, 1]}, "--name", action, "--parallel", "1")
            self.assertIn("3 runs in a row were broken", stopped, action)
            self.assertIn(words, stopped)
            rows = run.read_results(self.out / f"{action}.jsonl")[1]
            self.assertEqual(len(rows), 3)
            self.assertTrue(all("broken" in row and "success" not in row for row in rows))
        printed, stopped = self.start({}, "--name", "api")
        self.assertIsNone(stopped)
        self.assertIn("0 done, 8 to go", printed)
        config, rows = report.load([self.out / "api.jsonl"])
        self.assertEqual((len(rows), sum("broken" in row for row in rows)), (8, 0))

    def test_an_arm_without_its_server_is_broken(self):
        self.start({"tanda": ["no-server", 1]}, "--stop-after", "99")
        rows = self.rows()
        self.assertEqual({row["arm"] for row in rows if "broken" in row}, {"tanda"})
        self.assertIn("not connected", next(row["broken"] for row in rows if "broken" in row))

    def test_refuses_a_bad_start(self):
        self.assertIn("ended without an answer", self.start({}, "--tanda-args", "mute")[1])
        self.assertIn("not a program", self.start({}, "--tanda", "no-such-program-here")[1])
        (self.work / ".git").mkdir()
        self.assertIn("inside of the repository", self.start()[1])

    def test_the_order_is_fair_and_fixed(self):
        runs = run.plan(["a", "b", "c", "d"], ["normal", "tanda"], 5, 7)
        self.assertEqual(runs, run.plan(["a", "b", "c", "d"], ["normal", "tanda"], 5, 7))
        self.assertNotEqual(runs, run.plan(["a", "b", "c", "d"], ["normal", "tanda"], 5, 8))
        self.assertEqual(len(set(runs)), 40)
        self.assertEqual({rep for _, _, rep in runs[:8]}, {1})
        self.assertTrue(all(a[0] == b[0] for a, b in zip(runs[::2], runs[1::2])))
        self.assertEqual({arm for _, arm, _ in runs[::2]}, {"normal", "tanda"})


def results(scale, tasks=20, reps=3, noise=0.1, success=lambda arm, task, rep: True):
    """Rows as run.py writes them, where the language uses `scale` of the tokens."""
    rng = random.Random(5)
    rows = []
    for task in range(tasks):
        size = rng.uniform(20000, 200000)
        for arm in ["normal", "tanda"]:
            for rep in range(reps):
                used = size * (scale if arm == "tanda" else 1) * rng.uniform(1 - noise, 1 + noise)
                tokens = {"input": int(used * 0.1), "cache_write": int(used * 0.2), "cache_read": int(used * 0.65), "output": int(used * 0.05)}
                solved = success(arm, task, rep)
                rows.append({"task": f"{task:02}-x", "arm": arm, "rep": rep, "success": solved, "reason": "ok" if solved else "no: wrong", "tokens": tokens,
                             "cost": used / 1e6, "turns": 5, "seconds": 9.5, "tools": {"mcp__tanda__run": 1} if arm == "tanda" else {"Bash": 4},
                             "tool_errors": 0, "refused": 0})
    return rows


class Reporting(unittest.TestCase):
    def word(self, rows):
        text = report.report({"model": "m"}, rows)
        return next(line for line in text.splitlines() if line.startswith("**")), text

    def test_verdicts(self):
        for scale, noise, words in [(0.2, 0.1, "**Yes.** The claim holds"), (0.6, 0.1, "**No.** The claim of a third is false, although it does save"),
                                    (1.4, 0.1, "**No.** The claim is false, and the language costs more"), (0.33, 0.3, "**Undecided.**")]:
            line, _ = self.word(results(scale, noise=noise))
            self.assertTrue(line.startswith(words), f"{scale}: {line}")

    def test_too_few_runs(self):
        for rows in [results(0.2, tasks=5), results(0.2, reps=2)]:
            self.assertIn("**Too few runs.** There are too few runs to decide", self.word(rows)[0])

    def test_a_cheap_failure_is_no_saving(self):
        fails = results(0.2, success=lambda arm, task, rep: arm == "normal" or task % 2 == 0)
        line, text = self.word(fails)
        self.assertIn("**No.** The claim does not hold, because the agent solves less", line)
        self.assertIn("never solves 10 tasks", line)
        # Half of the tasks solved with a fifth of the tokens each time: two fifths per solved task
        self.assertAlmostEqual(report.compare(self.pairs(fails), samples=50)["ratios"]["all tokens"][0], 0.4, delta=0.03)
        self.assertIn("## What went wrong", text)
        self.assertIn("never solves 1 task that", self.word(results(0.2, success=lambda arm, task, rep: arm == "normal" or task))[0])

    def pairs(self, rows):
        cells = {}
        for row in rows:
            cells.setdefault((row["task"], row["arm"]), []).append(row)
        return [(cells[task, "normal"], cells[task, "tanda"]) for task in sorted({task for task, _ in cells})]

    def test_cheap_to_count_but_not_to_pay(self):
        rows = results(0.25)
        for row in rows:
            if row["arm"] == "tanda":
                row["tokens"]["output"] += row["tokens"].pop("cache_read") // 2
                row["tokens"]["cache_read"] = 0
        self.assertIn("**Undecided.** The claim holds for the number of tokens but not surely for their price", self.word(rows)[0])

    def test_the_interval_holds_what_is_true(self):
        now, low, high = report.compare(self.pairs(results(0.5, noise=0.3)))["ratios"]["all tokens"]
        self.assertTrue(low < 0.5 < high and low < now < high and high - low < 0.2, (now, low, high))

    def test_nothing_solved_at_all(self):
        for one, words in [("normal", "**No.** "), ("tanda", "**Undecided.** The normal tools solved nothing"), ("nobody", "**Undecided.** ")]:
            line, _ = self.word(results(0.2, success=lambda arm, task, rep: arm == one))
            self.assertTrue(line.startswith(words), line)
            self.assertNotIn("nan", line)

    def test_broken_and_missing_runs(self):
        rows = results(0.2)
        rows[0] = {"task": "00-x", "arm": "normal", "rep": 0, "broken": "the agent reported an error: 429", "tokens": {}}
        rows = [row for row in rows if not (row["task"] == "03-x" and row["arm"] == "tanda")]
        _, text = self.word(rows)
        self.assertIn("1 broken runs are left out (the agent reported an error: 1)", text)
        self.assertIn("only one arm has runs: 03-x", text)
        self.assertIn("| 00-x | ? | 2/2 | 3/3 |", text)
        self.assertIn("nothing to compare", report.report({"model": "m"}, [row for row in rows if row["arm"] == "tanda"]))
        self.assertIn("nothing to compare", report.report({"model": "m"}, []))

    def test_reads_files_together(self):
        with tempfile.TemporaryDirectory() as folder:
            def save(name, config, rows):
                Path(folder, name).write_text("".join(json.dumps(line) + "\n" for line in [{"config": config}, *rows]) + '{"cut', encoding="utf-8")
                return Path(folder, name)

            rows = results(0.2)
            normal = save("a", {"model": "m"}, [row for row in rows if row["arm"] == "normal"])
            tanda = save("b", {"model": "m", "tanda": {"version": "1"}}, [row for row in rows if row["arm"] == "tanda"])
            config, both = report.load([normal, tanda])
            self.assertEqual((len(both), config["tanda"]["version"]), (120, "1"))
            for other in [save("c", {"model": "n"}, []), save("d", {"model": "m", "tanda": {"version": "2"}}, [])]:
                with self.assertRaisesRegex(report.Refused, "measured with another"):
                    report.load([tanda, other])
            with self.assertRaisesRegex(report.Refused, "there twice"):
                report.load([tanda, tanda])


if __name__ == "__main__":
    unittest.main()
