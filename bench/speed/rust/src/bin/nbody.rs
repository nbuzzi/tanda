use std::f64::consts::PI;

const SUN: f64 = 4.0 * PI * PI;
const DAYS: f64 = 365.24;

struct Body {
    at: [f64; 3],
    speed: [f64; 3],
    mass: f64,
}

fn body(x: f64, y: f64, z: f64, vx: f64, vy: f64, vz: f64, mass: f64) -> Body {
    Body { at: [x, y, z], speed: [vx * DAYS, vy * DAYS, vz * DAYS], mass: mass * SUN }
}

fn square(v: [f64; 3]) -> f64 {
    v[0] * v[0] + v[1] * v[1] + v[2] * v[2]
}

fn between(a: &Body, b: &Body) -> [f64; 3] {
    [a.at[0] - b.at[0], a.at[1] - b.at[1], a.at[2] - b.at[2]]
}

fn energy(bodies: &[Body]) -> f64 {
    let mut e = 0.0;
    for (i, a) in bodies.iter().enumerate() {
        e += 0.5 * a.mass * square(a.speed);
        for b in &bodies[i + 1..] {
            e -= a.mass * b.mass / square(between(a, b)).sqrt();
        }
    }
    e
}

fn advance(bodies: &mut [Body], dt: f64) {
    for i in 0..bodies.len() {
        let (left, right) = bodies.split_at_mut(i + 1);
        let a = &mut left[i];
        for b in right {
            let d = between(a, b);
            let d2 = square(d);
            let mag = dt / (d2 * d2.sqrt());
            for k in 0..3 {
                a.speed[k] -= d[k] * b.mass * mag;
                b.speed[k] += d[k] * a.mass * mag;
            }
        }
    }
    for a in bodies {
        for k in 0..3 {
            a.at[k] += dt * a.speed[k];
        }
    }
}

fn main() {
    let steps: i64 = std::env::args().nth(1).unwrap().parse().unwrap();
    let mut bodies = [
        body(0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0),
        body(4.84143144246472090, -1.16032004402742839, -0.103622044471123109, 0.00166007664274403694, 0.00769901118419740425, -0.0000690460016972063023, 0.000954791938424326609),
        body(8.34336671824457987, 4.12479856412430479, -0.403523417114321381, -0.00276742510726411831, 0.00499852801234917238, 0.0000230417297573763929, 0.000285885980666130812),
        body(12.8943695621391310, -15.1111514016986312, -0.223307578892655734, 0.00296460137564761618, 0.00237847173959480950, -0.0000296589568540237556, 0.0000436624404335156298),
        body(15.3796971148509165, -25.9193146099879641, 0.179258772950371181, 0.00268067772490389322, 0.00162824170038242295, -0.0000951592254519715870, 0.0000515138902046611451),
    ];
    for _ in 0..steps {
        advance(&mut bodies, 0.01);
    }
    println!("{:.9}", energy(&bodies));
}
