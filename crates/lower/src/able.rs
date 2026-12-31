//! Which programs the native code does not know yet. They run in the machine of `tanda-vm`.
use tanda_core::hir;

/// Can this program become code of the processor? Handles, functions of C, routes and what runs beside the program cannot yet.
pub fn can_run(program: &hir::Program) -> bool {
    !uses_vm_only(program)
}

fn uses_vm_only(program: &hir::Program) -> bool {
    use tanda_core::hir::{Expr, ExprKind};
    use tanda_core::Type;
    fn ty_vm(ty: &Type) -> bool {
        match ty {
            Type::Ptr | Type::Open(_) | Type::Shared(_) => true,
            Type::List(a) | Type::Option(a) => ty_vm(a),
            Type::Map(a, b) | Type::Result(a, b) => ty_vm(a) || ty_vm(b),
            Type::Tuple(items) => items.iter().any(ty_vm),
            Type::Fn(params, ret) => params.iter().any(ty_vm) || ty_vm(ret),
            Type::Record(r) => r.fields.iter().any(|(_, t)| ty_vm(t)),
            Type::Enum(e) => e.variants.iter().any(|(_, ts)| ts.iter().any(ty_vm)),
            _ => false,
        }
    }
    fn expr_vm(e: &Expr) -> bool {
        if ty_vm(&e.ty) {
            return true;
        }
        use ExprKind::*;
        match &e.kind {
            Extern(_, _) => true,
            Builtin { id, args, .. } => {
                matches!(
                    tanda_core::builtins::ALL[*id as usize].name,
                    "save"
                        | "listen"
                        | "connect"
                        | "web_serve"
                        | "web_ask"
                        | "web_use"
                        | "web_tick"
                        | "openapi"
                        | "mistakes"
                        | "web_allow_origin"
                        | "service_run"
                ) || args.iter().any(expr_vm)
            }
            Const(_) | Local(_) | FuncRef(_) | Break(_) | Continue(_) | Return(None) => false,
            Lambda(l) => expr_vm(&l.body),
            Let { value: a, .. }
            | Unary(_, a)
            | IntToFloat(a)
            | RangeToList(a)
            | ToJson(a)
            | Field(a, _)
            | JsonField(a, _)
            | Propagate { value: a, .. }
            | Return(Some(a))
            | Try(a) => expr_vm(a),
            Binary(_, a, b) | Range { from: a, to: b, .. } | Index(a, b) | Slice(a, b) | While(a, b) | For { iter: a, body: b, .. } => {
                expr_vm(a) || expr_vm(b)
            }
            Block { items, .. } | Call(_, items) | List(items) | Tuple(items) | Record(items) | Variant(_, items) => {
                items.iter().any(expr_vm)
            }
            Take(_) => false,
            Assign { value, .. } => expr_vm(value),
            CallValue(f, args) => expr_vm(f) || args.iter().any(expr_vm),
            Map(pairs) => pairs.iter().any(|(k, v)| expr_vm(k) || expr_vm(v)),
            Update { base, fields } => expr_vm(base) || fields.iter().any(|(_, v)| expr_vm(v)),
            If(a, b, c) => expr_vm(a) || expr_vm(b) || c.as_ref().is_some_and(|c| expr_vm(c)),
            Match { value, arms } => expr_vm(value) || arms.iter().any(|a| a.guard.as_ref().is_some_and(expr_vm) || expr_vm(&a.body)),
            Assert { cond, msg, .. } => expr_vm(cond) || msg.as_ref().is_some_and(|m| expr_vm(m)),
            Interp(parts) => parts.iter().any(|p| matches!(p, hir::Part::Value(e, _) if expr_vm(e))),
        }
    }
    !program.externs.is_empty()
        || !program.routes.is_empty()
        || !program.jobs.is_empty()
        || std::iter::once(&program.main).chain(&program.funcs).chain(program.tests.iter().map(|(_, f)| f)).any(|f| {
            ty_vm(&f.result)
                || f.types.iter().any(ty_vm)
                || expr_vm(&f.body)
                || f.requires.iter().any(expr_vm)
                || f.ensures.iter().any(expr_vm)
        })
}
