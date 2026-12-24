from points import *
lib(); S = states(); full = code(len(PARTS)); seen = {}
for n in range(1, 225):
    d = fresh(make); tanda(d, full, *OPT, env={'LD_PRELOAD': LIB, 'FP_N': n}); t = files(tree(d)); shutil.rmtree(d)
    if mixed(S, tree(d)) if False else [k for k in range(3) if all(t.get(p) in (S[k].get(p), S[k+1].get(p)) for p in set(t)|set(S[k])|set(S[k+1]))]: continue
    best = min(range(3), key=lambda k: sum(t.get(p) not in (S[k].get(p), S[k+1].get(p)) for p in set(t)|set(S[k])|set(S[k+1])))
    for p in set(t)|set(S[best])|set(S[best+1]):
        if t.get(p) not in (S[best].get(p), S[best+1].get(p)): seen.setdefault((best+1, p, str(S[best].get(p))[:30], str(t.get(p))[:30], str(S[best+1].get(p))[:30]), []).append(n)
for k, v in seen.items(): print('save', k[0], 'path', k[1], '| old', k[2], '| now', k[3], '| new', k[4], '| at', v)
