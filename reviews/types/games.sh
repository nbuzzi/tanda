#!/usr/bin/env bash
# games.sh NEW OLD: counted instructions of loops as in a game, whole programs with the start taken off
. <(sed -n '/^N=/,/^R=/p' "$(dirname "$0")/speed.sh")
g() { # name, declarations and setup, one turn. Nothing else differs between k turns and none.
  for k in 0 $R; do printf '%s\nfor t in 0..%s { %s }\nn\n' "$2" $k "$3" > p.tanda; eval "n$k=\$(count $N); o$k=\$(count $O)"; done
  eval "a=\$((n$R-n0)); b=\$((o$R-o0))"; echo "RESULT game $1: new $a main $b = $(python3 -c "print(round($a/max($b,1),3))")"; $N p.tanda | head -c 60 > a; $O p.tanda | head -c 60 > b; cmp -s a b || echo "   ANOTHER RESULT: $(cat a) / $(cat b)"; }
B='struct Body { x: Float, y: Float, vx: Float, vy: Float, hp: Int }
let mut n = 0.0;
let mut bs = (0..5000).map(|i| Body { x: i.float(), y: 1.0, vx: 0.5, vy: -0.25, hp: 100 });'
g "move all, new records" "$B" 'bs = bs.map(|b| Body { x: b.x + b.vx, y: b.y + b.vy, vx: b.vx, vy: b.vy, hp: b.hp }); n += bs[0].x;'
g "move all, {..b, x}" "$B" 'bs = bs.map(|b| Body { ..b, x: b.x + b.vx, y: b.y + b.vy }); n += bs[0].x;'
g "move all in place" "$B" 'for i in 0..bs.len() { bs[i].x += bs[i].vx; bs[i].y += bs[i].vy; if bs[i].y < 0.0 { bs[i].vy = -bs[i].vy; } } n += bs[7].x;'
g "copy the list, change one" "$B" 'let mut c = bs; c[t % 5000].hp -= 1; bs = c; n += c[0].x;'
g "copy each record, change it, put it back" "$B" 'for i in 0..bs.len() { let mut b = bs[i]; b.x += b.vx; b.hp -= 1; bs[i] = b; } n += bs[7].x;'
g "read all, pairs near each other" "$B" 'for i in 0..150 { let a = bs[i]; for k in i + 1..150 { let b = bs[k]; let dx = a.x - b.x; let dy = a.y - b.y; if dx * dx + dy * dy < 4.0 { n += 1.0; } } }'
g "filter the dead, add new ones" "$B" 'bs = bs.filter(|b| b.x < 5000.0); while bs.len() < 5000 { bs.push(Body { x: 0.0, y: 0.0, vx: 1.0, vy: 1.0, hp: 1 }); } n += bs[0].x;'
g "function that takes and gives a record" "fn step(b: Body) -> Body { let mut c = b; c.x += c.vx; c.y += c.vy; c }
$B" 'bs = bs.map(|b| step(b)); n += bs[0].x;'
g "tuples of numbers" 'let mut n = 0; let mut ps = (0..5000).map(|i| (i, i));' 'ps = ps.map(|p| (p.0 + 1, p.1 - 1)); n += ps[0].0;'
g "records with a record in it" 'struct V { x: Float, y: Float }
struct U { p: V, v: V, hp: Int }
let mut n = 0.0; let mut us = (0..5000).map(|i| U { p: V { x: i.float(), y: 0.0 }, v: V { x: 1.0, y: 1.0 }, hp: 3 });' 'for i in 0..us.len() { us[i].p.x += us[i].v.x; us[i].p.y += us[i].v.y; } us = us.map(|u| U { p: V { x: u.p.x, y: u.p.y }, v: u.v, hp: u.hp }); n += us[0].p.x;'
g "grid of Int, neighbours" 'let mut n = 0; let mut grid = (0..80).map(|y| (0..80).map(|x| (x * 7 + y * 3) % 2));' 'let old = grid; grid = (0..80).map(|y| (0..80).map(|x| { let mut c = 0; for d in [-1, 1] { c += old[(y + d + 80) % 80][x] + old[y][(x + d + 80) % 80]; } if c == 2 { 1 } else { old[y][x] } })); n += grid[3][4];'
g "state as an enum" 'enum S { Idle, Run(Float), Hit(Int, Float) }
let mut n = 0.0; let mut ss = (0..5000).map(|i| if i % 2 == 0 { S::Idle } else { S::Run(1.0) });' 'ss = ss.map(|s| match s { S::Idle => S::Run(1.0), S::Run(x) => if x > 3.0 { S::Hit(1, x) } else { S::Run(x + 1.0) }, S::Hit(_, x) => S::Idle }); n += 1.0;'
g "== of records, find by value" "$B" 'let b = bs[2500]; for i in 0..5 { if bs.index_of(b) == Some(2500) { n += 1.0; } } if bs.contains(b) { n += 1.0; }'
g "map of positions" 'let mut n = 0; let mut m = {(0, 0): 0}; for i in 0..3000 { m[(i % 60, i / 60)] = i; }' 'for y in 0..50 { for x in 0..60 { n += m[(x, y)]; if m.has((x + 1, y)) { n += 1; } } }'
g "JSON into structs" 'struct Body { x: Float, y: Float, hp: Int }
let mut n = 0; let text = (0..3000).map(|i| Body { x: i.float() + 0.5, y: 1.5, hp: i }).to_json();' 'let bs: [Body] = text.json(); n += bs.len();'
g "floats only" 'let mut n = 0.0; let mut v = 1.0;' 'for i in 0..50000 { v = v * 0.999 + i.float() * 0.001; } n += v;'
