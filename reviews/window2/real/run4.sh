export DEBIAN_FRONTEND=noninteractive LANG=C.UTF-8
(apt-get update && apt-get install -y --no-install-recommends xvfb openbox xdotool x11-xkb-utils x11-utils imagemagick python3 python3-xlib xauth procps xinput x11-xserver-utils libxi6) >/out/apt.log 2>&1 || { tail -5 /out/apt.log; exit 3; }
echo "packages after $SECONDS s"
B=/bin-x; cd /out; Xvfb :5 -screen 0 1024x768x24 >/dev/null 2>&1 & export DISPLAY=:5; sleep 2; openbox >/dev/null 2>&1 & sleep 1
cat > /tmp/t.py <<'P'
import ctypes,time,sys
X=ctypes.CDLL('libX11.so.6'); T=ctypes.CDLL('libXtst.so.6'); X.XOpenDisplay.restype=ctypes.c_void_p; d=ctypes.c_void_p(X.XOpenDisplay(None))
def k(c,down): T.XTestFakeKeyEvent(d,c,down,0); X.XSync(d,0); time.sleep(.03)
P
win() { timeout 25 xdotool search --sync --onlyvisible --name "Review $1" | tail -1; sleep .7; }
cat > /tmp/lay.py <<'P'
exec(open('/tmp/t.py').read())
import subprocess
def tap(*c):
    for x in c: k(x,1); k(x,0)
for a in sys.argv[1:]:
    if a[0]=='k': tap(*map(int,a[1:].split(',')))
    elif a[0]=='d': k(int(a[1:]),1)
    elif a[0]=='u': k(int(a[1:]),0)
    elif a[0]=='g': X.XkbLockGroup(d,0x100,int(a[1:])); X.XSync(d,0)
    elif a[0]=='w': time.sleep(float(a[1:]))
    else: subprocess.run(a,shell=True)
P
# name, layout at first, steps; the same for play and for xev
go() { echo "- $1"; F=$2; shift 2
 for who in play xev; do setxkbmap $F; sleep .5
  if [ $who = play ]; then $B/play play 13 > l.txt & P=$!; W=$(win play); else xev -event keyboard -name "Review xev" > xev.txt & P=$!; W=$(win xev); fi
  xdotool windowactivate --sync $W; sleep .5; python3 /tmp/lay.py "$@"; sleep .5
  if [ $who = play ]; then wait $P; tail -n 1 l.txt; grep -v '^typed\|^open:' l.txt | grep -o 'held \[[^]]*\]' | uniq | tr '\n' ' '; echo; else kill $P; echo "xev: $(grep -A5 '^KeyPress' xev.txt | grep -o 'XLookupString gives.*' | grep -o '"[^"]*"' | tr -d '"\n')"; fi
 done; }
K=k47,48,38
go "us to es" us $K "setxkbmap es" $K w1 $K
go "us,ru to es" us,ru $K g1 $K g0 "setxkbmap es" $K w1 $K
go "us to es and back" us $K "setxkbmap es" $K "setxkbmap us" $K "setxkbmap es" "setxkbmap us" "setxkbmap es" $K
go "es to us,ru, second layout" es $K "setxkbmap us,ru" $K g1 $K g0
go "w held while it changes, then up; then shift held while it changes" us d25 w.3 "setxkbmap es" w.3 u25 w.3 "setxkbmap us" d50 "setxkbmap es" w.3 k47 u50 k47
setxkbmap us; xinput list | grep -i keyboard; T=$(xinput list --id-only "Virtual core XTEST keyboard")
go "only the XTEST keyboard gets es: a second keyboard with another layout" us $K "setxkbmap -device $T es" $K w1 $K
setxkbmap us
go "us, and xmodmap puts the letter on one key" us $K "xmodmap -e 'keycode 47 = ntilde Ntilde'" $K w1 $K
setxkbmap us
echo "== two devices with two layouts, in turns"
cat > /tmp/dev.py <<'P'
exec(open('/tmp/t.py').read())
I=ctypes.CDLL('libXi.so.6'); I.XOpenDevice.restype=ctypes.c_void_p; T.XTestFakeDeviceKeyEvent.argtypes=[ctypes.c_void_p,ctypes.c_void_p,ctypes.c_uint,ctypes.c_int,ctypes.c_void_p,ctypes.c_int,ctypes.c_ulong]
devs=[ctypes.c_void_p(I.XOpenDevice(d,int(a))) for a in sys.argv[3:]]; n=int(sys.argv[1]); pause=float(sys.argv[2]); t=time.time()
for i in range(n):
    for v in devs:
        for down in (1,0): T.XTestFakeDeviceKeyEvent(d,v,47,down,None,0,0); X.XSync(d,0); time.sleep(pause)
print('%d keys in %.1f s'%(n*len(devs),time.time()-t))
P
V=$(xinput list --id-only "Xvfb virtual keyboard" 2>/dev/null || xinput list | grep -i 'slave *keyboard' | grep -vi xtest | grep -o 'id=[0-9]*' | cut -d= -f2 | tail -1); echo "devices $T and $V"
for a in "40 .03" "300 0"; do setxkbmap us; setxkbmap -device $T es; setxkbmap -device $V us; for who in play xev; do
  if [ $who = play ]; then $B/play play 16 > l.txt & P=$!; W=$(win play); else xev -event keyboard -name "Review xev" > xev.txt & P=$!; W=$(win xev); fi
  xdotool windowactivate --sync $W; sleep .5; python3 /tmp/dev.py $a $T $V; sleep 1
  if [ $who = play ]; then wait $P; tail -n 1 l.txt | cut -c1-900; echo "play: $(tail -n 1 l.txt | grep -o 'ñ' | wc -l) times ñ, $(tail -n 1 l.txt | grep -o ';' | wc -l) times ;"; else kill $P; echo "xev: $(grep -A1 '^KeyPress' xev.txt | grep -c .) lines, $(grep -A5 '^KeyPress' xev.txt | grep -c 'keysym 0xf1') times ñ, $(grep -A5 '^KeyPress' xev.txt | grep -c 'keysym 0x3b') times ;"; fi
done; done
