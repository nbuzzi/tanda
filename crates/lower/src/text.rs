//! Texts that are put together: f-strings, chains of `+`, and what is added to a text that is there. Numbers in them go to the runtime as
//! they are, so that no block is made for each of them.
use crate::{Lower, Slot};
use tanda_core::builtins;
use tanda_core::hir::{Expr, ExprKind, Part};
use tanda_core::Type;
use tanda_ir::abi::{MARKED, SHOWN_BOOL, SHOWN_FLOAT, SHOWN_INT};
use tanda_ir::{Kind, Val};

/// What becomes one text, with two bits for each that say what it is, as `text_build` has them
#[derive(Default)]
pub struct Pieces {
    vals: Vec<Val>,
    marks: u64,
}

impl Pieces {
    fn add(&mut self, v: Val, mark: u64) {
        if self.vals.len() < MARKED {
            self.marks |= mark << (2 * self.vals.len());
        }
        self.vals.push(v);
    }

    /// Whether one more may be something else than a text
    fn room(&self) -> bool {
        self.vals.len() < MARKED
    }
}

/// How a value of this type stands in a text without becoming one before
fn mark(ty: &Type) -> Option<u64> {
    match ty {
        Type::Int => Some(SHOWN_INT),
        Type::Bool => Some(SHOWN_BOOL),
        Type::Float => Some(SHOWN_FLOAT),
        _ => None,
    }
}

/// The number in `str(number)`, which costs nothing and never fails
fn number(e: &Expr) -> Option<&Expr> {
    match &e.kind {
        ExprKind::Builtin { id, change: None, args, .. } if builtins::ALL[*id as usize].name == "str" => {
            args.first().filter(|arg| mark(&arg.ty).is_some())
        }
        _ => None,
    }
}

impl<'e> Lower<'e> {
    /// The parts of an f-string, after all of its values have run. What was made for them waits in `held`.
    fn shown(&mut self, parts: &'e [Part], avoid: Option<u32>) -> Option<Pieces> {
        let values: Vec<&Expr> = parts.iter().filter_map(|p| if let Part::Value(e, _) = p { Some(e) } else { None }).collect();
        let mut vals = vec![];
        for (i, e) in values.iter().enumerate() {
            vals.push(self.look(e, &values[i + 1..], avoid)?);
        }
        let mut vals = vals.into_iter();
        let mut out = Pieces::default();
        for part in parts {
            let (e, format) = match part {
                Part::Text(text) => {
                    let text = self.text(text);
                    out.add(text, 0);
                    continue;
                }
                Part::Value(e, format) => (e, format),
            };
            let vals = vals.next().unwrap_or_default();
            let id = self.id(&e.ty);
            match (format, mark(&e.ty)) {
                (None, _) if e.ty == Type::Str => out.add(vals[0], 0),
                (None, Some(mark)) if out.room() => {
                    let word = self.words(&vals)[0];
                    out.add(word, mark);
                }
                (None, _) => {
                    let mut args = vec![self.b.int(id as i64)];
                    args.extend(self.words(&vals));
                    let text = self.rt("show", args, &[])[0];
                    self.hold(&[text]);
                    out.add(text, 0);
                }
                (Some(format), _) => {
                    let mut args = vec![self.b.int(id as i64), self.text(format), self.site()];
                    args.extend(self.words(&vals));
                    let made = self.rt("format", args, &[]);
                    self.ok(made[0]);
                    self.hold(&made[1..]);
                    out.add(made[1], 0);
                }
            }
        }
        Some(out)
    }

    pub fn interp(&mut self, parts: &'e [Part]) -> Option<Vec<Val>> {
        let mark = self.held.len();
        let pieces = self.shown(parts, None)?;
        let text = self.join(&pieces, 1);
        self.give_back(mark);
        Some(vec![text])
    }

    /// The parts of `a + b + c`, after all of them have run. What was made for them waits in `held`.
    pub fn pieces(&mut self, parts: &[&'e Expr], avoid: Option<u32>) -> Option<Pieces> {
        let mut out = Pieces::default();
        for (i, part) in parts.iter().enumerate() {
            let later = &parts[i + 1..];
            match number(part) {
                Some(e) if out.room() => {
                    let vals = self.look(e, later, avoid)?;
                    let word = self.words(&vals)[0];
                    out.add(word, mark(&e.ty).unwrap_or_default());
                }
                _ => {
                    let text = self.look(part, later, avoid)?[0];
                    out.add(text, 0);
                }
            }
        }
        Some(out)
    }

    /// One text of several. `costs` as `text_join` has it.
    pub fn join(&mut self, pieces: &Pieces, costs: i64) -> Val {
        let n = self.b.int(pieces.vals.len() as i64);
        let mut args = vec![n];
        if pieces.marks != 0 {
            args.push(self.b.int(pieces.marks as i64));
        }
        args.extend([self.b.int(costs), self.site()]);
        args.extend(&pieces.vals);
        let out = self.rt(if pieces.marks == 0 { "text_join" } else { "text_build" }, args, &[]);
        self.ok(out[0]);
        out[1]
    }

    /// `text += a + b` for a text in a variable, when the runtime can add the parts without making a text of them before. None when this is
    /// one text and nothing else.
    pub fn append_text(&mut self, slot: Slot, parts: &[&'e Expr], avoid: Option<u32>) -> Option<Option<()>> {
        let one = match parts {
            [part] => match &part.kind {
                ExprKind::Interp(inside) => Some((*part, inside)),
                _ => {
                    number(part)?;
                    None
                }
            },
            _ => None,
        };
        let mark = self.held.len();
        let mut inside = self.b.int(-1);
        let pieces = match one {
            Some((part, parts)) => {
                let span = std::mem::replace(&mut self.span, part.span);
                let pieces = self.shown(parts, avoid);
                inside = self.site();
                self.span = span;
                pieces
            }
            None => self.pieces(parts, avoid),
        };
        let Some(pieces) = pieces else {
            self.held.truncate(mark);
            return Some(None);
        };
        let old = self.b.get(slot.first);
        let null = self.b.zero(Kind::Ptr);
        self.b.set(slot.first, null);
        let mut args = vec![old, self.b.int(pieces.vals.len() as i64), self.b.int(pieces.marks as i64), inside, self.site()];
        args.extend(&pieces.vals);
        let out = self.rt("text_grow", args, &[]);
        self.ok(out[0]);
        self.b.set(slot.first, out[1]);
        self.give_back(mark);
        Some(Some(()))
    }
}
