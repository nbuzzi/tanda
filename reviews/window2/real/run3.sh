export DEBIAN_FRONTEND=noninteractive LANG=C.UTF-8
(apt-get update && apt-get install -y --no-install-recommends xvfb openbox xdotool x11-xkb-utils x11-utils imagemagick python3 python3-xlib xauth procps) >/out/apt.log 2>&1 || { tail -5 /out/apt.log; exit 3; }
echo "packages after $SECONDS s"
B=/bin-x; cd /out; Xvfb :5 -screen 0 1024x768x24 >/dev/null 2>&1 & export DISPLAY=:5; sleep 2; openbox >/dev/null 2>&1 & sleep 1
cat > /tmp/t.py <<'P'
import ctypes,time,sys
X=ctypes.CDLL('libX11.so.6'); T=ctypes.CDLL('libXtst.so.6'); X.XOpenDisplay.restype=ctypes.c_void_p; d=ctypes.c_void_p(X.XOpenDisplay(None))
def k(c,down): T.XTestFakeKeyEvent(d,c,down,0); X.XSync(d,0); time.sleep(.03)
P
win() { timeout 25 xdotool search --sync --onlyvisible --name "Review $1" | tail -1; sleep .7; }
echo "== a layout that changes while the window is open: play, and xev as a second client"
cat > /tmp/lay.py <<'P'
exec(open('/tmp/t.py').read())
import subprocess
from Xlib import display
def tap(*c):
    for x in c: k(x,1); k(x,0)
wait=float(sys.argv[1]); D=display.Display()
def core(): D2=display.Display(); print('  core map of 47,48:',[hex(D2.get_keyboard_mapping(c,1)[0][0]) for c in (47,48)]); D2.close()
tap(47,48,38); core(); subprocess.run(['setxkbmap',sys.argv[2]]); core(); time.sleep(wait); tap(47,48,38); core(); time.sleep(.5); tap(47,48,38); core()
P
for wait in 0 2; do for first in us us,ru; do
 setxkbmap $first; sleep .5; $B/play play 14 > l.txt & P=$!; W=$(win play); xdotool windowactivate --sync $W; sleep .5
 echo "- from $first to es, $wait s before the keys, play"; python3 /tmp/lay.py $wait es; wait $P; tail -n 1 l.txt
 setxkbmap $first; sleep .5; xev -event keyboard -name "Review xev" > xev.txt & P=$!; W=$(win xev); xdotool windowactivate --sync $W; sleep .5
 echo "- the same, xev"; python3 /tmp/lay.py $wait es; sleep .5; kill $P; grep -A2 "^KeyPress" xev.txt | grep -o "keysym [^)]*" | tr '\n' ';'; echo; grep -c "^MappingNotify" xev.txt
done; done; setxkbmap us
echo "== covered and uncovered"
FIRST=30 $B/play once 14 > once.txt & W=$(win once); xdotool windowmove $W 100 100; sleep .7; import -window root /out/two-1.png
python3 - <<'P'
from Xlib import display
import time,subprocess
d=display.Display(); s=d.screen(); w=s.root.create_window(150,150,200,80,0,s.root_depth,background_pixel=0xff00ff,override_redirect=1); w.map(); d.sync(); time.sleep(.7); subprocess.run(['import','-window','root','/out/two-cover.png']); w.destroy(); d.sync()
P
sleep .7; import -window root /out/two-2.png; for x in cover 2; do echo "two-1 against two-$x: $(compare -metric AE two-1.png two-$x.png null: 2>&1) pixels differ"; done; wait %% 2>/dev/null
echo "== the picture on the screen against the one drawn, for windows of several sizes and a canvas of 320x200"
rm -f /tmp/size* /tmp/done*; $B/pixels screen & I=$(timeout 25 xdotool search --sync --onlyvisible --name "^Pixels" | tail -1); sleep 1; i=0
for s in "320 200" "640 400" "1000 700" "500 300" "321 201" "200 120" "90 700" "320 200" "7 5"; do xdotool windowsize $I $s; sleep .7; echo "$s" > /tmp/s; mv /tmp/s /tmp/size$i; for j in $(seq 1 200); do [ -e /tmp/done$i ] && break; sleep .2; done; sleep .5
import -window $I /out/got-$i.ppm; echo "$s: seen $(identify -format '%wx%h' /out/got-$i.ppm), $(compare -metric AE /out/exp-$i.ppm /out/got-$i.ppm null: 2>&1) pixels differ"; i=$((i+1)); done; kill %% 2>/dev/null
chmod -R a+rwX /out
