//! A short text for a tree, with every bracket written.
use tanda_core::ast::*;

fn join<T>(items: &[T], f: impl Fn(&T) -> String) -> String {
    items.iter().map(f).collect::<Vec<_>>().join(", ")
}

pub fn body(b: &Block) -> String {
    let mut parts: Vec<String> = b.stmts.iter().map(|s| stmt(s) + ";").collect();
    parts.extend(b.tail.as_ref().map(|e| expr(e)));
    parts.join(" ")
}

fn stmt(s: &Stmt) -> String {
    match s {
        Stmt::Expr(e) => expr(e),
        Stmt::Let { pat: p, mutable, ty: t, value, .. } => {
            let t = t.as_ref().map_or(String::new(), |t| format!(": {}", ty(t)));
            format!("let {}{}{t} = {}", if *mutable { "mut " } else { "" }, pat(p), expr(value))
        }
    }
}

fn types(items: &[TypeExpr]) -> String {
    if items.is_empty() {
        String::new()
    } else {
        format!("::<{}>", join(items, ty))
    }
}

fn sign(op: BinOp) -> &'static str {
    use BinOp::*;
    match op {
        Add => "+",
        Sub => "-",
        Mul => "*",
        Div => "/",
        Rem => "%",
        Eq => "==",
        Ne => "!=",
        Lt => "<",
        Le => "<=",
        Gt => ">",
        Ge => ">=",
        And => "&&",
        Or => "||",
    }
}

pub fn expr(e: &Expr) -> String {
    let block = |b: &Block| format!("{{{}}}", body(b));
    let other = |o: &Option<Box<Expr>>| o.as_ref().map_or(String::new(), |o| format!(" else {}", expr(o)));
    match &e.kind {
        ExprKind::Unit => "()".into(),
        ExprKind::Bool(b) => b.to_string(),
        ExprKind::Int(i64::MAX) => "MAX".into(),
        ExprKind::Int(n) => n.to_string(),
        ExprKind::Float(x) => format!("{x:?}"),
        ExprKind::Str(s) => format!("{s:?}"),
        ExprKind::Interp(parts) => format!(
            "f({})",
            join(parts, |p| match p {
                Part::Text(t) => format!("{t:?}"),
                Part::Value(e, None) => expr(e),
                Part::Value(e, Some(f)) => format!("{}:{f}", expr(e)),
            })
        ),
        ExprKind::Name(n) => n.clone(),
        ExprKind::List(items) => format!("[{}]", join(items, expr)),
        ExprKind::Map(pairs) if pairs.is_empty() => "{:}".into(),
        ExprKind::Map(pairs) => format!("map{{{}}}", join(pairs, |(k, v)| format!("{}: {}", expr(k), expr(v)))),
        ExprKind::Record { ty, fields, base } => {
            let base = base.as_ref().map_or(String::new(), |b| format!(" ..{}", expr(b)));
            let name = ty.as_ref().map_or("rec", |n| &n.text);
            format!("{name}{{{}{base}}}", join(fields, |(n, v)| format!("{}: {}", n.text, expr(v))))
        }
        ExprKind::Tuple(items) => format!("({},)", join(items, expr)),
        ExprKind::Range { from, to, inclusive } => format!("({}..{}{})", expr(from), if *inclusive { "=" } else { "" }, expr(to)),
        ExprKind::Unary(op, e) => format!("({}{})", if *op == UnOp::Neg { "-" } else { "!" }, expr(e)),
        ExprKind::Binary(op, a, b) => format!("({} {} {})", expr(a), sign(*op), expr(b)),
        ExprKind::Call { func, types: t, args } => format!("{}{}({})", expr(func), types(t), join(args, expr)),
        ExprKind::Method { recv, name, types: t, args } => format!("{}.{}{}({})", expr(recv), name.text, types(t), join(args, expr)),
        ExprKind::Path(a, b) => format!("{}::{}", a.text, b.text),
        ExprKind::Field(e, n) => format!("{}.{}", expr(e), n.text),
        ExprKind::TupleField(e, n) => format!("{}.{n}", expr(e)),
        ExprKind::Index(e, i) => format!("{}[{}]", expr(e), expr(i)),
        ExprKind::Propagate(e) => format!("{}?", expr(e)),
        ExprKind::Else(a, b) => format!("({} ?? {})", expr(a), expr(b)),
        ExprKind::Named(name, e) => format!("{}: {}", name.text, expr(e)),
        ExprKind::Block(b) => block(b),
        ExprKind::If { cond, then, other: o } => format!("if {} {}{}", expr(cond), block(then), other(o)),
        ExprKind::IfLet { pat: p, value, then, other: o } => format!("if let {} = {} {}{}", pat(p), expr(value), block(then), other(o)),
        ExprKind::Match { value, arms } => format!(
            "match {} {{{}}}",
            expr(value),
            join(arms, |a| {
                let guard = a.guard.as_ref().map_or(String::new(), |g| format!(" if {}", expr(g)));
                format!("{}{guard} => {}", pat(&a.pat), expr(&a.body))
            })
        ),
        ExprKind::While { cond, body } => format!("while {} {}", expr(cond), block(body)),
        ExprKind::WhileLet { pat: p, value, body } => format!("while let {} = {} {}", pat(p), expr(value), block(body)),
        ExprKind::For { pat: p, iter, body } => format!("for {} in {} {}", pat(p), expr(iter), block(body)),
        ExprKind::Loop(b) => format!("loop {}", block(b)),
        ExprKind::Label(name, inner) => format!("'{}: {}", name.text, expr(inner)),
        ExprKind::Break(label, value) => {
            let value = value.as_ref().map_or(String::new(), |v| format!(" {}", expr(v)));
            leave("break", label) + &value
        }
        ExprKind::Continue(label) => leave("continue", label),
        ExprKind::Return(e) => e.as_ref().map_or("return".into(), |e| format!("return {}", expr(e))),
        ExprKind::Lambda { params, body } => {
            let params = join(params, |(p, t)| pat(p) + &t.as_ref().map_or(String::new(), |t| format!(": {}", ty(t))));
            format!("|{params}| {}", expr(body))
        }
        ExprKind::Assign { op, place, value } => format!("({} {}= {})", expr(place), op.map_or("", sign), expr(value)),
        ExprKind::Try(b) => format!("try {}", block(b)),
        ExprKind::Assert { cond, msg } => {
            format!("assert {}{}", expr(cond), msg.as_ref().map_or(String::new(), |m| format!(" says {}", expr(m))))
        }
    }
}

fn leave(word: &str, label: &Option<Name>) -> String {
    label.as_ref().map_or(word.into(), |l| format!("{word} '{}", l.text))
}

pub fn ty(t: &TypeExpr) -> String {
    match &t.kind {
        TypeKind::Name(n, args) if args.is_empty() => n.clone(),
        TypeKind::Name(n, args) => format!("{n}<{}>", join(args, ty)),
        TypeKind::List(t) => format!("[{}]", ty(t)),
        TypeKind::Map(k, v) => format!("map{{{}: {}}}", ty(k), ty(v)),
        TypeKind::Record(fields) => format!("rec{{{}}}", join(fields, |(n, t)| format!("{}: {}", n.text, ty(t)))),
        TypeKind::Tuple(items) => format!("({})", join(items, ty)),
        TypeKind::Fn(params, result) => format!("fn({}) -> {}", join(params, ty), ty(result)),
        TypeKind::Infer => "_".into(),
    }
}

pub fn pat(p: &Pat) -> String {
    match &p.kind {
        PatKind::Any => "_".into(),
        PatKind::Bind(n) => n.clone(),
        PatKind::Literal(kind) => expr(&Expr { kind: (**kind).clone(), span: p.span }),
        PatKind::Range(a, b, inclusive) => format!("{a}..{}{b}", if *inclusive { "=" } else { "" }),
        PatKind::Tuple(items) => format!("({},)", join(items, pat)),
        PatKind::Variant { of, name, args } => {
            format!("{}{}<{}>", of.as_ref().map_or(String::new(), |n| format!("{}::", n.text)), name.text, join(args, pat))
        }
        PatKind::Record { ty, fields, rest } => {
            let name = ty.as_ref().map_or("rec", |n| &n.text);
            format!("{name}{{{}{}}}", join(fields, |(n, p)| format!("{}: {}", n.text, pat(p))), if *rest { " .." } else { "" })
        }
        PatKind::Or(items) => items.iter().map(pat).collect::<Vec<_>>().join(" | "),
    }
}
