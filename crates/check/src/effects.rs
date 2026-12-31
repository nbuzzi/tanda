//! What a program touches, compared with what its `needs` say.
use crate::Cx;
use std::collections::HashSet;
use tanda_core::ast::{self, NeedDecl};
use tanda_core::hir::{self, Expr, ExprKind, Part};
use tanda_core::net::{self, Local, Rule};
use tanda_core::rules::Rules;
use tanda_core::{Diag, Effect, Need, Span, Value};

/// One use of a builtin that touches something. `scope` is there when its argument is a literal.
#[derive(Debug, Clone)]
pub struct Use {
    pub effect: Effect,
    pub scope: Option<String>,
    pub span: Span,
    /// It is what a file that is used declares with `needs`. Without a scope that is everything of this kind.
    pub lent: bool,
}

/// What every function of a program touches, and what runs by itself.
#[derive(Default)]
pub struct Uses {
    pub funcs: Vec<crate::typing::Touch>,
    pub roots: Vec<crate::typing::Touch>,
}

impl crate::typing::Touch {
    pub fn call(&mut self, index: u32, span: Span) {
        if self.contract {
            self.contract_calls.push((index, span))
        } else {
            self.calls.push(index)
        }
    }
}

/// What a call of this builtin touches, by its arguments.
pub fn scopes(name: &str, args: &[Expr]) -> Vec<(Effect, Option<String>)> {
    let at = |i: usize, effect: Effect| {
        let scope = args.get(i).and_then(|e| match effect {
            Effect::Net if matches!(name, "connect" | "udp.send_to") => reached(e),
            Effect::Net => host(e),
            Effect::Listen => match &e.kind {
                ExprKind::Const(Value::Str(s)) => Local::parse(s).map(|l| l.to_string()),
                _ => None,
            },
            Effect::Read | Effect::Write => path(e),
            _ => match &e.kind {
                ExprKind::Const(Value::Str(s)) => Some(s.to_string()),
                _ => None,
            },
        });
        (effect, scope)
    };
    match name {
        "rename" => vec![at(0, Effect::Write), at(1, Effect::Write)],
        "copy" => vec![at(0, Effect::Read), at(1, Effect::Write)],
        // The first argument is the method, what sends, or a token.
        "request" | "udp.send_to" | "jwt_from" => vec![at(1, Effect::Net)],
        // Its title says nothing about what it touches, and a handle is for any library.
        "window" => vec![(Effect::Window, None)],
        "window.handle" => vec![(Effect::Lib, None)],
        "sound.play" | "sound.play_loop" => vec![(Effect::Sound, None)],
        // What the handlers touch is asked for anyway. Like reading, it cannot stand in a contract.
        "web_ask" | "web_tick" | "mistakes" => vec![(Effect::Read, None)],
        // What is inside can be different each time, so it is no part of a contract either.
        name if name.starts_with("shared") => vec![(Effect::Read, None)],
        // What they take is a text for a reader, and no path.
        name if name.starts_with("log_") => vec![(Effect::Read, None)],
        // They only make data, and the first text is no path.
        "sound" | "tone" => vec![],
        // Its argument is the diff, and the paths are inside of it.
        "patch" => vec![(Effect::Write, None)],
        "web_serve" => vec![at(0, Effect::Listen)],
        "db.migrate" => vec![at(1, Effect::Read)],
        // It has no file.
        "sqlite" if matches!(args.first().map(|a| &a.kind), Some(ExprKind::Const(Value::Str(s))) if &**s == ":memory:") => vec![],
        _ => {
            let effect = tanda_core::builtins::find(name).map_or(Effect::None, |(_, b)| b.effect);
            vec![at(0, effect)]
        }
    }
}

/// `f"reports/{name}.txt"` is somewhere in reports.
fn path(e: &Expr) -> Option<String> {
    let text = match &e.kind {
        ExprKind::Const(Value::Str(s)) => s.to_string(),
        ExprKind::Interp(parts) => match parts.first() {
            Some(Part::Text(t)) => t[..t.rfind('/').filter(|i| *i > 0)?].to_string(),
            _ => return None,
        },
        _ => return None,
    };
    let text = plain(&text);
    (!text.is_empty()).then_some(text)
}

fn host(e: &Expr) -> Option<String> {
    let (text, whole) = match &e.kind {
        ExprKind::Const(Value::Str(s)) => (s.clone(), true),
        ExprKind::Interp(parts) => match parts.first() {
            Some(Part::Text(t)) => (t.clone(), false),
            _ => return None,
        },
        _ => return None,
    };
    let rest = text.split_once("://")?.1;
    let end = rest.find(['/', '?', '#']);
    if end.is_none() && !whole {
        return None;
    }
    let place = &rest[..end.unwrap_or(rest.len())];
    let place = place.rsplit('@').next().unwrap_or(place);
    let name = if place.starts_with('[') { place.split_inclusive(']').next()? } else { place.split(':').next()? };
    net::host(name).map(|host| host.to_string())
}

/// `example.com:80` of `connect`. `f"localhost:{port}"` is somewhere on localhost.
fn reached(e: &Expr) -> Option<String> {
    match &e.kind {
        ExprKind::Const(Value::Str(s)) => net::remote(s).ok().map(|(host, port)| format!("{host}:{port}")),
        ExprKind::Interp(parts) => match parts.first() {
            Some(Part::Text(t)) => {
                let (name, port) = t.rsplit_once(':')?;
                let whole = port.bytes().all(|b| b.is_ascii_digit());
                net::host(name).filter(|_| whole).map(|host| host.to_string())
            }
            _ => None,
        },
        _ => None,
    }
}

/// Without `./`, empty parts and backslashes.
fn plain(path: &str) -> String {
    let path = path.replace('\\', "/");
    let start = if path.starts_with('/') { "/" } else { "" };
    let parts: Vec<&str> = path.split('/').filter(|p| !p.is_empty() && *p != ".").collect();
    format!("{start}{}", parts.join("/"))
}

/// Is this surely outside of what was declared? What cannot be told from the text is left to the host.
fn outside(effect: Effect, scope: &str, declared: &[String]) -> bool {
    declared.iter().all(|d| match effect {
        Effect::Read | Effect::Write => {
            let d = plain(d);
            let unclear = |p: &str| p.starts_with('/') || p.contains(':') || p.contains(['*', '?', '~']) || p.split('/').any(|p| p == "..");
            if d.is_empty() || unclear(&d) || unclear(scope) {
                return false;
            }
            let (d, s) = (d.to_lowercase(), scope.to_lowercase());
            !(s == d || s.strip_prefix(&d).is_some_and(|rest| rest.starts_with('/')))
        }
        Effect::Net => match (Rule::parse(d), Rule::parse(scope)) {
            (Some(d), Some(scope)) => !d.may_cover(&scope),
            _ => false,
        },
        Effect::Listen => match (Local::parse(d), Local::parse(scope)) {
            (Some(d), Some(scope)) => !d.covers(&scope),
            _ => false,
        },
        Effect::Exec => {
            let name = |p: &str| {
                let p = plain(p).to_lowercase();
                let p = p.rsplit('/').next().unwrap_or("").to_string();
                p.strip_suffix(".exe").map(String::from).unwrap_or(p)
            };
            name(d) != name(scope)
        }
        Effect::Lib => tanda_core::foreign::plain(d) != tanda_core::foreign::plain(scope),
        _ => !d.eq_ignore_ascii_case(scope),
    })
}

/// Is this surely more than what the program declared?
fn is_lacking(u: &Use, declared: &[String]) -> bool {
    let Some(scope) = &u.scope else { return u.lent };
    match u.effect {
        _ if !u.lent => outside(u.effect, scope, declared),
        // Written as in a `needs`, and compared like a place that is used
        Effect::Read | Effect::Write => outside(u.effect, &plain(scope.strip_suffix("/**").unwrap_or(scope)), declared),
        _ => outside(u.effect, scope, declared),
    }
}

/// Reading in the project needs nothing. A path that begins with `..` is outside of it.
fn is_free(u: &Use) -> bool {
    let outside = |s: &str| s.split('/').next() == Some("..") || (u.lent && (s.starts_with(['/', '\\']) || s.contains(':')));
    // A file that declares `needs read` wants more than the project.
    u.effect == Effect::Read && !u.scope.as_ref().map_or(u.lent, |s| outside(s))
}

/// Several files of one folder are the folder.
fn folders(scopes: Vec<String>) -> Vec<String> {
    let folder = |s: &str| s.rsplit_once('/').map(|(f, _)| f.to_string()).filter(|f| !f.is_empty() && f != "..");
    let mut out: Vec<String> = vec![];
    for scope in &scopes {
        let shared = folder(scope).filter(|f| scopes.iter().filter(|s| folder(s).as_ref() == Some(f)).count() > 1);
        let scope = shared.unwrap_or_else(|| scope.clone());
        if !out.contains(&scope) {
            out.push(scope);
        }
    }
    let all = out.clone();
    out.retain(|s| !all.iter().any(|f| s.strip_prefix(f.as_str()).is_some_and(|rest| rest.starts_with('/'))));
    out
}

fn written(effect: Effect, scope: &[String]) -> String {
    let word = effect.word();
    if scope.is_empty() {
        return word.to_string();
    }
    let args: Vec<String> = scope.iter().map(|s| format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))).collect();
    format!("{word}({})", args.join(", "))
}

impl Cx<'_> {
    /// What the program declares, after reporting what is missing in it.
    #[allow(clippy::too_many_arguments)]
    pub fn effects(
        &mut self,
        p: &ast::Program,
        uses: &Uses,
        routes: &[hir::Route],
        places: &[hir::Area],
        services: &[hir::Service],
        jobs: &[hir::Job],
        rules: &[Rules],
    ) -> Vec<Need> {
        let mut needs: Vec<Need> = vec![];
        let mut lent: Vec<Use> = vec![];
        for decl in &p.needs {
            let Some(effect) = Effect::from_word(&decl.kind.text) else {
                let words = Effect::ALL.map(Effect::word);
                let hint = format!("there are {}", words.join(", "));
                self.unknown("C010", &format!("needs has no \"{}\"", decl.kind.text), &decl.kind.text, decl.kind.span, &words, &hint);
                continue;
            };
            let mut scope: Vec<String> = decl.args.iter().map(|(s, _)| s.clone()).collect();
            if effect.is_whole() && !scope.is_empty() {
                let whole = Span { start: decl.kind.span.start, end: decl.span.end };
                let word = effect.word();
                let msg = format!("needs {word} takes nothing more: it stands for every {word} of the program");
                self.errors.push(Diag::new("C022", decl.span, msg).fix(whole, word));
                scope.clear();
            }
            if self.files.other(decl.span).is_some() {
                // It gives nothing by itself: the program has to declare the same or more.
                let all: Vec<Option<String>> = if scope.is_empty() { vec![None] } else { scope.into_iter().map(Some).collect() };
                lent.extend(all.into_iter().map(|scope| Use { effect, scope, span: decl.span, lent: true }));
                continue;
            }
            match needs.iter_mut().find(|n| n.effect == effect) {
                // Without arguments it is everything, also together with a smaller one.
                Some(need) if need.scope.is_empty() || scope.is_empty() => need.scope.clear(),
                Some(need) => need.scope.extend(scope),
                None => needs.push(Need { effect, scope }),
            }
        }
        self.contracts(uses);
        self.several(uses);

        let mut all: Vec<&Use> = vec![];
        let mut open: Vec<u32> = vec![];
        // Route handlers are invoked dynamically by web_serve.
        for route in routes {
            open.push(route.func);
            open.extend(route.around.funcs());
        }
        open.extend(places.iter().flat_map(|place| place.around.funcs()));
        open.extend(services.iter().map(|service| service.func));
        open.extend(jobs.iter().map(|job| job.func));
        open.extend(rules.iter().flat_map(|rules| &rules.checks));
        let mut seen: HashSet<u32> = HashSet::new();
        // The program itself first, then its tests.
        for (i, touch) in uses.roots.iter().enumerate() {
            all.extend(&touch.uses);
            open.extend(&touch.calls);
            while let Some(index) = open.pop() {
                if seen.insert(index) {
                    let touch = &uses.funcs[index as usize];
                    all.extend(&touch.uses);
                    open.extend(&touch.calls);
                }
            }
            if i == 0 {
                self.alive = seen.clone();
            }
        }
        // What a file does and also declares is asked for once, in the words of its `needs`.
        let said = |u: &Use| {
            let own: Vec<&Use> = lent.iter().filter(|l| l.effect == u.effect && self.files.same_file(l.span, u.span)).collect();
            let scope: Option<Vec<String>> = own.iter().map(|l| l.scope.clone()).collect();
            !own.is_empty() && scope.is_none_or(|scope| !u.scope.as_ref().is_some_and(|s| outside(u.effect, s, &scope)))
        };
        all.retain(|u| !said(u));
        all.extend(&lent);
        all.retain(|u| !is_free(u));
        all.sort_by_key(|u| u.span.start);
        self.missing(p, &needs, &all);
        needs
    }

    fn missing(&mut self, p: &ast::Program, needs: &[Need], uses: &[&Use]) {
        let mut wrong: Vec<Need> = vec![];
        let mut at = None;
        let mut narrow = vec![];
        for effect in Effect::ALL {
            let used: Vec<&&Use> = uses.iter().filter(|u| u.effect == effect).collect();
            let declared = needs.iter().find(|n| n.effect == effect);
            let lacking: Vec<&&Use> = match declared {
                None => used.clone(),
                Some(need) if need.scope.is_empty() => vec![],
                Some(need) => used.iter().filter(|u| is_lacking(u, &need.scope)).copied().collect(),
            };
            let Some(first) = lacking.first() else { continue };
            at = Some(at.map_or(first.span, |s: Span| if s.start <= first.span.start { s } else { first.span }));
            let literal: Option<Vec<String>> = lacking.iter().map(|u| u.scope.clone()).collect();
            let mut scope = folders_for(effect, literal.unwrap_or_default());
            if let Some(need) = declared {
                let what = if scope.is_empty() { format!("{} without a limit", effect.word()) } else { scope.join(", ") };
                narrow.push(format!("{what} is not in needs {}", written(effect, &need.scope)));
                if !scope.is_empty() {
                    scope = need.scope.iter().cloned().chain(scope).collect();
                }
            }
            wrong.push(Need { effect, scope });
        }
        let Some(at) = at else { return };
        let new: Vec<String> = wrong.iter().map(|n| written(n.effect, &n.scope)).collect();
        let words: Vec<&str> = wrong.iter().map(|n| n.effect.word()).collect();
        // What another file does is shown at the `use` that brings it.
        let msg = match self.files.other(at) {
            None if narrow.len() == wrong.len() => narrow.join("; "),
            Some(file) if narrow.len() == wrong.len() => format!("{file} needs more: {}", narrow.join("; ")),
            None => format!("the program uses {} and does not say so: add needs {}", words.join(" and "), new.join(", ")),
            Some(file) => {
                format!("{file} uses {}, and the program does not say so: add needs {}", words.join(" and "), new.join(", "))
            }
        };
        let mut diag = Diag::new("C060", self.files.entry(at), msg);
        let own: Vec<&NeedDecl> = p.needs.iter().filter(|d| self.files.other(d.span).is_none()).collect();
        diag.fix = Some(self.repair(&own, &wrong));
        self.errors.push(diag);
    }

    /// One text to insert or replace, so that `needs` says what is missing.
    fn repair(&self, decls: &[&NeedDecl], wrong: &[Need]) -> tanda_core::Fix {
        let new: Vec<String> = wrong.iter().map(|n| written(n.effect, &n.scope)).collect();
        if let (Some(first), Some(last)) = (decls.iter().map(|d| d.kind.span.start).min(), decls.iter().map(|d| d.span.end).max()) {
            let whole = Span { start: first, end: last };
            // Several needs in one line are one place to change. With something between them, another line is added.
            let mut left = self.text(whole).to_string();
            for d in decls {
                left = left.replacen(self.text(Span { start: d.kind.span.start, end: d.span.end }), "", 1);
            }
            if !left.is_empty() && left.chars().all(|c| c == ',' || c.is_whitespace()) || decls.len() == 1 {
                let kept = decls.iter().filter(|d| wrong.iter().all(|w| w.effect.word() != d.kind.text));
                let mut parts: Vec<String> =
                    kept.map(|d| self.text(Span { start: d.kind.span.start, end: d.span.end }).to_string()).collect();
                parts.extend(new);
                return tanda_core::Fix { span: whole, text: parts.join(", ") };
            }
        }
        let source = self.files.main();
        // After the mark at the start of the file and a line such as `#!/usr/bin/env tanda`
        let mut at = if source.starts_with('\u{feff}') { 3 } else { 0 };
        if source[at..].starts_with("#!") {
            at += source[at..].find('\n').map_or(source.len() - at, |i| i + 1);
        }
        let line = if at == source.len() && at > 3 && !source.ends_with('\n') { "\n" } else { "" };
        tanda_core::Fix { span: Span::new(at, at), text: format!("{line}needs {}\n", new.join(", ")) }
    }

    /// `requires` and `ensures` only look.
    fn contracts(&mut self, uses: &Uses) {
        // For every function, what it touches itself or through others
        let touches = |start: u32| -> Option<Effect> {
            let mut seen = HashSet::new();
            let mut open = vec![start];
            while let Some(index) = open.pop() {
                if seen.insert(index) {
                    let touch = &uses.funcs[index as usize];
                    if let Some(u) = touch.uses.first() {
                        return Some(u.effect);
                    }
                    open.extend(&touch.calls);
                }
            }
            None
        };
        for touch in &uses.funcs {
            for u in &touch.contract_uses {
                let what = match u.effect {
                    Effect::Lib => "call a library",
                    Effect::Window => "open a window",
                    Effect::Sound => "play a sound",
                    effect => effect.word(),
                };
                self.error("C061", u.span, format!("a contract may not {what}: it only looks at its arguments and at result"));
            }
            for (index, span) in &touch.contract_calls {
                if let Some(effect) = touches(*index) {
                    let name = self.sigs[*index as usize].name.clone();
                    self.error("C061", *span, format!("a contract may not call {name}, which uses {}", effect.word()));
                }
            }
        }
    }

    /// `par_map` runs its function in several threads, and many libraries belong to one.
    fn several(&mut self, uses: &Uses) {
        for touch in uses.funcs.iter().chain(&uses.roots) {
            for (start, span) in &touch.several {
                let mut seen = HashSet::new();
                let mut open = vec![*start];
                while let Some(index) = open.pop() {
                    if !seen.insert(index) {
                        continue;
                    }
                    let inner = &uses.funcs[index as usize];
                    if inner.uses.iter().any(|u| u.effect == Effect::Lib) {
                        let (name, start) = (&self.sigs[index as usize].name, &self.sigs[*start as usize].name);
                        let what = if name == start { name.clone() } else { format!("{start}, which calls {name},") };
                        self.no_library(*span, &format!("{what} uses a library"));
                        break;
                    }
                    open.extend(&inner.calls);
                }
            }
        }
    }

    pub fn no_library(&mut self, span: Span, what: &str) {
        self.error("C062", span, format!("{what}, and many libraries belong to one thread: use .map(...) instead of .par_map(...)"));
    }
}

fn folders_for(effect: Effect, scopes: Vec<String>) -> Vec<String> {
    if matches!(effect, Effect::Read | Effect::Write) {
        return folders(scopes);
    }
    let mut out: Vec<String> = vec![];
    for s in scopes {
        if !out.contains(&s) {
            out.push(s);
        }
    }
    out
}
