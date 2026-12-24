"""Random Tanda programs with places that are lent, and what they should print by a model that only copies values in and out."""
import copy, json, os, random, resource, subprocess, sys
class Err(Exception): pass
class Brk(Exception): pass
class Cont(Exception): pass
class Enough(Exception): pass
class Ret(Exception):
    def __init__(s, v): s.v = v
HEAD = """struct P { n: Int, xs: [Int] }
enum E { A(Int), B(Int, [Int]), C(P), D }
struct W { ps: [P], m: {Str: Int}, o: Option<P>, k: Int, e: E, t: (Int, [Int]) }
fn opt(n: Int) -> Option<Int> { if n % 3 == 0 { None } else { Some(n) } }
"""
TY = {'I': 'Int', 'LI': '[Int]', 'P': 'P', 'LP': '[P]', 'M': '{Str: Int}', 'OP': 'Option<P>', 'E': 'E', 'T': '(Int, [Int])', 'W': 'W', 'LLI': '[[Int]]'}
FIELDS = {'P': [('n', 'I'), ('xs', 'LI')], 'W': [('ps', 'LP'), ('m', 'M'), ('o', 'OP'), ('k', 'I'), ('e', 'E'), ('t', 'T')]}
ITEM = {'LI': 'I', 'LP': 'P', 'LLI': 'LI'}
dc = copy.deepcopy
CAUGHT = os.environ.get('CAUGHT') == '1'; NOTRY = os.environ.get('NOTRY') == '1'; TRIES = int(os.environ.get('TRIES', '3'))
if 'new' in sys.argv[1:2]:
    HEAD = HEAD.replace('t: (Int, [Int]) }', 't: (Int, [Int]), v: V }') + 'struct V { a: Int, b: Int }\nimpl V { fn add(self, o: V) -> V { if o.a == 3 { fail("add"); } V { a: self.a * 2 + o.a, b: self.b - o.b } } fn sub(self, o: V) -> V { V { a: self.a - o.a, b: o.b } } fn mul(self, k: Int) -> V { V { a: self.a * k, b: self.b + k } } fn neg(self) -> V { V { a: 0 - self.b, b: self.a } } }\n'
    TY.update(V='V', LV='[V]'); FIELDS['W'].append(('v', 'V')); FIELDS['V'] = [('a', 'I'), ('b', 'I')]; ITEM['LV'] = 'V'

class Gen:
    def __init__(g, seed, old=False):
        g.r = random.Random(seed); g.old = old; g.n = 0; g.funcs = []; g.work = 0; g.out = []
    def name(g, p): g.n += 1; return f"{p}{g.n}"
    def tick(g, n=1):
        g.work += n
        if g.work > 20000: raise Enough
    # --- values
    def lit(g, t):
        r = g.r
        if t == 'I': v = r.randint(0, 4); return str(v), v
        if t == 'V': a, b = g.lit('I'), g.lit('I'); return f"V {{ a: {a[0]}, b: {b[0]} }}", {'a': a[1], 'b': b[1]}
        if t in ('LI', 'LP', 'LLI', 'LV'):
            xs = [g.lit(ITEM[t]) for _ in range(r.randint(1 if t != 'LI' else 0, 3))]
            if t == 'LI' and not xs: xs = [g.lit('I')]
            return '[' + ', '.join(x[0] for x in xs) + ']', [x[1] for x in xs]
        if t == 'P': a, b = g.lit('I'), g.lit('LI'); return f"P {{ n: {a[0]}, xs: {b[0]} }}", {'n': a[1], 'xs': b[1]}
        if t == 'M': a, b = g.lit('I'), g.lit('I'); return f'{{"a": {a[0]}, "b": {b[0]}}}', {'a': a[1], 'b': b[1]}
        if t == 'OP':
            if r.random() < .25: return 'None', None
            a = g.lit('P'); return f"Some({a[0]})", ['S', a[1]]
        if t == 'T': a, b = g.lit('I'), g.lit('LI'); return f"({a[0]}, {b[0]})", [a[1], b[1]]
        if t == 'E':
            k = r.choice('AABBBCCD')
            if k == 'D': return 'E::D', ['D']
            a = [g.lit(x) for x in {'A': ['I'], 'B': ['I', 'LI'], 'C': ['P']}[k]]
            return f"E::{k}({', '.join(x[0] for x in a)})", [k] + [x[1] for x in a]
        if t == 'W':
            fs = [(n, g.lit(x)) for n, x in FIELDS['W']]
            return 'W { ' + ', '.join(f"{n}: {v[0]}" for n, v in fs) + ' }', {n: v[1] for n, v in fs}
    # --- places. A place is (text, root, steps, type, whole), a step is ('f', key) or ('i', fn)
    def free(g, s, root, steps):
        for (broot, bway) in s.ban:
            if broot == root and all(a is None or b[0] == 'i' or a == b[1] for a, b in zip(bway, steps)): return False
        return True
    def place(g, s, t, change, depth=0):
        """All ways are tried a few times"""
        r = g.r
        for _ in range(12):
            vs = [v for v in s.vars if v[2] or not change]
            if not vs: return None
            name, ty, _m = r.choice(vs[-8:]) if r.random() < .7 else r.choice(vs)
            text, steps = name, []
            while True:
                if ty == t and (r.random() < .8 or ty not in ('LI',)):
                    if g.free(s, name, steps): return (text, name, steps, ty)
                    break
                if ty in FIELDS: f, ty = r.choice(FIELDS[ty]); text += '.' + f; steps = steps + [('f', f)]
                elif ty == 'T': i = r.randint(0, 1); text += f'.{i}'; steps = steps + [('f', i)]; ty = 'I' if i == 0 else 'LI'
                elif ty == 'M': k = r.choice(['a', 'b', 'b', 'a', 'z']); text += f'["{k}"]'; steps = steps + [('i', lambda env, k=k: k)]; ty = 'I'
                elif ty in ITEM:
                    if r.random() < .8 or depth > 1: v = r.choice([0, 0, 0, 1, 1, -1, 2]); it, fn = str(v), (lambda env, v=v: v)
                    else: it, fn = g.int(s, 3, pure=True)
                    text += f'[{it}]'; steps = steps + [('i', fn)]; ty = ITEM[ty]
                else: break
        return None
    def conc(g, env, p): return (p[1], [x if k == 'f' else x(env) for k, x in p[2]])
    def at(g, env, c, steps=None):
        v = env[c[0]]
        for k in c[1]:
            if isinstance(v, list) and isinstance(k, int):
                if not -len(v) <= k < len(v): raise Err
            elif isinstance(v, dict) and k not in v: raise Err
            v = v[k]
        return v
    def put(g, env, c, val):
        if not c[1]: env[c[0]] = dc(val); return
        g.at(env, (c[0], c[1][:-1]))[c[1][-1]] = dc(val)
    def get(g, p):
        def f(env):
            c = g.conc(env, p); return dc(g.at(env, c))
        return f
    # --- expressions
    def int(g, s, depth=0, pure=False):
        r = g.r; k = r.random()
        if depth < 2 and k < .25:
            a, b = g.int(s, depth + 1, pure), g.int(s, depth + 1, pure); op = r.choice('+-')
            def f(env):
                x = a[1](env); y = b[1](env); return x + y if op == '+' else x - y
            return f"({a[0]} {op} {b[0]})", f
        if k < .65:
            p = g.place(s, 'I', False, 2)
            if p: return p[0], g.get(p)
        if k < .8:
            p = g.place(s, 'LI', False, 2)
            if p:
                get = g.get(p); w = r.choice(['len', 'sum'])
                return f"{p[0]}.{w}()", (lambda env: len(get(env)) if w == 'len' else sum(get(env)))
        if k < .86 and not pure:
            a = g.int(s, 2, True); leaves = s.fn == 'OI' and s.tries == 0
            def f(env):
                n = a[1](env)
                if n % 3 == 0:
                    if leaves: raise Ret(None)
                    raise Err
                return n
            return f"opt({a[0]})?", f
        v = r.randint(0, 5); return str(v), lambda env: v
    def cond(g, s):
        a, b = g.int(s, 1), g.int(s, 1); op = g.r.choice(['<', '>', '==', '!='])
        def f(env):
            x = a[1](env); y = b[1](env); return {'<': x < y, '>': x > y, '==': x == y, '!=': x != y}[op]
        return f"{a[0]} {op} {b[0]}", f
    # --- statements: (text, fn)
    def block(g, s, depth, most=4):
        s = s.inner(); out = [g.stmt(s, depth) for _ in range(g.r.randint(1, most))]
        out = [x for x in out if x]
        def f(env):
            for _t, run in out: g.tick(); run(env)
        return ' '.join(t for t, _ in out), f
    def stmt(g, s, depth):
        r = g.r
        for _ in range(6):
            kinds = ([] if g.old else ['own'] * 5) + ['assign'] * 4 + ['push'] * 2 + ['print', 'leave', 'leave', 'fail', 'let', 'par', 'store']
            if depth > 0: kinds += ['for'] * 5 + ['match'] * 5 + ['call'] * 5 + ['try'] * TRIES + (['fail'] * 3 if TRIES > 3 else []) + ['if'] * 2 + ['while'] + ['tuple', 'record']
            x = getattr(g, 's_' + r.choice(kinds))(s, depth - 1)
            if x: return x
        return None
    def s_let(g, s, d):
        t = g.r.choice(['I', 'LI', 'P', 'LP', 'OP', 'E', 'LLI', 'T']); p = g.place(s, t, False)
        if p and g.r.random() < .7: tx, fn = p[0], g.get(p)
        else: tx, v = g.lit(t); fn = lambda env: dc(v)
        n = g.name('v'); s.vars.append((n, t, True))
        def f(env): env[n] = fn(env)
        return f"let mut {n}{': ' + TY[t] if tx == 'None' else ''} = {tx};", f
    def s_store(g, s, d):
        t = g.r.choice(['LI', 'P', 'OP', 'E', 'T']); p = g.place(s, t, True); q = g.place(s, t, False)
        if not p: return None
        if q and g.r.random() < .6: tx, fn = q[0], g.get(q)
        else: tx, v = g.lit(t); fn = lambda env: v
        def f(env):
            c = g.conc(env, p); v = dc(fn(env)); g.at(env, c); g.put(env, c, v)
        # A new key of a map is no fault, but none of these types is a value of one.
        return f"{p[0]} = {tx};", f
    def s_assign(g, s, d):
        p = g.place(s, 'I', True)
        if not p: return None
        op = g.r.choice(['+=', '+=', '-=', '=', '*=', '/=']); a = g.int(s) if op not in ('*=',) else ('2', lambda env: 2)
        # Whether a key that is missing is put there differs between = and +=
        key = p[0].endswith('"]')
        def f(env):
            c = g.conc(env, p); y = a[1](env)
            if op == '=':
                if key: g.at(env, (c[0], c[1][:-1])); g.put(env, c, y); return
                g.at(env, c); g.put(env, c, y); return
            x = g.at(env, c)
            if op == '/=':
                if y == 0: raise Err
                q = abs(x) // abs(y); v = q if (x < 0) == (y < 0) else -q
            else: v = {'+=': x + y, '-=': x - y, '*=': x * y}[op]
            if abs(v) >= 2 ** 62: raise Enough
            g.put(env, c, v)
        return f"{p[0]} {op} {a[0]};", f
    def vex(g, s, d, depth=0):
        x = g.r.random()
        if depth < 3 and x < .5:
            a = g.vex(s, d, depth + 1); op = g.r.choice('+++-*n')
            if op == 'n': return f"(-{a[0]})", lambda env: neg(a[1](env))
            b = g.int(s) if op == '*' else g.vex(s, d, depth + 1)
            def f(env):
                x = a[1](env); return oper(op, x, b[1](env))
            return f"({a[0]} {op} {b[0]})", f
        if depth < 2 and x < .65:
            i = s.inner(); st = g.stmt(i, 0); a = g.vex(i, d, 3)
            if st:
                def f(env): st[1](env); return a[1](env)
                return f"{{ {st[0]} {a[0]} }}", f
        p = g.place(s, 'V', False)
        if p and x < .9: return p[0], g.get(p)
        tx, v = g.lit('V'); return f"({tx})", lambda env: dc(v)
    def s_own(g, s, d):
        p = g.place(s, 'V', True)
        if not p: return None
        op = g.r.choice('+++-*'); b = g.int(s) if op == '*' else g.vex(s, d)
        def f(env):
            c = g.conc(env, p); y = b[1](env); g.put(env, c, oper(op, g.at(env, c), y))
        return f"{p[0]} {op}= {b[0]};", f
    def s_push(g, s, d):
        t = g.r.choice(['LI', 'LI', 'LP']); p = g.place(s, t, True)
        if not p: return None
        if g.r.random() < .3:
            def f(env):
                c = g.conc(env, p); xs = g.at(env, c)
                if xs: xs.pop()
            return f"{p[0]}.pop();", f
        a = g.int(s) if t == 'LI' else (lambda l: (l[0], lambda env: l[1]))(g.lit('P'))
        def f(env):
            c = g.conc(env, p); v = dc(a[1](env)); g.at(env, c).append(v)
        return f"{p[0]}.push({a[0]});", f
    def s_print(g, s, d):
        a = g.int(s)
        def f(env): g.out.append(str(a[1](env)))
        return f"print({a[0]});", f
    def s_leave(g, s, d):
        c = g.cond(s); ways = []
        if s.loop: ways += ['break', 'continue'] * 2
        if s.fn: ways += ['return']
        if not ways: return None
        w = g.r.choice(ways)
        if w == 'return':
            a = g.int(s); t = a[0] if s.fn == 'I' else f"Some({a[0]})"
            def f(env):
                if c[1](env): raise Ret(a[1](env))
            return f"if {c[0]} {{ return {t}; }}", f
        def f(env):
            if c[1](env): raise (Brk if w == 'break' else Cont)
        return f"if {c[0]} {{ {w}; }}", f
    def s_fail(g, s, d):
        c = g.cond(s)
        if g.r.random() < .5: return None
        def f(env):
            if c[1](env): raise Err
        return f'if {c[0]} {{ fail("no"); }}', f
    def s_if(g, s, d):
        c = g.cond(s); a, b = g.block(s, d), g.block(s, d)
        return f"if {c[0]} {{ {a[0]} }} else {{ {b[0]} }}", lambda env: (a if c[1](env) else b)[1](env)
    def s_try(g, s, d):
        i = s.inner(); i.tries += 1; b = g.block(i, d); n = g.name('r')
        def f(env):
            try: b[1](env); ok = True
            except Err: ok = False
            g.out.append('true' if ok else 'false')
        if NOTRY: return f"if true {{ {b[0]} }}", b[1]
        return f"let {n} = try {{ {b[0]} 0 }}; print({n}.is_ok());", f
    def s_while(g, s, d):
        n = g.name('c'); i = s.inner(); i.vars.append((n, 'I', False)); i.loop = True; b = g.block(i, d); most = g.r.randint(1, 3)
        def f(env):
            env[n] = 0
            while env[n] < most:
                g.tick(); env[n] += 1
                try: b[1](env)
                except Brk: break
                except Cont: continue
        return f"let mut {n} = 0; while {n} < {most} {{ {n} += 1; {b[0]} }}", f
    def s_par(g, s, d):
        p = g.place(s, 'LI', False)
        if not p: return None
        n, q, z = g.name('r'), g.name('q'), g.name('z'); get = g.get(p); bad = g.r.random() < .3
        if not NOTRY and g.r.random() < .5:
            how = g.r.choice(['map', 'par_map']); t = g.name('r'); mark = CAUGHT or g.old
            def f2(env):
                xs = get(env); env[n] = sum(sum(x + i for x in xs) for i in (1, 2)) + sum(xs) + (3 if xs and mark else 0)
            s.vars.append((n, 'I', False)); loop = f"for j in 0..{q}.len() {{ {q}[j] += i;" if g.old else f"for {z} in &mut {q} {{ {z} += i;"
            return f"let {n} = [1, 2, 3].{how}(|i| {{ let mut {q} = {p[0]}; let {t} = try {{ {loop} if i == 3 {{ fail(\"p\"); }} }} }}; {q}.sum() }}).sum();", f2
        def f(env):
            total = 0; xs = get(env)
            for i in (1, 2, 3): 
                if bad and xs and (i == 3): raise Err
                total += sum(x + i for x in xs)
            env[n] = total
        s.vars.append((n, 'I', False))
        text = f"{z} += i;" + (' if i == 3 { fail("p"); }' if bad else '')
        tail = 'if i == 3 { fail("p"); }' if bad else ''
        if g.old: body = f"let mut {q} = {p[0]}; for j in 0..{q}.len() {{ {q}[j] += i; {tail} }}"
        else: body = f"let mut {q} = {p[0]}; for {z} in &mut {q} {{ {text} }}"
        return f"let {n} = [1, 2, 3].par_map(|i| {{ {body} {q}.sum() }}).sum();", f
    # Names for parts
    def marked(g, s, p, lent):
        whole = not p[2] and (p[1] in s.lent)
        if whole and g.r.random() < .6: return p[0]
        return ('&mut ' if lent or g.r.random() < .5 else '') + p[0]
    def way(g, p): return (p[1], [x if k == 'f' else None for k, x in p[2]])
    def lend(g, env, parts, lent, run):
        """parts: (name, concrete place)"""
        for n, c in parts: env[n] = dc(g.at(env, c))
        def back():
            if lent:
                for n, c in parts: g.put(env, c, env[n])
        try: v = run()
        except (Brk, Cont, Ret): back(); raise
        except Err:
            # What a try in the same function catches leaves the place as it is at that moment. In another function nobody sees it.
            if CAUGHT: back()
            raise
        back(); return v
    def turn(g, s, p, names, lent, loop=False):
        i = s.inner()
        if loop: i.loop = True
        for n, t, part in names:
            i.vars.append((n, t, lent and part))
            if lent and part: i.lent = i.lent | {n}
        if lent: i.ban = i.ban + [g.way(p)]
        return i
    def s_for(g, s, d):
        t = g.r.choice(['LI', 'LI', 'LP', 'LP', 'LP', 'M', 'LLI'] + ([] if g.old else ['LV', 'LV'])); lent = not g.old and g.r.random() < .8; p = g.place(s, t, lent)
        if not p: return None
        x, k = g.name('x'), g.name('k'); how = g.r.randint(0, 3)
        item = 'I' if t == 'M' else ITEM[t]; names = [(x, item, True)]
        head = g.marked(s, p, lent); pat = x
        if t == 'M':
            if how == 0 and lent: head = p[0] + '.values_mut()'
            else: pat = f"({k}, {x})"
        elif how == 0: pat = f"({k}, {x})"; head = p[0] + ('.iter_mut()' if lent else '') + '.enumerate()'; names.append((k, 'I', False))
        elif how == 1 and lent: head = p[0] + '.iter_mut()'
        i = g.turn(s, p, names, lent, True); b = g.block(i, d)
        def f(env):
            c = g.conc(env, p); all_ = dc(g.at(env, c)); keys = list(all_) if t == 'M' else range(len(all_))
            for key in keys:
                g.tick(); env[k] = key
                if lent: run = lambda: g.lend(env, [(x, (c[0], c[1] + [key]))], True, lambda: b[1](env))
                else:
                    env[x] = dc(all_[key]); run = lambda: b[1](env)
                try: run()
                except Brk: break
                except Cont: continue
        return f"for {pat} in {head} {{ {b[0]} }}", f
    def s_match(g, s, d):
        t = g.r.choice(['OP', 'E', 'E']); lent = not g.old and g.r.random() < .8; p = g.place(s, t, lent)
        if not p: return None
        head = g.marked(s, p, lent); gives = g.r.random() < .4; arms = []
        def arm(case, types, extra=''):
            names = [(g.name('a'), ty, True) for ty in types]; steps = [[j + 1] for j in range(len(types))]
            texts = [n[0] for n in names]
            if types == ['P'] and g.r.random() < .5:
                a, b = g.name('a'), g.name('a'); names = [(a, 'I', True), (b, 'LI', True)]; steps = [[1, 'n'], [1, 'xs']]; texts = [f"P {{ n: {a}, xs: {b} }}"]
            i = g.turn(s, p, names, lent); guard = None
            if g.r.random() < .3 and names[0][1] == 'I':
                v = g.r.randint(0, 3); guard = (f" if {names[0][0]} > {v}", lambda env, n=names[0][0]: env[n] > v)
            b = g.block(i, d, 3); last = g.int(i) if gives else None
            word = {'S': 'Some'}.get(case, 'E::' + case)
            arms.append((case, names, steps, guard, b, last, f"{word}({', '.join(texts)}){guard[0] if guard else ''} => {{ {b[0]} {last[0] if gives else ''} }}"))
        if t == 'OP': arm('S', ['P']); arm('S', ['P'])
        else:
            for c in g.r.sample('ABCABC', 4): arm(c, {'A': ['I'], 'B': ['I', 'LI'], 'C': ['P']}[c])
        rest = g.block(s, d, 2); n = g.name('r')
        def f(env):
            c = g.conc(env, p); v = dc(g.at(env, c)); res = 0
            for case, names, steps, guard, b, last, _t in arms:
                if v is None or v[0] != case: continue
                def val(st):
                    x = v
                    for q in st: x = x[q]
                    return dc(x)
                for (nm, _x, _y), st in zip(names, steps): env[nm] = val(st)
                if guard and not guard[1](env): continue
                def run():
                    b[1](env); return last[1](env) if last else 0
                res = g.lend(env, [(nm[0], (c[0], c[1] + st)) for nm, st in zip(names, steps)], lent, run) if lent else run()
                break
            else: rest[1](env)
            if gives: env[n] = res
        text = f"match {head} {{ {' '.join(a[6] for a in arms)} _ => {{ {rest[0]} {'0' if gives else ''} }} }}"
        if gives: s.vars.append((n, 'I', False)); text = f"let {n} = {text};"
        return text, f
    def s_tuple(g, s, d):
        lent = not g.old; p = g.place(s, 'T', lent)
        if not p: return None
        a, b = g.name('a'), g.name('a'); names = [(a, 'I', True), (b, 'LI', True)]; i = g.turn(s, p, names, lent); body = g.block(i, d)
        def f(env):
            c = g.conc(env, p); v = dc(g.at(env, c)); env[a], env[b] = v
            g.lend(env, [(a, (c[0], c[1] + [0])), (b, (c[0], c[1] + [1]))], True, lambda: body[1](env)) if lent else body[1](env)
        return f"match {'&mut ' if lent else ''}{p[0]} {{ ({a}, {b}) => {{ {body[0]} }} }}", f
    def s_record(g, s, d):
        lent = not g.old; p = g.place(s, 'W', lent)
        if not p: return None
        fs = g.r.sample(FIELDS['W'], 3); names = [(g.name('a'), t, True) for _f, t in fs]; i = g.turn(s, p, names, lent); body = g.block(i, d)
        def f(env):
            c = g.conc(env, p); v = dc(g.at(env, c))
            for (fl, _t), nm in zip(fs, names): env[nm[0]] = v[fl]
            parts = [(nm[0], (c[0], c[1] + [fl])) for (fl, _t), nm in zip(fs, names)]
            g.lend(env, parts, True, lambda: body[1](env)) if lent else body[1](env)
        return f"match {'&mut ' if lent else ''}{p[0]} {{ W {{ {', '.join(f'{fl}: {nm[0]}' for (fl, _t), nm in zip(fs, names))}, .. }} => {{ {body[0]} }} }}", f
    # --- functions
    def func(g):
        r = g.r; k = r.randint(1, 3); s = Scope(); params = []; name = g.name('f'); s.fn = r.choice(['I', 'OI'])
        for i in range(k):
            t = r.choice(['I', 'LI', 'P', 'P', 'LP', 'W', 'W', 'OP', 'E', 'T', 'M'] + ([] if g.old else ['V', 'V', 'LV'])); ch = not g.old and (i == 0 or r.random() < .4)
            params.append([g.name('p'), t, ch])
        method = params[0][1] in ('P', 'W') and params[0][2] and r.random() < .6
        if method: params[0][0] = 'self'
        for n, t, ch in params:
            s.vars.append((n, t, ch))
            if ch: s.lent = s.lent | {n}
        b = g.block(s, 3, 5); last = g.int(s, pure=True); ret = {'I': 'Int', 'OI': 'Option<Int>'}[s.fn]
        plist = ', '.join('&mut self' if n == 'self' else f"{n}: {'&mut ' if ch else ''}{TY[t]}" for n, t, ch in params)
        text = f"fn {name}({plist}) -> {ret} {{ {b[0]} {last[0] if s.fn == 'I' else 'Some(' + last[0] + ')'} }}"
        if method: text = f"impl {params[0][1]} {{ {text} }}"
        g.funcs.append((name, params, s.fn, method, b, last, text))
    def s_call(g, s, d):
        if not g.funcs: return None
        name, params, ret, method, b, last, _ = g.r.choice(g.funcs); args = []; texts = []; ways = []
        for n, t, ch in params:
            if ch:
                p = g.place(s, t, True)
                if not p: return None
                w = g.way(p)
                for o in ways:
                    if o[0] == w[0] and not any(x is not None and y is not None and x != y for x, y in zip(o[1], w[1])): return None
                ways.append(w); args.append((True, p))
                whole = not p[2] and p[1] in s.lent and g.r.random() < .5
                texts.append(p[0] if whole or n == 'self' else '&mut ' + p[0])
            else:
                if t == 'I': tx, fn = g.int(s)
                else:
                    p = g.place(s, t, False)
                    if p: tx, fn = p[0], g.get(p)
                    else: tx, v = g.lit(t); fn = lambda env, v=v: dc(v)
                args.append((False, fn)); texts.append(tx)
        n = g.name('r'); q = ret == 'OI' and g.r.random() < .5; leaves = s.fn == 'OI' and s.tries == 0
        text = f"{texts[0]}.{name}({', '.join(texts[1:])})" if method else f"{name}({', '.join(texts)})"
        text = f"let {n} = {text}{'?' if q else '.or(-7)' if ret == 'OI' else ''};"
        def f(env):
            g.tick(); vals = [g.conc(env, a) if c else dc(a(env)) for c, a in args]
            inner = {}
            for (pn, _t, ch), v in zip(params, vals): inner[pn] = dc(g.at(env, v)) if ch else v
            try: b[1](inner); v = last[1](inner)
            except Ret as e: v = e.v
            for (pn, _t, ch), c in zip(params, vals):
                if ch: g.put(env, c, inner[pn])
            if v is None:
                if q:
                    if leaves: raise Ret(None)
                    raise Err
                v = -7
            env[n] = v
        s.vars.append((n, 'I', False))
        return text, f
    def program(g):
        for _ in range(g.r.randint(1, 4)): g.func()
        s = Scope(); start = []; env = {}
        for n, t in [('w', 'W'), ('ps', 'LP'), ('grid', 'LLI'), ('e', 'E'), ('o', 'OP')] + ([] if g.old else [('vs', 'LV')]):
            tx, v = g.lit(t); env[n] = v; s.vars.append((n, t, True)); start.append(f"let mut {n}: {TY[t]} = {tx};")
        body = []; end = 0
        for _ in range(g.r.randint(1, 4)):
            body.append(g.s_try(s, 4)); body.append(g.stmt(s, 3))
        body = [b for b in body if b]
        keep = [v for v in s.vars[:5 if g.old else 6]]
        try:
            for _t, run in body: run(env)
            for n, t, _m in keep: g.out.append(json.dumps(show(env[n], t), separators=(',', ':')))
        except Err: end = 1
        text = HEAD + '\n'.join(f[6] for f in g.funcs) + '\n' + '\n'.join(start) + '\n' + '\n'.join(t for t, _ in body) + '\n'
        return text + '\n'.join(f"print({n}.to_json());" for n, _t, _m in keep) + '\n', g.out, end

def neg(x): return {'a': 0 - x['b'], 'b': x['a']}
def oper(op, x, y):
    if op == '*': v = {'a': x['a'] * y, 'b': x['b'] + y}
    elif op == '-': v = {'a': x['a'] - y['a'], 'b': y['b']}
    else:
        if y['a'] == 3: raise Err
        v = {'a': x['a'] * 2 + y['a'], 'b': x['b'] - y['b']}
    if max(abs(v['a']), abs(v['b'])) >= 2 ** 60: raise Enough
    return v

class Scope:
    def __init__(s): s.vars = []; s.ban = []; s.lent = frozenset(); s.loop = False; s.fn = None; s.tries = 0
    def inner(s): o = copy.copy(s); o.vars = list(s.vars); o.ban = list(s.ban); return o

def show(v, t):
    if t == 'OP': return None if v is None else show(v[1], 'P')
    if t == 'E':
        if v[0] == 'D': return 'D'
        return {v[0]: v[1] if len(v) == 2 else v[1:]}
    if t == 'W': return {n: show(v[n], x) for n, x in FIELDS['W']}
    return v

def limit(): resource.setrlimit(resource.RLIMIT_AS, (3 << 30, 3 << 30))
def run(tanda, path, *more):
    try: p = subprocess.run([tanda, path, '--json', *more], capture_output=True, text=True, timeout=60, preexec_fn=limit)
    except subprocess.TimeoutExpired: return None, 'TIMEOUT', ''
    try: return json.loads(p.stdout), p.stdout, p.stderr
    except ValueError: return None, p.stdout, p.stderr

if __name__ == '__main__':
    import time
    mode, tanda, seconds, first = sys.argv[1], sys.argv[2], float(sys.argv[3]), int(sys.argv[4])
    other = sys.argv[5] if len(sys.argv) > 5 else None
    t0 = time.time(); n = {}; shown = {}; seed = first
    path = f"/tmp/own-{os.getpid()}.tanda"; os.makedirs('review/found', exist_ok=True)
    def early(text, want, seed):
        """Stopped by steps or time, the program ends: no try catches that, and nothing more is printed."""
        steps = random.Random(seed).choice([5, 20, 60, 150, 400]); got, raw, _ = run(tanda, path, '--steps', str(steps))
        codes = [e['code'] for e in (got or {}).get('errors') or []]; n['with a limit'] = n.get('with a limit', 0) + 1; n['stopped by it'] = n.get('stopped by it', 0) + ('R009' in codes)
        said = (got or {}).get('printed') or []; n['stopped without a word printed'] = n.get('stopped without a word printed', 0) + (not said)
        if got is None or said != want[:len(said)] or 'R009' not in codes and len(said) != len(want): tell('stopped', text, f"steps {steps}: {raw[:300]}"); return False
        return True
    def tell(kind, text, why):
        n[kind] = n.get(kind, 0) + 1
        if n[kind] <= 6:
            open(f"review/found/{mode}-{kind}-{seed}.tanda", 'w').write(text); print(f"== {kind} seed {seed} ({len(text)} chars): {why[:700]}", flush=True)
    while time.time() - t0 < seconds:
        seed += 1; g = Gen(seed, mode == 'old')
        try: text, want, end = g.program()
        except Enough: n['long'] = n.get('long', 0) + 1; continue
        except RecursionError: continue
        open(path, 'w').write(text)
        got, raw, err = run(tanda, path)
        if got is None: tell('crash', text, raw[:300] + err[-400:]); continue
        errs = got.get('errors') or []
        if errs and errs[0]['code'][0] in 'CP': tell('refused', text, json.dumps(errs[0]) + ' in: ' + text.split('\n')[errs[0]['line'] - 1][max(0, errs[0]['col'] - 80):errs[0]['col'] + 60])
        elif (got.get('printed') or []) != want or bool(errs) != bool(end): 
            i = next((i for i, (a, b) in enumerate(zip((got.get('printed') or []), want)) if a != b), min(len(want), len((got.get('printed') or []))))
            tell('differs', text, f"line {i} of {len(want)}: {(got.get('printed') or [])[i:i+2]} instead of {want[i:i+2]}, {errs}")
        elif CAUGHT and seed % 3 == 0 and not early(text, want, seed): pass
        else: n['same'] = n.get('same', 0) + 1; n['with error' if end else 'to the end'] = n.get('with error' if end else 'to the end', 0) + 1
        if other:
            for steps in (None, 7, 40, 150):
                more = [] if steps is None else ['--steps', str(steps)]
                a, b = run(tanda, path, *more)[1], run(other, path, *more)[1]
                if a != b: tell('versions', text, f"steps {steps}: {a[:250]} / {b[:250]}"); break
            else: n['same as main'] = n.get('same as main', 0) + 1
    print(mode, 'seeds', first, 'to', seed, n)
