//! The rules before the fields of a struct, and the functions of `@check`: are there such ones, and do they go with the types?
use crate::Cx;
use std::sync::Arc;
use tanda_core::ast::{self, Attr};
use tanda_core::rules::{Demand, Number, Rule, Rules, NAMES};
use tanda_core::Type;

impl Cx<'_> {
    pub(crate) fn rules(&mut self, p: &ast::Program) -> Vec<Rules> {
        let mut out = vec![];
        for s in &p.structs {
            let checks: Vec<&Attr> = s.attrs.iter().filter(|a| a.name.text == "check").collect();
            if s.rules.is_empty() && checks.is_empty() {
                continue;
            }
            let Some(ty @ Type::Record(_)) = self.named(&s.name.text, s.name.span) else { continue };
            let Type::Record(shape) = &ty else { continue };
            let mut rules = Rules { of: Arc::from(&*s.name.text), fields: vec![], checks: vec![] };
            for (at, attr) in &s.rules {
                let (Some((name, ty)), Some((written, _))) = (shape.fields.get(*at), s.fields.get(*at)) else { continue };
                let Some(rule) = self.rule(attr, &written.text, ty) else { continue };
                let same = |r: &Rule| std::mem::discriminant(&r.asks) == std::mem::discriminant(&rule.asks);
                match rules.fields.iter_mut().find(|(n, _)| n == name) {
                    Some((_, all)) if all.iter().any(same) && !matches!(rule.asks, Demand::Pattern(_)) => {
                        self.error("C011", attr.span, format!("{} has @{} already", written.text, attr.name.text));
                    }
                    Some((_, all)) => {
                        all.push(rule);
                        if let Some((least, most)) = never(all) {
                            self.error("C022", attr.span, format!("no value fits: it has to be at least {least} and at most {most}"));
                        }
                    }
                    None => rules.fields.push((name.clone(), vec![rule])),
                }
            }
            // Whoever leaves the field out would hear about a value that they did not send.
            for (at, (name, _)) in shape.fields.iter().enumerate() {
                let Some(asked) = rules.fields.iter().find(|(n, _)| n == name).map(|(_, all)| all) else { continue };
                let Some(value) = shape.defaults.of(at) else { continue };
                if let Ok(Some(why)) = tanda_std::rules::field(asked, value) {
                    let span = s.fields[at].0.span;
                    self.error("C022", span, format!("the value that {name} has when it is left out breaks its own rule: {why}"));
                }
            }
            for attr in checks {
                let [(name, span)] = attr.args.as_slice() else {
                    self.error("C022", attr.span, "@check takes the name of 1 function");
                    continue;
                };
                let shape = format!("fn({}) -> {{Str: Str}}, with what is wrong under the name of its field", s.name.text);
                let gives = Type::Map(Box::new(Type::Str), Box::new(Type::Str));
                let found = self.hook(p, ("check", 1, &[]), &(name.clone(), *span), &shape, |cx, params, result| {
                    let takes = matches!(params, [value] if cx.types_match(value, &ty));
                    (takes && cx.types_match(result, &gives)).then_some(())
                });
                rules.checks.extend(found.map(|(hook, ())| hook.func));
            }
            out.push(rules);
        }
        out
    }

    fn rule(&mut self, attr: &Attr, field: &str, ty: &Type) -> Option<Rule> {
        let name = attr.name.text.as_str();
        if !NAMES.contains(&name) {
            let hint = format!("before a field there can be {}", NAMES.join(", "));
            self.unknown("C010", &format!("no rule @{name}"), name, attr.name.span, NAMES, &hint);
            return None;
        }
        let takes = usize::from(matches!(name, "min" | "max" | "pattern"));
        if attr.args.len() < takes || attr.args.len() > takes + 1 {
            let what = match name {
                "min" | "max" => "a number, and may take what to say: @min(1, \"Who comes?\")",
                "pattern" => "a regex, and may take what to say: @pattern(\"[A-Z]{3}\", \"Three letters\")",
                _ => "nothing, or what to say to who got it wrong",
            };
            self.error("C022", attr.span, format!("@{name} takes {what}"));
            return None;
        }
        let ty = if let Type::Option(inner) = ty { inner } else { ty };
        let long = matches!(ty, Type::Str | Type::List(_) | Type::Map(..));
        let fits = match name {
            "min" | "max" => long || matches!(ty, Type::Int | Type::Float),
            _ => *ty == Type::Str,
        };
        if !fits {
            let on = if takes == 1 && name != "pattern" { "a number, a text, a list or a map" } else { "a text" };
            self.error("C023", attr.span, format!("@{name} is for {on}, and {field} is of type {ty}"));
            return None;
        }
        let asks = match name {
            "min" | "max" => {
                let (text, span) = &attr.args[0];
                let number = Number::read(text);
                let whole = long || *ty == Type::Int;
                let good = match number {
                    Some(Number::Int(n)) => !long || n >= i64::from(name == "min"),
                    Some(Number::Float(_)) => !whole,
                    None => false,
                };
                let Some(number) = number.filter(|_| good) else {
                    let what = match (long, whole) {
                        (true, _) => "how many: a whole number",
                        (_, true) => "a whole number",
                        _ => "a number",
                    };
                    self.error("C022", *span, format!("@{name} of {field} says {what}, as in @{name}(1)"));
                    return None;
                };
                if name == "min" {
                    Demand::Min(number)
                } else {
                    Demand::Max(number)
                }
            }
            "pattern" => {
                let (text, span) = &attr.args[0];
                if let Err(error) = tanda_std::rules::check_pattern(text) {
                    self.error("C022", *span, error.msg);
                    return None;
                }
                Demand::Pattern(Arc::from(&**text))
            }
            "filled" => Demand::Filled,
            "email" => Demand::Email,
            _ => Demand::Url,
        };
        Some(Rule { asks, says: attr.args.get(takes).map(|(text, _)| Arc::from(&**text)) })
    }
}

/// The least and the most, when nothing is between them
fn never(rules: &[Rule]) -> Option<(Number, Number)> {
    let least = rules.iter().find_map(|r| if let Demand::Min(n) = r.asks { Some(n) } else { None })?;
    let most = rules.iter().find_map(|r| if let Demand::Max(n) = r.asks { Some(n) } else { None })?;
    let over = match (least, most) {
        (Number::Int(a), Number::Int(b)) => a > b,
        (a, b) => a.float() > b.float(),
    };
    over.then_some((least, most))
}
