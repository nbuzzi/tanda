export DEBIAN_FRONTEND=noninteractive LANG=C.UTF-8 HOME=/tmp XDG_RUNTIME_DIR=/tmp/run; mkdir -p /tmp/run
(apt-get update && apt-get install -y --no-install-recommends python3 procps time) >/out/apt.log 2>&1 || { tail -5 /out/apt.log; exit 3; }; echo "packages after $SECONDS s"
T=/b/tanda; cp -r /r/t /tmp/t; cd /tmp/t; W=--allow-sound
r() { echo "\$ $*"; local s=$(date +%s%N); timeout ${TO:-60} "$@" 2>&1 | tail -n ${L:-6} | cut -c1-400; echo "   [${PIPESTATUS[0]}] $(( ($(date +%s%N)-s)/1000000 )) ms"; }
srv() { [ -n "$S" ] && kill $S 2>/dev/null; python3 /r/server.py $1 /tmp/$1.raw & S=$!; for i in $(seq 1 50); do [ -s /tmp/$1.raw.log ] || [ -S /tmp/run/pulse/native ] && break; sleep .1; done; sleep .3; }
echo "##### nothing without permission: the server counts who comes"; srv ok
for f in one noneeds only hide par2; do r $T $f.tanda; done; r $T --plan $W one.tanda; r $T plan one.tanda; r $T test intest.tanda; r $T test $W intest.tanda; r $T -e 'needs sound
tone("sine", 440.0, 0.5).play(1.0).finish()'
cat > /tmp/mcp.py <<'P'
import json,subprocess,sys,time,os,glob
def go(opts,codes,cancel=None):
    p=subprocess.Popen(['/b/tanda','mcp']+opts,stdin=subprocess.PIPE,stdout=subprocess.PIPE,text=True)
    th=lambda: len(os.listdir('/proc/%d/task'%p.pid)); fd=lambda: len(os.listdir('/proc/%d/fd'%p.pid))
    def s(m): p.stdin.write(json.dumps(m)+'\n'); p.stdin.flush()
    s({"jsonrpc":"2.0","id":0,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"t","version":"1"}}}); p.stdout.readline()
    print(opts,'threads',th(),'files',fd())
    for i,(c,a) in enumerate(codes):
        t=time.time(); s({"jsonrpc":"2.0","id":i+1,"method":"tools/call","params":{"name":"tanda","arguments":dict(code=c,**a)}})
        if cancel: time.sleep(cancel); s({"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":i+1}}); t=time.time(); s({"jsonrpc":"2.0","id":"p","method":"ping"}); p.stdout.readline(); print('  ping %.2f s after the cancel'%(time.time()-t)); continue
        m=json.loads(p.stdout.readline())
        if i<2 or i==len(codes)-1: print('  %.2f s'%(time.time()-t),json.dumps(m.get('result',m))[:260],'threads',th(),'files',fd())
    time.sleep(6); print('  6 s later: threads',th(),'files',fd()); p.stdin.close(); print('  server ends with',p.wait(20))
o='needs sound\ntone("sine", 440.0, 0.1).play(0.5).finish();\n"played"'; ever='needs sound\ntone("sine", 440.0, 0.1).play_loop(0.5);\nwait(50.0);'
if sys.argv[1]=='no': go([],[(o,{}),(o,{"plan":True}),(o,{"allow_sound":True})]); go(['--plan','--allow-sound'],[(o,{})])
elif sys.argv[1]=='yes': go(['--allow-sound'],[(o,{})]*30); go(['--allow-sound'],[(ever,{})]*3,1); go(['--allow-sound','--seconds','2'],[(ever,{})])
else: go(['--allow-sound'],[(o,{})]*12)
P
python3 /tmp/mcp.py no; echo "connections until here: $(grep -c 'connection [0-9]*$' /tmp/ok.raw.log) (0 is right)"
echo "##### heard"; r $T $W one.tanda; r $T $W par.tanda; sleep .5; cat /tmp/ok.raw.log
python3 - <<'P'
import struct
d=open('/tmp/ok.raw','rb').read(); f=struct.unpack('<%df'%(len(d)//4),d); l=f[::2]; nz=[i for i,v in enumerate(l) if v]; print('samples',len(l),'first and last that are heard',nz[0],nz[-1],'loudest',max(map(abs,f)),'left is right',f[::2]==f[1::2])
P
echo "##### values"; L=20 r $T data.tanda; for f in m/*.tanda; do echo "$(tail -n 1 $f)"; timeout 20 $T $W $f 2>&1 | head -n 3 | cut -c1-330 | sed 's/^/    /'; done
echo "##### limits"; for f in thousand comego hours loops flood; do L=3 r /usr/bin/time -f "%M KB %e s" $T $W $f.tanda; done
python3 - <<'P'
import struct
n=95_000_000; h=b'RIFF\0\0\0\0WAVEfmt '+struct.pack('<IHHIIHH',16,1,1,768000,768000,1,8)+b'data'+struct.pack('<I',n); open('big.wav','wb').write(h+b'\x80'*n)
P
for f in bigseq bigpar; do r /usr/bin/time -f "%M KB %e s" $T $W $f.tanda; done; nproc
echo "##### devices that are odd"
for m in mute full slow refuse nodev die greedy hang; do echo "--- $m"; srv $m; TO=30 r $T $W long.tanda; TO=30 r $T $W --seconds 2 ever.tanda; $T $W --seconds 0 ever.tanda >/tmp/o 2>&1 & P=$!; sleep 1.5; s=$(date +%s%N); kill -INT $P; wait $P; echo "   Ctrl+C: [$?] $(( ($(date +%s%N)-s)/1000000 )) ms, out.txt $(ls out.txt 2>/dev/null || echo 'taken back'): $(tail -n 2 /tmp/o | cut -c1-200)"; rm -f out.txt; sleep .3; head -4 /tmp/$m.raw.log; done
echo "##### mcp"; srv ok; python3 /tmp/mcp.py yes; echo "connections $(grep -c 'connection [0-9]*$' /tmp/ok.raw.log), ended $(grep -c ends /tmp/ok.raw.log)"; srv mute; python3 /tmp/mcp.py mute; srv full; python3 /tmp/mcp.py mute
echo "##### the end of a program"; srv ok; r $T $W leave.tanda; sleep .5
python3 - <<'P'
import struct
d=open('/tmp/ok.raw','rb').read(); f=struct.unpack('<%df'%(len(d)//4),d)[::2]; nz=[i for i,v in enumerate(f) if v]; last=f[nz[-1]-250:nz[-1]+1]; print('heard',nz[0]/48000,'to',nz[-1]/48000,'s; the last 250:',[round(max(map(abs,last[i:i+50])),3) for i in range(0,250,50)],'biggest step',max(abs(a-b) for a,b in zip(f,f[1:])))
P
kill $S
