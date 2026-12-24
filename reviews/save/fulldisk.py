"""A disk that is really full, as a small tmpfs in a container of its own: saves, kills and undo there."""
from common import *
from container import image
import uuid
IMAGE = image()
# Everything runs in one sh inside of the container. /w is the small disk. $K is the room that is left, in KB.
HEAD = r'''
T="/tanda --seconds 0"; w="needs write
"
setup() { cd /; rm -rf /w/* /w/.tanda /w/.t* 2>/dev/null; cd /w; head -c 300000 /dev/zero | tr '\0' A > a; head -c 300000 /dev/zero | tr '\0' B > b; echo c0 > c; mkdir d; echo one > d/one; sum=$(state); }
state() { (find . -path ./.tanda -prune -o -name '.tanda-tmp-*' -prune -o -type f -print | sort | xargs md5sum | md5sum | cut -c1-8); }
fill() { free=$(df -k /w | tail -1 | awk '{print $4}'); n=$((free - $1)); [ $n -gt 0 ] && dd if=/dev/zero of=/w/.tfill bs=1024 count=$n 2>/dev/null; }
room() { rm -f /w/.tfill; }
temps() { find /w -name '.tanda-tmp-*' | wc -l; }
'''
def box(script, size='4m'):
    name = 'tanda-rvsave-' + uuid.uuid4().hex[:8]
    cmd = ['docker', 'run', '--rm', '--pull=never', '--name', name, '--network=none', '--cpus=2', '--memory=1g', '--user', f'{os.getuid()}:{os.getgid()}', '--tmpfs', f'/w:size={size},mode=1777', '-v', f'{TANDA}:/tanda:ro', '--entrypoint', '/bin/sh', IMAGE, '-c', HEAD + script]
    try: p = subprocess.run(cmd, capture_output=True, text=True, timeout=600); return p.stdout + p.stderr[-1500:]
    except subprocess.TimeoutExpired: subprocess.run(['docker', 'kill', name], capture_output=True); return 'TIMEOUT'
CODE = '''let a = read("a"); write("a", a.replace("A", "x")); write("c", "c1"); rename("b", "e/b2"); write("n", "new"); remove("d/one"); save();'''
print('### the program needs about 300 KB more; room left in KB -> what it says, and the files before, after, and after undo')
print(box(rf'''
for K in 0 4 8 16 64 200 296 300 304 308 312 316 320 324 328 340 400 700 1200; do setup; fill $K; $T -e "$w"'{CODE}' >/tmp/o 2>&1; x=$?; s=$(state); t=$(temps)
 $T undo >/tmp/u 2>&1; y=$?; u=$(state); room; $T undo >/tmp/v 2>&1; z=$?; v=$(state)
 same() {{ [ "$1" = "$sum" ] && echo start || echo changed; }}
 rm -f /w/.tfill; echo "  room $K: exit $x, files $(same $s) temps $t | undo on the full disk: exit $y $(same $u) | with room again: exit $z $(same $v) | $(head -c 160 /tmp/o | tr '\n' ' ') | $(head -c 200 /tmp/u | tr '\n' ' ')"; done
'''))
print('### a finished run, then the disk gets full by something else, then undo; then room again and undo')
print(box(rf'''
for K in 0 4 8 40; do setup; $T -e "$w"'{CODE}' >/tmp/o 2>&1; x=$?; fill $K; $T undo >/tmp/u 2>&1; y=$?; s=$(state); f1=$([ "$s" = "$sum" ] && echo start || echo changed); room; $T undo >/tmp/v 2>&1; z=$?; [ "$(state)" = "$sum" ] && f2=start || f2=changed
 echo "  room $K: save exit $x | undo exit $y $f1 | with room: exit $z $f2 | $(head -c 240 /tmp/u | tr '\n' ' ')"; done
'''))
print('### a service that saves in a loop while the disk gets full, then room again: does it go on, is each file whole?')
print(box(rf'''
setup; $T -e "$w"'let mut i = 0; let mut bad = 0; while i < 400 {{ i += 1; match try {{ write("p", f"{{i}} ".repeat(20000)); write("q", f"{{i}}"); save(); }} {{ Ok(_) => {{}}, Err(_) => {{ bad += 1; }} }} wait(0.01); }} print(f"errors {{bad}}");' >/tmp/o 2>&1 & p=$!
sleep 1.5; fill 0; sleep 1.5; room; wait $p; echo "  exit $? | $(tail -c 300 /tmp/o | tr '\n' ' ') | q=$(cat q) p=$(cut -d' ' -f1 p) words=$(wc -w < p) temps=$(temps)"
''', '16m'))
