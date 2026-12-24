#!/usr/bin/env bash
# speed.sh NEW OLD: counted instructions of the same program, without the start
N=$1; O=$2; D=$(mktemp -d); cd $D
if perf stat -x, -e instructions:u true 2>&1 | grep -q '^[0-9]'; then M=perf; elif command -v valgrind >/dev/null; then M=valgrind; else echo "RESULT speed: neither perf nor valgrind"; perf stat -e instructions:u true 2>&1 | head -3; exit; fi
echo "with $M"
count() { if [ $M = perf ]; then perf stat -x, -e instructions:u "$1" p.tanda 2>&1 >/dev/null | grep instructions | cut -d, -f1; else valgrind --tool=none true 2>/dev/null; valgrind --tool=callgrind --callgrind-out-file=/dev/null "$1" p.tanda 2>&1 | grep -oE "Collected : [0-9]+" | grep -oE "[0-9]+"; fi; }
R=20; [ $M = valgrind ] && R=2
P='struct P { x: Int, y: Int, s: Str }
fn mk(n: Int) -> [P] { (0..n).map(|i| P { x: i * 7919 % 1000003, y: i, s: "a" }) }
'
one() { # name, setup, body in the loop
  for k in 0 $R; do printf '%s%s\nlet mut n = 0; for t in 0..%s { %s }\nn\n' "$P" "$2" $k "$3" > p.tanda; eval "n$k=\$(count $N); o$k=\$(count $O)"; done
  eval "a=\$((n$R-n0)); b=\$((o$R-o0))"; echo "RESULT speed $1: new $a main $b = $(python3 -c "print(round($a/max($b,1),3))")"; }
one "== of records in a list" 'let a = mk(20000); let b = mk(20000);' 'if a == b { n += 1; }'
one "== of [Int]" 'let a = (0..100000).map(|i| i); let b = (0..100000).map(|i| i);' 'if a == b { n += 1; }'
one "== of [Str]" 'let a = (0..50000).map(|i| f"{i}"); let b = (0..50000).map(|i| f"{i}");' 'if a == b { n += 1; }'
one "== of small records, one by one" 'let a = mk(20000);' 'for p in a { if p == p { n += 1; } }'
one "== of tuples" 'let a = (0..20000).map(|i| (i, i)); let b = a.map(|x| (x.0, x.1));' 'if a == b { n += 1; }'
one "== of options" 'let a = (0..20000).map(|i| Some(i)); let b = (0..20000).map(|i| Some(i));' 'if a == b { n += 1; }'
one "== of maps" 'let mut a = {0: 1}; for i in 0..20000 { a[i] = i; } let mut b = {0: 1}; for i in 0..20000 { b[i] = i; }' 'if a == b { n += 1; }'
one "make and drop records" '' 'n += mk(20000).len();'
one "make and drop records with a list" 'struct Q { l: [Int] }' 'n += (0..20000).map(|i| Q { l: [i] }).len();'
one "copy and change" 'let a = mk(20000);' 'let mut b = a; b[0].x = t; n += b.len();'
one "sort_by" 'let a = mk(20000);' 'n += a.sort_by(|p| p.x)[0].x;'
one "sort of tuples" 'let a = mk(20000).map(|p| (p.x, p.y));' 'n += a.sort()[0].0;'
one "unique of records" 'let a = mk(20000);' 'n += a.unique().len();'
one "unique of Int" 'let a = mk(20000).map(|p| p.x);' 'n += a.unique().len();'
one "to_json and back" 'let a = mk(5000);' 'let b: [P] = a.to_json().json(); n += b.len();'
one "enums" 'enum E { A(Int), B(Str) }' 'n += (0..20000).map(|i| E::A(i)).filter(|e| e == E::A(5)).len();'
one "sort of (Int, Str)" 'let a = mk(20000).map(|p| (p.x, p.s));' 'n += a.sort()[0].0;'
one "sort of (Str, Int)" 'let a = (0..20000).map(|i| (f"{i * 7919 % 1000}", i));' 'n += a.sort()[0].1;'
one "sort of short lists" 'let a = (0..20000).map(|i| [i * 7919 % 1000, i]);' 'n += a.sort()[0][0];'
one "sort of short texts" 'let a = (0..20000).map(|i| f"{i * 7919 % 100003}");' 'n += a.sort()[0].len();'
one "sort of long texts" 'let a = (0..5000).map(|i| f"{i * 7919 % 100003}".repeat(200));' 'n += a.sort()[0].len();'
one "sort of floats" 'let a = (0..20000).map(|i| (i * 7919 % 100003).float());' 'n += a.sort()[0].floor();'
one "sort of records" 'let a = mk(20000);' 'n += a.map(|p| (p.x, p.y, p.s)).sort()[0].0;'
one "sort_by a pair" 'let a = mk(20000);' 'n += a.sort_by(|p| (p.x % 100, p.y))[0].x;'
one "sort_by a text" 'let a = mk(20000).map(|p| f"{p.x}");' 'n += a.sort_by(|p| p)[0].len();'
one "sort of lists of 20 (not simple)" 'let a = (0..5000).map(|i| (0..20).map(|k| if k < 10 { 1 } else { i * 7919 % 1000 }));' 'n += a.sort()[0][0];'
one "sort of options" 'let a = (0..20000).map(|i| Some(i * 7919 % 1000));' 'n += a.sort()[0].or(0);'
one "sort of 300000 pairs" 'let a = (0..300000).map(|i| (i * 7919 % 1000003, i));' 'n += a.sort()[0].0;'
one "drop of a flat list of records" '' 'let a = mk(20000); n += 1;'
one "drop of [[Int]]" '' 'let a = (0..20000).map(|i| [i, i]); n += 1;'
one "map keys, text" 'let ks = (0..20000).map(|i| f"key{i}"); let m = ks.map(|k| (k, 1)).to_map();' 'for k in ks { n += m[k]; }'
one "map keys, pairs" 'let ks = (0..20000).map(|i| (i, i)); let m = ks.map(|k| (k, 1)).to_map();' 'for k in ks { n += m[k]; }'
one "map keys, Int" 'let ks = (0..20000).map(|i| i); let m = ks.map(|k| (k, 1)).to_map();' 'for k in ks { n += m[k]; }'
one "text == text" 'let a = (0..20000).map(|i| f"key{i}"); let b = (0..20000).map(|i| f"key{i}");' 'for i in 0..20000 { if a[i] == b[i] { n += 1; } }'
one "text == constant" 'let a = (0..20000).map(|i| f"key{i}");' 'for x in a { if x == "key77" { n += 1; } }'
one "group_by text" 'let a = mk(20000);' 'n += a.group_by(|p| p.s).len();'
one "str of records" 'let a = mk(2000);' 'n += str(a).len();'
one "contains text" 'let a = (0..20000).map(|i| f"key{i}");' 'if a.contains("key19999") { n += 1; }'
