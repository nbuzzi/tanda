"""Json that is too deep for its place, for the number that has own-types and limits-are-errors. The rule is the exact one: the error comes at the change, and what fitted stays. The other rule (giving back ends the program, R009) only counts when every program follows it."""
exec(open('review/cases.py').read().split("print('######## cases')")[0]); DEEP = 'data nested more than 256 levels'; exact, back = [], []
START = 'let mut j: Json = {a: 1}; let r = try { '
END = ' }; match r { Ok(v) => { print("ok"); } Err(m) => { print(m); } } if j.to_json().len() > 100 { print(j.to_json().len()); } else { print(j.to_json()); }'
for name, both, text in read('deep.txt'):
    name, want = name.rsplit(' | ', 1); other = both; text = re.sub(r'(^|(?<=[};] ))J ', lambda m: START, text.strip(), count=1); text = re.sub(r' S(?= |$)', lambda m: END, text, count=1)
    open(P, 'w').write('fn deep(n: Int) -> Json { let mut k: Json = 1; for i in 0..n { k = [k]; } k }\n' + text); raw = run(own, P); got = ' / '.join(raw.split('\n')).replace('[' * 254 + '1' + ']' * 254, 'LONG254').replace(DEEP, 'DEEP')
    seen = re.sub(r'\{"b":[23]\}$', '{"b":OLD OR NEW}', got) if 'leaves two' in name else got
    a = seen == want or want == 'R004' and got.startswith('R004 2:'); b = a if other == 'same' else True if other == 'any' else 'R009' in got
    exact.append(a); back.append(b); print(f"{'exact ' if a else 'back  ' if b else 'WRONG '} {name}: {got[:230]}" + ('' if a else f'   (exact: {want})'))
print('ALL FOLLOW THE EXACT RULE' if all(exact) else 'all follow the other rule: giving back ends the program' if all(back) else f'A MIXTURE OR A FAULT: {exact.count(False)} of {len(exact)} are not exact, {back.count(False)} do not follow the other rule')
