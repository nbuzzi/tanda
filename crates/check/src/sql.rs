//! SQL that stands in the program, compared with the parameters that it is given. What is put together before is left to the database.
use crate::expr::count;
use crate::Cx;
use tanda_core::ast::BinOp;
use tanda_core::hir::{Expr, ExprKind};
use tanda_core::{closest, sql, Diag, Span, Type, Value};

/// The text of constants that are joined with `+`
pub fn constant(e: &Expr) -> Option<String> {
    match &e.kind {
        ExprKind::Const(Value::Str(text)) => Some(text.to_string()),
        ExprKind::Binary(BinOp::Add, a, b) => Some(constant(a)? + &constant(b)?),
        _ => None,
    }
}

impl Cx<'_> {
    /// `args` are the database, the SQL and its parameters.
    pub fn sql(&mut self, name: &str, args: &[Expr]) {
        let [_, text, given] = args else { return };
        let sql = match &text.kind {
            ExprKind::Const(Value::Str(sql)) => sql.clone(),
            ExprKind::Interp(_) | ExprKind::Binary(BinOp::Add, ..) => {
                let msg =
                    "a value inside of SQL can change what it does: write @id in the SQL and give {id: id} after it. For the name of a \
                    column or table, put the text together in a let before";
                return self.error("C023", text.span, msg);
            }
            _ => return,
        };
        let params = sql::params(&sql);
        let mut names: Vec<&str> = vec![];
        params.iter().for_each(|p| {
            if !names.contains(&p.name) {
                names.push(p.name)
            }
        });
        let ty = match (self.full(&given.ty), name) {
            (Type::List(item), "db.run") if matches!(*item, Type::Record(_) | Type::Map(..)) => *item,
            (ty, _) => ty,
        };
        let list = |names: &[&str]| names.iter().map(|n| format!("@{n}")).collect::<Vec<_>>().join(", ");
        match &ty {
            Type::Never | Type::Var(_) | Type::Map(..) => {}
            Type::Unit => {
                if !names.is_empty() {
                    let fields: Vec<String> = names.iter().map(|n| format!("{n}: ...")).collect();
                    let msg = format!("the SQL has {}, and nothing gives it a value: add {{{}}}", list(&names), fields.join(", "));
                    self.error("C022", text.span, msg);
                }
            }
            Type::Record(shape) => {
                let fields: Vec<&str> = shape.fields.iter().map(|(n, _)| &**n).collect();
                let lacking: Vec<&str> = names.iter().filter(|n| !fields.contains(n)).copied().collect();
                if !lacking.is_empty() {
                    return lacking.into_iter().for_each(|name| self.no_field(name, &fields, text.span));
                }
                // A model may have more than one statement needs. A record that is written for this one may not.
                let own = shape.name.is_none() && matches!(given.kind, ExprKind::Record(_));
                if let Some(more) = fields.iter().find(|f| own && !names.contains(f)) {
                    let has = if names.is_empty() { "no parameters".to_string() } else { list(&names) };
                    self.error("C020", given.span, format!("the SQL does not use {more:?}: it has {has}"));
                }
            }
            ty if names.len() != 1 => {
                let msg = match names.len() {
                    0 => format!("the SQL has no parameter for this {ty}: write @name where it belongs"),
                    n => format!("the SQL has {}, {}: give a record with a field for each", count(n, "parameter"), list(&names)),
                };
                self.error("C022", given.span, msg);
            }
            _ => {}
        }
    }

    fn no_field(&mut self, name: &str, fields: &[&str], span: Span) {
        let mut diag = Diag::new("C020", span, format!("the SQL has @{name}, and no field {name:?} is in {{{}}}", fields.join(", ")));
        if let Some(near) = closest(name, fields.iter().copied()) {
            diag.msg.push_str(&format!(", did you mean \"@{near}\"?"));
            // Where the text of the program is the text of the SQL, and says it once.
            let written = self.text(span);
            let at = format!("@{name}");
            let mut places = written.match_indices(&at).filter(|(i, _)| {
                !written[i + at.len()..].starts_with(|c: char| c.is_alphanumeric() || c == '_') && !written[..*i].ends_with('@')
            });
            if let (Some((i, _)), None) = (places.next(), places.next()) {
                let start = span.start + i as u32;
                diag = diag.fix(Span { start, end: start + at.len() as u32 }, format!("@{near}"));
            }
        }
        self.errors.push(diag);
    }
}
