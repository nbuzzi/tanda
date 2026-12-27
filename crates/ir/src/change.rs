//! For passes: every value that an operation or an end reads, and every way out of a block, to be written anew.
use crate::*;

impl Op {
    /// Calls `f` with each value that it reads, in order, to change it.
    pub fn change(&mut self, f: &mut dyn FnMut(&mut Val)) {
        match self {
            Op::Int(_) | Op::Bool(_) | Op::Float(_) | Op::Null | Op::Static(_) | Op::Func(_) | Op::Context => {}
            Op::Step(_) | Op::Enter | Op::Leave => {}
            Op::Bin(_, a, b) | Op::Over(_, a, b) | Op::Cmp(_, a, b) | Op::Float2(_, a, b) | Op::FloatCmp(_, a, b) | Op::Offset(a, b) => {
                f(a);
                f(b);
            }
            Op::One(_, a) | Op::Load(_, a, _) | Op::Retain(a) | Op::Release(a) | Op::StepBy(a) => f(a),
            Op::Store(_, p, _, a) => {
                f(p);
                f(a);
            }
            Op::Select(c, a, b) => {
                f(c);
                f(a);
                f(b);
            }
            Op::Item { base, index, .. } => {
                f(base);
                f(index);
            }
            Op::Call(_, args) | Op::Rt(_, args) => args.iter_mut().for_each(f),
            Op::CallPtr(p, args, _) => {
                f(p);
                args.iter_mut().for_each(f);
            }
        }
    }

    /// It only makes its values: when nobody needs them, it need not be there.
    pub fn is_pure(&self) -> bool {
        !matches!(
            self,
            Op::Store(..)
                | Op::Retain(_)
                | Op::Release(_)
                | Op::Step(_)
                | Op::StepBy(_)
                | Op::Enter
                | Op::Leave
                | Op::Call(..)
                | Op::CallPtr(..)
                | Op::Rt(..)
        )
    }
}

impl End {
    pub fn change(&mut self, f: &mut dyn FnMut(&mut Val)) {
        match self {
            End::Branch(v, ..) | End::Switch(v, ..) => f(v),
            End::Ret(values) => values.iter_mut().for_each(&mut *f),
            End::Jump(_) | End::Trap => {}
        }
        self.change_ways(&mut |to| to.args.iter_mut().for_each(&mut *f));
    }

    pub fn change_ways(&mut self, f: &mut dyn FnMut(&mut To)) {
        match self {
            End::Jump(to) => f(to),
            End::Branch(_, a, b) => {
                f(a);
                f(b);
            }
            End::Switch(_, cases, other) => {
                cases.iter_mut().for_each(|(_, to)| f(to));
                f(other);
            }
            End::Ret(_) | End::Trap => {}
        }
    }
}
