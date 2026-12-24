import re
b='cutnewsrc/crates/'
def sub(f, pairs):
    s=open(b+f,encoding='utf8',newline='').read()
    for a,c in pairs:
        assert s.count(a)==1,(f,a,s.count(a)); s=s.replace(a,c)
    open(b+f,'w',encoding='utf8',newline='').write(s)
f='core/src/work.rs'
s=open(b+f,encoding='utf8').read(); s=s[:s.index('#[cfg(test)]\nmod tests')]; open(b+f,'w',encoding='utf8',newline='').write(s)
sub(f,[('pub const TEXT: usize = 1024;','''pub const TEXT: usize = 1;

// REVIEW: the time ends at the n-th point where values are counted, on any thread, and nowhere else.
static POINTS: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(i64::MAX);
static EXPIRED: AtomicBool = AtomicBool::new(false);
pub fn arm(n: i64) {
    EXPIRED.store(false, SeqCst);
    POINTS.store(n, SeqCst);
}
pub fn left_points() -> i64 {
    POINTS.load(SeqCst)
}
pub fn expired() -> bool {
    EXPIRED.load(SeqCst)
}'''),
('''    let left = LEFT.get();
    if values < left {
        LEFT.set(left - values);
        return true;
    }
''','''    let _ = values;
    if UNTIL.get().is_none() {
        return true;
    }
    if POINTS.fetch_sub(1, SeqCst) == 1 {
        EXPIRED.store(true, SeqCst);
    }
'''),
('if !OVER.get() && UNTIL.get().is_some_and(|until| Instant::now() >= until) {','if !OVER.get() && expired() {')])
sub('vm/src/exec.rs',[('if self.cut_short() || self.until.is_some_and(|until| Instant::now() >= until) {','if self.cut_short() {')])
sub('std/src/basic.rs',[('const SORTED: usize = 1 << 18;','const SORTED: usize = 4;'),('const LOOK: usize = 4096;','const LOOK: usize = 1;')])
c=open('cut/Cargo.toml').read().replace('../cutsrc','../cutnewsrc').replace('"review-cut"','"review-cutnew"')
open('cutnew/Cargo.toml','w',newline='').write(c+'\n[[bin]]\nname = "review-cutnew"\npath = "../cut/src/main.rs"\n')
# more programs
m=open('cut.txt',encoding='utf8').read()
if 'NESTED' not in m:
    m=m.rstrip('\n')+'\n---\n'+'\n---\n'.join([
'// NESTED\n[1, 2, 3].par_map(|i| [(1, 1), (4, 4)].par_map(|k| tm.get(k).or(0) + i))',
'let r = [1, 2, 3].par_map(|i| [ps[0], ps[1]].par_map(|p| if p == ps[1] { print(f"yes{i}"); 1 } else { print(f"no{i}"); 2 })); print("x"); r',
'let r = try { [1, 2, 3].par_map(|i| [(1, 1), (2, 2)].par_map(|k| tm3[k] + i).sum()) }; print("x"); r.is_ok()',
'let r = (0..6).par_map(|i| (try { [(1, 1), (4, 4)].map(|k| tm[k]).sum() }).is_ok()); print("x"); r',
'let r = (0..6).par_map(|i| { let a = try { ps.sort_by(|p| p.y); 1 }; print(f"after{i}"); a.or(5) }); write("f", f"{r}"); r',
'let r = [[3, 1], [1, 2], [1, 1]].par_map(|x| x.sort()).par_map(|x| x == [1, 1]); print("x"); r',
'let r = try { try { tm[(4, 4)] }.or(3) }; print("x"); r.or(4)',
'for i in 0..3 { let r = try { write("f", "a"); if ps[0] == ps[i] { fail("no") }; 1 }; print(f"{i} {r.is_ok()}"); }',
'fn g(k: (Int, Int)) -> Int { (try { tm3[k] }).or(-1) }\nlet r = [(1, 1), (9, 9), (2, 2)].par_map(g); print("x"); r',
])+'\n'
    open('cut.txt','w',encoding='utf8',newline='').write(m)
