import re, subprocess, sys
exec(open('review/cases.py').read().split("def read(")[0]); P = '/tmp/own-stop.tanda'
for part in re.split(r'^=== ', open('review/stops.txt').read(), flags=re.M)[1:]:
    head, text = part.split('\n', 1); name, args, want = [x.strip() for x in head.rsplit('|', 2)]; open(P, 'w').write(text); got = run(own, P, *args.split())
    norm = lambda s: re.sub(r'[\s"\[\]()]|Some', '', s.replace(' / ', ',').replace('\n', ','))
    good = norm(got) == norm(want) or want[:2] == 'R0' and got.startswith(want)
    print('LOOK ' if want == '?' else 'ok   ' if good else 'WRONG', name, ':', ' / '.join(got.split('\n'))[:260], '' if good or want == '?' else f'  instead of {want}')
