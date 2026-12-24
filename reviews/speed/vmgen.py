"""python3 vmgen.py SEED FROM TO > programs : random programs as text, for what compare.rs does not make: records with Float, Str, lists
and records inside, records of maps, tuples, changes in place during loops and lambdas, aliases, try in the middle, constants of Float."""
import random, sys
HEAD = '''needs write
const K: Int = 7;
const KF: Float = 0.1;
struct P { a: Int, b: Float }
struct R { n: Int, f: Float, s: Str, t: [Int], p: P, o: Option<Int>, q: Bool }
fn deep(n: Int, r: R) -> Int { if n <= 0 { r.n } else { deep(n - 1, r) + r.t.len() } }
fn swap(r: R) -> R { let mut r = r; r.n = r.t.len(); r.s = r.s + "'"; r }
fn bump(rs: [R], i: Int) -> [R] { let mut rs = rs; rs[i].n += 1; rs[i].t.push(i); rs }
'''
T = ['I','F','B','S','LI','LF','LP','LR','P','R','MI','MR','OI','OR','TP']
NAME = {'I':'Int','F':'Float','B':'Bool','S':'Str','LI':'[Int]','LF':'[Float]','LP':'[P]','LR':'[R]','P':'P','R':'R','MI':'{Str: Int}','MR':'{Str: R}','OI':'Option<Int>','OR':'Option<R>','TP':'(Int, P)'}
FIELDS = {'I':['n'],'F':['f'],'S':['s'],'LI':['t'],'P':['p'],'OI':['o'],'B':['q']}
class G:
    def __init__(s, seed):
        s.r = random.Random(seed); s.v = []; s.c = 0; s.loop = 0; s.ret = None; s.quiet = False
    def n(s, k): return s.r.randrange(k)
    def one(s, l): return s.r.choice(l)
    def new(s, t, mut):
        s.c += 1; name = 'v%d' % s.c; s.v.append((name, t, mut)); return name
    def var(s, t, mut=False):
        f = [n for n, u, m in s.v if u == t and (m or not mut)]
        if not f: return None
        return f[max(s.n(len(f)), s.n(len(f)))]
    def lit(s, t):
        r = s
        if t == 'I': return s.one(['0','1','2','3','(-1)','2','1','0','K','10','(-3)','1000','2147483647','(-2147483648)','9223372036854775807','(-9223372036854775807)']) if s.n(14)==0 else str(s.n(4))
        if t == 'F': return s.one(['0.0','(-0.0)','1.5','0.1','KF','1e300','(-2.0)','3.0','1e-320','0.5','(0.0 / 0.0)','(1.0 / 0.0)'])
        if t == 'B': return s.one(['true','false'])
        if t == 'S': return s.one(['""','"a"','"bc"','"ñ"','"k0"','"k1"','"a text that is longer than it"'])
        if t == 'LI': return '[' + ', '.join(s.lit('I') for _ in range(1+s.n(4))) + ']'
        if t == 'LF': return '[' + ', '.join(s.lit('F') for _ in range(1+s.n(4))) + ']'
        if t == 'P': return 'P { a: %s, b: %s }' % (s.lit('I'), s.lit('F'))
        if t == 'R': return 'R { n: %s, f: %s, s: %s, t: %s, p: %s, o: %s, q: %s }' % tuple(s.lit(x) for x in ['I','F','S','LI','P','OI','B'])
        if t in ('LP','LR'): return '[' + ', '.join(s.lit(t[1]) for _ in range(1+s.n(4))) + ']'
        if t == 'MI': return '{' + ', '.join('"k%d": %s' % (i, s.lit('I')) for i in range(1+s.n(3))) + '}'
        if t == 'MR': return '{' + ', '.join('"k%d": %s' % (i, s.lit('R')) for i in range(1+s.n(3))) + '}'
        if t == 'OI': return s.one(['None','Some(1)','Some(4)'])
        if t == 'OR': return 'Some(%s)' % s.lit('R') if s.n(3) else 'None'
        if t == 'TP': return '(%s, %s)' % (s.lit('I'), s.lit('P'))
    def idx(s, d): return s.one('00000112') if s.n(7) else s.one(['-1', s.ex('I', d)])
    def key(s, d): return '"k%d"' % s.n(3) if s.n(4) else s.ex('S', d)
    # a list of records and a lambda over it that mostly reads fields only
    def lam(s, elem, gives, d, params='x'):
        old, s.v = s.v, [(n, t, False) for n, t, m in s.v]
        loop, s.loop = s.loop, 0; ret, s.ret = s.ret, gives
        x = s.new(elem, False)
        if s.n(3):
            s.v = s.v[:-1]; body = s.fielded(x, elem, gives, d)
        else: body = s.ex(gives, d)
        if s.n(5) == 0: body = '{ ' + s.stmts(d, 2) + body + ' }'
        elif body.startswith('{'): body = '(%s)' % body
        s.v = old; s.loop = loop; s.ret = ret
        return '|%s| %s' % (x, body)
    def part(s, x, elem, t):
        if elem == 'P': return {'I': x+'.a', 'F': x+'.b'}.get(t)
        if elem == 'R':
            if t == 'I' and s.n(3) == 0: return s.one([x+'.t[0]', x+'.p.a', x+'.t.len()', x+'.s.len()', x+'.t[%s.n]' % x])
            if t == 'F' and s.n(3) == 0: return x+'.p.b'
            if t in FIELDS: return x+'.'+FIELDS[t][0]
    def fielded(s, x, elem, t, d):
        p = s.part(x, elem, t)
        if t == 'B':
            u = s.one(['I','F'] + (['S','LI'] if elem == 'R' else []))
            return '%s %s %s' % (s.part(x, elem, u), s.one(['<','<=','>','>=','==','!=']), s.one([s.part(x, elem, u), s.lit(u), s.ex(u, d)]))
        if t in 'IF' and p: return '%s %s %s' % (p, s.one('+-*/' if s.n(3) == 0 else '+-*'), s.one([s.part(x, elem, t), s.lit(t), s.ex(t, d)]))
        if t == 'S' and p: return 'f"{%s}-{%s}"' % (p, x+'.n')
        return p or s.ex(t, d)
    def lst(s, d):
        e = s.one('PR'); return e, s.ex('L'+e, d)
    def ex(s, t, d):
        if d <= 0 or s.n(6) == 0:
            v = s.var(t)
            return v if v and s.n(4) else s.lit(t)
        d -= 1; k = s.n(20)
        if k == 0: return 'if (%s) { %s } else { %s }' % (s.cond(d), s.ex(t, d), s.ex(t, d)) if s.n(2) else '(if (%s) { %s } else { %s })' % (s.cond(d), s.ex(t, d), s.ex(t, d))
        if k == 1:
            keep = list(s.v); b = s.stmts(d, 3); e = s.ex(t, d); s.v = keep
            return '({ %s %s })' % (b, e)
        if k == 2:
            keep = list(s.v); lo, s.loop = s.loop, 0; b = s.stmts(d, 3); e = s.ex(t, d); s.v = keep; s.loop = lo
            return '(match try { %s %s } { Ok(x) => x, Err(e) => { %s %s } })' % (b, e, 'print(e);' if not s.quiet else '', s.ex(t, d))
        if k == 3:
            e, l = s.lst(d)
            old, s.v = s.v, [(n, u, False) for n, u, m in s.v]; loop, s.loop = s.loop, 0; ret, s.ret = s.ret, t
            x = s.new(e, False); acc = s.new(t, False)
            s.v = [q for q in s.v if q[0] != x]
            body = s.ex(t, d)
            if t in 'IFS' and s.n(3): body = '%s + %s' % (acc, s.fielded(x, e, t, d) if t != 'S' else s.part(x, e, 'S') or '"z"')
            s.v = old; s.loop = loop; s.ret = ret
            return '%s.fold(%s, |%s, %s| %s)' % (l, s.ex(t, d), acc, x, '(%s)' % body)
        if k in (4, 5, 6):
            # a field or an item of something
            o = []
            if t in FIELDS:
                f = FIELDS[t][0]
                o += [lambda: '%s.%s' % (s.ex('R', d), f), lambda: '%s[%s].%s' % (s.var('LR') or s.lit('LR'), s.idx(d), f), lambda: '%s[%s].%s' % (s.var('LR') or s.lit('LR'), s.idx(d), f), lambda: '%s[%s].%s' % (s.var('MR') or s.lit('MR'), s.key(d), f)]
            if t in ('I','F'):
                g = {'I':'a','F':'b'}[t]
                o += [lambda: '%s.%s' % (s.ex('P', d), g), lambda: '%s[%s].%s' % (s.var('LP') or s.lit('LP'), s.idx(d), g), lambda: '%s.1.%s' % (s.ex('TP', d), g), lambda: '%s[%s].p.%s' % (s.var('LR') or s.lit('LR'), s.idx(d), g), lambda: '%s[%s]' % (s.ex('L'+t, d), s.idx(d))]
            if t in 'PR': o += [lambda: '%s[%s]' % (s.ex('L'+t, d), s.idx(d))]*2
            if t == 'R': o += [lambda: '%s[%s]' % (s.ex('MR', d), s.key(d)), lambda: 'swap(%s)' % s.ex('R', d)]
            if o: return s.one(o)()
        if k == 7 and t in ('I','F','S','R','P','OI','LI'):
            # match on a record or an option with patterns that take parts
            x, y = 'm%d' % s.c, 'w%d' % s.c; s.c += 1
            keep = list(s.v)
            if s.n(2):
                h = s.ex('OR', d); h = '[%s].get(5)' % s.lit('R') if 'None' in h else h; s.v.append((x, 'R', False)); a = s.one([s.fielded(x, 'R', t, d), s.ex(t, d)]); s.v = keep
                return '(match (%s) { Some(%s) => %s, None => %s })' % (h, x, '(%s)' % a, s.ex(t, d))
            h = s.ex('R', d); s.v += [(x, 'I', False), (y, 'LI', False)]; a = s.ex(t, d); s.v = keep
            return '(match (%s) { R { n: %s, t: %s, q: true, .. } if %s > 0 => %s, _ => %s })' % (h, x, y, x, '(%s)' % a, s.ex(t, d))
        if k == 8 and t in ('LI','LF','LP','LR','I','F'):
            e, l = s.lst(d)
            if t[0] == 'L': return '%s.map(%s)' % (l, s.lam(e, t[1], d))
        if t == 'I':
            c = s.n(9)
            if c < 4: return '(%s %s %s)' % (s.ex('I', d), s.one('+-*+-*+-/%'), s.ex('I', d))
            if c == 4: e, l = s.lst(d); return '%s.count(%s)' % (l, s.lam(e, 'B', d))
            if c == 5: return '%s.len()' % s.ex(s.one(['LI','LR','S','MI']), d)
            if c == 6: return 'deep(%s, %s)' % (s.lit('I') if s.n(9)==0 else str(s.n(5)), s.ex('R', d))
            if c == 7: return '%s.sum()' % s.ex('LI', d)
            return '%s.get(%s).or(%s)' % (s.ex('MI', d), s.key(d), s.ex('I', d))
        if t == 'F':
            c = s.n(8)
            if c < 4: return '(%s %s %s)' % (s.ex('F', d), s.one('+-*/'), s.one([s.ex('F', d), s.lit('F'), str(s.n(4))]))
            if c == 4: return '(%s %s %s)' % (s.lit('F'), s.one('+-*/'), s.ex('F', d))
            if c == 5: return '%s.sqrt()' % s.ex('F', d)
            if c == 6: return '%s.float()' % s.ex('I', d)
            return '(-%s)' % s.ex('F', d)
        if t == 'B': return '(%s)' % s.cond(d)
        if t == 'S':
            c = s.n(5)
            if c == 0: return '(%s + %s)' % (s.ex('S', d), s.ex('S', d))
            if c == 1: return 'f"{%s}|{%s}"' % (s.name('I') , s.name(s.one(['F','R','LP','S'])))
            if c == 2: return '%s.upper()' % s.ex('S', d)
            if c == 3: e, l = s.lst(d); return '%s.map(%s).join(",")' % (l, s.lam(e, 'S', d)) if e == 'R' else '"p"'
            return '%s.str()' % s.ex(s.one(['I','F']), d)
        if t in ('LP','LR'):
            c = s.n(8); l = s.ex(t, d)
            if c == 0: return '(%s + %s)' % (l, s.ex(t, d))
            if c in (1, 2): return '%s.filter(%s)' % (l, s.lam(t[1], 'B', d))
            if c == 3: return '%s.sort_by(%s)' % (l, s.lam(t[1], s.one(['I','F','S']) if t == 'LR' else 'I', d))
            if c == 4 and t == 'LR': return 'bump(%s, %s)' % (l, s.idx(d))
            if c == 5: return '%s[%d..]' % (l, s.n(2))
            if c == 6 and s.n(2):
                q, s.quiet = s.quiet, True
                try: return '%s.par_map(%s)' % (l, s.lam(t[1], t[1], d))
                finally: s.quiet = q
            return '[%s, %s]' % (s.ex(t[1], d), s.ex(t[1], d))
        if t in ('LI','LF'):
            return s.one([lambda: '(%s + %s)' % (s.ex(t, d), s.ex(t, d)), lambda: '[%s, %s]' % (s.ex(t[1], d), s.ex(t[1], d)), lambda: '%s.sort()' % s.ex(t, d)])()
        if t in 'PR' and s.n(2):
            f = s.one([('n','I'),('f','F'),('t','LI'),('p','P'),('s','S')]) if t == 'R' else s.one([('a','I'),('b','F')])
            return '%s { %s: %s, ..%s }' % (t, f[0], s.ex(f[1], d), s.ex(t, d))
        if t == 'P': return 'P { a: %s, b: %s }' % (s.ex('I', d), s.ex('F', d))
        if t == 'R': e, l = 'R', s.ex('LR', d); return '%s.%s(%s).or(%s)' % (l, *s.one([('find', s.lam('R','B',d)), ('min_by', s.lam('R','I',d)), ('max_by', s.lam('R','F',d))]), s.ex('R', d))
        if t == 'OI': return s.one([lambda: '%s.position(%s)' % (s.ex('LR', d), s.lam('R','B',d)), lambda: 'Some(%s)' % s.ex('I', d), lambda: '%s.get(%s)' % (s.ex('LI', d), s.idx(d))])()
        if t == 'OR': return s.one([lambda: '%s.get(%s)' % (s.ex('LR', d), s.idx(d)), lambda: '%s.get(%s)' % (s.ex('MR', d), s.key(d)), lambda: '%s.find(%s)' % (s.ex('LR', d), s.lam('R','B',d))])()
        if t == 'TP': return '(%s, %s)' % (s.ex('I', d), s.ex('P', d))
        return s.lit(t)
    def name(s, t): return s.var(t) or {'I':'1','F':'2.5','S':'K','R':'KF','LP':'K'}[t]
    def cond(s, d):
        k = s.n(7); d -= 1
        if k < 4:
            t = s.one(['I','I','F','F','S','LI']); return '%s %s %s' % (s.ex(t, d) if s.n(3) else s.var(t) or s.lit(t), s.one(['<','<=','>','>=','==','!=']), s.ex(t, d) if s.n(2) else s.lit(t))
        if k == 4: return '%s == %s' % ((lambda t: (s.ex(t, d), s.ex(t, d)))(s.one(['R','LP','MI','OI'])))
        if k == 5: e, l = s.lst(d); return '%s.%s(%s)' % (l, s.one(['any','all']), s.lam(e, 'B', d))
        return '(%s && %s) || %s' % (s.ex('B', d), s.ex('B', d), s.ex('B', d))
    def place(s, t, d):
        o = []
        a = s.var(t, True)
        if a: o.append(lambda: a)
        lr, lp, mr, r, li, tp = (s.var(x, True) for x in ['LR','LP','MR','R','LI','TP'])
        if t in FIELDS:
            f = FIELDS[t][0]
            if lr: o += [lambda: '%s[%s].%s' % (lr, s.idx(d), f)]*4
            if mr: o += [lambda: '%s[%s].%s' % (mr, s.key(d), f)]*2
            if r: o += [lambda: '%s.%s' % (r, f)]*2
        if t in 'IF':
            g = {'I':'a','F':'b'}[t]
            if lp: o += [lambda: '%s[%s].%s' % (lp, s.idx(d), g)]*4
            if lr: o += [lambda: '%s[%s].p.%s' % (lr, s.idx(d), g)]*2
            if t == 'I' and lr: o.append(lambda: '%s[%s].t[%s]' % (lr, s.idx(d), s.idx(d)))
            if t == 'I' and li: o.append(lambda: '%s[%s]' % (li, s.idx(d)))
            if t == 'I' and s.var('MI', True): o.append(lambda: '%s[%s]' % (s.var('MI', True), s.key(d)))
        if t == 'R':
            if lr: o += [lambda: '%s[%s]' % (lr, s.idx(d))]*2
            if mr: o += [lambda: '%s[%s]' % (mr, s.key(d))]*2
        if t == 'P' and lp: o += [lambda: '%s[%s]' % (lp, s.idx(d))]*2
        return s.one(o)() if o else None
    def stmts(s, d, most): return ''.join(s.st(d) for _ in range(s.n(most + 1)))
    def body(s, d, most=4):
        keep = list(s.v); s.loop += 1; b = s.stmts(d, most); s.loop -= 1; s.v = keep; return b
    def st(s, d):
        k = s.n(26)
        if d <= 0: k = s.n(12)
        d -= 1
        if k < 4:
            t = s.one(T); e = s.ex(t, d); m = s.n(4) > 0; v = s.new(t, m); return 'let %s%s: %s = %s;\n' % ('mut ' if m else '', v, NAME[t], e)
        if k < 8:
            t = s.one(['I','I','F','F','S','LI','R','P','OI','LR']); e = s.ex(t, d) if s.n(3) else s.lit(t); p = s.place(t, d)
            if not p: return ''
            op = '=' if t in ('R','P','OI') or s.n(3) == 0 else s.one(['+=','-=','*=','+=','-=','*=','+=','/=','%=']) if t == 'I' else s.one(['+=','-=','*=','/=']) if t == 'F' else '+='
            return '%s %s %s;\n' % (p, op, s.lit('I') if op in ('/=','%=') and s.n(4) else e)
        if k == 8:
            p = s.place('LI', d)
            return s.one(['%s.push(%s);\n' % (p, s.ex('I', d)), '%s.pop();\n' % p, '%s.insert(0, %s);\n' % (p, s.ex('I', d)), '%s.remove(%s);\n' % (p, s.idx(d))]) if p else ''
        if k == 9:
            t = s.one('RP'); p = s.var('L'+t, True)
            return s.one(['%s.push(%s);\n' % (p, s.ex(t, d)), '%s.pop();\n' % p, '%s.insert(0, %s);\n' % (p, s.ex(t, d))]) if p else ''
        if k == 10:
            p = s.var('MR', True); return s.one(['%s.insert(%s, %s);\n' % (p, s.key(d), s.ex('R', d)), '%s.remove(%s);\n' % (p, s.key(d))]) if p else ''
        if k == 11:
            if s.quiet: return ''
            w = s.one([n for n, t, m in s.v] or ['K']); return s.one(['print(f"{%s}");\n' % w, 'write(f"{%s}", "x");\n' % w])
        if k in (12, 13, 14):
            # let x = xs[i], read by fields only, with changes in between
            t = s.one('RRP'); l = s.var('L'+t) ; m = s.var('MR')
            src = '%s[%s]' % (l, s.idx(d)) if l and s.n(4) else ('%s[%s]' % (m, s.key(d)) if t == 'R' and m else s.ex(t, d))
            x = 'z%d' % s.c; s.c += 1; b = 'let %s: %s = %s;\n' % (x, t, src)
            if l and s.n(2) and (l, 'L'+t, True) in s.v: 
                g = s.one(['n += 1','s = %s.s + "!"' % x,'t.push(%s.n)' % x,'f = %s.f / 3.0' % x,'p.a = %s.n' % x]) if t == 'R' else s.one(['a = %s.a * 2 + 1' % x,'b *= 1.5'])
                b += '%s[%s].%s;\n' % (l, s.idx(d), g)
            for _ in range(1 + s.n(2)):
                b += s.stmts(d, 1); u = s.one('IF'); p = s.place(u, d)
                if p: b += '%s %s %s;\n' % (p, s.one(['+=','=']), s.fielded(x, t, u, d))
            if t == 'R' and not s.quiet: b += 'print(f"{%s.s} {%s.t}");\n' % (x, x)
            if s.n(3) == 0: b += s.reads(x, t, l, d)
            return b
        if k in (15, 16, 17):
            t = s.one('RRP'); l = s.ex('L'+t, d) if s.n(3) == 0 else s.var('L'+t) or s.lit('L'+t); x = 'y%d' % s.c; s.c += 1
            b = ''
            for _ in range(1 + s.n(2)):
                u = s.one('IF'); p = s.place(u, d)
                if s.n(4) == 0: b += 'if (%s) { %s }\n' % (s.fielded(x, t, 'B', d), s.one(['break;','continue;']))
                if p: b += '%s %s %s;\n' % (p, s.one(['+=','=','-=']), s.fielded(x, t, u, d))
                b += s.body(d, 2)
            if s.n(4) == 0: b += s.reads(x, t, None, d)
            return 'for %s in (%s) {\n%s}\n' % (x, l, b)
        if k == 18:
            keep = list(s.v); i = s.new('I', False); b = s.body(d); s.v = keep; return 'for %s in 0..%d {\n%s}\n' % (i, s.n(5), b)
        if k == 19:
            i = s.new('I', False); n = i; b = s.body(d); s.v = [q for q in s.v if q[0] != i]
            return 'let mut %s = 0;\nwhile %s < %d%s {\n%s += 1;\n%s}\n' % (n, n, s.n(5), ' && (%s)' % s.ex('B', d) if s.n(3) == 0 else '', n, b)
        if k == 20:
            keep = list(s.v); a, b = s.new('S', False), s.new('R', False); x = s.body(d); s.v = keep; return 'for (%s, %s) in (%s) {\n%s}\n' % (a, b, s.ex('MR', d), x)
        if k == 21: return 'if (%s) {\n%s}\n' % (s.cond(d), s.body(d) if not s.loop else s.body(d))
        if k == 22 and s.loop: return 'if (%s) { %s }\n' % (s.cond(d), s.one(['break;','continue;']))
        if k == 23: return 'let _ = try { %s 1 };\n' % s.keepv(d)
        if k == 24: e, l = s.lst(d); return '%s.each(|x| { %s });\n' % (l, 'print(f"{x.%s}")' % ('a' if e == 'P' else 's')) if not s.quiet else ''
        if k == 25 and s.ret and s.n(3) == 0: return 'if (%s) { return %s; }\n' % (s.cond(d), s.ex(s.ret, d))
        return ''
    def reads(s, x, t, l, d):
        # every other way to read a variable that is mostly read by fields
        g = 'n' if t == 'R' else 'a'; h = 'f' if t == 'R' else 'b'; c = s.c; s.c += 1; pr = 'write' if s.quiet else 'print'
        P = lambda e: '' if s.quiet else 'print(f"{%s}");\n' % e
        o = [
            'let c%d = |k: Int| k + %s.%s;\n%s' % (c, x, g, P('c%d(1)' % c)),
            'let c%d = |k: Int| %s;\n%s' % (c, x, P('c%d(1)' % c)),
            P('(0..3).map(|k| k + %s.%s)' % (x, g)),
            P('(0..3).par_map(|k| (k, %s.%s))' % (x, h)),
            P('(0..3).par_map(|k| %s)' % x),
            'assert %s.%s > %s, f"{%s.%s}";\n' % (x, g, s.lit('I'), x, h),
            'assert %s.%s != %s;\n' % (x, h, s.lit('F')),
            'assert %s.%s >= 0, f"{%s}";\n' % (x, g, x),
            'let w%d = %s;\n%s' % (c, x, P('w%d.%s' % (c, h))),
            'let mut w%d = %s;\nw%d.%s = 5;\n%s' % (c, x, c, g, P('(w%d.%s, %s.%s)' % (c, g, x, g))),
            'let (q%d, w%d) = (%s.%s, %s.%s);\n%s' % (c, c, x, g, x, h, P('(q%d, w%d)' % (c, c))),
            'let r%d = try { let u = %s; if u.%s > 1 { fail(f"{%s.%s}"); } u.%s };\n%s' % (c, x, g, x, h, h, P('r%d' % c)),
            P('match %s.%s { 0 => %s.%s, 1..=3 => 1.5, _ => -%s.%s }' % (x, g, x, h, x, h)),
            P('%s { %s: %s.%s + 1, ..%s }' % (t, g, x, g, x)),
            P('[%s, %s]' % (x, x)), P('%s.%s:>8' % (x, g)), P('%s.%s:.2' % (x, h)),
            P('%s == %s' % (x, s.lit(t))), P('if %s.%s < KF { K } else { %s.%s }' % (x, h, x, g)),
        ]
        if t == 'R': o += ['let u%d = %s.p;\n%s' % (c, x, P('u%d.a + u%d.a' % (c, c))), P('deep(2, %s)' % x), P('match %s { R { n, p, .. } => (n, p.b) }' % x), P('%s.t.map(|k| k * %s.n)' % (x, x)), 'for k in %s.t { %s }\n' % (x, P('k + %s.n' % x)), 'let mut g%d = %s.t;\ng%d.push(7);\n%s' % (c, x, c, P('(g%d, %s.t)' % (c, x))), 'let mut g%d = %s.s;\ng%d += "+";\ng%d += %s.s;\n%s' % (c, x, c, c, x, P('(g%d, %s.s)' % (c, x)))]
        return s.one(o)
    def keepv(s, d):
        keep = list(s.v); l, s.loop = s.loop, 0; b = s.stmts(d, 4); s.v = keep; s.loop = l; return b
    def program(s):
        out = HEAD
        # two functions
        for i in range(2):
            t = s.one(['I','F','LR','R','S']); s.v = [('a', 'LR', False), ('b', 'I', False), ('c', 'P', False)]; s.ret = t
            out += 'fn g%d(a: [R], b: Int, c: P) -> %s {\n%s%s\n}\n' % (i, NAME[t], s.stmts(3, 6), s.ex(t, 2)); s.v = []
            s.fn = t
            if i == 0: first = t
        s.ret = None; s.v = []
        for t in ['LR','LP','I','F','MR','R']:
            e = s.lit(t); out += 'let mut %s: %s = %s;\n' % (s.new(t, True), NAME[t], e)
        first = s.v[0][0]
        def top():
            b = s.st(3)
            return b if b.startswith('let ') or s.n(3) == 0 else 'let _ = try { %s 1 };\n' % b
        for i in range(2 + s.n(5)): out += top()
        out += 'let x0 = try { g0(%s, %s, %s) };\nlet x1 = try { g1(%s, %s, %s) };\nprint(f"{x0} {x1}");\n' % (s.ex('LR',1), s.ex('I',1), s.ex('P',1), s.ex('LR',1), s.ex('I',1), s.ex('P',1))
        for i in range(s.n(4)): out += top()
        # what is there at the end, for some of the variables
        out += ''.join('print(f"%s {%s}");\n' % (n, n) for n, t, m in s.v if s.n(3)) + first + '.map(|r| (r.n, r.f, r.p.b))\n'
        return out
if __name__ == '__main__':
    seed, a, b = map(int, sys.argv[1:4])
    sys.stdout.reconfigure(encoding='utf-8', newline='\n')
    for i in range(a, b): sys.stdout.write(G('%d/%d' % (seed, i)).program() + '=====\n')
