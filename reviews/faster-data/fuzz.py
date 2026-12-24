import random,sys,os,subprocess,shutil,time,json,stat,hashlib
OLD,NEW,mode,seed,secs=sys.argv[1],sys.argv[2],sys.argv[3],int(sys.argv[4]),float(sys.argv[5])
R=random.Random(seed*1000003+len(mode))
W=f"/dev/shm/zzr-{mode}-{seed}"
pick=R.choice
def snap(d):
    out={}
    for p,ds,fs in os.walk(d):
        for n in ds+fs:
            q=os.path.join(p,n); r=os.path.relpath(q,d)
            if r.startswith('.tanda'): continue
            s=os.lstat(q)
            if stat.S_ISLNK(s.st_mode): out[r]=('l',os.readlink(q))
            elif stat.S_ISDIR(s.st_mode): out[r]=('d',s.st_mode)
            else:
                try: c=open(q,'rb').read()
                except OSError: c=b'?'
                out[r]=('f',s.st_mode,c,s.st_nlink)
    return out
def wipe(d):
    if os.path.lexists(d):
        subprocess.run(['chmod','-R','u+rwX',d],stderr=subprocess.DEVNULL); shutil.rmtree(d,ignore_errors=True)
def at_stdin(pid):
    try:
        for t in os.listdir(f'/proc/{pid}/task'):
            if open(f'/proc/{pid}/task/{t}/syscall').read().startswith('0 0x0 '): return True
    except OSError: pass
    return False
def go(exe,setup,prog,args,meanwhile,undo):
    wipe(W); os.makedirs(W+'/p'); setup(W+'/p'); open(W+'/x.tanda','wb').write(prog)
    p=subprocess.Popen([exe,*args,'--root',W+'/p',W+'/x.tanda'],stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=subprocess.PIPE,cwd=W+'/p')
    if meanwhile:
        end=time.time()+20
        while p.poll() is None and not at_stdin(p.pid) and time.time()<end: time.sleep(0.001)
        subprocess.run(['sh','-c',meanwhile],cwd=W+'/p',stderr=subprocess.DEVNULL)
    try: o,e=p.communicate(b'',timeout=90)
    except subprocess.TimeoutExpired: p.kill(); o,e=p.communicate(); e+=b'TIMEOUT'
    res=[p.returncode,o,e,snap(W+'/p')]
    if undo:
        u=subprocess.run([exe,'undo','--root',W+'/p'],capture_output=True,cwd=W+'/p')
        import re
        res+=[u.returncode,re.sub(rb'\d+ (seconds?|minutes?)( ago)?',b'',u.stdout),u.stderr,snap(W+'/p')]
    return res
# ---- data
STR=['a','','same','north','ñandú','x,y','q"q','l\nm','\r','\r\n','\t','\\','\x01','\x02','\x7f','\ufeff','\u2028','😀','a'*31,'a'*32,'a'*33,'ñ'*16,'ñ'*17,'nul\0l','null','true','1','-0','01','+5',' 7','1e5','NaN','inf','12345678','1234567"','123456\\8',' lead','</x>','\x1f\x1f']
def text():
    k=R.random()
    if k<.55: return pick(STR)
    if k<.8: return 'w%d'%R.randrange(400)
    return ''.join(pick('abñ",\n\r\\ 0😀\x02') for _ in range(R.randrange(40)))
INTS=['0','-0','1','42','-7','999999999999999999','1000000000000000000','9223372036854775807','9223372036854775808','-9223372036854775808','-9223372036854775809','1'*40,'1'*41,'01','--1','-','+1','1_0','0x1','123456789012345678']
FL=['0.0','-0.0','1.5','.5','1.','1e308','1e309','-1e999','1e-400','0.1','123456789012345.6','99999999999999.9','999999999999999.9','0.000000000000001','0.30000000000000004','1E5','1e','1.2.3','9007199254740993.0','9007199254740993','4.35','2.675','1.7976931348623157e308','5e-324','00.5','0.10','100000000000000.0']
class T: pass
def ty(d,csv=False):
    ks=['Str','Int','Float','Bool','Enum','Json']+(['Opt'] if True else [])
    if d>0 and not csv: ks+=['List','Rec','Rec','MapS','MapI','MapT','Tup','EnumA','Res','Rec']
    k=pick(ks)
    if k=='Opt':
        i=ty(d-1,csv)
        if i[0]=='Opt': i=('Int',)
        return ('Opt',i)
    if k in('List','MapS','MapI','MapT'): return (k,ty(d-1))
    if k=='Rec': return rec(d-1)
    if k=='Tup': return ('Tup',[ty(d-1) for _ in range(R.randrange(2,4))])
    if k=='Res': return ('Res',ty(d-1))
    return (k,)
NAMES=['a','b','id','name','score','x1','long_name_that_is_longer_than_thirty_two_bytes','e','n','type_']
def rec(d,csv=False):
    n=R.randrange(1,7); return ('Rec',[(m,ty(d,csv)) for m in R.sample(NAMES,n)])
def show(t):
    k=t[0]
    return {'Str':'Str','Int':'Int','Float':'Float','Bool':'Bool','Json':'Json','Enum':'Color','EnumA':'Shape'}.get(k) or {
     'Opt':lambda:f'Option<{show(t[1])}>','List':lambda:f'[{show(t[1])}]','MapS':lambda:'{Str: %s}'%show(t[1]),'MapI':lambda:'{Int: %s}'%show(t[1]),
     'MapT':lambda:'{(Str, Int): %s}'%show(t[1]),'Tup':lambda:'('+', '.join(map(show,t[1]))+')','Res':lambda:f'Result<{show(t[1])}, Str>',
     'Rec':lambda:'{'+', '.join(f'{n}: {show(x)}' for n,x in t[1])+'}'}[k]()
def js(s):
    r=R.random()
    if r<.7: return json.dumps(s,ensure_ascii=False)
    if r<.95: return json.dumps(s)
    return '"'+s+'"'
def anyj(d):
    k=R.randrange(8 if d>0 else 5)
    if k==0: return js(text())
    if k==1: return pick(INTS[:10])
    if k==2: return pick(FL)
    if k==3: return pick(['true','false','null'])
    if k==4: return str(R.randrange(100))
    if k==5: return '['+','.join(anyj(d-1) for _ in range(R.randrange(4)))+']'
    ns=R.sample(NAMES+['ñ','q"','','\x01'],R.randrange(6))
    if R.random()<.05 and ns: ns.append(ns[0])
    return '{'+pick([',',' , ',',\n'] ).join(js(n)+pick([':',': ','\t:'])+anyj(d-1) for n in ns)+'}'
def val(t):
    if R.random()<.01: return anyj(1)
    k=t[0]
    if k=='Str': return js(text())
    if k=='Int': return pick(INTS[:5]*3+INTS) if R.random()<.12 else str(R.randrange(-1000,100000))
    if k=='Float': return pick(FL) if R.random()<.2 else pick([str(R.randrange(1000)),'%.2f'%(R.random()*1000),repr(R.random()*10**R.randrange(12))])
    if k=='Bool': return pick(['true','false'])
    if k=='Json': return anyj(2)
    if k=='Enum': return pick(['"Red"','"Blue"','"Red"','"Blue"','"Red"','"red"','"Bl\\u0075e"'])
    if k=='EnumA': return pick(['"Dot"','{"Circle":1.5}','{"Box":[1,2.5]}','{"Box":[1,2.5]}','{"Box":[1]}','{"Circle":1,"x":2}'] if R.random()<.1 else ['"Dot"','{"Circle":1.5}','{"Box":[1,2.5]}'])
    if k=='Opt': return 'null' if R.random()<.3 else val(t[1])
    if k=='List': return '['+','.join(val(t[1]) for _ in range(R.randrange(5)))+']'
    if k=='MapS': return '{'+','.join(js(pick(NAMES) if R.random()<.7 else text())+':'+val(t[1]) for _ in range(R.randrange(5)))+'}'
    if k=='MapI': return '{'+','.join('"%s":'%R.randrange(50)+val(t[1]) for _ in range(R.randrange(4)))+'}'
    if k=='MapT': return '{'+','.join(js(json.dumps([text(),R.randrange(9)]))+':'+val(t[1]) for _ in range(R.randrange(4)))+'}'
    if k=='Tup': return '['+','.join(map(val,t[1]))+']'
    if k=='Res': return '{"Ok":%s}'%val(t[1]) if R.random()<.7 else '{"Err":%s}'%js(text())
    fs=list(t[1])
    if R.random()<.15: R.shuffle(fs)
    out=[]
    for n,x in fs:
        if x[0]=='Opt' and R.random()<.2 or R.random()<.004: continue
        out.append((js(n) if R.random()<.97 else '"'+''.join('\\u%04x'%ord(c) for c in n)+'"',val(x)))
    if R.random()<.1: out.insert(R.randrange(len(out)+1),(js(pick(['more','ñ','z','']+NAMES[:2])),anyj(1)))
    if R.random()<.005 and out: out.append(out[0])
    s=pick([':',': ',' :'])if R.random()<.2 else ':'
    return '{'+(', ' if R.random()<.2 else ',').join(a+s+b for a,b in out)+'}'
JUNK=[b'\xff',b'\xc3',b'\xed\xa0\x80',b'"',b'\\',b',',b':',b'{',b'}',b'[',b']',b'\n',b'\r',b'\0',b'\x1f',b'null',b'1',b'-',b'.',b'\xef\xbb\xbf',b'\\u12',b'\\ud800',b'//x\n',b"'",b' ',b'\xe2\x80\xa8']
def breakit(b,p=.35):
    if R.random()>p: return b
    b=bytearray(b)
    for _ in range(R.randrange(1,4)):
        i=R.randrange(len(b)+1); k=R.randrange(5)
        if k==0: del b[i:i+R.randrange(1,4)]
        elif k==1: del b[i:]
        elif k==2 and b: j=R.randrange(len(b)); b[i:i]=b[j:j+R.randrange(20)]
        else: b[i:i]=pick(JUNK)
    return bytes(b)
def enc(s):
    r=R.random()
    if r<.06: return '\ufeff'.encode()+s.encode('utf-8','surrogatepass')
    if r<.09: return b'\xff\xfe'+s.encode('utf-16-le','surrogatepass')
    return s.encode('utf-8','surrogatepass')
HEAD='needs write\nenum Color { Red, Blue }\nenum Shape { Dot, Circle(Float), Box(Int, Float) }\n'
def cell(t):
    k=t[0]
    if R.random()<.01: return ''
    if k=='Opt': return '' if R.random()<.4 else cell(t[1])
    if k in('Str','Json'): s=text()
    elif k=='Int': s=pick(INTS) if R.random()<.03 else str(R.randrange(100000))
    elif k=='Float': s=pick(FL+['NaN','inf','-inf','infinity','nan']) if R.random()<.05 else '%.2f'%(R.random()*100)
    elif k=='Bool': s=pick(['true','false','True','FALSE',' true'])
    else: s=pick(['Red','Blue'])
    if any(c in s for c in ',"\n\r') and R.random()<.97 or R.random()<.1: return '"'+s.replace('"','""')+'"'
    return s
def limits():
    a=[]
    if R.random()<.25: a+=['--steps',str(pick([5,50,200,1000,3000,10000]))]
    if R.random()<.15: a+=['--json']
    if R.random()<.1: a+=['--all']
    if R.random()<.1: a+=['--plan']
    return a
def data_case():
    f=pick(['json','json','json','csv','csv','jsonl','yaml','text','deep'])
    if f=='csv':
        t=rec(0,True); cols=[n for n,_ in t[1]]; use=list(t[1]); rng=R.random()
        file=list(t[1])
        if rng<.3: R.shuffle(file)
        if R.random()<.2: file.append((pick(['more','ñ','']+cols[:1]),('Str',)))
        if R.random()<.1: file.pop()
        e=pick(['\n','\n','\r\n','\r'])
        rows=[','.join(n if R.random()<.95 else '"%s"'%n for n,_ in file)]
        for _ in range(pick([0,1,3,20,700])):
            r=[cell(x) for _,x in file]
            if R.random()<.002: r=r[:-1]
            if R.random()<.002: r.append('z')
            rows.append(','.join(r)+(e if R.random()<.03 else ''))
        s=e.join(rows)+(e if R.random()<.7 else '')
        p=f'let d = read("d").csv::<{show(t)}>();\nlet m = try {{ read("d").csv() }};\nprint(m);\nwrite("o.csv", d.csv());\nwrite("o.json", d.to_json_pretty());\nprint(try {{ read("o.csv").csv::<{show(t)}>() == d }});\nd\n'
        if R.random()<.3: p=f'let d = read("d").csv::<{{Str: {show(ty(0,True))}}}>();\nwrite("o.csv", d.csv());\nd\n'
        if R.random()<.2: p='let mut d = read("d").csv();\nfor i in 0..d.len() { d[i]["new"] = "x"; d[i]["a"] = "y"; }\nwrite("o.csv", d.csv());\nd\n'
    elif f=='yaml':
        t=ty(2); s=val(t); p=f'let d = read("d").yaml::<{show(t)}>();\nprint(d.to_yaml());\nprint(d.to_json());\nd\n'
    elif f=='text':
        s=''.join(pick(['w%d'%R.randrange(20),'ñ',' ','  ','\n','\r\n','\r','\t','\x0b','\x0c','\x1c','\x85','\xa0','\u2003','1.5','-3','+4 ','999999999999999.9','1e3','\0']) for _ in range(R.randrange(200)))
        p='''let t = read("d");
let mut c: {Str: Int} = {:};
let mut g: {(Str, Str): Int} = {:};
for w in t.words() { c[w] = c.get(w).or(0) + 1; g[(w, w.lower())] = g.get((w, "z")).or(5) + c[w]; }
for l in t.lines() { print(l.to_json()); print(l.words()); print(try { l.trim().int() }); print(try { l.float() }); print(try { l.int() }); }
print(c); print(g); print(c.has("w1")); print(try { c["w2"] });
let mut ws = t.words(); for i in 0..ws.len() { ws[i] = ws[i] + "!"; }
print(ws); print(t.words());
c.remove("w3"); (c, g.keys(), t.lines().len())
'''
    elif f=='deep':
        n=pick([10,63,64,99,100,127,128,129,199,200,255,256,257,500,5000]); o=pick(['[','{"a":','{"a":[']); c={'[':']','{"a":':'}','{"a":[':']}'}[o]
        s=o*n+pick(['1','','null','"x"'])+c*n; p='let d = read("d").json();\nwrite("o", d.to_json());\nd\n'
    elif f=='jsonl':
        t=rec(1); s=pick(['\n','\r\n','\n\n']).join(val(t).replace('\n',' ') for _ in range(pick([0,1,5,60])))
        p=f'let d = read("d").jsonl::<{show(t)}>();\nprint(try {{ read("d").jsonl() }});\nd\n'
    else:
        t=('List',rec(2)) if R.random()<.7 else ty(3)
        s='['+pick([',',', ',',\n']).join(val(t[1]) for _ in range(pick([0,1,2,5,40,300])))+']' if t[0]=='List' else val(t)
        q=R.random()
        if q<.6: p=f'let d = read("d").json::<{show(t)}>();\nwrite("o", d.to_json());\nwrite("o2", d.to_json_pretty());\nprint(d == read("o").json::<{show(t)}>());\nprint(try {{ read("d").json() }});\nd\n'
        else: p='''let mut d = read("d").json();
print(d.to_json());
print(try { d[0].keys() }); print(try { d[1].a }); print(try { d.get("id") }); print(try { d[0].get("name") }); print(try { d[0].has("b") });
let r = try { d[0].a = 5; d[1].set("zz", d[0]); d[1].remove("id"); d[1].b.c = 1; };
print(r); print(d == read("d").json());
write("o", d.to_json_pretty());
d
'''
    b=breakit(enc(s))
    def setup(d): open(d+'/d','wb').write(b)
    return setup,(HEAD+p).encode(),limits(),None,False,b
# ---- files
P=['a.txt','b.txt','d/a.txt','d/b.txt','d/e/c.txt','n/x.txt','n/m/y.txt','ro.txt','rod/z.txt','link.txt','ld/a.txt','dang','big.txt','crlf.txt','bom.txt','bin','d','n','ld','empty','ed','../out.txt','d/../a.txt','./b.txt','cr.txt','a.txt/x','fifo','u16.txt','secret']
LN=['fetchUser','one','two','x = 1','','}','fn a() {','ñ']
LN2=LN+['two\nlines']
def body(n=None):
    e=pick(['\n','\n','\n','\r\n','\r','\n\r']); n=R.randrange(12) if n is None else n
    return ''.join(pick(LN)+(' %d'%R.randrange(5) if R.random()<.5 else '')+e for _ in range(n))+pick(['','','x'])
def q(s): return json.dumps(s,ensure_ascii=False).replace('{','{')
def op(d=0):
    p=lambda: q(pick(P)); k=R.randrange(24 if d<2 else 22)
    if k<3: return f'print(try {{ read({p()}) }});' if R.random()<.7 else f'read({p()});'
    if k<6: s=f'write({p()}, {q(body())});'
    elif k==6: s=f'append({p()}, {q(body(1))});'
    elif k<9: s=f'edit_all({p()}, {q(pick(LN[:4]))}, {q(pick(LN2))});'
    elif k==9: s=f'edit({p()}, {q(pick(LN[:4]))}, {q(pick(LN))});'
    elif k==10: s=f'remove({p()});'
    elif k==11: s=f'remove_all({p()});'
    elif k<14: s=f'rename({p()}, {p()});'
    elif k<16: s=f'copy({p()}, {p()});'
    elif k==16: s=f'print(files({q(pick(["**/*","*","d/**","n/**","ld/*"]))}).map(|f| (f.path, f.size, f.dir)));'
    elif k==17: s=f'print((exists({p()}), try {{ stat({p()}).size }}));'
    elif k==18:
        a=pick(P[:7]); s='patch(%s);'%q(f'--- a/{a}\n+++ b/{a}\n@@ -1,1 +1,1 @@\n-{pick(LN[:3])}\n+zz\n') if R.random()<.7 else 'patch(%s);'%q(f'--- /dev/null\n+++ b/{a}\n@@ -0,0 +1 @@\n+new\n')
    elif k==19: s=f'print(search("**", {q(pick(["fetch","one","x"]))}));'
    elif k==20: s=f'for f in files("**/*.txt") {{ if read(f.path).contains("fetchUser") {{ edit_all(f.path, "fetchUser", {q(pick(["loadUser","u"]))}); }} }}'
    elif k==21: s=f'exec("sh", ["-c", {q(pick(SH))}]);'
    else: return 'print(try { '+' '.join(op(d+1) for _ in range(R.randrange(1,5)))+(' fail("no"); ' if R.random()<.4 else '')+' });'
    if R.random()<.8: s='print(try { '+s+' });'
    return s
SH=['rm -rf d','rm -f a.txt','echo z > a.txt','echo z >> d/a.txt','mkdir -p n; echo q > n/x.txt','chmod 444 a.txt','chmod 755 b.txt','rm -rf d; ln -s ld d','ln -sf b.txt a.txt','rm -f a.txt; mkdir a.txt','mv d dd; mkdir d','chmod 555 d','touch a.txt','rm -f d/a.txt','mv d/a.txt d/q; cp d/q d/a.txt; rm d/q','echo fetchUser > d/a.txt','mv d dd; ln -s dd d','mv a.txt t; mv b.txt a.txt; mv t b.txt','rm -rf d; echo f > d','cat a.txt','chmod 000 a.txt','rm -rf n ed','true']
def file_case():
    cont={n:body() for n in P[:5]}; big='one line\n'*150000 if R.random()<.05 else 'fetchUser\n'*300
    u=body(4)
    def setup(d):
        W=lambda n,b: (os.makedirs(os.path.dirname(d+'/'+n) or d,exist_ok=True),open(d+'/'+n,'wb').write(b))
        for n,b in cont.items(): W(n,b.encode())
        W('ro.txt',b'one\nfetchUser\n'); os.chmod(d+'/ro.txt',0o444); W('rod/z.txt',b'one\n'); os.chmod(d+'/rod',0o555)
        W('real/a.txt',b'one\ntwo\n'); os.symlink('b.txt',d+'/link.txt'); os.symlink('real',d+'/ld'); os.symlink('nowhere',d+'/dang')
        W('big.txt',big.encode()); W('crlf.txt',b'one\r\nfetchUser\r\n'); W('bom.txt',b'\xef\xbb\xbfone\n'); W('bin',b'\0\xff\xfeone\n'); W('empty',b''); os.mkdir(d+'/ed'); W('cr.txt',b'one\rtwo\rfetchUser')
        os.mkfifo(d+'/fifo'); W('u16.txt',b'\xff\xfe'+u.encode('utf-16-le')); W('secret',b'one\n'); os.chmod(d+'/secret',0); os.chmod(d+'/b.txt',0o750)
        open(d+'/../out.txt','w').write('one\n')
    ops=[op() for _ in range(R.randrange(1,14))]; mw=None
    if R.random()<.5: ops.insert(R.randrange(len(ops)+1),'stdin();'); mw=pick(SH)+('; '+pick(SH) if R.random()<.4 else '')
    if R.random()<.12: ops.append('fail("end");')
    a=['--allow-exec']+limits()
    if R.random()<.06: a.append('--read-only')
    if R.random()<.1: a+=['--allow-write',W+'/']
    return setup,('needs write, exec, read\n'+'\n'.join(ops)+'\n"done"\n').encode(),a,mw,True,b''
n=bad=0; codes={}; end=time.time()+secs
while time.time()<end:
    setup,prog,args,mw,undo,b=(data_case if mode=='data' else file_case)()
    a=go(OLD,setup,prog,args,mw,undo); c=go(NEW,setup,prog,args,mw,undo); n+=1
    k=(a[2] or a[1])[:4].decode('latin1') if a[0] else 'ok'; codes[k]=codes.get(k,0)+1
    if a!=c:
        a2=go(OLD,setup,prog,args,mw,undo); c2=go(NEW,setup,prog,args,mw,undo)
        same=a2!=a or c2!=c
        bad+=1
        if bad<=12:
            print('#### DIFFERENT' + (' (not stable)' if same else ''),mode,seed,n,args,'meanwhile:',mw); print(prog.decode('utf-8','replace')[:3000]); print('data',b[:1500])
            for i,(x,y) in enumerate(zip(a,c)):
                if x!=y:
                    if isinstance(x,dict):
                        for f in sorted(set(x)|set(y)):
                            if x.get(f)!=y.get(f): print(i,f,str(x.get(f))[:300],'|||',str(y.get(f))[:300])
                    else: print(i,'OLD',str(x)[-1200:]); print(i,'NEW',str(y)[-1200:])
wipe(W); print(mode,seed,'cases',n,'different',bad,dict(sorted(codes.items(),key=lambda x:-x[1])[:14]))
