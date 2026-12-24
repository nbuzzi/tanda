"""Single questions, each in a folder of its own. Prints what happened; I compare it with SPEC.md."""
from common import *
import threading
lib()
only = sys.argv[1:]
def case(f):
    if f.__module__ == "cases" or only and f.__name__ not in only: return   # "cases" only when more.py imports it
    d = fresh(lambda d: None); print(f'\n### {f.__name__}: {f.__doc__}')
    try: f(d)
    except Exception as e: print('EXCEPTION', repr(e))
    finally: WIN or subprocess.run(['chmod', '-R', 'u+rwx', d]); shutil.rmtree(d, ignore_errors=True)
def show(p): print(f'  exit {p.returncode} | out: {p.stdout.strip()[:700]!r} | err: {p.stderr.strip()[:500]!r}')
W = 'needs write, exec\n'
O = ['--allow-exec', '--seconds', '0']
def undo(d, **k): p = tanda(d, None, 'undo', **k); show(p); return p
@case
def big_moved(d):
    'a file above 1 MiB is moved, saved, edited, saved; undo twice'
    put(d, 'a', 'A' * 1_100_000)
    show(tanda(d, W + 'rename("a","b"); save(); append("b","x"); save();', *O)); undo(d); undo(d); print('  ', {k: len(v[2]) for k, v in files(tree(d)).items()})
@case
def big_copied(d):
    'the same with copy'
    put(d, 'a', 'A' * 1_100_000)
    show(tanda(d, W + 'copy("a","b"); save(); append("b","x"); save();', *O)); undo(d); undo(d); print('  ', {k: len(v[2]) for k, v in files(tree(d)).items()})
@case
def small_moved(d):
    'control: the same with a small file'
    put(d, 'a', 'A' * 100)
    show(tanda(d, W + 'rename("a","b"); save(); append("b","x"); save();', *O)); undo(d); undo(d); print('  ', brief(tree(d)))
@case
def stuck(d):
    'R010 of save() caught by a try that holds only the save; the file was changed once by someone else'
    put(d, 'state', '0\n')
    show(tanda(d, W + '''write("other",""); save();
for i in 1..=6 { write("state", f"{i}\\n"); write("other", f"{i}\\n"); if i == 2 { exec("true", []); } if i == 3 { }
 match try { save() } { Ok(_) => print(f"{i} saved"), Err(e) => print(f"{i} {e}") }
 if i == 1 { exec("sh", ["-c", "(sleep 0.3; echo user > state) & "]); wait(0.6); } }''', *O)); print('  ', brief(tree(d)))
@case
def in_try(d):
    'the write inside of the try too'
    put(d, 'state', '0\n')
    show(tanda(d, W + '''print(read("state")); exec("true",[]);
let r = read("state"); wait(0.1);
for i in 1..=5 { match try { write("state", f"{i}\\n"); if i == 2 { print("now"); wait(1); } save() } { Ok(_) => print(f"{i} saved"), Err(e) => print(f"{i} {e}") } }''', *O)); 
@case
def outer_try(d):
    'inner try catches the R010, outer try takes the change back, then the next change'
    put(d, 'state', '0\n')
    p = subprocess.Popen([TANDA, *O, '-e', W + '''write("state","1\\n"); save(); wait(1);
let o = try { write("state","2\\n"); print("wrote"); wait(1.5); let i = try { save() }; print(f"{i}"); fail("outer") }; print(f"{o}");
for i in 3..=5 { let r = try { write("state", f"{i}\\n"); save() }; print(f"{i} {r}"); }'''], cwd=d, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    time.sleep(1.8); put(d, 'state', 'user\n'); print('  ', p.communicate()[0].splitlines()); print('  ', brief(tree(d)))
@case
def folder_rights(d):
    'a folder that only the owner may enter is deleted, saved, and undone'
    put(d, 'private/key', 'k\n', 0o600); os.chmod(d + '/private', 0o700); print('  ', brief(tree(d)))
    show(tanda(d, W + 'remove_all("private"); save();', *O)); undo(d); print('  ', brief(tree(d)))
@case
def folder_rights_error(d):
    'the same, and the program fails after an exec (no undo needed: SPEC says nothing has changed)'
    put(d, 'private/key', 'k\n', 0o600); os.chmod(d + '/private', 0o700)
    show(tanda(d, W + 'remove_all("private"); exec("true",[]); fail("x")', *O)); print('  ', brief(tree(d)))
@case
def one_line(d):
    'one line for each file, for the whole run'
    show(tanda(d, W + 'write("a","1\\n"); save(); rename("a","b"); save(); append("b","2\\n"); save(); rename("b","c"); save();', *O)); print('  ', brief(tree(d)))
    put(d, 'k', '1\n'); show(tanda(d, W + 'write("k","2\\n"); save(); write("k","1\\n"); save();', *O))
@case
def clock_back(d):
    'the clock was put back an hour between two runs; undo has to take back the last one'
    show(tanda(d, W + 'write("a","1\\n"); save();', *O))
    e = {'LD_PRELOAD': LIB, 'FP_SHIFT': -3600}
    show(tanda(d, W + 'write("b","1\\n"); save();', *O, env=e)); undo(d); print('  ', brief(tree(d)))
@case
def clock_back_20(d):
    '20 runs, clock back, a run: can it be undone?'
    for i in range(21): tanda(d, W + f'write("a","{i}\\n"); save();', *O)
    e = {'LD_PRELOAD': LIB, 'FP_SHIFT': -3600}
    show(tanda(d, W + 'write("precious","changed\\n"); save(); write("precious","again\\n");', *O, env=e)); print('  ', len(os.listdir(d + '/.tanda/undo')) - 1, 'kept'); undo(d); print('  ', brief(tree(d)))
@case
def fifo(d):
    'a started program puts a pipe in place of a file of ours; save()'
    p = subprocess.Popen([TANDA, *O, '-e', W + 'write("a","1\\n"); exec("sh",["-c","rm a; mkfifo a"]); print("before"); save(); print("after");'], cwd=d, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    time.sleep(3); print('   still runs:', p.poll() is None); p.terminate(); time.sleep(12); print('   12 s after SIGTERM still runs:', p.poll() is None); p.kill(); print('  ', p.communicate())
@case
def twenty(d):
    '25 saves: 20 undone, one by one'
    show(tanda(d, W + 'for i in 1..=25 { write("a", f"{i}\\n"); save(); }', *O)); n = 0
    seen = []
    while True:
        p = tanda(d, None, 'undo')
        if p.returncode: show(p); break
        n += 1; seen.append(open(d + '/a').read().strip())
    print('  ', n, 'undone', seen)
@case
def two_hundred(d):
    'each save replaces 60 MB'
    put(d, 'a', 'x' * 60_000_000)
    show(tanda(d, W + 'let s = read("a"); for i in 1..=6 { write("a", f"{i}" + s); save(); }', *O)); n = 0
    print('  ', subprocess.run(['du', '-sm', d + '/.tanda'], capture_output=True, text=True).stdout.strip())
    while (p := tanda(d, None, 'undo')).returncode == 0: n += 1; print('   now', open(d + '/a').read(2))
    show(p); print('  ', n, 'undone')
@case
def too_large(d):
    'one save replaces more than 200 MB, then a small one'
    for i in range(4): put(d, f'a{i}', 'x' * 60_000_000)
    show(tanda(d, W + 'write("s","1"); save(); for i in 0..4 { write(f"a{i}", "y"); } save(); write("s","2"); save();', *O)); undo(d); undo(d); undo(d)
@case
def errors(d):
    'after an error, twice, nothing, in a test, in a plan'
    show(tanda(d, W + 'save(); save(); write("a","1\\n"); save(); save(); let r = try { write("b","x"); fail("no") }; save(); write("c","1\\n"); fail("end")', *O)); print('  ', brief(tree(d))); undo(d); undo(d); print('  ', brief(tree(d)))
    put(d, 't.tanda', W + 'test "t" { write("q","1\\n"); save(); exec("sh",["-c","cat q > seen"]); write("q","2\\n"); let r = try { write("q","3\\n"); save(); write("q","4\\n"); fail("x") }; assert read("q") == "3\\n"; exec("true",[]); save(); }\ntest "u" { assert !exists("q"); save(); }')
    show(tanda(d, None, 'test', 't.tanda', '--allow-exec')); print('  ', brief(tree(d)))
    show(tanda(d, W + 'write("p","1\\n"); save(); let r = try { write("p","2\\n"); fail("x") }; let s = try { write("p","3\\n"); save(); write("p","4\\n"); fail("x") }; read("p")', '--plan', '--seconds', '0')); print('  ', brief(tree(d)))
def between(name, act):
    def f(d):
        put(d, 'a', '0\n'); put(d, 'd/x', '0\n')
        p = subprocess.Popen([TANDA, *O, '-e', W + '''write("a","1\\n"); write("d/x","1\\n"); save(); print("s"); wait(1);
let r = try { write("a","2\\n"); write("d/x","2\\n"); save() }; print(f"{r}"); let r = try { write("a","3\\n"); save() }; print(f"{r}"); let r = try { write("d/x","3\\n"); save() }; print(f"{r}");'''], cwd=d, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
        p.stdout.readline(); time.sleep(.2); subprocess.run(act, shell=True, cwd=d, check=True); print('  ', p.communicate()[0]); print('  ', brief(tree(d))); undo(d); print('  ', brief(tree(d)))
    f.__name__ = 'between_' + name; f.__doc__ = act; case(f)
for name, act in [('changed', 'echo user > a'), ('deleted', 'rm a'), ('folder', 'rm a; mkdir a; echo in > a/in'), ('link', 'echo target > t; rm a; ln -s t a'), ('folderlink', 'mkdir ../$(basename $PWD)-o; mv d/x ../$(basename $PWD)-o/x; rmdir d; ln -s ../$(basename $PWD)-o d'), ('same', 'cp a z; mv z a'), ('fifo', 'rm a; mkfifo a')]:
    between(name, act)
@case
def undo_while_running(d):
    'undo while a program waits between two saves, then the program goes on'
    p = subprocess.Popen([TANDA, *O, '-e', W + 'write("a","1\\n"); save(); write("a","2\\n"); save(); print("s"); wait(1); let r = try { append("a","3\\n"); save() }; print(f"{r}"); let r = try { append("a","4\\n"); save() }; print(f"{r}");'], cwd=d, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    p.stdout.readline(); undo(d); print('  ', p.communicate()[0]); print('  ', brief(tree(d))); undo(d); undo(d); undo(d); print('  ', brief(tree(d)))
@case
def exec_changes(d):
    'a started program changes our file between saves; then undo'
    show(tanda(d, W + 'write("a","1\\n"); save(); write("a","2\\n"); exec("sh",["-c","echo 3 >> a"]); print(read("a")); save(); append("a","4\\n"); save();', *O)); 
    for i in range(3): undo(d); print('  ', brief(tree(d)))
@case
def crash_after_exec(d):
    'a started program changes our file, and tanda is killed before the save'
    p = subprocess.Popen([TANDA, *O, '-e', W + 'write("a","1\\n"); save(); write("a","2\\n"); exec("sh",["-c","echo 3 >> a"]); print("x"); wait(100);'], cwd=d, stdout=subprocess.PIPE, text=True)
    p.stdout.readline(); p.kill(); p.wait(); undo(d); print('  ', brief(tree(d)))
@case
def many_files(d):
    'more than 10 000 files'
    show(p := tanda(d, W + 'for i in 1..=10050 { write(f"f/{i}", "x\\n"); if i % 3000 == 0 { save(); } }', *O, '--all')); print('  ', len(p.stdout.splitlines()), 'lines;', [l for l in p.stdout.splitlines() if 'note' in l])
@case
def readonly_folder(d):
    'a folder that may not be written, a file that may not, save twice'
    put(d, 'r/x', '0\n'); put(d, 'ro', '0\n', 0o444); os.chmod(d + '/r', 0o555)
    show(tanda(d, W + 'write("ok","1\\n"); let r = try { write("r/x","1\\n"); save() }; print(f"{r}"); let q = try { write("ro","1\\n"); save() }; print(f"{q}"); let z = try { remove("r/x"); save() }; print(f"{z}"); save();', *O)); print('  ', brief(tree(d)))
@case
def outside(d):
    'a save that also writes to an allowed folder outside of the project'
    o = d + '-out'; os.mkdir(o)
    show(tanda(d, W + f'write("a","1\\n"); write("{o}/b","1\\n"); save();', *O, '--allow-write=' + o)); undo(d); print('  ', brief(tree(d)), brief(tree(o))); shutil.rmtree(o)
