//! What both the compiler and its runtime have to know about a program: how a value of each type lies in memory, and the tables that say
//! what the numbers in a call of the runtime mean. docs/decisions/001-layout.md has the rules.
use std::collections::HashMap;
use std::sync::Arc;
use tanda_core::ast::BinOp;
use tanda_core::{Type, Value};
use tanda_ir::abi::MOST_PARTS;
use tanda_ir::{BlockKind, Layout, Mem, PartAt};

/// One component of a value: a word in a register
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Part {
    pub mem: Mem,
    /// Only for `Ptr`
    pub nullable: bool,
}

/// How the components of a value are made from what is inside of it. The numbers are positions in `Types::list`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Form {
    /// No components
    Unit,
    /// One component that is the value: Bool, Int, Float, and every type that is a pointer
    One,
    /// From, and up to but not including
    Range,
    /// A tuple or a record: the components of each one, in order
    Group(Vec<u32>),
    /// An Option without a tag. When this component of the value inside is null, it is None, and all others are 0.
    Plain { inside: u32, sign: u32 },
    /// Option (None is 0), Result (Ok is 0) and enums. The first component is the tag.
    Tagged(Vec<Variant>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Variant {
    /// What it has inside
    pub fields: Vec<u32>,
    /// Where each component of the fields goes, one after another: positions in the components of the whole
    pub places: Vec<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub ty: Type,
    /// The components that a value has in registers. For a boxed one that is one `Ptr`.
    pub parts: Vec<Part>,
    pub form: Form,
    /// With more than 16 components the value is a box, and these are the components inside of it, which `form` speaks of.
    pub boxed: Option<Vec<Part>>,
    /// Position in `Types::layouts`: a value in a list or in a block
    pub layout: u32,
    /// Position in `Types::blocks`: what the pointer refers to, for texts, lists, maps, Json and boxes. A function value has none here,
    /// because it depends on what was captured.
    pub block: Option<u32>,
}

impl Entry {
    /// The components that `form` speaks of
    pub fn inside(&self) -> &[Part] {
        self.boxed.as_deref().unwrap_or(&self.parts)
    }
}

/// All types of a program, each one once, with everything that they contain
#[derive(Debug, Clone, Default)]
pub struct Types {
    pub list: Vec<Entry>,
    /// These two become the ones of `tanda_ir::Module`.
    pub layouts: Vec<Layout>,
    pub blocks: Vec<BlockKind>,
    known: HashMap<Type, u32>,
}

impl Types {
    /// The position of a type, which is added with everything in it when it is new.
    pub fn id(&mut self, ty: &Type) -> u32 {
        if let Some(id) = self.known.get(ty) {
            return *id;
        }
        let one = |mem| vec![Part { mem, nullable: false }];
        let (parts, form) = match ty {
            Type::Unit | Type::Never => (vec![], Form::Unit),
            Type::Bool => (one(Mem::Bool), Form::One),
            Type::Int => (one(Mem::Int), Form::One),
            Type::Float => (one(Mem::Float), Form::One),
            Type::Range => ([one(Mem::Int), one(Mem::Int)].concat(), Form::Range),
            Type::Str | Type::Bytes | Type::Json | Type::List(_) | Type::Map(..) | Type::Fn(..) => (one(Mem::Ptr), Form::One),
            Type::Tuple(items) => self.group(items.iter()),
            Type::Record(shape) => self.group(shape.fields.iter().map(|(_, ty)| ty)),
            Type::Option(inside) => self.option(inside),
            Type::Result(good, bad) => self.tagged(&[vec![(**good).clone()], vec![(**bad).clone()]]),
            Type::Enum(of) => self.tagged(&of.variants.iter().map(|(_, types)| types.clone()).collect::<Vec<_>>()),
            // They never leave the checker.
            Type::Var(_) | Type::Param(_) => (vec![], Form::Unit),
        };
        let mut boxed = None;
        let mut block = match ty {
            Type::Str | Type::Bytes => Some(self.block(BlockKind::Text)),
            Type::Json | Type::Map(..) => Some(self.block(BlockKind::Value)),
            Type::List(item) => {
                let item = self.id(item);
                let layout = self.list[item as usize].layout;
                Some(self.block(BlockKind::List(layout)))
            }
            _ => None,
        };
        // The runtime meets these too.
        match ty {
            Type::Map(k, v) => {
                self.id(k);
                self.id(v);
            }
            Type::Fn(params, result) => params.iter().chain([&**result]).for_each(|t| {
                self.id(t);
            }),
            _ => {}
        }
        let parts = if parts.len() > MOST_PARTS {
            let layout = self.layout(&parts);
            block = Some(self.block(BlockKind::Box(layout)));
            boxed = Some(parts);
            one(Mem::Ptr)
        } else {
            parts
        };
        let layout = self.layout(&parts);
        let id = self.list.len() as u32;
        self.list.push(Entry { ty: ty.clone(), parts, form, boxed, layout, block });
        self.known.insert(ty.clone(), id);
        id
    }

    /// The position of a type that was added before
    pub fn find(&self, ty: &Type) -> Option<u32> {
        self.known.get(ty).copied()
    }

    pub fn parts(&self, id: u32) -> &[Part] {
        &self.list[id as usize].parts
    }

    fn group<'t>(&mut self, types: impl Iterator<Item = &'t Type>) -> (Vec<Part>, Form) {
        let ids: Vec<u32> = types.map(|ty| self.id(ty)).collect();
        (ids.iter().flat_map(|id| self.parts(*id).to_vec()).collect(), Form::Group(ids))
    }

    fn option(&mut self, inside: &Type) -> (Vec<Part>, Form) {
        let id = self.id(inside);
        let sign = self.parts(id).iter().position(|p| p.mem == Mem::Ptr && !p.nullable);
        match sign {
            Some(sign) => {
                let parts = self.parts(id).iter().map(|p| Part { mem: p.mem, nullable: p.mem == Mem::Ptr }).collect();
                (parts, Form::Plain { inside: id, sign: sign as u32 })
            }
            None => self.tagged(&[vec![], vec![inside.clone()]]),
        }
    }

    fn tagged(&mut self, variants: &[Vec<Type>]) -> (Vec<Part>, Form) {
        let mut parts = vec![Part { mem: Mem::Tag, nullable: false }];
        let mut made = vec![];
        for types in variants {
            let fields: Vec<u32> = types.iter().map(|ty| self.id(ty)).collect();
            let mut taken = vec![false; parts.len()];
            taken[0] = true;
            let mut places = vec![];
            for mem in fields.iter().flat_map(|id| self.parts(*id).iter().map(|p| p.mem).collect::<Vec<_>>()) {
                let free = (0..parts.len()).find(|i| !taken[*i] && parts[*i].mem == mem).unwrap_or_else(|| {
                    parts.push(Part { mem, nullable: mem == Mem::Ptr });
                    taken.push(false);
                    parts.len() - 1
                });
                taken[free] = true;
                places.push(free as u32);
            }
            made.push(Variant { fields, places });
        }
        (parts, Form::Tagged(made))
    }

    /// The layout of these components in memory, each layout once
    pub fn layout(&mut self, parts: &[Part]) -> u32 {
        let (mut at, mut largest) = (0, 1);
        let mut out = vec![];
        for part in parts {
            let size = part.mem.size();
            at = up(at, size);
            largest = largest.max(size);
            out.push(PartAt { mem: part.mem, at, nullable: part.nullable });
            at += size;
        }
        let layout = Layout { size: up(at, largest), parts: out };
        position(&mut self.layouts, layout)
    }

    pub fn block(&mut self, kind: BlockKind) -> u32 {
        position(&mut self.blocks, kind)
    }

    /// The block of a function value that has captured values of these types
    pub fn func_block(&mut self, captured: &[u32]) -> u32 {
        let parts: Vec<Part> = captured.iter().flat_map(|id| self.parts(*id).to_vec()).collect();
        let layout = self.layout(&parts);
        self.block(BlockKind::Func(layout))
    }
}

fn up(at: u32, size: u32) -> u32 {
    at.div_ceil(size) * size
}

fn position<T: PartialEq>(list: &mut Vec<T>, item: T) -> u32 {
    let at = list.iter().position(|x| *x == item).unwrap_or_else(|| {
        list.push(item);
        list.len() - 1
    });
    at as u32
}

/// What the runtime has to know besides the module. The numbers that compiled code gives it are positions here.
#[derive(Debug, Clone, Default)]
pub struct Tables {
    pub types: Types,
    pub calls: Vec<Call>,
    pub checks: Vec<Check>,
    /// Constants that are neither numbers nor texts, with their types
    pub constants: Vec<(Value, u32)>,
}

/// `call`, `change` and `next_pair` of the runtime
#[derive(Debug, Clone)]
pub struct Call {
    pub what: What,
    /// The types of the arguments, without the place
    pub args: Vec<u32>,
    /// The type of the variable that is changed
    pub place: Option<u32>,
    pub result: u32,
}

#[derive(Debug, Clone)]
pub enum What {
    /// A builtin of `std` or of the host, by its position in `builtins::ALL`, and what its type parameters are
    Builtin(u16, Vec<Type>),
    /// The same for one that changes a place. The path goes from the variable to it, and its indexes are the first arguments.
    Change(u16, Vec<Type>, Vec<Step>),
    /// `x.path = value`, or `op=`. The indexes of the path are the first arguments, the value is the last one. For paths through maps
    /// and Json, and for every value that is Json, because it may not be nested too deeply there. All others are done by compiled code. It
    /// costs nothing: `lower` counts the value of `+=` before.
    Set(Vec<Step>, Option<BinOp>),
    /// `{}`, and one more entry of `{k: v}`: the place is the map, the arguments are the key and the value. Neither costs steps.
    NewMap,
    Entry,
    /// `x[i]` of a map or Json
    Index,
    /// `x.name` of Json
    JsonField(Arc<str>),
    /// `x[a..b]`: a value and a range
    Slice,
    /// Of something that is no constant, because it costs the result
    ToJson,
    /// `for` over Json: its items as a list of Json, or R004
    JsonItems,
    /// `for` over a map: the key and the value are the result, as a tuple
    NextPair,
    /// The end of `sort_by` and its relatives: the list, and the key of each item
    Combine(How),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum How {
    Sort,
    Min,
    Max,
    Group,
    Partition,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Field(u32),
    /// The next argument
    Index,
}

/// A condition that did not hold, for `fail_check`
#[derive(Debug, Clone, PartialEq)]
pub struct Check {
    /// R005, R006 or R007
    pub code: &'static str,
    /// `requires of f does not hold`, or the condition of an `assert`
    pub text: Arc<str>,
    /// For a comparison, the type of both sides, which are then given
    pub sides: Option<u32>,
    /// A message of the program follows, a text
    pub message: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use tanda_core::types::EnumType;

    fn parts(ty: &Type) -> String {
        let mut types = Types::default();
        let id = types.id(ty);
        let word = |p: &Part| format!("{:?}{}", p.mem, if p.nullable { "?" } else { "" }).to_lowercase();
        types.parts(id).iter().map(word).collect::<Vec<_>>().join(" ")
    }
    fn option(ty: Type) -> Type {
        Type::Option(Box::new(ty))
    }

    #[test]
    fn components() {
        let row = Type::Tuple(vec![Type::Int, Type::Str, Type::Bool]);
        for (ty, want) in [
            (Type::Unit, ""),
            (Type::Range, "int int"),
            (row.clone(), "int ptr bool"),
            (option(Type::Int), "tag int"),
            (option(Type::Unit), "tag"),
            // The Str is never null, so None needs no room.
            (option(row.clone()), "int ptr? bool"),
            // Null already means None here.
            (option(option(Type::Str)), "tag ptr?"),
            (option(option(option(Type::Str))), "tag tag ptr?"),
            (Type::Result(Box::new(Type::Int), Box::new(Type::Str)), "tag int ptr?"),
            (Type::Result(Box::new(row.clone()), Box::new(Type::Str)), "tag int ptr? bool"),
            (Type::Tuple(vec![Type::Int; 17]), "ptr"),
            (option(Type::Tuple(vec![Type::Int; 16])), "ptr"),
            (option(Type::Tuple(vec![Type::Int; 17])), "ptr?"),
        ] {
            assert_eq!(parts(&ty), want, "{ty}");
        }
    }

    #[test]
    fn variants_share_places() {
        let variants =
            vec![("A".into(), vec![Type::Float]), ("B".into(), vec![Type::Int, Type::Int]), ("C".into(), vec![Type::Str, Type::Int])];
        let ty = Type::Enum(Arc::new(EnumType { name: "E".into(), variants }));
        let mut types = Types::default();
        let id = types.id(&ty);
        assert_eq!(parts(&ty), "tag float int int ptr?");
        let Form::Tagged(variants) = &types.list[id as usize].form else { panic!() };
        assert_eq!(variants.iter().map(|v| v.places.clone()).collect::<Vec<_>>(), [vec![1], vec![2, 3], vec![4, 2]]);
    }

    #[test]
    fn records_in_records_do_not_explode() {
        let mut types = Types::default();
        let mut small = Type::Int;
        for _ in 0..6 {
            small = Type::Tuple(vec![small.clone(), small.clone(), small]);
        }
        let id = types.id(&small);
        assert!(types.list.iter().all(|e| e.parts.len() <= MOST_PARTS && e.inside().len() <= 3 * MOST_PARTS));
        assert!(types.list[id as usize].boxed.is_some());
        assert_eq!(types.list.len(), 7);
    }

    #[test]
    fn memory() {
        let mut types = Types::default();
        let id = types.id(&Type::Tuple(vec![Type::Bool, option(Type::Bool), Type::Int, Type::Bool]));
        let layout = &types.layouts[types.list[id as usize].layout as usize];
        assert_eq!(layout.parts.iter().map(|p| p.at).collect::<Vec<_>>(), [0, 4, 8, 16, 24]);
        assert_eq!(layout.size, 32);
        let list = types.id(&Type::List(Box::new(Type::Bool)));
        let Some(BlockKind::List(item)) = types.list[list as usize].block.map(|b| types.blocks[b as usize]) else { panic!() };
        assert_eq!(types.layouts[item as usize].size, 1);
    }
}
