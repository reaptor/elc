//! Pattern checking.
use super::env::*;
use super::exhaust::*;
use super::scope::suggest;
use super::types::*;
use super::*;
use crate::ast::*;
use crate::diag::Diagnostic;
use std::sync::Arc;

pub struct PatBind {
    pub name: Sym,
    pub ty: Ty,
    pub id: BindId,
}

fn single_ctor(name: &str, arity: usize, shape: CtorShape) -> Ctor {
    Ctor {
        key: CtorKey::Single,
        arity,
        name: name.to_string(),
        siblings: Some(Arc::new(vec![(CtorKey::Single, name.to_string(), arity)])),
        kind: shape,
    }
}

fn lit_ctor(key: String, name: String) -> Ctor {
    Ctor { key: CtorKey::Lit(key), arity: 0, name, siblings: None, kind: CtorShape::Other }
}

fn list_ctors() -> Arc<Vec<(CtorKey, String, usize)>> {
    Arc::new(vec![(CtorKey::Idx(0), "[]".to_string(), 0), (CtorKey::Idx(1), "::".to_string(), 2)])
}

pub fn nil_spat() -> SPat {
    SPat::Con(Ctor { key: CtorKey::Idx(0), arity: 0, name: "[]".into(), siblings: Some(list_ctors()), kind: CtorShape::Nil }, vec![])
}

pub fn cons_spat(h: SPat, t: SPat) -> SPat {
    SPat::Con(Ctor { key: CtorKey::Idx(1), arity: 2, name: "::".into(), siblings: Some(list_ctors()), kind: CtorShape::Cons }, vec![h, t])
}

impl<'g> Checker<'g> {
    /// Find a union case by (possibly qualified) name. Returns (type full name, case index).
    pub(crate) fn lookup_case(&mut self, path: &LongIdent) -> Option<(Sym, u32)> {
        let parts: Vec<&str> = path.parts.iter().map(|p| &*p.name).collect();
        if parts.len() == 1 {
            let r = self.scope.find_case(self.g, parts[0]);
            if let Some((ty, _)) = &r {
                self.note_type_dep(ty);
            }
            return r;
        }
        let (last, prefix) = parts.split_last().unwrap();
        // Type.Case
        if prefix.len() == 1 {
            if let Some(tfull) = self.scope.find_type(self.g, prefix[0]) {
                if let Some(td) = self.g.types.get(&tfull) {
                    if let TypeKindDef::Union(cases) = &td.kind {
                        if let Some(i) = cases.iter().position(|c| &*c.name == *last) {
                            self.note_type_dep(&tfull);
                            return Some((tfull, i as u32));
                        }
                    }
                }
            }
        }
        // Module.Case or Module.Type.Case
        if let Some(m) = self.scope.find_module_path(self.g, prefix) {
            self.touch_module(&m);
            if let Some(c) = self.g.modules.get(&m).and_then(|mi| mi.cases.get(*last)) {
                return Some(c.clone());
            }
        }
        if prefix.len() >= 2 {
            let (t, mp) = prefix.split_last().unwrap();
            if let Some(m) = self.scope.find_module_path(self.g, mp) {
                if let Some(tfull) = self.g.modules.get(&m).and_then(|mi| mi.types.get(*t)).cloned() {
                    if let Some(td) = self.g.types.get(&tfull) {
                        if let TypeKindDef::Union(cases) = &td.kind {
                            if let Some(i) = cases.iter().position(|c| &*c.name == *last) {
                                return Some((tfull, i as u32));
                            }
                        }
                    }
                }
            }
        }
        None
    }

    pub(crate) fn note_type_dep(&mut self, tfull: &str) {
        if let Some(td) = self.g.types.get(tfull) {
            if td.file != self.file {
                self.deps.insert(td.file);
            }
        }
    }

    /// Find the record type that declares `label` (possibly qualified).
    pub(crate) fn lookup_label(&mut self, path: &LongIdent) -> Option<Sym> {
        let parts: Vec<&str> = path.parts.iter().map(|p| &*p.name).collect();
        if parts.len() == 1 {
            let r = self.scope.find_label(self.g, parts[0]);
            if let Some(t) = &r {
                self.note_type_dep(t);
            }
            return r;
        }
        let (last, prefix) = parts.split_last().unwrap();
        if prefix.len() == 1 {
            if let Some(tfull) = self.scope.find_type(self.g, prefix[0]) {
                if let Some(td) = self.g.types.get(&tfull) {
                    if let TypeKindDef::Record(fs) = &td.kind {
                        if fs.iter().any(|(n, _)| &**n == *last) {
                            self.note_type_dep(&tfull);
                            return Some(tfull);
                        }
                    }
                }
            }
        }
        if let Some(m) = self.scope.find_module_path(self.g, prefix) {
            self.touch_module(&m);
            if let Some(t) = self.g.modules.get(&m).and_then(|mi| mi.labels.get(*last)) {
                return Some(t.clone());
            }
        }
        None
    }

    pub(crate) fn visible_case_names(&self) -> Vec<Sym> {
        let mut v: Vec<Sym> = self.scope.cases.keys().cloned().collect();
        for m in self.scope.opens.iter().chain(self.g.auto_open.iter()) {
            if let Some(mi) = self.g.modules.get(m) {
                v.extend(mi.cases.keys().cloned());
            }
        }
        v
    }

    pub(crate) fn case_siblings(cases: &[CaseDef]) -> Arc<Vec<(CtorKey, String, usize)>> {
        Arc::new(cases.iter().enumerate().map(|(i, c)| (CtorKey::Idx(i as u32), c.name.to_string(), c.fields.len())).collect())
    }

    pub(crate) fn instantiate_type_params(&mut self, td: &TypeDef) -> Vec<Ty> {
        (0..td.nparams).map(|_| self.fresh()).collect()
    }

    pub(crate) fn check_pat(&mut self, p: &Pat, expected: &Ty, binds: &mut Vec<PatBind>, or_reuse: Option<&HashMap<Sym, BindId>>) -> SPat {
        match &p.kind {
            PatKind::Wild => SPat::Wild,
            PatKind::Unit => {
                self.unify_at(p.span, expected, &unit_ty());
                SPat::Wild
            }
            PatKind::Var(id) => {
                let bid = or_reuse.and_then(|m| m.get(&id.name).copied()).unwrap_or_else(|| self.new_bind());
                if binds.iter().any(|b| b.name == id.name) {
                    self.err(Diagnostic::error(
                        "duplicate",
                        "Duplicate variable in pattern",
                        id.span,
                        format!("The variable `{}` is bound twice in this pattern.", id.name),
                    ));
                }
                binds.push(PatBind { name: id.name.clone(), ty: expected.clone(), id: bid });
                self.pat_binds.insert(p.id, bid);
                SPat::Wild
            }
            PatKind::Lit(l) => {
                let (ty, key, name) = match l {
                    Lit::Int(i) => (prim("int"), i.to_string(), i.to_string()),
                    Lit::Float(f) => (prim("float"), f.to_string(), f.to_string()),
                    Lit::Str(s) => (prim("string"), format!("s:{}", s), format!("{:?}", s)),
                    Lit::Char(c) => (prim("char"), format!("c:{}", c), format!("'{}'", c)),
                    Lit::Bool(b) => {
                        self.unify_at(p.span, expected, &prim("bool"));
                        let sibs = Arc::new(vec![(CtorKey::Idx(0), "false".to_string(), 0), (CtorKey::Idx(1), "true".to_string(), 0)]);
                        return SPat::Con(
                            Ctor { key: CtorKey::Idx(*b as u32), arity: 0, name: b.to_string(), siblings: Some(sibs), kind: CtorShape::Bool },
                            vec![],
                        );
                    }
                    Lit::Unit => {
                        self.unify_at(p.span, expected, &unit_ty());
                        return SPat::Wild;
                    }
                };
                self.unify_at(p.span, expected, &ty);
                SPat::Con(lit_ctor(key, name), vec![])
            }
            PatKind::Tuple(ps) => {
                let tys: Vec<Ty> = ps.iter().map(|_| self.fresh()).collect();
                self.unify_at(p.span, expected, &tuple(tys.clone()));
                let subs: Vec<SPat> = ps.iter().zip(tys.iter()).map(|(sp, t)| self.check_pat(sp, t, binds, or_reuse)).collect();
                SPat::Con(single_ctor("tuple", ps.len(), CtorShape::Tuple), subs)
            }
            PatKind::List(ps) => {
                let elem = self.fresh();
                self.unify_at(p.span, expected, &list_of(elem.clone()));
                let subs: Vec<SPat> = ps.iter().map(|sp| self.check_pat(sp, &elem, binds, or_reuse)).collect();
                subs.into_iter().rev().fold(nil_spat(), |acc, h| cons_spat(h, acc))
            }
            PatKind::Array(ps) => {
                let elem = self.fresh();
                self.unify_at(p.span, expected, &array_of(elem.clone()));
                for sp in ps {
                    self.check_pat(sp, &elem, binds, or_reuse);
                }
                SPat::Con(lit_ctor(format!("array{}", ps.len()), "[| |]".into()), vec![])
            }
            PatKind::Cons(h, t) => {
                let elem = self.fresh();
                self.unify_at(p.span, expected, &list_of(elem.clone()));
                let hs = self.check_pat(h, &elem, binds, or_reuse);
                let ts = self.check_pat(t, &list_of(elem), binds, or_reuse);
                cons_spat(hs, ts)
            }
            PatKind::Ctor(path, args) => self.check_ctor_pat(p, path, args, expected, binds, or_reuse),
            PatKind::Record(fields) => {
                let Some(first) = fields.first() else { return SPat::Wild };
                let tfull = match self.lookup_label(&first.0) {
                    Some(t) => t,
                    None => {
                        self.unknown_label(&first.0);
                        return SPat::Wild;
                    }
                };
                let td = self.g.types[&tfull].clone();
                let params = self.instantiate_type_params(&td);
                self.unify_at(p.span, expected, &Arc::new(TyK::Con(tfull.clone(), params.clone())));
                let TypeKindDef::Record(rfields) = &td.kind else { return SPat::Wild };
                let mut subs = vec![SPat::Wild; rfields.len()];
                for (fp, sp) in fields {
                    let fname = &fp.parts.last().unwrap().name;
                    match rfields.iter().position(|(n, _)| n == fname) {
                        Some(i) => {
                            let fty = subst_gen(&rfields[i].1, &params);
                            subs[i] = self.check_pat(sp, &fty, binds, or_reuse);
                        }
                        None => self.err(Diagnostic::error(
                            "unknown-field",
                            "Unknown record field",
                            fp.span(),
                            format!("The record type `{}` has no field named `{}`.", td.short, fname),
                        )),
                    }
                }
                SPat::Con(single_ctor("record", rfields.len(), CtorShape::Other), subs)
            }
            PatKind::Or(a, b) => {
                let mut ba = Vec::new();
                let sa = self.check_pat(a, expected, &mut ba, or_reuse);
                let reuse: HashMap<Sym, BindId> = ba.iter().map(|x| (x.name.clone(), x.id)).collect();
                let mut bb = Vec::new();
                let sb = self.check_pat(b, expected, &mut bb, Some(&reuse));
                // both sides must bind the same names
                for x in &bb {
                    match ba.iter().find(|y| y.name == x.name) {
                        Some(y) => {
                            let (yt, xt) = (y.ty.clone(), x.ty.clone());
                            self.unify_at(p.span, &yt, &xt);
                        }
                        None => self.err(Diagnostic::error(
                            "or-pattern",
                            "Or-pattern mismatch",
                            p.span,
                            format!("The variable `{}` is bound on only one side of this `|` pattern.", x.name),
                        )),
                    }
                }
                for y in &ba {
                    if !bb.iter().any(|x| x.name == y.name) {
                        self.err(Diagnostic::error(
                            "or-pattern",
                            "Or-pattern mismatch",
                            p.span,
                            format!("The variable `{}` is bound on only one side of this `|` pattern.", y.name),
                        ));
                    }
                }
                binds.extend(ba);
                SPat::Or(vec![sa, sb])
            }
            PatKind::As(inner, id) => {
                let s = self.check_pat(inner, expected, binds, or_reuse);
                let bid = or_reuse.and_then(|m| m.get(&id.name).copied()).unwrap_or_else(|| self.new_bind());
                binds.push(PatBind { name: id.name.clone(), ty: expected.clone(), id: bid });
                self.pat_binds.insert(p.id, bid);
                s
            }
            PatKind::Typed(inner, te) => {
                let ty = self.resolve_type_expr(te);
                self.ctx.push(ExpectCtx::LetAnnot);
                self.unify_at(te.span, &ty, expected);
                self.ctx.pop();
                self.check_pat(inner, expected, binds, or_reuse)
            }
        }
    }

    fn unknown_label(&mut self, path: &LongIdent) {
        let name = path.parts.last().unwrap().name.clone();
        let labels: Vec<Sym> = {
            let mut v: Vec<Sym> = self.scope.labels.keys().cloned().collect();
            for m in self.scope.opens.iter().chain(self.g.auto_open.iter()) {
                if let Some(mi) = self.g.modules.get(m) {
                    v.extend(mi.labels.keys().cloned());
                }
            }
            v
        };
        let mut d = Diagnostic::error("unknown-field", "Unknown record field", path.span(), format!("I cannot find a record field named `{}`.", name));
        if let Some(s) = suggest(&name, labels.iter().map(|s| &**s)) {
            d = d.hint(format!("Maybe you meant `{}`?", s));
        }
        self.err(d);
    }

    fn check_ctor_pat(
        &mut self,
        p: &Pat,
        path: &LongIdent,
        args: &[Pat],
        expected: &Ty,
        binds: &mut Vec<PatBind>,
        or_reuse: Option<&HashMap<Sym, BindId>>,
    ) -> SPat {
        let Some((tfull, idx)) = self.lookup_case(path) else {
            let name = path.dotted();
            let names = self.visible_case_names();
            let mut d = Diagnostic::error("unknown-case", "Unknown union case", path.span(), format!("I cannot find a union case named `{}`.", name));
            if let Some(s) = suggest(path.parts.last().map(|p| &*p.name).unwrap_or(""), names.iter().map(|s| &**s)) {
                d = d.hint(format!("Maybe you meant `{}`?", s));
            } else {
                d = d.hint("Patterns that start with an uppercase letter must be union cases; use a lowercase name to bind a variable.");
            }
            self.err(d);
            for a in args {
                let t = self.fresh();
                self.check_pat(a, &t, binds, or_reuse);
            }
            return SPat::Wild;
        };
        let td = self.g.types[&tfull].clone();
        let TypeKindDef::Union(cases) = &td.kind else { return SPat::Wild };
        let case = &cases[idx as usize];
        let params = self.instantiate_type_params(&td);
        self.unify_at(p.span, expected, &Arc::new(TyK::Con(tfull.clone(), params.clone())));
        self.res.insert(p.id, ResEntry { res: Res::Case { ty: tfull.clone(), idx, nfields: case.fields.len() }, consumed: path.parts.len() });
        let k = case.fields.len();
        let ftys: Vec<Ty> = case.fields.iter().map(|t| subst_gen(t, &params)).collect();
        // map argument patterns onto fields
        let arg_pats: Vec<Option<&Pat>> = if args.len() == k {
            args.iter().map(Some).collect()
        } else if args.len() == 1 && k > 1 {
            match &args[0].kind {
                PatKind::Tuple(items) if items.len() == k => items.iter().map(Some).collect(),
                PatKind::Wild => vec![None; k],
                _ => {
                    self.arity_error(p, path, k, args.len());
                    vec![None; k]
                }
            }
        } else {
            self.arity_error(p, path, k, args.len());
            vec![None; k]
        };
        let mut subs = Vec::new();
        for (ap, fty) in arg_pats.iter().zip(ftys.iter()) {
            match ap {
                Some(ap) => subs.push(self.check_pat(ap, fty, binds, or_reuse)),
                None => subs.push(SPat::Wild),
            }
        }
        let ctor = Ctor {
            key: CtorKey::Idx(idx),
            arity: k,
            name: case.name.to_string(),
            siblings: Some(Self::case_siblings(cases)),
            kind: CtorShape::Union,
        };
        SPat::Con(ctor, subs)
    }

    fn arity_error(&mut self, p: &Pat, path: &LongIdent, k: usize, got: usize) {
        self.err(
            Diagnostic::error(
                "case-arity",
                "Wrong number of arguments",
                p.span,
                format!("The union case `{}` carries {} value(s), but this pattern supplies {}.", path.dotted(), k, got),
            )
            .hint(if k == 0 { "Write the case without arguments.".to_string() } else { format!("Write it like `{}({})`.", path.dotted(), vec!["_"; k].join(", ")) }),
        );
    }
}
