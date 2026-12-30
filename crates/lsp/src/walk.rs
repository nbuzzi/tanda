//! The parts of a tree, so that nobody else has to list them again.
use tanda_core::ast::*;
use tanda_core::Span;

pub enum Node<'a> {
    Expr(&'a mut Expr),
    Block(&'a mut Block),
    Pat(&'a mut Pat),
    Type(&'a mut TypeExpr),
    Name(&'a mut Name),
}

/// What stands directly inside of an expression, in the order of the text
pub fn parts(e: &mut ExprKind) -> Vec<Node<'_>> {
    use Node as N;
    match e {
        ExprKind::Unit
        | ExprKind::Bool(_)
        | ExprKind::Int(_)
        | ExprKind::Float(_)
        | ExprKind::Str(_)
        | ExprKind::Name(_)
        | ExprKind::Return(None) => vec![],
        ExprKind::Break(label, value) => label.iter_mut().map(N::Name).chain(value.iter_mut().map(|e| N::Expr(e))).collect(),
        ExprKind::Continue(label) => label.iter_mut().map(N::Name).collect(),
        ExprKind::Label(name, e) => vec![N::Name(name), N::Expr(e)],
        ExprKind::Interp(parts) => {
            let values = parts.iter_mut().filter_map(|p| if let Part::Value(e, _) = p { Some(N::Expr(e)) } else { None });
            values.collect()
        }
        ExprKind::List(items) | ExprKind::Tuple(items) => items.iter_mut().map(N::Expr).collect(),
        ExprKind::Map(pairs) => pairs.iter_mut().flat_map(|(k, v)| [N::Expr(k), N::Expr(v)]).collect(),
        ExprKind::Record { ty, fields, base } => {
            let mut out: Vec<Node> = ty.iter_mut().map(N::Name).collect();
            out.extend(fields.iter_mut().flat_map(|(name, e)| [N::Name(name), N::Expr(e)]));
            out.extend(base.iter_mut().map(|e| N::Expr(e)));
            out
        }
        ExprKind::Range { from, to, .. } => vec![N::Expr(from), N::Expr(to)],
        ExprKind::Unary(_, e) | ExprKind::Propagate(e) | ExprKind::TupleField(e, _) | ExprKind::Return(Some(e)) => vec![N::Expr(e)],
        ExprKind::Binary(_, a, b) | ExprKind::Index(a, b) | ExprKind::Else(a, b) => vec![N::Expr(a), N::Expr(b)],
        ExprKind::Named(name, e) => vec![N::Name(name), N::Expr(e)],
        ExprKind::Assign { place, value, .. } => vec![N::Expr(place), N::Expr(value)],
        ExprKind::Call { func, types, args } => {
            let types = types.iter_mut().map(N::Type);
            std::iter::once(N::Expr(func)).chain(types).chain(args.iter_mut().map(N::Expr)).collect()
        }
        ExprKind::Method { recv, name, types, args } => {
            let types = types.iter_mut().map(N::Type);
            [N::Expr(recv), N::Name(name)].into_iter().chain(types).chain(args.iter_mut().map(N::Expr)).collect()
        }
        ExprKind::Path(of, name) => vec![N::Name(of), N::Name(name)],
        ExprKind::Field(e, name) => vec![N::Expr(e), N::Name(name)],
        ExprKind::Block(b) | ExprKind::Loop(b) | ExprKind::Try(b) => vec![N::Block(b)],
        ExprKind::If { cond, then, other } => {
            let other = other.iter_mut().map(|e| N::Expr(e));
            [N::Expr(cond), N::Block(then)].into_iter().chain(other).collect()
        }
        ExprKind::IfLet { pat, value, then, other } => {
            let other = other.iter_mut().map(|e| N::Expr(e));
            [N::Pat(pat), N::Expr(value), N::Block(then)].into_iter().chain(other).collect()
        }
        ExprKind::Match { value, arms } => {
            let mut out = vec![N::Expr(value)];
            for arm in arms {
                out.push(N::Pat(&mut arm.pat));
                out.extend(arm.guard.iter_mut().map(N::Expr));
                out.push(N::Expr(&mut arm.body));
            }
            out
        }
        ExprKind::While { cond, body } => vec![N::Expr(cond), N::Block(body)],
        ExprKind::WhileLet { pat, value, body } => vec![N::Pat(pat), N::Expr(value), N::Block(body)],
        ExprKind::For { pat, iter, body } => vec![N::Pat(pat), N::Expr(iter), N::Block(body)],
        ExprKind::Lambda { params, body } => {
            let mut out = vec![];
            for (pat, ty) in params {
                out.push(N::Pat(pat));
                out.extend(ty.iter_mut().map(N::Type));
            }
            out.push(N::Expr(body));
            out
        }
        ExprKind::Assert { cond, msg } => std::iter::once(N::Expr(cond)).chain(msg.iter_mut().map(|e| N::Expr(e))).collect(),
    }
}

pub fn pat_parts(p: &mut PatKind) -> Vec<Node<'_>> {
    use Node as N;
    match p {
        PatKind::Any | PatKind::Bind(_) | PatKind::Literal(_) | PatKind::Range(..) => vec![],
        PatKind::Tuple(items) | PatKind::Or(items) => items.iter_mut().map(N::Pat).collect(),
        PatKind::Variant { of, name, args } => {
            of.iter_mut().map(N::Name).chain([N::Name(name)]).chain(args.iter_mut().map(N::Pat)).collect()
        }
        PatKind::Record { ty, fields, .. } => {
            let fields = fields.iter_mut().flat_map(|(name, p)| [N::Name(name), N::Pat(p)]);
            ty.iter_mut().map(N::Name).chain(fields).collect()
        }
    }
}

pub fn type_parts(t: &mut TypeKind) -> Vec<Node<'_>> {
    use Node as N;
    match t {
        TypeKind::Infer => vec![],
        TypeKind::Name(_, args) | TypeKind::Tuple(args) => args.iter_mut().map(N::Type).collect(),
        TypeKind::List(t) => vec![N::Type(t)],
        TypeKind::Map(k, v) => vec![N::Type(k), N::Type(v)],
        TypeKind::Record(fields) => fields.iter_mut().flat_map(|(name, t)| [N::Name(name), N::Type(t)]).collect(),
        TypeKind::Fn(params, result) => params.iter_mut().map(N::Type).chain([N::Type(result)]).collect(),
    }
}

/// Changes every place in the tree.
pub fn move_spans(p: &mut Program, to: &dyn Fn(Span) -> Span) {
    for n in &mut p.needs {
        n.kind.span = to(n.kind.span);
        n.span = to(n.span);
        n.args.iter_mut().for_each(|a| a.1 = to(a.1));
    }
    for c in &mut p.consts {
        c.name.span = to(c.name.span);
        c.ty.iter_mut().for_each(|t| move_node(Node::Type(t), to));
        move_node(Node::Expr(&mut c.value), to);
    }
    for s in &mut p.structs {
        s.name.span = to(s.name.span);
        move_params(&mut s.generics, to);
        s.interfaces.iter_mut().for_each(|t| move_node(Node::Type(t), to));
        for (name, ty) in &mut s.fields {
            name.span = to(name.span);
            move_node(Node::Type(ty), to);
        }
        s.defaults.iter_mut().flatten().for_each(|e| move_node(Node::Expr(e), to));
    }
    for a in &mut p.aliases {
        a.name.span = to(a.name.span);
        move_params(&mut a.generics, to);
        move_node(Node::Type(&mut a.ty), to);
    }
    for c in &mut p.classes {
        c.name.span = to(c.name.span);
        c.span = to(c.span);
        move_params(&mut c.generics, to);
        for field in c.params.iter_mut().chain(&mut c.fields) {
            field.name.span = to(field.name.span);
            move_node(Node::Type(&mut field.ty), to);
            field.value.iter_mut().for_each(|e| move_node(Node::Expr(e), to));
        }
        for (face, args) in &mut c.supers {
            move_node(Node::Type(face), to);
            args.iter_mut().flatten().for_each(|e| move_node(Node::Expr(e), to));
        }
        c.requires.iter_mut().for_each(|e| move_node(Node::Expr(e), to));
        c.methods.iter_mut().for_each(|m| m.name.span = to(m.name.span));
    }
    for e in &mut p.enums {
        e.name.span = to(e.name.span);
        move_params(&mut e.generics, to);
        e.interfaces.iter_mut().for_each(|t| move_node(Node::Type(t), to));
        for (name, types) in &mut e.variants {
            name.span = to(name.span);
            types.iter_mut().for_each(|t| move_node(Node::Type(t), to));
        }
    }
    for i in &mut p.interfaces {
        i.name.span = to(i.name.span);
        move_params(&mut i.generics, to);
        i.parents.iter_mut().for_each(|t| move_node(Node::Type(t), to));
    }
    for (name, face) in &mut p.impls {
        name.span = to(name.span);
        move_node(Node::Type(face), to);
    }
    for f in &mut p.funcs {
        if let Some(owner) = &mut f.owner {
            owner.name.span = to(owner.name.span);
        }
        f.name.span = to(f.name.span);
        move_params(&mut f.generics, to);
        f.span = to(f.span);
        for (name, ty) in &mut f.params {
            name.span = to(name.span);
            move_node(Node::Type(ty), to);
        }
        f.defaults.iter_mut().for_each(|e| move_node(Node::Expr(e), to));
        f.result.iter_mut().for_each(|t| move_node(Node::Type(t), to));
        f.requires.iter_mut().chain(&mut f.ensures).for_each(|e| move_node(Node::Expr(e), to));
        move_node(Node::Block(&mut f.body), to);
    }
    for f in &mut p.externs {
        f.lib.1 = to(f.lib.1);
        f.name.span = to(f.name.span);
        f.span = to(f.span);
        f.params.iter_mut().for_each(|(name, _)| name.span = to(name.span));
    }
    for t in &mut p.tests {
        t.span = to(t.span);
        move_node(Node::Block(&mut t.body), to);
    }
    move_node(Node::Block(&mut p.main), to);
}

fn move_params(params: &mut [TypeParam], to: &dyn Fn(Span) -> Span) {
    for p in params {
        p.name.span = to(p.name.span);
        p.bounds.iter_mut().for_each(|b| move_node(Node::Type(b), to));
    }
}

fn move_node(node: Node, to: &dyn Fn(Span) -> Span) {
    let inside = match node {
        Node::Name(n) => {
            n.span = to(n.span);
            return;
        }
        Node::Expr(e) => {
            e.span = to(e.span);
            parts(&mut e.kind)
        }
        Node::Pat(p) => {
            p.span = to(p.span);
            pat_parts(&mut p.kind)
        }
        Node::Type(t) => {
            t.span = to(t.span);
            type_parts(&mut t.kind)
        }
        Node::Block(b) => {
            b.span = to(b.span);
            for s in &mut b.stmts {
                match s {
                    Stmt::Let { pat, ty, value, span, .. } => {
                        *span = to(*span);
                        move_node(Node::Pat(pat), to);
                        ty.iter_mut().for_each(|t| move_node(Node::Type(t), to));
                        move_node(Node::Expr(value), to);
                    }
                    Stmt::Expr(e) => move_node(Node::Expr(e), to),
                }
            }
            b.tail.iter_mut().for_each(|e| move_node(Node::Expr(e), to));
            return;
        }
    };
    inside.into_iter().for_each(|n| move_node(n, to));
}
