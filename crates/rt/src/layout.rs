//! How a value of each type lies in registers and in memory. docs/decisions/001-layout.md says why. The lowering and the runtime read the
//! same table, and nobody else decides an offset.
//!
//! A value is a row of parts. Each part is one value of the IR while it is in registers, and has its place in memory when the value lies
//! in a list, a map, a box, a closure or a slot. The parts of a field are neighbours in both, so a field is a value like any other.
use std::collections::HashMap;
use tanda_core::Type;
use tanda_ir::Mem;

/// Number of a type in `Types`. The runtime gets it as an argument, and `release` has it.
pub type Ty = u32;

/// A value with more parts than this is one pointer to an object that holds it.
pub const MAX_PARTS: usize = 16;

/// One register. The IR type is `mem.ty()`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Part {
    /// `Mem::U32` is the number of a variant.
    pub mem: Mem,
    /// Bytes from the beginning of the value
    pub at: u32,
    /// For `Mem::Ptr`: the type of what it leads to, for `retain`, `release` and `drop`
    pub object: Option<Ty>,
    /// It can be null, because it belongs to a variant that is not there. Then `retain?` and `release?` are needed.
    pub null: bool,
}

/// A value inside of another one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Field {
    pub ty: Ty,
    /// Bytes from the beginning of the outer value
    pub at: u32,
    /// The first of its parts, a position in the parts of the outer value. It has as many as its type.
    pub first: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kind {
    /// `()`, and what never gives a value. No parts.
    Nothing,
    Bool,
    Int,
    Float,
    Str,
    Bytes,
    Json,
    /// Two whole numbers: from, and up to but not including
    Range,
    /// Of these items, one after the other, each `size` bytes of its type
    List(Ty),
    /// Entries one after the other. The type is `Fields` with the key and the value.
    Map(Ty),
    /// A record or a tuple
    Fields(Vec<Field>),
    /// `null`: this part is null for None and never null for Some. Without it part 0 is the variant, 0 for None and 1 for Some.
    Option {
        item: Field,
        null: Option<u32>,
    },
    /// An enum, or a Result, where Ok is 0 and Err is 1. Part 0 is the variant. Each variant has parts of its own, and those of the
    /// others are 0 or null.
    Variants(Vec<Vec<Field>>),
    /// One pointer to an object whose body has this type
    Boxed(Ty),
    Func,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Layout {
    pub ty: Type,
    pub kind: Kind,
    /// In a list, a multiple of `align`
    pub size: u32,
    pub align: u32,
    pub parts: Vec<Part>,
}

/// The types of one program, by number.
#[derive(Debug, Clone, Default)]
pub struct Types {
    list: Vec<Layout>,
    /// True for the forms that are never in a box
    known: HashMap<(Type, bool), Ty>,
}

impl Types {
    pub fn get(&self, ty: Ty) -> &Layout {
        &self.list[ty as usize]
    }
    pub fn count(&self) -> usize {
        self.list.len()
    }

    /// The number of this type, which is added with everything in it when it is new. The type is one that left the checker.
    pub fn add(&mut self, ty: &Type) -> Ty {
        if let Some(known) = self.known.get(&(ty.clone(), false)) {
            return *known;
        }
        let flat = self.flat(ty);
        let id = if self.get(flat).parts.len() > MAX_PARTS {
            let new = self.list.len() as Ty;
            let layout = one(ty, Kind::Boxed(flat), Mem::Ptr, Some(new));
            self.push(layout)
        } else {
            flat
        };
        self.known.insert((ty.clone(), false), id);
        id
    }

    /// Values side by side, never in a box, however many they are: arguments of a builtin, what a function captures, an entry of a map.
    pub fn add_fields(&mut self, types: &[Type]) -> Ty {
        self.flat(&Type::Tuple(types.to_vec()))
    }

    fn push(&mut self, layout: Layout) -> Ty {
        self.list.push(layout);
        self.list.len() as Ty - 1
    }

    fn flat(&mut self, ty: &Type) -> Ty {
        let key = (ty.clone(), true);
        if let Some(known) = self.known.get(&key) {
            return *known;
        }
        let layout = match ty {
            Type::Unit | Type::Never => Layout { ty: ty.clone(), kind: Kind::Nothing, size: 0, align: 1, parts: vec![] },
            Type::Bool => one(ty, Kind::Bool, Mem::Bool, None),
            Type::Int => one(ty, Kind::Int, Mem::I64, None),
            Type::Float => one(ty, Kind::Float, Mem::F64, None),
            Type::Range => {
                let part = |at| Part { mem: Mem::I64, at, object: None, null: false };
                Layout { ty: ty.clone(), kind: Kind::Range, size: 16, align: 8, parts: vec![part(0), part(8)] }
            }
            Type::Str => self.object(ty, Kind::Str),
            Type::Bytes => self.object(ty, Kind::Bytes),
            Type::Json => self.object(ty, Kind::Json),
            Type::Fn(..) => self.object(ty, Kind::Func),
            Type::List(item) => {
                let item = self.add(item);
                self.object(ty, Kind::List(item))
            }
            Type::Map(key, value) => {
                let entry = self.add_fields(&[(**key).clone(), (**value).clone()]);
                self.object(ty, Kind::Map(entry))
            }
            Type::Tuple(items) => self.fields(ty, items),
            Type::Record(shape) => {
                let types: Vec<Type> = shape.fields.iter().map(|(_, ty)| ty.clone()).collect();
                self.fields(ty, &types)
            }
            Type::Option(item) => self.option(ty, item),
            Type::Result(good, bad) => self.variants(ty, &[vec![(**good).clone()], vec![(**bad).clone()]]),
            Type::Enum(e) => {
                let variants: Vec<Vec<Type>> = e.variants.iter().map(|(_, types)| types.clone()).collect();
                self.variants(ty, &variants)
            }
            Type::Var(_) | Type::Param(_) => unreachable!("an open type never leaves the checker"),
        };
        let id = self.push(layout);
        self.known.insert(key, id);
        id
    }

    /// A pointer to an object of this type. The number is the one that the type gets when it is added right after this.
    fn object(&self, ty: &Type, kind: Kind) -> Layout {
        one(ty, kind, Mem::Ptr, Some(self.list.len() as Ty))
    }

    fn fields(&mut self, ty: &Type, types: &[Type]) -> Layout {
        let mut out = Layout { ty: ty.clone(), kind: Kind::Nothing, size: 0, align: 1, parts: vec![] };
        let fields = types.iter().map(|ty| self.field(&mut out, ty)).collect();
        close(&mut out);
        out.kind = Kind::Fields(fields);
        out
    }

    fn option(&mut self, ty: &Type, item: &Type) -> Layout {
        let mut out = Layout { ty: ty.clone(), kind: Kind::Nothing, size: 0, align: 1, parts: vec![] };
        let id = self.add(item);
        let null = self.get(id).parts.iter().position(|p| p.mem == Mem::Ptr && !p.null).map(|i| i as u32);
        if null.is_none() {
            tag(&mut out);
        }
        let item = self.field(&mut out, item);
        out.parts.iter_mut().for_each(|p| p.null = p.mem == Mem::Ptr);
        close(&mut out);
        out.kind = Kind::Option { item, null };
        out
    }

    fn variants(&mut self, ty: &Type, variants: &[Vec<Type>]) -> Layout {
        let mut out = Layout { ty: ty.clone(), kind: Kind::Nothing, size: 0, align: 1, parts: vec![] };
        tag(&mut out);
        let fields = variants.iter().map(|types| types.iter().map(|ty| self.field(&mut out, ty)).collect()).collect();
        out.parts.iter_mut().for_each(|p| p.null = p.mem == Mem::Ptr);
        close(&mut out);
        out.kind = Kind::Variants(fields);
        out
    }

    /// Puts a value behind what is there.
    fn field(&mut self, out: &mut Layout, ty: &Type) -> Field {
        let ty = self.add(ty);
        let inner = self.get(ty);
        let at = out.size.next_multiple_of(inner.align);
        let first = out.parts.len() as u32;
        out.parts.extend(inner.parts.iter().map(|p| Part { at: at + p.at, ..*p }));
        out.size = at + inner.size;
        out.align = out.align.max(inner.align);
        Field { ty, at, first }
    }
}

fn one(ty: &Type, kind: Kind, mem: Mem, object: Option<Ty>) -> Layout {
    Layout { ty: ty.clone(), kind, size: mem.size(), align: mem.size(), parts: vec![Part { mem, at: 0, object, null: false }] }
}

fn tag(out: &mut Layout) {
    out.parts.push(Part { mem: Mem::U32, at: 0, object: None, null: false });
    (out.size, out.align) = (4, 4);
}

fn close(out: &mut Layout) {
    out.size = out.size.next_multiple_of(out.align);
}

/// What follows the head of each kind of object (`tanda_ir::object`: owners, length, room, information). Everything begins at `BODY`.
///
/// | Object | `LEN`, `CAP` | `INFO` | Body |
/// |---|---|---|---|
/// | Str | bytes | characters, or -1 when nobody counted them. The same as `LEN`: only ASCII | UTF-8 |
/// | Bytes | bytes | 0 | the bytes |
/// | List | items | 0 | the items, `size` of their type apart |
/// | Map | entries | 0 | the address of the entries, `size` of `Kind::Map` apart, in the order of insertion and without holes. The rest is for the runtime alone |
/// | Boxed | 0 | 0 | the value |
/// | Func | 0 | type of what is captured, from `add_fields` | the address of the code, and at `CAPTURED` what is captured |
/// | Json | 0 | 0 | for the runtime alone |
pub mod objects {
    use tanda_ir::object::BODY;
    /// The address of the entries of a map. It changes when the map does.
    pub const ENTRIES: i32 = BODY;
    pub const CODE: i32 = BODY;
    pub const CAPTURED: i32 = BODY + 8;
    pub const NOT_COUNTED: i64 = -1;
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use tanda_core::types::{parse, EnumType, Shape};

    fn layout(types: &mut Types, ty: &str) -> Layout {
        let id = types.add(&parse(ty));
        types.get(id).clone()
    }
    fn parts(ty: &str) -> String {
        let l = layout(&mut Types::default(), ty);
        let one = |p: &Part| format!("{:?}{}@{}", p.mem, if p.null { "?" } else { "" }, p.at);
        format!("{} {}: {}", l.size, l.align, l.parts.iter().map(one).collect::<Vec<_>>().join(" "))
    }

    #[test]
    fn each_type_has_its_parts() {
        for (ty, want) in [
            ("()", "0 1: "),
            ("Int", "8 8: I64@0"),
            ("Bool", "1 1: Bool@0"),
            ("Str", "8 8: Ptr@0"),
            ("Range", "16 8: I64@0 I64@8"),
            ("(Bool, Int, Bool)", "24 8: Bool@0 I64@8 Bool@16"),
            ("(Bool, Bool)", "2 1: Bool@0 Bool@1"),
            ("(Int, (), (Float, Bool))", "24 8: I64@0 F64@8 Bool@16"),
            ("Option<Int>", "16 8: U32@0 I64@8"),
            ("Option<Bool>", "8 4: U32@0 Bool@4"),
            ("Option<()>", "4 4: U32@0"),
            ("Option<Str>", "8 8: Ptr?@0"),
            ("Option<(Int, Str)>", "16 8: I64@0 Ptr?@8"),
            // The inner one uses null already.
            ("Option<Option<Str>>", "16 8: U32@0 Ptr?@8"),
            ("Result<Int, Str>", "24 8: U32@0 I64@8 Ptr?@16"),
            ("Option<Result<(), Str>>", "24 8: U32@0 U32@8 Ptr?@16"),
            ("[(Int, Int)]", "8 8: Ptr@0"),
            ("fn(Int) -> Int", "8 8: Ptr@0"),
            ("File", "48 8: Ptr@0 Ptr@8 Ptr@16 I64@24 I64@32 Bool@40"),
        ] {
            assert_eq!(parts(ty), want, "{ty}");
        }
    }

    #[test]
    fn a_pointer_knows_what_it_leads_to() {
        let mut types = Types::default();
        for ty in ["Str", "[Str]", "{Str: [Int]}", "Json", "Bytes", "fn() -> Int", "(Int, [Bool], Option<Str>)"] {
            let l = layout(&mut types, ty);
            for p in &l.parts {
                assert_eq!(p.object.is_some(), p.mem == Mem::Ptr);
                if let Some(object) = p.object {
                    let to = types.get(object);
                    assert_eq!(to.parts[0].object, Some(object), "{ty}");
                    assert!(!matches!(to.kind, Kind::Fields(_)), "{ty}");
                }
            }
        }
        let id = types.add(&parse("[Str]"));
        let count = types.count();
        assert_eq!((types.add(&parse("[Str]")), types.count()), (id, count));
        let Kind::List(item) = types.get(id).kind else { panic!() };
        assert_eq!(types.get(item).ty, Type::Str);
    }

    #[test]
    fn a_large_value_is_in_a_box() {
        let mut types = Types::default();
        let tuple = |n: usize| Type::Tuple(vec![Type::Int; n]);
        let id = types.add(&tuple(MAX_PARTS));
        assert_eq!(types.get(id).parts.len(), MAX_PARTS);
        let id = types.add(&tuple(MAX_PARTS + 1));
        let boxed = types.get(id).clone();
        assert_eq!((boxed.size, boxed.parts.len(), boxed.parts[0].object), (8, 1, Some(id)));
        let Kind::Boxed(body) = boxed.kind else { panic!() };
        assert_eq!((types.get(body).size, types.get(body).parts.len()), (136, 17));
        // An Option of it is null or the box, and a list has the pointers.
        let id = types.add(&Type::Option(Box::new(tuple(20))));
        assert!(matches!(types.get(id).kind, Kind::Option { null: Some(0), .. }));
        // Arguments never are in a box, but one of them can be.
        let id = types.add_fields(&vec![tuple(20); 30]);
        assert_eq!(types.get(id).parts.len(), 30);
    }

    #[test]
    fn variants_do_not_share_room() {
        let name = |s: &str| Arc::<str>::from(s);
        let e = EnumType {
            name: name("Shape"),
            variants: vec![(name("Dot"), vec![]), (name("Circle"), vec![Type::Float]), (name("Text"), vec![Type::Str, Type::Bool])],
        };
        let mut types = Types::default();
        let id = types.add(&Type::Enum(Arc::new(e)));
        let l = types.get(id);
        assert_eq!((l.size, l.parts.len()), (32, 4));
        let Kind::Variants(v) = &l.kind else { panic!() };
        assert_eq!((v[0].len(), v[1][0].first, v[2][0].first, v[2][1].at), (0, 1, 2, 24));
        let shape = Shape { name: None, fields: vec![(name("a"), Type::Int), (name("b"), Type::Str)] };
        let id = types.add(&Type::Record(Arc::new(shape)));
        assert_eq!(types.get(id).size, 16);
    }
}
