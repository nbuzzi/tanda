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
    pub consts: Vec<ConstDecl>,
    pub structs: Vec<StructDecl>,
    pub enums: Vec<EnumDecl>,
    pub impls: Vec<ImplDecl>,
    /// Those of every `impl` too, each with the name of its type
    pub funcs: Vec<FnDecl>,
    /// The functions of every `extern` block, in the order of the text
    pub externs: Vec<ExternDecl>,
    pub tests: Vec<TestDecl>,
    pub main: Block,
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

#[derive(Debug, Clone, PartialEq)]
pub struct StructDecl {
    pub name: Name,
    pub fields: Vec<(Name, TypeExpr)>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct EnumDecl {
    pub name: Name,
    /// Variants carry values by position: `Circle(Float)`.
    pub variants: Vec<(Name, Vec<TypeExpr>)>,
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

/// `impl Player { }`. Its functions are in `Program::funcs`.
#[derive(Debug, Clone, PartialEq)]
pub struct ImplDecl {
    pub of: Name,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FnDecl {
    /// The type of the `impl` that it stands in
    pub of: Option<Name>,
    pub name: Name,
    /// `<T, U>`
    pub letters: Vec<Letter>,
    pub params: Vec<(Name, TypeExpr)>,
    /// One for each parameter
    pub marks: Vec<Mark>,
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

/// A type parameter of a function
#[derive(Debug, Clone, PartialEq)]
pub struct Letter {
    pub name: Name,
    /// `F: Fn(T) -> U` makes F another name for `fn(T) -> U`. Other bounds do nothing.
    pub is: Option<TypeExpr>,
}

/// How a function gets a parameter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mark {
    /// A value that does not change
    Plain,
    /// `mut n: Int`: a copy that the function can change
    Mut,
    /// `n: &mut Int`: the caller names a place, and it has the new value afterwards.
    Lent,
}

impl FnDecl {
    /// `x.f()` calls it. Its first parameter has the name `self`, which no other can have.
    pub fn takes_self(&self) -> bool {
        self.of.is_some() && self.params.first().is_some_and(|(name, _)| name.text == "self")
    }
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

impl Expr {
    /// Without the `&mut` in front of it
    pub fn plain(&self) -> &Expr {
        match &self.kind {
            ExprKind::Lent(e) => e.plain(),
            _ => self,
        }
    }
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
    /// `&mut x`: a call may change this place. Anywhere else it is the value of `x`.
    Lent(Box<Expr>),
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
