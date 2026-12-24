#!/bin/bash
# In a container of debian: a real X server, a window manager, and hands. Pictures and logs go to /out.
export DEBIAN_FRONTEND=noninteractive LANG=C.UTF-8
(apt-get update && apt-get install -y --no-install-recommends xvfb openbox xdotool x11-xkb-utils x11-utils x11-xserver-utils xkb-data imagemagick python3 python3-xlib libxkbcommon0 xauth) >/out/apt.log 2>&1 || { tail -5 /out/apt.log; exit 3; }
B=/bin-x; cd /out
python3 - <<'P'
import ctypes,subprocess
x=ctypes.CDLL('libxkbcommon.so.0'); x.xkb_keysym_to_utf32.restype=ctypes.c_uint32
ours={int(a,16):int(b,16) for a,b in (l.split() for l in subprocess.check_output(['/bin-x/table','keys'],text=True).splitlines())}
bad=[];miss=[]
for s in list(range(0x20,0x20000))+list(range(0x1000100,0x1003000)):
    t=x.xkb_keysym_to_utf32(s)
    if t and t<32 or t==127: t=0
    o=ours.get(s,0)
    if o and o!=t: bad.append((hex(s),chr(o),chr(t) if t else None))
    elif t and not o: miss.append(s)
print('keysyms that give another character than libxkbcommon:',bad)
b={}
for s in miss: b.setdefault(s>>8,[]).append(chr(x.xkb_keysym_to_utf32(s)))
print('keysyms without a character here:',{hex(k):''.join(v) if len(v)<90 else len(v) for k,v in b.items()})
P
Xvfb :5 -screen 0 1024x768x24 >/out/xvfb.log 2>&1 & export DISPLAY=:5; sleep 2
openbox >/dev/null 2>&1 & sleep 1
shot() { import -window root /out/$1.png; }
echo "== keys, mouse, focus, resize, close"
$B/play play 60 > play.txt & sleep 2
W=$(xdotool search --name 'Review play' | tail -1); xdotool windowactivate --sync $W
xdotool type --delay 40 'hi Q!'; xdotool keydown w; sleep .3; xdotool keydown shift; sleep .2; xdotool keyup shift
echo "-- focus away while w is held"; xterm 2>/dev/null; python3 - <<'P'
from Xlib import X,display
import time
d=display.Display(); s=d.screen(); w=s.root.create_window(500,500,100,100,0,s.root_depth,event_mask=X.KeyPressMask); w.map(); d.sync(); time.sleep(.5)
w.set_input_focus(X.RevertToParent,0); d.sync(); time.sleep(.5); w.destroy(); d.sync()
P
sleep .3; xdotool keyup w; xdotool windowactivate --sync $W; sleep .3
echo "-- a grab of the keyboard for a moment while w is held"; echo GRAB >> play.txt
xdotool keydown w; sleep .5
python3 - <<'P'
from Xlib import X,display
import time
d=display.Display(); r=d.screen().root
print('grab', r.grab_keyboard(False,X.GrabModeAsync,X.GrabModeAsync,X.CurrentTime)); d.sync(); time.sleep(.2); d.ungrab_keyboard(X.CurrentTime); d.sync()
k=d.query_keymap(); print('the server says w is', 'down' if k[25//8]>>(25%8)&1 else 'up')
P
sleep .3; echo ENDGRAB >> play.txt; xdotool keyup w
xdotool mousemove --window $W 100 100; sleep .1; xdotool mousedown 1; sleep .1; xdotool mousemove --window $W 200 120; sleep .1; xdotool mouseup 1; xdotool click 4; xdotool click 5; xdotool click 3
sleep .2; shot play-small
xdotool windowsize $W 900 500; sleep .5; shot play-big; xdotool windowsize $W 200 300; sleep .4; shot play-tall
for i in $(seq 1 60); do xdotool windowsize $W $((60+i*11)) $((500-i*7)); done; sleep .3
xdotool key --window 0 alt+F4; sleep .5; cat play.txt | cut -c1-230
for L in "es" "latam" "de" "us intl" "ru" "us,ru"; do set -- $L; setxkbmap $1 ${2:+-variant $2}; sleep .5
 echo "== layout $L"; $B/play play 30 > lay.txt & sleep 1.5; W=$(xdotool search --name 'Review play' | tail -1); xdotool windowactivate --sync $W
 if [ "$L" = "us,ru" ]; then xdotool key a; python3 - <<'P'
import ctypes
x=ctypes.CDLL('libX11.so.6'); x.XOpenDisplay.restype=ctypes.c_void_p; d=x.XOpenDisplay(None); x.XkbLockGroup(ctypes.c_void_p(d),0x100,1); x.XSync(ctypes.c_void_p(d),0)
P
 xdotool key --clearmodifiers 38 39 40; else
 # keycodes, so that nothing of the keymap is changed: row by row plain, shift, altgr, shift+altgr, then dead keys before a and space
 python3 - "$L" <<'P'
import ctypes,sys,time
X=ctypes.CDLL('libX11.so.6'); T=ctypes.CDLL('libXtst.so.6'); X.XOpenDisplay.restype=ctypes.c_void_p; d=ctypes.c_void_p(X.XOpenDisplay(None))
def k(c,down): T.XTestFakeKeyEvent(d,c,down,0); X.XFlush(d); time.sleep(.004)
def tap(c,mods=()):
    for m in mods:k(m,1)
    k(c,1);k(c,0)
    for m in reversed(mods):k(m,0)
rows=[49,*range(10,22),*range(24,36),*range(38,49),51,94,*range(52,62)]
for mods in ((),(50,),(108,),(50,108)):
    for c in rows:
        tap(c,mods); tap(65)      # a space after each key: a dead key gives its sign
    tap(36)
for mods in ((),(50,),(108,)):
    for dk in rows:
        tap(dk,mods); tap(38); tap(65)
P
 fi; sleep .5; xdotool windowclose $W; sleep .7; tail -3 lay.txt; python3 - "$L" <<'P'
# What libX11's own layout says for the same keys
import subprocess,sys
P
done; setxkbmap us
echo "== one picture, then only pump; covered and uncovered"
$B/play once 14 > once.txt & sleep 2; W=$(xdotool search --name 'Review once' | tail -1); xdotool windowmove $W 100 100; sleep .5; shot once-1
python3 - <<'P'
from Xlib import X,display
import time
d=display.Display(); s=d.screen(); w=s.root.create_window(150,150,200,80,0,s.root_depth,background_pixel=0xff00ff,override_redirect=1); w.map(); d.sync(); time.sleep(1); w.destroy(); d.sync()
P
sleep .5; shot once-2; wait %3 2>/dev/null; sleep 9; cat once.txt
echo "== follow"; $B/play follow 8 > f.txt & sleep 1.5; W=$(xdotool search --name 'Review follow' | tail -1); for s in "500 400" "120 90" "1000 700" "333 222"; do xdotool windowsize $W $s; sleep .4; done; shot follow; sleep 6; grep -v held f.txt
echo "== the window is killed, and destroyed"; for how in windowkill windowclose windowquit; do $B/play play 8 > k.txt & sleep 1.5; W=$(xdotool search --name 'Review play' | tail -1); xdotool $how $W; sleep 1; echo "$how: $(tail -2 k.txt | tr '\n' ' ')"; done
echo "== letters"; $B/play signs 5 & sleep 2; shot signs; sleep 4
echo "== many"; $B/play many 5 500; $B/play many 5 200
echo "== movements while the program is busy"; $B/play play 40 > b.txt & P=$!; sleep 2; W=$(xdotool search --name 'Review play' | tail -1); xdotool windowactivate --sync $W; kill -STOP $P
python3 - <<'P'
import ctypes,time
X=ctypes.CDLL('libX11.so.6'); T=ctypes.CDLL('libXtst.so.6'); X.XOpenDisplay.restype=ctypes.c_void_p; d=ctypes.c_void_p(X.XOpenDisplay(None))
import subprocess
g=dict(l.split('=') for l in subprocess.check_output("xdotool search --name 'Review play' getwindowgeometry --shell",shell=True,text=True).split())
t=time.time()
for i in range(110000): T.XTestFakeMotionEvent(d,-1,int(g['X'])+20+i%200,int(g['Y'])+30+i%90,0)
X.XSync(d,0); print('110000 movements in %.1f s'%(time.time()-t))
P
kill -CONT $P; sleep 2; tail -2 b.txt | cut -c1-200; kill $P 2>/dev/null
echo "== pace"; for s in 320x180 1024x700; do $B/play pace 12 $s; done
echo "== other depths and screens"; for d in 8 16 30 24; do Xvfb :6 -screen 0 800x600x$d >/dev/null 2>&1 & X=$!; sleep 1.5; echo "depth $d: $(DISPLAY=:6 $B/play once 1 | head -1)"; kill $X; wait $X 2>/dev/null; done
echo "== with a key"; xauth -f /tmp/k add :7 . 00112233445566778899aabbccddeeff 2>/dev/null; Xvfb :7 -auth /tmp/k >/dev/null 2>&1 & sleep 1.5; echo "right: $(DISPLAY=:7 XAUTHORITY=/tmp/k $B/play once 1 | head -1)"; echo "none: $(DISPLAY=:7 XAUTHORITY=/none $B/play once 1 | head -1)"
chmod -R a+rwX /out
