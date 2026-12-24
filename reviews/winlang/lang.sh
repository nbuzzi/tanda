export DEBIAN_FRONTEND=noninteractive LANG=C.UTF-8 HOME=/tmp
(apt-get update && apt-get install -y --no-install-recommends xvfb openbox xdotool wmctrl x11-utils x11-apps imagemagick python3 valgrind time procps) >/out/apt.log 2>&1 && touch /tmp/ready || { tail -5 /out/apt.log; exit 3; }
echo "packages after $SECONDS s"; until [ -e /out/built ]; do sleep 2; [ $SECONDS -gt 1500 ] && exit 4; done; echo "programs after $SECONDS s"
T=/b/tanda; cp -r /r/t /tmp/t; cd /tmp/t; W="--allow-window"
r() { echo "\$ $*"; local s=$(date +%s%N); timeout 60 "$@" 2>&1 | tail -n ${L:-6} | cut -c1-420; echo "   [${PIPESTATUS[0]}] $(( ($(date +%s%N)-s)/1000000 )) ms"; }
echo "##### permissions: no X server at :99, so R011 says that nobody even asked for one"
export DISPLAY=:99
for f in open noneeds intest par1; do r $T $f.tanda; done
r $T --plan open.tanda; r $T plan open.tanda; r $T --plan $W open.tanda; r $T $W open.tanda; r env -u DISPLAY $T $W open.tanda; r $T --seconds 4 test intest.tanda; r $T -e 'needs window
window("e", 9, 9).is_open()'
r /b/embed
cat > /tmp/mcp.py <<'P'
import json,subprocess,sys,time,threading
def go(opts,codes,cancel=None):
    p=subprocess.Popen(['/b/tanda','mcp']+opts,stdin=subprocess.PIPE,stdout=subprocess.PIPE,text=True)
    def s(m): p.stdin.write(json.dumps(m)+'\n'); p.stdin.flush()
    s({"jsonrpc":"2.0","id":0,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"t","version":"1"}}}); p.stdout.readline()
    s({"jsonrpc":"2.0","id":"l","method":"tools/list"}); print(opts,'the description names windows:','indow' in p.stdout.readline())
    for i,(c,a) in enumerate(codes):
        t=time.time(); s({"jsonrpc":"2.0","id":i+1,"method":"tools/call","params":{"name":"tanda","arguments":dict(code=c,**a)}})
        if cancel:
            time.sleep(cancel); print('windows during the call:',subprocess.run("xdotool search --name '^Mcp' | wc -l",shell=True,capture_output=True,text=True).stdout.strip())
            s({"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":i+1}}); s({"jsonrpc":"2.0","id":"p","method":"ping"}); p.stdout.readline(); time.sleep(.5)
            print('windows 0.5 s after the cancel:',subprocess.run("xdotool search --name '^Mcp' | wc -l",shell=True,capture_output=True,text=True).stdout.strip())
        else:
            m=json.loads(p.stdout.readline()); print('  %.2f s'%(time.time()-t),json.dumps(m.get('result',m))[:330])
    p.stdin.close(); print('  server ends with',p.wait(20))
o='needs window\nlet w = window("Mcp", 90, 90);\nw.show();\nw.is_open()'; ever='needs window\nlet w = window("Mcp", 90, 90);\nwhile w.is_open() { w.show(); }'
if sys.argv[1]=='no': go([],[(o,{}),(o,{"plan":True}),(o,{"allow_window":True})]); go(['--plan','--allow-window'],[(o,{})])
else: go(['--allow-window'],[(o,{})]*30); go(['--allow-window','--seconds','2'],[(ever,{})]); go(['--allow-window'],[(ever,{})],1.5)
P
python3 /tmp/mcp.py no
echo "##### messages"; for f in m/*.tanda; do echo "$f: $(sed 1,2d $f | tail -n 1)"; timeout 9 $T $f 2>&1 | head -n 5 | cut -c1-300 | sed 's/^/    /'; done
Xvfb :5 -screen 0 1400x900x24 >/dev/null 2>&1 & export DISPLAY=:5; sleep 2; openbox >/dev/null 2>&1 & sleep 1
echo "##### time and stop"
r $T $W open.tanda; r $T $W inf.tanda; r $T $W par2.tanda; r $T $W par3.tanda; for f in idle never neverdraw loop big; do r $T $W --seconds 2 $f.tanda; done; cat out.txt; r $T undo; ls out.txt
r $T test testtext.tanda --seconds 3; r $T --steps 20000 $W never.tanda; r $T --steps 20000 $W neverdraw.tanda
up() { for z in $(seq 1 150); do [ -n "$(wmctrl -l 2>/dev/null)" ] && return; sleep .2; done; echo "   no window after 30 s"; }
win() { timeout 30 xdotool search --sync --onlyvisible --name "$1" | tail -1; }
st() { echo "\$ $1, signal $2 after $3 s"; timeout 90 $T $W --seconds 0 $1.tanda >/tmp/o 2>&1 & P=$!; up; sleep $3; C=$(pgrep -P $P); echo "   windows: $(wmctrl -l | wc -l)"; s=$(date +%s%N); kill -$2 $C; wait $P; echo "   [$?] $(( ($(date +%s%N)-s)/1000000 )) ms, windows left $(wmctrl -l | wc -l)"; tail -n 5 /tmp/o | cut -c1-300; }
for s in INT TERM HUP; do st many $s 3; done; st loop INT 2; cat out.txt; rm -f out.txt; st big INT 4; st neverdraw TERM 2
cl() { echo "\$ $1, closed by its user"; s=$(date +%s%N); timeout 40 $T $W --seconds ${3:-0} $1.tanda >/tmp/o 2>&1 & P=$!; win "^$2" >/dev/null; sleep 1; wmctrl -c "$2"; c=$(date +%s%N); wait $P; echo "   [$?] $(( ($(date +%s%N)-c)/1000000 )) ms after closing"; tail -n 5 /tmp/o | cut -c1-300; }
cl loop Loop; cat out.txt; r $T undo; cl never Never; cl neverdraw NeverDraw 6; cl two "Two A"
echo "##### values, the hint, embed with a screen"; L=40 r $T $W values.tanda; for s in 1 2 3; do r $T $W --seconds $s hint.tanda; r $T $W --seconds $s hint2.tanda; done; L=40 r /b/embed
echo "##### my game"; r $T test snake.tanda; $T $W --seconds 0 snake.tanda >/tmp/o 2>&1 & P=$!; I=$(win "^Snake"); xdotool windowactivate --sync $I; for k in Down Left Up Left Down Right; do xdotool key $k; sleep .4; done; import -window $I /out/snake.png; xdotool key Left; xdotool key Escape; wait $P; echo "[$?] $(cat /tmp/o)"
$T $W --seconds 0 minutes.tanda >/tmp/minutes 2>&1 & M=$!; MS=$SECONDS; sleep 4; MA=$(ps -o rss= -p $M; pgrep -P $M | xargs -r -n1 ps -o rss= -p); echo "minutes: KB after 4 s" $MA
echo "##### save and undo"; rm -f out.txt; r $T $W err.tanda; ls out.txt; r $T $W err.tanda -- x; cat out.txt; r $T undo; ls out.txt
echo "##### many that come and go"; r /usr/bin/time -f "%M KB %e s" $T drop.tanda; r /usr/bin/time -f "%M KB %e s" $T $W closing.tanda; r /usr/bin/time -f "%M KB %e s" $T pixels.tanda
echo "##### mcp with windows"; python3 /tmp/mcp.py yes
echo "##### the game"
key() { xdotool keydown $1; sleep $2; xdotool keyup $1; }
rm -rf /tmp/g; mkdir /tmp/g; cp stones.tanda notes.tanda /tmp/g; cd /tmp/g; r $T test stones.tanda; r $T test notes.tanda; echo 0 > best.txt
$T $W --seconds 0 stones.tanda >/tmp/o 2>&1 & P=$!; I=$(win "^Stones"); xdotool windowactivate --sync $I
import -window root /out/s1.png; xdotool keydown Left; sleep .4; import -window root /out/s2.png; xdotool keyup Left; key Right 2; import -window root /out/s3.png
for i in $(seq 1 25); do key Left .5; key Right .5; done; import -window root /out/s4.png; sleep 8; import -window root /out/s5.png; xdotool key space; sleep .7; import -window root /out/s6.png; wmctrl -c Stones; wait $P; echo "stones ends with $?: $(tail -n 3 /tmp/o); best.txt: $(cat best.txt)"
$T $W --seconds 0 notes.tanda >/tmp/o 2>&1 & P=$!; I=$(win "^Notes"); xdotool windowactivate --sync $I; eval $(xdotool getwindowgeometry --shell $I)
xdotool type --delay 60 'Hello World, 1+1=2!'; import -window root /out/n1.png; xdotool key Return; sleep .2; xdotool type --delay 60 'abcd'; xdotool key BackSpace BackSpace; sleep .2; xdotool mousemove $((X+340)) $((Y+34)); sleep .3; import -window root /out/n2.png; xdotool click 1; sleep .3; xdotool key Return; xdotool type --delay 60 'not added'; xdotool mousemove $((X+200)) $((Y+200)) click 1; sleep .3
xdotool windowsize $I 1000 600; sleep .6; eval $(xdotool getwindowgeometry --shell $I); xdotool mousemove $((X+100+680)) $((Y+68+0)) click 1; sleep .4; import -window root /out/n3.png; wmctrl -c Notes; wait $P; echo "notes ends with $?: $(tail -n 3 /tmp/o)"; cat -A notes.txt; r $T undo; cd /tmp/t
echo "##### counted instructions of one frame"
c() { valgrind --tool=callgrind --callgrind-out-file=/tmp/c.$1.$2 $T $W --seconds 0 $1.tanda -- $2 2>&1 | grep Collected | grep -o '[0-9]*$'; }
for g in game game-notext game-noimages; do a=$(c $g 3); b=$(c $g 13); echo "$g: $(( (b-a)/10 )) a frame"; done; callgrind_annotate /tmp/c.game.13 | grep -v '^--\|^$' | sed -n 8,30p | cut -c1-170
true
echo "##### a loop of some minutes"; while [ $((SECONDS-MS)) -lt 200 ]; do sleep 2; done; echo "KB after $((SECONDS-MS)) s:" $(ps -o rss= -p $M; pgrep -P $M | xargs -r -n1 ps -o rss= -p); wmctrl -c Minutes; wait $M; echo "[$?] $(cat /tmp/minutes)"
chmod -R a+rwX /out
