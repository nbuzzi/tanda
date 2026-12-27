//! Who has a reference. Everything that has to be given back stands in `held`, from the outside to the inside: the variables that are alive,
//! and values that wait for something that uses them. A block of the program gives back what it added.
//!
//! A variable whose value was taken out holds null, so that giving it back does nothing, whichever way the program came. That a variable
//! has one reference or null is always true, and needs no analysis.
//!
//! When something fails, all that is held inside of the nearest `try` is given back by blocks that stand aside. Each of them releases one
//! value and goes on to the one for the rest, so two errors share the blocks for what they both have. A value stands in them as it is, not
//! as a variable: whoever comes there has it.
use crate::ssa::Var;
use crate::Lower;
use std::collections::HashMap;
use tanda_ir::{Block, End, Op, Val};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Held {
    /// One component of a variable of the program, and whether the program changes it
    Var(Var, bool),
    /// The same of a variable that keeps its value until it ends
    Name(Val),
    /// A value that waits
    Val(Val),
    /// A value that grows while others wait, such as the list that `map` makes
    Temp(Var),
}

/// The function, or a `try` that is open
pub struct Level {
    /// What `held` had when it began: an error leaves this alone.
    base: usize,
    /// Where an error goes in the end
    root: Option<Block>,
    /// The block that releases this value and then goes to that block
    nodes: HashMap<(Block, Val), Block>,
    /// The way of the last error: each value with its block. The next one often begins in the same way.
    way: Vec<(Val, Block)>,
}

impl Level {
    pub fn new(base: usize) -> Level {
        Level { base, root: None, nodes: HashMap::new(), way: vec![] }
    }
}

impl Lower<'_> {
    pub fn retain(&mut self, vals: &[Val]) {
        for v in vals {
            if self.b.counts(*v) {
                self.b.none(Op::Retain(*v));
            }
        }
    }

    pub fn release(&mut self, vals: &[Val]) {
        for v in vals {
            if self.b.counts(*v) {
                self.b.none(Op::Release(*v));
            }
        }
    }

    /// Keeps these values while something else runs.
    pub fn hold(&mut self, vals: &[Val]) {
        let new: Vec<Held> = vals.iter().filter(|v| self.b.counts(**v)).map(|v| Held::Val(*v)).collect();
        self.held.extend(new);
    }

    /// They were given on, or somebody else keeps them now.
    pub fn forget(&mut self, mark: usize) {
        self.held.truncate(mark);
    }

    /// One of the values that wait since `mark` was given on.
    pub fn given(&mut self, mark: usize, vals: &[Val]) {
        for v in vals {
            if let Some(i) = self.held[mark..].iter().position(|h| *h == Held::Val(*v)) {
                self.held.remove(mark + i);
            }
        }
    }

    /// Of what was added since `mark`, only these values, which somebody has, wait from now on.
    pub fn waits(&mut self, mark: usize, vals: &[Val]) {
        self.given(mark, vals);
        self.give_back(mark);
        self.hold(vals);
    }

    /// Gives back what was added since `mark`.
    pub fn give_back(&mut self, mark: usize) {
        self.leave(mark);
        self.held.truncate(mark);
    }

    /// The same on a way out, after which others go on with all of it.
    pub fn leave(&mut self, mark: usize) {
        for i in (mark..self.held.len()).rev() {
            let v = self.held_now(self.held[i]);
            self.release(&[v]);
        }
    }

    fn held_now(&mut self, held: Held) -> Val {
        match held {
            Held::Var(var, _) | Held::Temp(var) => self.b.get(var),
            Held::Name(v) | Held::Val(v) => v,
        }
    }

    // Errors

    pub fn open_try(&mut self) {
        self.levels.push(Level::new(self.held.len()));
    }

    /// The block to which errors inside of the `try` came, if there is one.
    pub fn close_try(&mut self) -> Option<Block> {
        let level = self.levels.pop()?;
        let root = level.root?;
        level.nodes.into_values().for_each(|b| self.b.seal(b));
        self.b.seal(root);
        Some(root)
    }

    /// Where to go from here with an error: a block that gives back what is held.
    pub fn unwind(&mut self) -> Block {
        let mut at = self.root();
        let Some(base) = self.levels.last().map(|l| l.base) else { return at };
        // What changes least comes first, which is given back last, so that many errors have the same blocks at the end of their way.
        let turn = |held: &Held| match held {
            Held::Name(_) => 0,
            Held::Var(_, changes) => u8::from(*changes),
            Held::Val(_) | Held::Temp(_) => 2,
        };
        let mut way = self.levels.last_mut().map(|l| std::mem::take(&mut l.way)).unwrap_or_default();
        let mut done = 0;
        for now in 0..3 {
            for i in base..self.held.len() {
                let held = self.held[i];
                if turn(&held) != now {
                    continue;
                }
                let v = self.held_now(held);
                if !self.b.counts(v) {
                    continue;
                }
                if way.get(done).is_none_or(|(before, _)| *before != v) {
                    way.truncate(done);
                    way.push((v, self.node(at, v)));
                }
                at = way[done].1;
                done += 1;
            }
        }
        if let Some(level) = self.levels.last_mut() {
            level.way = way;
        }
        at
    }

    fn node(&mut self, rest: Block, v: Val) -> Block {
        let known = self.levels.last().and_then(|l| l.nodes.get(&(rest, v)).copied());
        known.unwrap_or_else(|| {
            let (here, block) = (self.b.here(), self.b.rare());
            self.b.go_to(block);
            self.b.none(Op::Release(v));
            self.b.jump(rest, vec![]);
            self.b.back(here);
            if let Some(level) = self.levels.last_mut() {
                level.nodes.insert((rest, v), block);
            }
            block
        })
    }

    fn root(&mut self) -> Block {
        if let Some(root) = self.levels.last().and_then(|l| l.root) {
            return root;
        }
        let (here, block) = (self.b.here(), self.b.rare());
        if self.levels.len() == 1 {
            self.b.go_to(block);
            let mut out = vec![self.b.int(1)];
            for kind in self.results.clone() {
                out.push(self.b.zero(kind));
            }
            self.b.end(End::Ret(out));
            self.b.back(here);
        }
        if let Some(level) = self.levels.last_mut() {
            level.root = Some(block);
        }
        block
    }
}
