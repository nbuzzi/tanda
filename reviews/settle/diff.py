import sys, collections
src, a, b = sys.argv[1:4]; T = open(src).read().split('\0'); A, B = (open(p).read().split('\n') for p in (a, b)); fixed = int(open(src + '.n').read()); c = collections.Counter()
N = min(len(T), len(A) - 1, len(B) - 1); print('compared', N, 'of', len(T), 'texts:', fixed); T = T[:N]
for i in range(3): print('CONTROL', 'as it should be' if A[i][:2] == 'OK' and B[i][:2] == 'NO' else 'WRONG, THE COMPARISON SAYS NOTHING', '| new', A[i][:60], '| main', B[i][:90])
def tell(kind, i, *more):
    c[kind] += 1
    if c[kind] <= 7: print(f"== {kind}\n{T[i][:600]}\n new:  {A[i][:260]}\n main: {B[i][:260]}", *more, sep='\n')
val = lambda x: x.split('\t')[2:]
for i in range(3, len(T)):
    x, y = A[i], B[i]; w = 'text ' if i < fixed else ''; twin = i + 1 if i >= fixed and (i - fixed) % 2 == 0 and i + 1 < N else None; c[w + 'programs'] += 1; c[w + 'accepted by main'] += y[:2] == 'OK'; c[w + 'accepted by new'] += x[:2] == 'OK'; c['panics'] += 'PANIC' in (x, y)
    if twin:
        t = A[twin]; c['typed twin accepted'] += t[:2] == 'OK'
        for who, z in (('new', x), ('main', y)): c[f'{who} refuses, twin is right'] += z[:2] == 'NO' and t[:2] == 'OK'; c[f'{who} accepts with another value or type than the twin'] += z[:2] == 'OK' == t[:2] and val(z) != val(t)
    if x == y: continue
    more = [' typed: ' + A[twin][:260]] if twin else []
    if x[:2] == y[:2] == 'OK': tell(w + ('BOTH ACCEPT, OTHER VALUE OR TYPE' if val(x) != val(y) else 'both accept, same value, another tree'), i, *more)
    elif y[:2] == 'OK': tell(w + 'REFUSED NOW' + (', TYPED IS RIGHT' if twin and A[twin][:2] == 'OK' else ''), i, *more)
    elif x[:2] == 'OK': tell(w + 'accepted now' + ('' if not twin else ', like the twin' if val(x) == val(A[twin]) else ', NOT LIKE THE TWIN'), i, *more)
    else: tell(w + ('other codes' if [m.split(' ')[0] for m in x[3:].split(' ;; ')] != [m.split(' ')[0] for m in y[3:].split(' ;; ')] else 'other message'), i, *more)
print(dict(c))
