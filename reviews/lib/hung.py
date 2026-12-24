"""A library call that never comes back, its run is cancelled or not, then the client closes stdin: does the server end? python3 hung.py EXE closing|plain"""
import os, sys, time
want = sys.argv.pop()
src = open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "closing.py"), encoding="utf8").read().split('def server(')[0].split('\nprint("')[0]
exec(src)
for k in (["yes", "no"] if want == "closing" else ["no"]):
    for stop in (True, False):
        d = proj(); s = Server(d); a = s.run("needs write, exec\n" + head(closing=k == "yes") + 'write("f", "1"); e_open(1); e_block();'); t = time.time()
        while not os.path.exists(d + "/in.block") and time.time() - t < 20: time.sleep(0.01)
        there = os.path.exists(d + "/in.block")
        if stop: s.p.stdin.write((json.dumps(dict(jsonrpc="2.0", method="notifications/cancelled", params=dict(requestId=a))) + "\n").encode()); s.p.stdin.flush(); time.sleep(5)
        t = time.time(); s.p.stdin.close()
        try: r = f"ends with {s.p.wait(30)} after {time.time() - t:.1f} s"
        except subprocess.TimeoutExpired:
            r = "DOES NOT END in 30 s"; s.p.send_signal(signal.SIGTERM); t = time.time()
            try: r += f"; SIGTERM: ends with {s.p.wait(20)} after {time.time() - t:.1f} s"
            except subprocess.TimeoutExpired: r += "; SIGTERM: DOES NOT END in 20 s"; s.p.kill()
        print(f"   closing {k}, cancelled {stop}, call began {there}: the server {r} | f {get(d, 'f')}", flush=True); shutil.rmtree(d, ignore_errors=True)
shutil.rmtree(made, ignore_errors=True)
