//! What the parser produces. Names are not resolved and nothing has a type yet.
use crate::{CType, Span};

#[derive(Debug, Clone, PartialEq)]
pub struct Name {
    pub text: String,
    pub span: Span,
}

/// A whole source file: declarations in any order, and the statements that run.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Program {
    pub needs: Vec<NeedDecl>,
    pub imports: Vec<ImportDecl>,
    pub consts: Vec<ConstDecl>,
    pub structs: Vec<StructDecl>,
    pub enums: Vec<EnumDecl>,
    pub aliases: Vec<AliasDecl>,
    pub interfaces: Vec<InterfaceDecl>,
    /// `impl Store for Memory`: the type, and the interface that it has. The methods are in `funcs`.
    pub impls: Vec<(Name, TypeExpr)>,
    /// The checker makes structs, interfaces and functions of them. Their methods are in `funcs`.
    pub classes: Vec<ClassDecl>,
    /// Methods too, see `FnDecl::owner`
    pub funcs: Vec<FnDecl>,
    /// The functions of every `extern` block, in the order of the text
    pub externs: Vec<ExternDecl>,
    pub tests: Vec<TestDecl>,
    pub main: Block,
}

/// `import web, socket;`
#[derive(Debug, Clone, PartialEq)]
pub struct ImportDecl {
    pub module: Name,
    pub span: Span,
}

/// `@get("/users/:id")`, `@api`
#[derive(Debug, Clone, PartialEq)]
pub struct Attr {
    pub name: Name,
    pub args: Vec<(String, Span)>,
    pub span: Span,
}

/// `needs write("logs"), exec("git")`. Without arguments it covers everything of that kind.
#[derive(Debug, Clone, PartialEq)]
pub struct NeedDecl {
    pub kind: Name,
    pub args: Vec<(String, Span)>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ConstDecl {
    pub name: Name,
    pub ty: Option<TypeExpr>,
    pub value: Expr,
}

/// `T: Ordered + Store<Int>` in `fn f<T: Ordered + Store<Int>>(x: T)`
#[derive(Debug, Clone, PartialEq)]
pub struct TypeParam {
    pub name: Name,
    /// Each one is a `TypeKind::Name`.
    pub bounds: Vec<TypeExpr>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct StructDecl {
    pub attrs: Vec<Attr>,
    pub name: Name,
    pub generics: Vec<TypeParam>,
    /// `struct Memory: Store`
    pub interfaces: Vec<TypeExpr>,
    pub fields: Vec<(Name, TypeExpr)>,
    /// `@min(1)` and others before a field, with its position
    pub rules: Vec<(usize, Attr)>,
    /// The values of fields that may be left out: `y: Int = 0`. As many as there are fields.
    pub defaults: Vec<Option<Expr>>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct EnumDecl {
    pub attrs: Vec<Attr>,
    pub name: Name,
    pub generics: Vec<TypeParam>,
    /// As in `StructDecl`
    pub interfaces: Vec<TypeExpr>,
    /// Variants carry values by position: `Circle(Float)`.
    pub variants: Vec<(Name, Vec<TypeExpr>)>,
}

/// `type Point = (Float, Float);`, another name for a type
#[derive(Debug, Clone, PartialEq)]
pub struct AliasDecl {
    pub name: Name,
    pub generics: Vec<TypeParam>,
    pub ty: TypeExpr,
}

/// `class Discounted(name: Str, percent: Int): Product(name), Priced requires percent <= 100 { }`
#[derive(Debug, Clone, PartialEq)]
pub struct ClassDecl {
    pub name: Name,
    pub is_abstract: bool,
    pub generics: Vec<TypeParam>,
    /// The constructor, in the head of the class. Each one is a field.
    pub params: Vec<ClassField>,
    /// The fields that stand in the body. Each one has a value.
    pub fields: Vec<ClassField>,
    /// What stands after `:`, and the arguments of the one that is a class
    pub supers: Vec<(TypeExpr, Option<Vec<Expr>>)>,
    pub requires: Vec<Expr>,
    pub methods: Vec<Member>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ClassField {
    pub name: Name,
    pub ty: TypeExpr,
    pub value: Option<Expr>,
    pub private: bool,
}

/// What stands before a method of a class. The method itself is in `Program::funcs`, and `name` is where it is.
#[derive(Debug, Clone, PartialEq)]
pub struct Member {
    pub name: Name,
    pub private: bool,
    pub overrides: bool,
}

/// `interface Store: Reader { fn find(self, id: Int) -> Str; }`
#[derive(Debug, Clone, PartialEq)]
pub struct InterfaceDecl {
    pub name: Name,
    pub generics: Vec<TypeParam>,
    /// Who has this one has these too.
    pub parents: Vec<TypeExpr>,
}

/// The type that a method belongs to
#[derive(Debug, Clone, PartialEq)]
pub struct Owner {
    /// The name as it was written at the type or after `impl`
    pub name: Name,
    /// It is an interface. The first type parameter is `Self` then, the type that has it.
    pub interface: bool,
    /// How many of the type parameters stand at the type. The others belong to the method.
    pub generics: usize,
    pub receiver: Receiver,
    /// It stands in the body of a class
    pub class: bool,
    /// A method of an interface or of an abstract class that has only a head: its body is empty.
    pub bare: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Receiver {
    /// `Memory::open("data")`
    None,
    /// `self`, the first parameter
    Read,
    /// `mut self`: the variable that it is called on changes
    Change,
}

/// One function of `extern "user32" { }`
#[derive(Debug, Clone, PartialEq)]
pub struct ExternDecl {
    /// The library, as it was written
    pub lib: (String, Span),
    pub name: Name,
    pub params: Vec<(Name, CType)>,
    pub result: Option<CType>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FnDecl {
    pub attrs: Vec<Attr>,
    pub owner: Option<Owner>,
    pub name: Name,
    pub generics: Vec<TypeParam>,
    pub params: Vec<(Name, TypeExpr)>,
    /// The values of the last parameters, for calls that leave them out: `fn f(a: Int, b: Int = 2)`
    pub defaults: Vec<Expr>,
    /// None is the unit type.
    pub result: Option<TypeExpr>,
    pub requires: Vec<Expr>,
    /// The name `result` stands for the returned value.
    pub ensures: Vec<Expr>,
    pub body: Block,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TestDecl {
    pub name: String,
    pub body: Block,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TypeExpr {
    pub kind: TypeKind,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub enum TypeKind {
    /// `Int`, `Row`, `Option<Int>`, `Result<Int, Str>`
    Name(String, Vec<TypeExpr>),
    /// `[T]`, also written `Vec<T>`
    List(Box<TypeExpr>),
    /// `{Str: Int}`, also written `HashMap<Str, Int>`
    Map(Box<TypeExpr>, Box<TypeExpr>),
    /// `{name: Str, size: Int}`
    Record(Vec<(Name, TypeExpr)>),
    /// `()` when empty
    Tuple(Vec<TypeExpr>),
    /// `fn(Int) -> Bool`
    Fn(Vec<TypeExpr>, Box<TypeExpr>),
    /// `_`: find it out
    Infer,
}

/// The value of a block is its last expression, when no `;` follows it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Block {
    pub stmts: Vec<Stmt>,
    pub tail: Option<Box<Expr>>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Stmt {
    Let { pat: Pat, mutable: bool, ty: Option<TypeExpr>, value: Expr, span: Span },
    Expr(Expr),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Expr {
    pub kind: ExprKind,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ExprKind {
    Unit,
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(String),
    /// `f"{name} has {size}"`
    Interp(Vec<Part>),
    Name(String),
    List(Vec<Expr>),
    /// `{"a": 1}`. An empty map is `{:}`.
    Map(Vec<(Expr, Expr)>),
    /// `{name: "a", size: 1}` without a type, `Row { name, size: 1 }` with one. `..base` fills in the rest.
    Record {
        ty: Option<Name>,
        fields: Vec<(Name, Expr)>,
        base: Option<Box<Expr>>,
    },
    Tuple(Vec<Expr>),
    Range {
        from: Box<Expr>,
        to: Box<Expr>,
        inclusive: bool,
    },
    Unary(UnOp, Box<Expr>),
    Binary(BinOp, Box<Expr>, Box<Expr>),
    /// `f(x)`, and `Shape::Circle(1.0)` through `Path`
    Call {
        func: Box<Expr>,
        types: Vec<TypeExpr>,
        args: Vec<Expr>,
    },
    /// `x.f(y)`, `text.json::<Row>()`
    Method {
        recv: Box<Expr>,
        name: Name,
        types: Vec<TypeExpr>,
        args: Vec<Expr>,
    },
    /// `Shape::Circle`
    Path(Name, Name),
    Field(Box<Expr>, Name),
    /// `pair.0`
    TupleField(Box<Expr>, u32),
    /// `xs[0]`, `xs[1..3]`, `map["key"]`
    Index(Box<Expr>, Box<Expr>),
    /// `x?`
    Propagate(Box<Expr>),
    /// `a ?? b`: what is in `a`, and `b` when there is nothing
    Else(Box<Expr>, Box<Expr>),
    /// `size: 2`, only as an argument
    Named(Name, Box<Expr>),
    Block(Block),
    If {
        cond: Box<Expr>,
        then: Block,
        other: Option<Box<Expr>>,
    },
    /// `if let Some(x) = e { } else { }`
    IfLet {
        pat: Pat,
        value: Box<Expr>,
        then: Block,
        other: Option<Box<Expr>>,
    },
    Match {
        value: Box<Expr>,
        arms: Vec<Arm>,
    },
    While {
        cond: Box<Expr>,
        body: Block,
    },
    /// `while let Some(x) = e { }`: e is worked out again before every turn
    WhileLet {
        pat: Pat,
        value: Box<Expr>,
        body: Block,
    },
    For {
        pat: Pat,
        iter: Box<Expr>,
        body: Block,
    },
    Loop(Block),
    /// `'out: for ...`. What is inside is a loop. The name stands without its quote.
    Label(Name, Box<Expr>),
    /// Only a `loop` takes a value.
    Break(Option<Name>, Option<Box<Expr>>),
    Continue(Option<Name>),
    Return(Option<Box<Expr>>),
    Lambda {
        params: Vec<(Pat, Option<TypeExpr>)>,
        body: Box<Expr>,
    },
    /// `x = 1`, `x.a[0] += 1`
    Assign {
        op: Option<BinOp>,
        place: Box<Expr>,
        value: Box<Expr>,
    },
    /// `try { ... }`: the value or the error, and changes to files of a failed block are taken back
    Try(Block),
    /// `assert x > 0, "message"`, also accepted as `assert!(...)`
    Assert {
        cond: Box<Expr>,
        msg: Option<Box<Expr>>,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub enum Part {
    Text(String),
    /// The text after `:` in `{size:>8}` is the format.
    Value(Expr, Option<String>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Arm {
    pub pat: Pat,
    pub guard: Option<Expr>,
    pub body: Expr,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Pat {
    pub kind: PatKind,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub enum PatKind {
    Any,
    Bind(String),
    /// Unit, Bool, Int, Float or Str, with the minus sign already applied
    Literal(Box<ExprKind>),
    /// `1..=9`
    Range(i64, i64, bool),
    Tuple(Vec<Pat>),
    /// `Some(x)`, `None`, `Shape::Circle(r)`
    Variant {
        of: Option<Name>,
        name: Name,
        args: Vec<Pat>,
    },
    /// `Row { name, .. }`, `{name, size}`
    Record {
        ty: Option<Name>,
        fields: Vec<(Name, Pat)>,
        rest: bool,
    },
    Or(Vec<Pat>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnOp {
    Neg,
    Not,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    And,
    Or,
}
