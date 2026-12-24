"""Compile Tanda on this Windows PC, in its turn of the queue of all projects.
Use: python ~/tanda-lang/win.py WORKTREE 'COMMAND'      one command line for Git Bash, run inside of WORKTREE
It can wait long for its turn: start it in the background. A turn ends after 15 minutes at the latest, so split work into parts of
10 minutes: first "cargo build" or "cargo test --no-run", then the tests. Only compiling and short tests; no servers, no Docker."""
import os, subprocess, sys
ROOT = os.path.dirname(os.path.abspath(__file__))
if len(sys.argv) != 3 or not os.path.isdir(os.path.join(ROOT, sys.argv[1])):
    sys.exit(__doc__)
if os.path.exists(os.path.join(ROOT, 'HOLD')):
    print('HOLD: nothing of Tanda compiles on this PC now. Use lab.sh.'); sys.exit(75)
import line
mine = line.enter()      # at most two builds of Tanda in the shared queue
bash = 'C:/Program Files/Git/bin/bash.exe'      # never the bash of WSL
env = dict(os.environ, TANDA_TURN='1', CARGO_BUILD_JOBS='4')
code = subprocess.run([sys.executable, 'QUEUE/heavy.py', '--compila', '--timeout', '900', '--', bash, '-c', sys.argv[2]],
    cwd=os.path.join(ROOT, sys.argv[1]), env=env, creationflags=0x4000).returncode      # below normal priority, also for its children
try: os.remove(mine)
except OSError: pass
sys.exit(code)
