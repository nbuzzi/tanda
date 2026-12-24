//! Many moves that happen at the same time, as they do when a jump gives values to parameters: in which order one does them after the
//! other, so that nothing is written over before it was read.
use crate::enc::R11;
use crate::info::{Loc, Src};

/// Holds one value while the others of a circle move up. Memory to memory needs one more, see `Emit::copy`.
pub const SPARE: Loc = Loc::Reg(R11);
pub const SPARE_FLOAT: Loc = Loc::Xmm(15);

/// No place is written twice.
pub fn in_order(moves: &[(Loc, Src)]) -> Vec<(Loc, Src)> {
    let mut left: Vec<(Loc, Src)> = moves.iter().filter(|(to, from)| *from != Src::Loc(*to)).copied().collect();
    let mut done = Vec::with_capacity(left.len());
    while !left.is_empty() {
        let before = left.len();
        let mut i = 0;
        while i < left.len() {
            let to = Src::Loc(left[i].0);
            if left.iter().any(|(_, from)| *from == to) {
                i += 1;
            } else {
                done.push(left.swap_remove(i));
            }
        }
        if left.len() == before {
            // Only circles are left. One value steps aside, and that circle is a line.
            let from = left[0].1;
            let spare = if matches!(from, Src::Loc(Loc::Xmm(_))) { SPARE_FLOAT } else { SPARE };
            done.push((spare, from));
            for (_, f) in left.iter_mut().filter(|(_, f)| *f == from) {
                *f = Src::Loc(spare);
            }
        }
    }
    done
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::enc::RSP;

    /// All ways to fill 5 places from 5 places: registers, floats and memory
    #[test]
    fn every_way_ends_with_the_right_values() {
        let places = [Loc::Reg(0), Loc::Reg(1), Loc::Xmm(3), Loc::At(RSP, 8), Loc::At(RSP, 16)];
        let n = places.len();
        for way in 0..n.pow(n as u32) {
            let from: Vec<usize> = (0..n).map(|i| way / n.pow(i as u32) % n).collect();
            for used in 1..1 << n {
                let moves: Vec<(Loc, Src)> =
                    (0..n).filter(|i| used >> i & 1 == 1).map(|i| (places[i], Src::Loc(places[from[i]]))).collect();
                let mut has: Vec<(Loc, usize)> = places.iter().copied().zip(0..).collect();
                for (to, from) in in_order(&moves) {
                    let value = has.iter().find(|(p, _)| Src::Loc(*p) == from).unwrap().1;
                    has.retain(|(p, _)| *p != to);
                    has.push((to, value));
                }
                for i in 0..n {
                    let want = if used >> i & 1 == 1 { from[i] } else { i };
                    assert_eq!(has.iter().find(|(p, _)| *p == places[i]).unwrap().1, want, "{moves:?}");
                }
            }
        }
    }

    #[test]
    fn constants_wait_until_their_place_was_read() {
        let (a, b) = (Loc::Reg(0), Loc::Reg(1));
        assert_eq!(in_order(&[(a, Src::Int(5)), (b, Src::Loc(a))]), [(b, Src::Loc(a)), (a, Src::Int(5))]);
    }
}
