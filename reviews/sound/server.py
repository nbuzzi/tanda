# A server that nobody hears: server.py MODE OUT. It speaks the protocol of PulseAudio and writes the samples into OUT, and one line for each connection into OUT.log.
import socket,sys,os,struct,threading,time
mode,out=sys.argv[1:3]; N=0xffffffff; path=os.environ['XDG_RUNTIME_DIR']+'/pulse/native'; os.makedirs(os.path.dirname(path),exist_ok=True)
if os.path.exists(path): os.remove(path)
u=socket.socket(socket.AF_UNIX); u.bind(path); u.listen(0 if mode=='full' else 128); log=open(out+'.log','w',buffering=1); data=open(out,'wb',buffering=0); t0=time.time(); count=0
if mode=='full':
    keep=[]
    for i in range(9):
        s=socket.socket(socket.AF_UNIX); s.setblocking(False)
        try: s.connect(path); keep.append(s)
        except BlockingIOError: break
    log.write('full after %d\n'%len(keep)); time.sleep(600)
def msg(*f): b=b''.join(b'L'+struct.pack('>I',x) for x in f); return struct.pack('>5I',len(b),N,0,0,0)+b
def serve(s,n):
    got=0; stop=[False]; lock=threading.Lock()
    def send(b):
        with lock: s.sendall(b)
    def ask():
        try:
            t=time.time(); given=0
            while not stop[0]:
                time.sleep(.01)
                if mode=='greedy': send(msg(61,N,7,N)); continue
                due=int((time.time()-t)*384000)//8*8
                if due>given: send(msg(61,N,7,due-given)); given=due
        except OSError: pass
    try:
        f=s.makefile('rb')
        while True:
            h=f.read(20)
            if len(h)<20: break
            size,ch=struct.unpack('>5I',h)[:2]; b=f.read(size)
            if ch!=N: got+=size; data.write(b); continue
            c,tag=struct.unpack('>I',b[1:5])[0],struct.unpack('>I',b[6:10])[0]
            if mode=='mute': continue
            if mode=='slow' and c==8: time.sleep(3)
            if c==8: send(msg(0,tag,1) if mode=='refuse' else msg(2,tag,0x80000023))
            elif c==9: send(msg(2,tag,3))
            elif c==3:
                if mode=='nodev': send(msg(0,tag,5)); continue
                send(msg(2,tag,7,1,15360))
                if mode!='hang': threading.Thread(target=ask,daemon=True).start()
                if mode=='die' and n==1: threading.Timer(1,lambda:s.shutdown(2)).start()
            else: send(msg(2,tag))
    except OSError as e: log.write('error %s\n'%e)
    stop[0]=True; log.write('%.2f connection %d ends, %d bytes\n'%(time.time()-t0,n,got)); s.close()
while True:
    s,_=u.accept(); count+=1; log.write('%.2f connection %d\n'%(time.time()-t0,count)); threading.Thread(target=serve,args=(s,count),daemon=True).start()
