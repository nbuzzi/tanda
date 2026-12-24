//! Times ways to keep values in memory: the best of several runs, in nanoseconds for one item.
use std::hint::black_box;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

fn best(name: &str, items: usize, mut run: impl FnMut() -> u64) {
    let mut least = f64::MAX;
    for _ in 0..15 {
        let start = Instant::now();
        black_box(run());
        least = least.min(start.elapsed().as_secs_f64() * 1e9 / items as f64);
    }
    println!("{name:<44} {least:7.2} ns");
}

/// What the interpreter has: 16 bytes, a tag and a pointer or a number
#[derive(Clone)]
#[allow(dead_code)]
enum Tagged {
    Int(i64),
    Float(f64),
    Record(Arc<Vec<Tagged>>),
}

#[derive(Clone, Copy)]
struct Row {
    id: i64,
    price: f64,
    count: i64,
}

fn main() {
    const N: usize = 200_000;
    let flat: Vec<Row> = (0..N as i64).map(|i| Row { id: i, price: i as f64 * 0.5, count: i % 7 }).collect();
    let boxed: Vec<Rc<Row>> = flat.iter().map(|r| Rc::new(*r)).collect();
    let tagged: Vec<Tagged> =
        flat.iter().map(|r| Tagged::Record(Arc::new(vec![Tagged::Int(r.id), Tagged::Float(r.price), Tagged::Int(r.count)]))).collect();

    println!("-- read two fields of each record of a list, 200,000 records");
    best("flat in the list", N, || flat.iter().map(|r| r.price * r.count as f64).sum::<f64>().to_bits());
    best("a pointer to each record", N, || boxed.iter().map(|r| r.price * r.count as f64).sum::<f64>().to_bits());
    best("tagged values behind pointers", N, || {
        let value = |r: &Tagged| match r {
            Tagged::Record(f) => match (&f[1], &f[2]) {
                (Tagged::Float(p), Tagged::Int(c)) => p * *c as f64,
                _ => 0.0,
            },
            _ => 0.0,
        };
        tagged.iter().map(value).sum::<f64>().to_bits()
    });

    println!("-- make the list of records");
    best("flat in the list", N, || {
        let mut out: Vec<Row> = vec![];
        (0..N as i64).for_each(|i| out.push(Row { id: i, price: i as f64, count: i }));
        out.len() as u64
    });
    best("a pointer to each record", N, || {
        let mut out: Vec<Rc<Row>> = vec![];
        (0..N as i64).for_each(|i| out.push(Rc::new(Row { id: i, price: i as f64, count: i })));
        out.len() as u64
    });

    println!("-- share a value and let it go again");
    let (plain, atomic) = (Rc::new(1u64), Arc::new(1u64));
    best("plain count", N, || (0..N).map(|_| *black_box(plain.clone())).sum());
    best("atomic count", N, || (0..N).map(|_| *black_box(atomic.clone())).sum());

    println!("-- sort a list of 200,000 records by a field, moving records of this many bytes");
    fn sorted<const W: usize>(name: &str) {
        let mut x = 88172645463325252u64;
        let rows: Vec<[u64; W]> = (0..N)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                [x; W]
            })
            .collect();
        best(name, N, || {
            let mut rows = rows.clone();
            rows.sort_by_key(|r| r[0]);
            rows[0][0]
        });
        best(&format!("{name}, positions first"), N, || {
            let mut keys: Vec<(u64, u32)> = rows.iter().zip(0u32..).map(|(r, i)| (r[0], i)).collect();
            keys.sort_unstable();
            keys.iter().map(|(_, i)| rows[*i as usize]).collect::<Vec<_>>()[0][0]
        });
    }
    sorted::<1>("8 bytes");
    sorted::<4>("32 bytes");
    sorted::<16>("128 bytes");
    sorted::<32>("256 bytes");

    println!("-- pass a record of whole numbers through a call that is not inlined and add a field");
    #[inline(never)]
    fn by_registers(a: u64, b: u64, c: u64, d: u64) -> u64 {
        black_box(a.wrapping_add(b) ^ c ^ d)
    }
    #[inline(never)]
    fn by_pointer(r: &Rc<[u64; 4]>) -> u64 {
        black_box(r[0].wrapping_add(r[1]) ^ r[2] ^ r[3])
    }
    best("four numbers in registers", N, || (0..N as u64).map(|i| by_registers(i, 2, 3, 4)).fold(0, |a, b| a ^ b));
    best("made on the heap and passed by a pointer", N, || (0..N as u64).map(|i| by_pointer(&Rc::new([i, 2, 3, 4]))).fold(0, |a, b| a ^ b));
}
