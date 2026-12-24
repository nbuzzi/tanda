import sys
src, new, other, must = sys.argv[1:5]; T = open(src).read().split('\0'); fixed = int(open(src + '.n').read()); same = ok = no = texts = 0; bad = []; kinds = {}
for part in (0, 1):
    A, B = (open(f'{p}.{part}').read().split('\n')[:-1] for p in (new, other))
    for j, (x, y) in enumerate(zip(A, B)):
        i = part + 2 * j; same += x == y; ok += y[:2] == 'OK'; no += y[:2] == 'NO'; texts += i < fixed
        if x != y: bad.append((len(T[i]), i, x, y)); k = x[:2] + ' instead of ' + y[:2]; kinds[k] = kinds.get(k, 0) + 1
    print('part', part, 'compared', min(len(A), len(B)))
print('same', same, 'different', len(bad), kinds, '| base accepts', ok, 'refuses', no, '| texts of the repository', texts)
if must == 'differ': print('CONTROL', 'as it should be: a difference is seen' if bad else 'WRONG: NO DIFFERENCE SEEN, THE COMPARISON SAYS NOTHING')
for _, i, x, y in sorted(bad)[:3 if must == 'differ' else 12]: print(f'==\n{T[i][:700]}\n  here:  {x[:400]}\n  other: {y[:400]}')
