import os
os.chdir(os.path.dirname(os.path.abspath(__file__)))
s=open('../../crates/vm/tests/compare.rs',encoding='utf8').read()
def sub(a,b,n=1):
    global s
    assert s.count(a)>=1,a; s=s.replace(a,b,n)
s=s[:s.index('#[test]\nfn random_programs')]
s='\n'.join(l for l in s.split('\n') if not l.startswith('//!'))
sub('mod common;\nuse common::*;','#[path = "../../../crates/vm/tests/common/mod.rs"]\nmod common;\nmod copies;\nuse common::*;')
# A jump, an early end or an error in the place of any value
sub('''        if depth == 0 || self.random.one_in(5) {
            return match self.var(ty, false) {''','''        if self.random.one_in(rate()) {
            let depth = depth.saturating_sub(1);
            let cond = self.expr(&Bool, depth.min(1));
            let out = match self.random.below(4) {
                0 | 1 if self.looping > 0 => {
                    let out = self.random.below(self.looping) as u32;
                    leave(if self.random.one_in(2) { ExprKind::Break(out) } else { ExprKind::Continue(out) })
                }
                0..=2 if !self.contract => {
                    let ty = self.result.clone();
                    give(self.expr(&ty, depth))
                }
                _ => fail("no"),
            };
            JUMPS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let rest = self.expr(ty, depth);
            return if self.random.one_in(2) { iff(cond, out, rest) } else { iff(not(cond), rest, out) };
        }
        if depth == 0 || self.random.one_in(5) {
            return match self.var(ty, false) {''')
s+='''
static JUMPS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
static RATE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(8);
fn rate() -> usize { RATE.load(std::sync::atomic::Ordering::Relaxed) }

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args[0] == "copies" { return copies::main(); }
    let (rate, first, secs) = (args[0].parse().unwrap(), args[1].parse::<u64>().unwrap(), args[2].parse::<u64>().unwrap());
    RATE.store(rate, std::sync::atomic::Ordering::Relaxed);
    std::panic::set_hook(Box::new(|_| {}));
    let work = move || {
        let start = std::time::Instant::now();
        let (mut n, mut seed) = ([0usize; 4], first);
        while start.elapsed().as_secs() < secs {
            match std::panic::catch_unwind(|| same(seed)) {
                Ok(end) => n[end.map_or(2, usize::from)] += 1,
                Err(p) => {
                    n[3] += 1;
                    let text = p.downcast_ref::<String>().cloned().or_else(|| p.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default();
                    if n[3] <= 6 { println!("WRONG seed {seed}, {} characters: {}", text.len(), text.chars().take(1800).collect::<String>()); }
                }
            }
            seed += 1;
        }
        println!("RESULT one jump in {rate} values, from seed {first}: {} programs, {} with a value, {} with an error, {} too long, WRONG {}; jumps made {}", seed - first, n[1], n[0], n[2], n[3], JUMPS.load(std::sync::atomic::Ordering::Relaxed));
    };
    std::thread::Builder::new().stack_size(1 << 30).spawn(work).unwrap().join().unwrap();
}
'''
open('src/main.rs','w',encoding='utf8',newline='').write(s)
