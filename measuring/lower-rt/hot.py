# joins callgrind's counts per address with the disassembly: hot.py NAME MIN
import re,sys,subprocess
name,least=sys.argv[1],int(sys.argv[2])
base=None;fn=None;cost={};last=0
infn=False;skip=False
names={}
cur=None
for line in open(f'cg/{name}.native.cg',encoding='utf-8',errors='replace'):
    line=line.rstrip('\n')
    m=re.match(r'^(c?)(fn|ob|fl|fi|fe)=\((\d+)\)(?: (.*))?$',line)
    if m:
        c,k,i,n=m.groups()
        key=('fn' if k=='fn' else 'ob' if k=='ob' else 'f',i)
        if n is not None: names[key]=n
        if k=='fn' and not c: cur=names[key]
        continue
    if line.startswith('calls='): skip=True; continue
    m=re.match(r'^(0x[0-9a-f]+|\+\d+|-\d+|\*)\s+(\S+)(?:\s+(\d+))?$',line)
    if m:
        a=m[1]
        if a.startswith('0x'): last=int(a,16)
        elif a[0]=='+': last+=int(a[1:])
        elif a[0]=='-': last-=int(a[1:])
        if skip: skip=False; continue
        if m[3] and cur and 0x15600000<=last<0x15800000: cost[last]=cost.get(last,0)+int(m[3])
lo=0x156bb000
for line in open(f'lr-out/{name}.asm',encoding='utf-8',errors='replace'):
    m=re.match(r'^\s*([0-9a-f]+):\t[0-9a-f ]+\t(.*)$',line)
    if not m: continue
    c=cost.get(lo+int(m[1],16),0)
    if c>=least: print(f"{c:>10} {m[1]:>5} {m[2]}")
