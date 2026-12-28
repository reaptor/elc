//! Name scopes and type-expression resolution shared by the signature and body passes.
use super::env::*;
use super::types::*;
use crate::ast::*;
use crate::diag::Diagnostic;
use std::collections::HashMap;
use std::sync::Arc;

#[derive(Clone, Default)]
pub struct Scope {
    pub opens: Vec<Sym>,
    pub types: HashMap<Sym, Sym>,
    pub cases: HashMap<Sym, (Sym, u32)>,
    pub labels: HashMap<Sym, Sym>,
    pub modules: HashMap<Sym, Sym>,
    pub aliases_local: HashMap<Sym, (usize, Ty)>,
}

pub const PRIMS: &[&str] = &["int", "float", "string", "bool", "unit", "char", "obj", "exn"];

pub fn edit_distance(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut cur = vec![i; b.len() + 1];
        for j in 1..=b.len() {
            let cost = if a[i - 1] == b[j - 1] { 0 } else { 1 };
            cur[j] = (prev[j] + 1).min(cur[j - 1] + 1).min(prev[j - 1] + cost);
        }
        prev = cur;
    }
    prev[b.len()]
}

pub fn suggest<'a>(name: &str, candidates: impl Iterator<Item = &'a str>) -> Option<String> {
    let mut best: Option<(usize, String)> = None;
    let max = (name.chars().count() / 3 + 1).max(2);
    for c in candidates {
        if c == name {
            continue;
        }
        let d = edit_distance(&name.to_lowercase(), &c.to_lowercase());
        if d <= max && best.as_ref().map_or(true, |(bd, _)| d < *bd) {
            best = Some((d, c.to_string()));
        }
    }
    best.map(|(_, s)| s)
}

impl Scope {
    fn open_chain<'a>(&'a self, g: &'a Globals) -> impl Iterator<Item = &'a ModuleInfo> + 'a {
        self.opens
            .iter()
            .rev()
            .chain(g.auto_open.iter().rev())
            .filter_map(move |m| g.modules.get(m).map(|a| &**a))
    }

    pub fn find_module(&self, g: &Globals, name: &str) -> Option<Sym> {
        if let Some(m) = self.modules.get(name) {
            return Some(m.clone());
        }
        for mi in self.open_chain(g) {
            if let Some(m) = mi.modules.get(name) {
                return Some(m.clone());
            }
        }
        g.roots.get(name).cloned()
    }

    /// All modules visible under this simple name (F# merges modules of the same name from several opens).
    pub fn find_modules(&self, g: &Globals, name: &str) -> Vec<Sym> {
        let mut out: Vec<Sym> = Vec::new();
        let mut push = |m: &Sym| {
            if !out.contains(m) {
                out.push(m.clone());
            }
        };
        if let Some(m) = self.modules.get(name) {
            push(m);
        }
        for mi in self.open_chain(g) {
            if let Some(m) = mi.modules.get(name) {
                push(m);
            }
        }
        if let Some(m) = g.roots.get(name) {
            push(m);
        }
        out
    }

    /// Every module `A.B.C` can name. Several modules may be visible as `A` (a root namespace and a namespace of
    /// the same name below an opened one); F# searches all of them, so the path is followed through each.
    pub fn find_module_paths(&self, g: &Globals, parts: &[&str]) -> Vec<Sym> {
        let mut cur = self.find_modules(g, parts[0]);
        for p in &parts[1..] {
            let mut next: Vec<Sym> = Vec::new();
            for m in &cur {
                if let Some(n) = g.modules.get(m).and_then(|mi| mi.modules.get(*p)) {
                    if !next.contains(n) {
                        next.push(n.clone());
                    }
                }
            }
            cur = next;
        }
        cur
    }

    /// Resolve `A.B.C` where every part names a module/namespace.
    pub fn find_module_path(&self, g: &Globals, parts: &[&str]) -> Option<Sym> {
        self.find_module_paths(g, parts).into_iter().next()
    }

    pub fn find_type(&self, g: &Globals, name: &str) -> Option<Sym> {
        if let Some(t) = self.types.get(name) {
            return Some(t.clone());
        }
        for mi in self.open_chain(g) {
            if let Some(t) = mi.types.get(name) {
                return Some(t.clone());
            }
        }
        None
    }

    pub fn find_case(&self, g: &Globals, name: &str) -> Option<(Sym, u32)> {
        if let Some(c) = self.cases.get(name) {
            return Some(c.clone());
        }
        for mi in self.open_chain(g) {
            if let Some(c) = mi.cases.get(name) {
                return Some(c.clone());
            }
        }
        None
    }

    pub fn find_label(&self, g: &Globals, name: &str) -> Option<Sym> {
        if let Some(c) = self.labels.get(name) {
            return Some(c.clone());
        }
        for mi in self.open_chain(g) {
            if let Some(c) = mi.labels.get(name) {
                return Some(c.clone());
            }
        }
        None
    }

    pub fn find_value_in_opens(&self, g: &Globals, name: &str) -> Option<Arc<ValueInfo>> {
        for mi in self.open_chain(g) {
            if let Some(v) = mi.values.get(name) {
                return Some(v.clone());
            }
        }
        None
    }

    /// Names of all types visible (for suggestions).
    pub fn visible_type_names(&self, g: &Globals) -> Vec<Sym> {
        let mut v: Vec<Sym> = self.types.keys().cloned().collect();
        for mi in self.open_chain(g) {
            v.extend(mi.types.keys().cloned());
        }
        v
    }

    pub fn open_module(&mut self, m: Sym) {
        self.opens.push(m);
    }

    /// Bring a type's cases and labels (declared in the current file) into local scope.
    /// `[<RequireQualifiedAccess>]` types only contribute their name: cases and labels need `Type.` in front.
    pub fn add_type_names(&mut self, g: &Globals, short: &Sym, full: &Sym) {
        self.types.insert(short.clone(), full.clone());
        if let Some(td) = g.types.get(full).filter(|td| !td.rqa) {
            match &td.kind {
                TypeKindDef::Union(cases) => {
                    for (i, c) in cases.iter().enumerate() {
                        self.cases.insert(c.name.clone(), (full.clone(), i as u32));
                    }
                }
                TypeKindDef::Record(fields) => {
                    for (n, _) in fields {
                        self.labels.insert(n.clone(), full.clone());
                    }
                }
                _ => {}
            }
        }
    }
}

pub enum TvMode<'a> {
    /// Signature mode: type variables become `Gen(i)` in first-seen order.
    Gen(&'a mut Vec<Sym>),
    /// Body mode: type variables are inference variables shared across a binding.
    Infer(&'a mut HashMap<Sym, Ty>, &'a mut Infer),
    /// Type declaration mode: only listed parameters allowed.
    Fixed(&'a [Sym]),
}

pub struct TyCtx<'a> {
    pub g: &'a Globals,
    pub scope: &'a Scope,
    pub diags: &'a mut Vec<Diagnostic>,
}

impl<'a> TyCtx<'a> {
    pub fn resolve(&mut self, te: &TypeExpr, tv: &mut TvMode) -> Ty {
        match &te.kind {
            TypeExprKind::Var(n) => match tv {
                TvMode::Gen(names) => {
                    let i = match names.iter().position(|x| x == n) {
                        Some(i) => i,
                        None => {
                            names.push(n.clone());
                            names.len() - 1
                        }
                    };
                    Arc::new(TyK::Gen(i as u32))
                }
                TvMode::Infer(map, infer) => {
                    if let Some(t) = map.get(n) {
                        t.clone()
                    } else {
                        let t = infer.fresh();
                        map.insert(n.clone(), t.clone());
                        t
                    }
                }
                TvMode::Fixed(params) => match params.iter().position(|x| x == n) {
                    Some(i) => Arc::new(TyK::Gen(i as u32)),
                    None => {
                        self.diags.push(Diagnostic::error(
                            "unknown-type",
                            "Unknown type variable",
                            te.span,
                            format!("The type variable `{}` is not declared by this type.", n),
                        ).hint(format!("Add it to the type's parameters, e.g. `type Foo<{}> = ...`.", n)));
                        err_ty()
                    }
                },
            },
            TypeExprKind::Wild => match tv {
                TvMode::Infer(_, infer) => infer.fresh(),
                _ => {
                    // other files are checked against this signature alone, so nothing is left to infer it from
                    self.diags.push(
                        Diagnostic::error("unsupported", "Not supported in elc", te.span, "A `_` type in a public signature or a type declaration is not supported by elc.")
                            .hint("Write the type out, or use a type variable such as `'a`."),
                    );
                    err_ty()
                }
            },
            TypeExprKind::Fun(a, b) => {
                let a = self.resolve(a, tv);
                let b = self.resolve(b, tv);
                fun(a, b)
            }
            TypeExprKind::Tuple(items) => {
                let ts: Vec<Ty> = items.iter().map(|t| self.resolve(t, tv)).collect();
                tuple(ts)
            }
            TypeExprKind::Array(t) => {
                let t = self.resolve(t, tv);
                array_of(t)
            }
            TypeExprKind::Anon(fields) => {
                let mut fs: Vec<(Sym, Ty)> = fields.iter().map(|(n, t)| (n.name.clone(), self.resolve(t, tv))).collect();
                fs.sort_by(|a, b| a.0.cmp(&b.0));
                Arc::new(TyK::Anon(fs))
            }
            TypeExprKind::Named(path, args) => {
                let args: Vec<Ty> = args.iter().map(|t| self.resolve(t, tv)).collect();
                self.resolve_named(path, args, te.span)
            }
        }
    }

    pub fn resolve_named(&mut self, path: &LongIdent, args: Vec<Ty>, span: crate::span::Span) -> Ty {
        let parts: Vec<&str> = path.parts.iter().map(|p| &*p.name).collect();
        let full: Option<Sym> = if parts.len() == 1 {
            let n = parts[0];
            if PRIMS.contains(&n) && args.is_empty() {
                return prim(n);
            }
            match n {
                "list" | "array" if args.len() == 1 => return con(n, args),
                "seq" if args.len() == 1 => {
                    self.diags.push(
                        Diagnostic::error("unsupported", "Not supported in elc", span, "`seq` is not supported by elc.")
                            .hint("Use `list` or `array` instead."),
                    );
                    return err_ty();
                }
                _ => {}
            }
            self.scope.find_type(self.g, n)
        } else {
            let (last, prefix) = parts.split_last().unwrap();
            self.scope.find_module_paths(self.g, prefix).iter().find_map(|m| self.g.modules.get(m).and_then(|mi| mi.types.get(*last).cloned()))
        };
        let Some(full) = full else {
            let name = parts.join(".");
            let cands = self.scope.visible_type_names(self.g);
            let mut d = Diagnostic::error("unknown-type", "Unknown type", span, format!("I cannot find a type named `{}`.", name));
            if let Some(s) = suggest(parts.last().unwrap(), cands.iter().map(|s| &**s).chain(PRIMS.iter().copied())) {
                d = d.hint(format!("Maybe you meant `{}`?", s));
            }
            self.diags.push(d);
            return err_ty();
        };
        // aliases
        if let Some((n, body)) = self.scope.aliases_local.get(&full).cloned().or_else(|| self.g.alias(&full)) {
            if n != args.len() {
                self.diags.push(Diagnostic::error(
                    "type-args",
                    "Wrong number of type arguments",
                    span,
                    format!("`{}` expects {} type argument(s) but was given {}.", parts.join("."), n, args.len()),
                ));
                return err_ty();
            }
            return subst_gen(&body, &args);
        }
        match self.g.types.get(&full) {
            Some(td) => {
                if td.nparams != args.len() {
                    self.diags.push(Diagnostic::error(
                        "type-args",
                        "Wrong number of type arguments",
                        span,
                        format!("`{}` expects {} type argument(s) but was given {}.", td.short, td.nparams, args.len()),
                    ));
                    return err_ty();
                }
                Arc::new(TyK::Con(full, args))
            }
            None => {
                // type declared earlier in this file but not yet in globals (recursive group): assume no params
                Arc::new(TyK::Con(full, args))
            }
        }
    }
}

impl Globals {
    pub fn alias(&self, full: &str) -> Option<(usize, Ty)> {
        self.aliases.get(full).cloned()
    }
}
