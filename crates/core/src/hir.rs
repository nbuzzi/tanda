//! What the checker produces and the machine runs: names are slots, every expression has its final type, and nothing can be missing.
use crate::ast::{BinOp, UnOp};
use crate::{Extern, Need, Span, Type, Value};
use std::sync::Arc;

/// An annotation preserved from the source, such as `@service("MySvc")`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Attr {
    pub name: String,
    pub args: Vec<String>,
    pub span: Span,
}

/// How `web_serve` wraps the return value of a route handler.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RouteWrap {
    None,
    /// `@page`: `HtmlNode` is wrapped in `http_page`.
    Page,
    /// `@action`: `HtmlNode` is wrapped in `http_html(200, render_html(node))`.
    Action,
}

/// Where a parameter of a route handler comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RouteFrom {
    /// The whole `HttpRequest`
    Request,
    /// `:id` in the path, by the name of the parameter
    Path,
    /// `?page=2`, by the name of the parameter
    Query,
    /// The body: JSON, or the fields of a form
    Body,
    /// Made by a function with `@singleton` or `@scoped`: a position in `Program::services`
    Service(u32),
}

#[derive(Debug, Clone, PartialEq)]
pub struct RouteParam {
    pub name: String,
    pub ty: Type,
    pub from: RouteFrom,
    /// For a query that leaves it out
    pub default: Option<Value>,
}

impl RouteParam {
    /// Is this a body that `multipart/form-data` gives?
    pub fn takes_uploads(&self) -> bool {
        self.from == RouteFrom::Body && self.ty.takes_uploads()
    }

    /// Is this the body, and never a text in `req.body`: `Bytes` as they were sent, or files of a form?
    pub fn takes_raw(&self) -> bool {
        self.from == RouteFrom::Body && (self.ty == Type::Bytes || self.ty.takes_uploads())
    }
}

/// What a route handler gives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RouteGives {
    /// `HttpResponse`, sent as it is
    Response,
    /// `HtmlNode`, for `@page` and `@action`
    Html,
    /// Any other value, sent as JSON. None of an `Option` is 404
    Data,
    /// `()`: a status and no body
    Nothing,
}

/// What a route handler does with the `Err` of its `Result`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RouteFails {
    /// It gives no `Result`
    Never,
    /// `Err(HttpResponse)`, sent as it is
    Response,
    /// `Err(HttpError)`
    Error,
    /// Any other type: a filter takes it
    Typed,
}

/// A function with `@singleton` or `@scoped`: whoever has a parameter of its type gets what it makes.
#[derive(Debug, Clone, PartialEq)]
pub struct Service {
    pub func: u32,
    /// Made once for each request, and not once for the whole server
    pub scoped: bool,
    /// What it makes, without the `Result` around it
    pub gives: Type,
    pub params: Vec<Asks>,
    /// Never `RouteFails::Typed`. The `Err` of a singleton can be of any type, and the server does not start then.
    pub fails: RouteFails,
    /// It, or one that it is made from, can end with an `Err` while a request waits.
    pub can_fail: bool,
}

/// What a service is made from
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Asks {
    Request,
    /// A position in `Program::services`, before its own
    Service(u32),
}

/// A function that an annotation names, and the services that it takes after the arguments that all of its kind have
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hook {
    pub func: u32,
    /// Of `@guard("may", "orders:write")`: what stands behind the name of the function
    pub texts: Vec<String>,
    pub services: Vec<u32>,
}

/// What `@filter` names: a `fn(E, HttpRequest) -> HttpResponse`.
#[derive(Debug, Clone, PartialEq)]
pub struct Filter {
    pub hook: Hook,
    /// None for `HttpError`, which is everything that no other type stands for
    pub takes: Option<Type>,
}

/// What `@interceptor` names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Interceptor {
    pub hook: Hook,
    /// `fn(HttpRequest, fn() -> Json) -> Json`, and not the one with `HttpResponse`
    pub data: bool,
}

/// What stands around handlers: on a route, or on a `struct` with `@controller`, for every path below it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Around {
    /// Functions, from the outside to the inside
    pub middleware: Vec<Hook>,
    /// Functions of `@guard`, asked in this order before the handler
    pub guards: Vec<Hook>,
    pub interceptors: Vec<Interceptor>,
    pub filters: Vec<Filter>,
    /// `@limit("body", "5 MB")`, in bytes
    pub body: Option<u64>,
    /// `@limit("time", "2 s")`, in milliseconds
    pub time: Option<u64>,
    /// `@limit("file", "1 MB")`: the bytes of one file of a form
    pub file: Option<u64>,
    /// `@limit("parts", "20")`: the parts of a form with files
    pub parts: Option<u64>,
    /// `@limit("part header", "8 KB")`: the bytes of the headers of one part
    pub part_header: Option<u64>,
}

impl Around {
    /// Every function that may be called
    pub fn funcs(&self) -> impl Iterator<Item = u32> + '_ {
        self.hooks().map(|hook| hook.func)
    }

    pub fn hooks(&self) -> impl Iterator<Item = &Hook> + '_ {
        let interceptors = self.interceptors.iter().map(|i| &i.hook);
        self.middleware.iter().chain(&self.guards).chain(interceptors).chain(self.filters.iter().map(|f| &f.hook))
    }

    pub fn hooks_mut(&mut self) -> impl Iterator<Item = &mut Hook> + '_ {
        let interceptors = self.interceptors.iter_mut().map(|i| &mut i.hook);
        self.middleware.iter_mut().chain(&mut self.guards).chain(interceptors).chain(self.filters.iter_mut().map(|f| &mut f.hook))
    }
}

/// A `struct` with `@controller("/prefix")`: what holds for every request whose path is there or below.
#[derive(Debug, Clone, PartialEq)]
pub struct Area {
    pub path: String,
    pub around: Around,
}

/// A validated HTTP route bound to a function in `Program::funcs`.
#[derive(Debug, Clone, PartialEq)]
pub struct Route {
    pub method: String,
    pub path: String,
    pub func: u32,
    pub params: Vec<RouteParam>,
    pub gives: RouteGives,
    pub wrap: RouteWrap,
    /// `@status(201)`. None is the usual one.
    pub status: Option<u16>,
    /// `@page("/", "Title")`
    pub title: Option<String>,
    pub fails: RouteFails,
    /// The type in the `Err`, for `RouteFails::Typed`
    pub error: Option<Type>,
    pub around: Around,
    /// The lines with `///` before it
    pub about: String,
    pub span: Span,
}

/// A function with `@every`, which a server runs again and again
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Job {
    pub func: u32,
    /// Milliseconds between two runs
    pub every: u64,
    /// What it takes: positions in `Program::services`
    pub services: Vec<u32>,
    /// It gives a `Result`, whose `Err` is a run that failed.
    pub fails: bool,
}

#[derive(Debug, Clone)]
pub struct Program {
    pub needs: Vec<Need>,
    /// One for each function, and one for each use of a generic function with other types, with a name such as `largest<Int>`.
    pub funcs: Vec<Func>,
    /// Generic functions as they were written, with `Type::Own` in them. For editors: nothing runs them, and the numbers of calls in them mean nothing.
    pub generics: Vec<Func>,
    /// Functions of libraries of the system
    pub externs: Vec<Arc<Extern>>,
    /// Annotated HTTP routes served by `web_serve`.
    pub routes: Vec<Route>,
    /// What stands around them, by path. The shortest path first
    pub places: Vec<Area>,
    /// What they can ask for by its type. Each one is after those that it is made from.
    pub services: Vec<Service>,
    /// What a server runs from time to time
    pub jobs: Vec<Job>,
    /// What the structs ask of values that come from outside
    pub rules: Vec<crate::rules::Rules>,
    /// The statements outside of functions. Its value is what the program gives back.
    pub main: Func,
    pub tests: Vec<(String, Func)>,
}

/// Metadata about a local variable or parameter slot for debuggers.
#[derive(Debug, Clone)]
pub struct SlotInfo {
    pub slot: u32,
    pub name: String,
    pub ty: Type,
    pub scope: Span,
}

/// Arguments are in slots 0..params. Constants were put in place by the checker.
#[derive(Debug, Clone)]
pub struct Func {
    pub attrs: Vec<Attr>,
    pub name: String,
    pub params: u32,
    /// The type of each parameter. Who calls a function from outside of the program has to check its arguments.
    pub types: Vec<Type>,
    pub slots: u32,
    pub result: Type,
    /// Checked on entry, with the arguments in place
    pub requires: Vec<Expr>,
    /// Checked before returning. The returned value is in `result_slot`. The parameters still have the values they came with,
    /// because a parameter cannot change.
    pub ensures: Vec<Expr>,
    pub result_slot: u32,
    pub body: Expr,
    pub span: Span,
    /// Names, types, and scopes of named slots for debugging (zero runtime cost when debug is off).
    pub slot_names: Vec<SlotInfo>,
}

/// Arguments are in slots 0..params, then the captured values, in order.
#[derive(Debug, Clone)]
pub struct Lambda {
    pub params: u32,
    /// Slots of the surrounding function whose values are copied when the lambda is made
    pub captures: Vec<u32>,
    pub slots: u32,
    pub body: Expr,
    /// Names, types, and scopes of named slots for debugging.
    pub slot_names: Vec<SlotInfo>,
}

#[derive(Debug, Clone)]
pub struct Expr {
    pub kind: ExprKind,
    pub ty: Type,
    pub span: Span,
}

impl Expr {
    /// Every expression right inside of this one, and not those of a lambda
    pub fn inside(&mut self, f: &mut dyn FnMut(&mut Expr)) {
        fn place(place: &mut Place, f: &mut dyn FnMut(&mut Expr)) {
            for step in &mut place.path {
                if let Step::Index(e) = step {
                    f(e);
                }
            }
        }
        match &mut self.kind {
            ExprKind::Const(_) | ExprKind::Local(_) | ExprKind::FuncRef(_) | ExprKind::Lambda(_) => {}
            ExprKind::Break(_) | ExprKind::Continue(_) => {}
            ExprKind::Call(_, items)
            | ExprKind::Block { items, .. }
            | ExprKind::List(items)
            | ExprKind::Tuple(items)
            | ExprKind::Record(items)
            | ExprKind::Variant(_, items) => items.iter_mut().for_each(f),
            ExprKind::Let { value, .. } | ExprKind::Propagate { value, .. } => f(value),
            ExprKind::Take(p) => place(p, f),
            ExprKind::Assign { place: p, value, .. } => {
                place(p, f);
                f(value);
            }
            ExprKind::Unary(_, a)
            | ExprKind::IntToFloat(a)
            | ExprKind::RangeToList(a)
            | ExprKind::ToJson(a)
            | ExprKind::Field(a, _)
            | ExprKind::JsonField(a, _)
            | ExprKind::Try(a) => f(a),
            ExprKind::Binary(_, a, b) | ExprKind::Index(a, b) | ExprKind::Slice(a, b) | ExprKind::While(a, b) => {
                f(a);
                f(b);
            }
            ExprKind::Range { from, to, .. } => {
                f(from);
                f(to);
            }
            ExprKind::CallValue(func, args) => {
                f(func);
                args.iter_mut().for_each(f);
            }
            ExprKind::Builtin { change, args, .. } => {
                if let Some(p) = change {
                    place(p, f);
                }
                args.iter_mut().for_each(f);
            }
            ExprKind::Extern(_, args) => {
                for arg in args {
                    match arg {
                        Arg::Value(e) => f(e),
                        Arg::Place(p) => place(p, f),
                    }
                }
            }
            ExprKind::Map(items) => {
                for (k, v) in items {
                    f(k);
                    f(v);
                }
            }
            ExprKind::Update { base, fields } => {
                f(base);
                fields.iter_mut().for_each(|(_, v)| f(v));
            }
            ExprKind::If(cond, then, other) => {
                f(cond);
                f(then);
                if let Some(other) = other {
                    f(other);
                }
            }
            ExprKind::Match { value, arms } => {
                f(value);
                for arm in arms {
                    if let Some(guard) = &mut arm.guard {
                        f(guard);
                    }
                    f(&mut arm.body);
                }
            }
            ExprKind::For { iter, body, .. } => {
                f(iter);
                f(body);
            }
            ExprKind::Return(value) => {
                if let Some(value) = value {
                    f(value);
                }
            }
            ExprKind::Assert { cond, msg, .. } => {
                f(cond);
                if let Some(msg) = msg {
                    f(msg);
                }
            }
            ExprKind::Interp(parts) => {
                for part in parts {
                    if let Part::Value(e, _) = part {
                        f(e);
                    }
                }
            }
        }
    }
}

#[derive(Debug, Clone)]
pub enum ExprKind {
    Const(Value),
    Local(u32),
    /// A named function used as a value
    FuncRef(u32),
    /// The value of a place that is not read again before it gets a new one. Whoever runs it may move the value out, unless an error can
    /// come back to a variable that is older than the `try` around this.
    Take(Place),
    /// The value of the last one, or unit when `value` is false. A slot declared inside is new on each pass of a loop.
    Block {
        items: Vec<Expr>,
        value: bool,
    },
    Let {
        pat: Pat,
        value: Box<Expr>,
    },
    /// `op` is there for `+=` and the like. The place is evaluated once.
    Assign {
        place: Place,
        op: Option<BinOp>,
        value: Box<Expr>,
    },
    Unary(UnOp, Box<Expr>),
    /// Both sides have the same type. `And` and `Or` stop early. `Add` also joins Str, Bytes and lists.
    Binary(BinOp, Box<Expr>, Box<Expr>),
    IntToFloat(Box<Expr>),
    RangeToList(Box<Expr>),
    /// Wraps any value that JSON can hold, so that lists and records can mix types
    ToJson(Box<Expr>),
    Call(u32, Vec<Expr>),
    CallValue(Box<Expr>, Vec<Expr>),
    /// `id` is a position in `builtins::ALL`. When the signature changes its first argument, `change` is that place and `args` has the rest.
    Builtin {
        id: u16,
        types: Vec<Type>,
        change: Option<Place>,
        args: Vec<Expr>,
    },
    /// A call of one of `Program::externs`. Its arguments are evaluated from left to right, and the steps to a place are part of that.
    Extern(u32, Vec<Arg>),
    Lambda(Arc<Lambda>),
    List(Vec<Expr>),
    Map(Vec<(Expr, Expr)>),
    Tuple(Vec<Expr>),
    /// All fields, in the order of the type in `ty`, whatever order they were written in
    Record(Vec<Expr>),
    /// A copy of `base` with some fields replaced
    Update {
        base: Box<Expr>,
        fields: Vec<(u32, Expr)>,
    },
    /// Option and Result too: `Some` is variant 1 of Option, `None` 0, `Ok` 0 and `Err` 1 of Result. `ty` says which.
    Variant(u32, Vec<Expr>),
    Range {
        from: Box<Expr>,
        to: Box<Expr>,
        inclusive: bool,
    },
    /// A field of a record or tuple
    Field(Box<Expr>, u32),
    /// A field of Json data. Error R003 when it is not there, with the names that are.
    JsonField(Box<Expr>, Arc<str>),
    /// List by Int (negative counts from the end), Map by key, Json by Int or Str. Error R002 when it is not there.
    Index(Box<Expr>, Box<Expr>),
    /// `xs[1..3]` on a list, Str (characters) or Bytes. Error R002 when out of range.
    Slice(Box<Expr>, Box<Expr>),
    /// `x?` on Option or Result. Leaves the function with the empty value when it gives back the same kind, and is error R008 otherwise.
    Propagate {
        value: Box<Expr>,
        leaves: bool,
    },
    If(Box<Expr>, Box<Expr>, Option<Box<Expr>>),
    /// The checker makes sure that some arm fits.
    Match {
        value: Box<Expr>,
        arms: Vec<Arm>,
    },
    /// `loop` is a while with a constant true
    While(Box<Expr>, Box<Expr>),
    /// Over a list, Range, Map (pairs) or Str (characters)
    For {
        pat: Pat,
        iter: Box<Expr>,
        body: Box<Expr>,
    },
    /// Leaves this many loops around the one that it is in, and then that one. The condition of a `While` and what a `For` goes over are
    /// outside of their loop.
    Break(u32),
    /// Leaves this many loops, and goes on with the next turn of the one around them.
    Continue(u32),
    Return(Option<Box<Expr>>),
    /// Type Result<T, Str>. Rolls the host back to a savepoint when it fails. R009 is not caught.
    Try(Box<Expr>),
    /// `text` is the source of the condition, for the message
    Assert {
        cond: Box<Expr>,
        msg: Option<Box<Expr>>,
        text: Arc<str>,
    },
    Interp(Vec<Part>),
}

#[derive(Debug, Clone)]
pub enum Part {
    Text(Arc<str>),
    Value(Expr, Option<Arc<str>>),
}

/// An argument of a function of a library
#[derive(Debug, Clone)]
pub enum Arg {
    Value(Expr),
    /// `out bytes`: Bytes that the function changes. No two of one call are in the same variable.
    Place(Place),
}

#[derive(Debug, Clone)]
pub struct Place {
    pub slot: u32,
    pub path: Vec<Step>,
    pub span: Span,
    /// What stands before each step in the text, and its type. Only editors ask for it.
    pub before: Vec<(Span, Type)>,
}

#[derive(Debug, Clone)]
pub enum Step {
    Field(u32),
    /// Setting a key that is not in a map adds it. On a list it has to be there.
    Index(Expr),
}

#[derive(Debug, Clone)]
pub struct Arm {
    pub pat: Pat,
    pub guard: Option<Expr>,
    pub body: Expr,
}

#[derive(Debug, Clone)]
pub enum Pat {
    Any,
    Bind(u32),
    Literal(Value),
    /// Both ends included
    Range(i64, i64),
    Tuple(Vec<Pat>),
    /// Numbered as in `ExprKind::Variant`
    Variant(u32, Vec<Pat>),
    Record(Vec<(u32, Pat)>),
    /// No names inside
    Or(Vec<Pat>),
}
