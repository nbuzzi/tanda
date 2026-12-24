sed -n '1,/^srv()/p' /r/lang.sh > /tmp/h.sh; . /tmp/h.sh
sed -n "/^cat > \/tmp\/mcp.py/,/^P\$/p" /r/lang.sh > /tmp/m.sh; . /tmp/m.sh
srv ok; r $T hide.tanda; r $T test stones.tanda; for f in one only par2; do r $T $f.tanda; done; r $T --plan $W one.tanda; r $T test intest.tanda; python3 /tmp/mcp.py no
echo "connections until here: $(grep -c 'connection [0-9]*$' /tmp/ok.raw.log) (0 is right)"
for f in thousand hours loops; do echo "$f: $($T $W $f.tanda 2>&1 | grep -a 'R0' | cut -c1-300)"; done; r $T $W comego.tanda; r $T $W flood.tanda
cat > w.tanda <<'P'
needs sound
let s = tone("sine", 440.0, 0.2);
let p = s.play_loop(0.3);
print([1].par_map(|n| { p.stop(); n }));
P
cat > w2.tanda <<'P'
needs sound
let p = tone("sine", 440.0, 1.0).play(0.5);
fn hush(p: Playing) { p.close(); }
print([1, 2].par_map(|n| { hush(p); n }));
print(p.is_playing());
P
cat > dies.tanda <<'P'
needs sound
let s = tone("sine", 440.0, 0.5);
for i in 0..8 { s.play(0.5).finish(); }
"eight"
P
cat > look.tanda <<'P'
needs sound
let p = tone("sine", 440.0, 0.3).play(0.5);
wait(3.0);
p.is_playing()
P
python3 - <<'P'
import struct
n=95_000_000; h=b'RIFF\0\0\0\0WAVEfmt '+struct.pack('<IHHIIHH',16,1,1,768000,768000,1,8)+b'data'+struct.pack('<I',n); open('big.wav','wb').write(h+b'\x80'*n)
P
for T in /b/tanda-old /b/tanda; do echo "########## $T"
  for f in par w w2; do r $T $W $f.tanda; done; r $T test w2.tanda
  for i in 1 2 3; do r /usr/bin/time -f "%M KB %e s" $T $W bigpar.tanda; done
  for m in mute full slow hang; do srv $m; echo "--- $m"; r $T $W look.tanda
    for i in 1 2 3; do TO=30 r $T $W --seconds 2 ever.tanda | tail -1; done; TO=20 r $T $W --seconds 0 long.tanda
    for i in 1 2 3; do $T $W --seconds 0 ever.tanda >/tmp/o 2>&1 & P=$!; sleep 1.5; s=$(date +%s%N); kill -INT $P; wait $P; echo "   Ctrl+C: [$?] $(( ($(date +%s%N)-s)/1000000 )) ms: $(tail -n 2 /tmp/o | tr '\n' '|' | cut -c1-200)"; done
  done
  srv die; echo "--- die"; r $T $W dies.tanda; head /tmp/die.raw.log
  srv ok; echo "--- ok"; r $T $W one.tanda; r $T $W leave.tanda; sleep .5
  python3 - <<'P'
import struct
d=open('/tmp/ok.raw','rb').read(); f=struct.unpack('<%df'%(len(d)//4),d)[::2]; nz=[i for i,v in enumerate(f) if v]; print('samples',len(f),'heard',nz[0],nz[-1],'biggest step',round(max(abs(a-b) for a,b in zip(f,f[1:])),4))
P
done
srv full; sed 's#/b/tanda-old#/b/tanda#' /tmp/mcp.py > /tmp/mcp2.py; python3 /tmp/mcp2.py mute
kill $S; uptime
