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
echo "== two keys held, and a grab for 0.2 s"
$B/play play 16 > g.txt & sleep 2; xdotool windowactivate --sync $(win play)
python3 - <<'P'
exec(open('/tmp/t.py').read()); from Xlib import X as XX, display; D=display.Display(); r=D.screen().root
k(25,1); k(40,1); time.sleep(.3)
r.grab_keyboard(False,XX.GrabModeAsync,XX.GrabModeAsync,0); D.sync(); time.sleep(.2); D.ungrab_keyboard(0); D.sync(); time.sleep(1.5)
q=D.query_keymap(); print('the server: w',q[3]>>1&1,'d',q[5]&1); k(25,0); k(40,0)
P
wait $!; grep -v 'pressed \[\]' g.txt | cut -c1-150; echo ...; awk '/focus false/{f=1} f' g.txt | cut -c1-120 | awk '{$1="";print}' | uniq | head -20
echo "== w and d held, a grab, and d goes up while the grab lasts"
$B/play play 16 > g2.txt & sleep 2; xdotool windowactivate --sync $(win play)
python3 - <<'P'
exec(open('/tmp/t.py').read()); from Xlib import X as XX, display; D=display.Display(); r=D.screen().root
k(25,1); k(40,1); time.sleep(.3)
r.grab_keyboard(False,XX.GrabModeAsync,XX.GrabModeAsync,0); D.sync(); time.sleep(.1); k(40,0); time.sleep(.2); D.ungrab_keyboard(0); D.sync(); time.sleep(1); k(25,0)
P
wait $!; cut -c1-120 g2.txt | awk '{$1="";print}' | cut -d' ' -f1-9 | uniq | head -20
echo "== second layout, and a layout that changes while the window is open"
setxkbmap us,ru; $B/play play 20 > l.txt & sleep 2; xdotool windowactivate --sync $(win play)
python3 - <<'P'
exec(open('/tmp/t.py').read())
def tap(*c):
    for x in c: k(x,1); k(x,0)
tap(38,39,40); X.XkbLockGroup(d,0x100,1); X.XSync(d,0); tap(38,39,40); X.XkbLockGroup(d,0x100,0); X.XSync(d,0)
import subprocess; subprocess.run(['setxkbmap','es']); tap(47,48,38)
P
sleep 5; tail -n 1 l.txt; setxkbmap us
echo "== shown 30 times, then only pump; covered and uncovered"
FIRST=30 $B/play once 22 > once.txt & W=$(win once); sleep 1; xdotool windowmove $W 100 100; sleep .5; import -window root /out/two-1.png
python3 - <<'P'
from Xlib import X,display
import time
d=display.Display(); s=d.screen(); w=s.root.create_window(150,150,200,80,0,s.root_depth,background_pixel=0xff00ff,override_redirect=1); w.map(); d.sync(); time.sleep(1); w.destroy(); d.sync()
P
sleep .5; import -window root /out/two-2.png; xdotool windowsize $(win once) 640 320; sleep .5; import -window root /out/two-3.png; sleep 5
pkill -x play; sleep .5; FIRST=1 $B/play once 14 >/dev/null & sleep 1; W=$(win once); sleep 1.5; import -window root /out/one.png; import -window $W /out/one-window.png; echo "shown once: $(identify -format "%k colors, mean %[mean]" /out/one-window.png)"; wait $!
echo "== the program is busy while the mouse moves"
$B/play play 40 > b.txt & P=$!; sleep 2; W=$(win play); xdotool windowactivate --sync $W; kill -STOP $P; eval $(xdotool getwindowgeometry --shell $W); export X Y
python3 - <<'P'
import os; ox,oy=int(os.environ['X']),int(os.environ['Y'])
exec(open('/tmp/t.py').read()); t=time.time()
for i in range(110000): T.XTestFakeMotionEvent(d,-1,ox+20+i%200,oy+30+i%90,0)
X.XSync(d,0); print('110000 movements in %.1f s'%(time.time()-t))
P
kill -CONT $P; sleep 3; tail -n 2 b.txt | cut -c1-200; kill $P 2>/dev/null
echo "== other depths"; for d in 8 16 30 24; do Xvfb :6 -screen 0 800x600x$d >/dev/null 2>&1 & Q=$!; sleep 2; echo "depth $d: $(DISPLAY=:6 $B/play once 1 | head -n 1)"; kill $Q; wait $Q 2>/dev/null; done
echo "== with a key"; touch /tmp/k; xauth -f /tmp/k add :7 . 00112233445566778899aabbccddeeff; Xvfb :7 -auth /tmp/k >/dev/null 2>&1 & sleep 2; echo "right: $(DISPLAY=:7 XAUTHORITY=/tmp/k $B/play once 1 | head -n 1)"; echo "none: $(DISPLAY=:7 XAUTHORITY=/none $B/play once 1 | head -n 1)"
echo "== the picture on the screen against the one drawn, for windows of several sizes and a canvas of 320x200"
rm -f /tmp/size* /tmp/done*; $B/pixels screen & I=$(timeout 25 xdotool search --sync --onlyvisible --name "^Pixels" | tail -1); sleep 1; i=0
for s in "320 200" "640 400" "1000 700" "500 300" "321 201" "200 120" "90 700" "320 200" "7 5"; do xdotool windowsize $I $s; sleep .7; echo "$s" > /tmp/s; mv /tmp/s /tmp/size$i; for j in $(seq 1 200); do [ -e /tmp/done$i ] && break; sleep .2; done; sleep .5
import -window $I /out/got-$i.ppm; echo "$s: seen $(identify -format '%wx%h' /out/got-$i.ppm), $(compare -metric AE /out/exp-$i.ppm /out/got-$i.ppm null: 2>&1) pixels differ"; i=$((i+1)); done; kill %% 2>/dev/null
chmod -R a+rwX /out
