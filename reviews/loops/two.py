import subprocess, sys, time, tempfile
for body in ["for i in 0..3000 { xs.push(i); two(xs, if i >= 0 { continue; } else { 1 }); }", "'a: for i in 0..3000 { xs.push(i); loop { two(xs, if i >= 0 { continue 'a; } else { 1 }); } }", "for i in 0..3000 { xs.push(i); two(xs, 1); }", "for i in 0..3000 { xs.push(i); let r = try { two(xs, [0][3]) }; }"]:
    for n in (1000, 100000, 300000):
        f = tempfile.NamedTemporaryFile("w", suffix=".tanda", delete=False); f.write("fn two(a: [Int], b: Int) -> Int { b }\nlet mut xs = (0..%d).map(|x| x); %s print(xs.len());" % (n, body)); f.close()
        t = time.process_time(); s = time.time(); r = subprocess.run([sys.argv[1], f.name, "--seconds", "100"], capture_output=True, text=True); print("RESULT call", n, "%.2fs" % (time.time() - s), (r.stdout + r.stderr)[:90].strip().replace("\n", " | "), "<-", body)
