//! Phase B: per-file, in-order type inference and checking of declaration bodies.
pub mod call;
pub mod env;
pub mod exhaust;
pub mod expr;
pub mod pat;
pub mod scope;
pub mod sigs;
pub mod types;

use crate::ast::*;
use crate::diag::Diagnostic;
use crate::span::Span;
use env::*;
use scope::*;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use types::*;

pub type BindId = u32;

#[derive(Clone, Debug)]
pub enum Res {
    Local { id: BindId, arity: u8 },
    /// Top-level binding of the file being compiled.
    Top { prefix: Vec<Sym>, name: Sym, arity: u8 },
    Value(Arc<ValueInfo>),
    Case { ty: Sym, idx: u32, nfields: usize },
    Method(Arc<MemberSig>),
}

/// Built-in instance member of a primitive/collection type (e.g. string `.Length`, `.Trim()`).
#[derive(Clone, Copy, Debug)]
pub struct InstMember {
    /// JS template: `$0` = receiver, `$1..` = arguments.
    pub template: &'static str,
    pub is_method: bool,
}

#[derive(Clone, Debug)]
pub struct ResEntry {
    pub res: Res,
    /// Number of identifier path parts consumed by the resolution; the rest are field accesses.
    pub consumed: usize,
}

#[derive(Clone, Debug)]
pub struct CallInfo {
    pub sig: Arc<MemberSig>,
    /// For each declared parameter, the index of the supplied argument expression (None = omitted optional).
    pub slots: Vec<Option<usize>>,
}

pub struct Checked {
    pub diags: Vec<Diagnostic>,
    pub infer: Infer,
    pub node_ty: Vec<Option<Ty>>,
    pub res: HashMap<NodeId, ResEntry>,
    pub pat_binds: HashMap<NodeId, BindId>,
    pub let_binds: HashMap<NodeId, BindId>,
    pub bind_arity: HashMap<BindId, u8>,
    pub calls: HashMap<NodeId, CallInfo>,
    pub inst: HashMap<(NodeId, usize), InstMember>,
    /// Files whose exports this file's checking depended on.
    pub deps: HashSet<u32>,
}

#[derive(Clone)]
pub(crate) struct Var {
    pub id: BindId,
    pub scheme: Scheme,
    pub arity: u8,
    pub top: Option<(Vec<Sym>, Sym)>,
    /// Set for external bindings (`[<Emit>]`, `[<Import>]`, `[<Global>]`): references compile to the JS they name.
    pub ext: Option<Arc<ValueInfo>>,
}

#[derive(Default)]
pub(crate) struct Env {
    map: HashMap<Sym, Vec<Var>>,
    stack: Vec<Sym>,
}

impl Env {
    pub fn mark(&self) -> usize {
        self.stack.len()
    }
    pub fn restore(&mut self, m: usize) {
        while self.stack.len() > m {
            let n = self.stack.pop().unwrap();
            if let Some(v) = self.map.get_mut(&n) {
                v.pop();
            }
        }
    }
    pub fn add(&mut self, name: Sym, v: Var) {
        self.map.entry(name.clone()).or_default().push(v);
        self.stack.push(name);
    }
    pub fn get(&self, name: &str) -> Option<&Var> {
        self.map.get(name).and_then(|v| v.last())
    }
    pub fn names(&self) -> impl Iterator<Item = &Sym> {
        self.map.iter().filter(|(_, v)| !v.is_empty()).map(|(k, _)| k)
    }
    /// Replace the most recent binding of `name`.
    pub fn replace_last(&mut self, name: &str, v: Var) {
        if let Some(x) = self.map.get_mut(name).and_then(|x| x.last_mut()) {
            *x = v;
        }
    }
}

#[derive(Clone)]
pub(crate) enum ExpectCtx {
    General,
    FnArg { name: String, idx: usize },
    IfCond,
    IfBranch,
    MatchArm,
    ListItem,
    Guard,
    LetAnnot,
    RetAnnot,
}

pub struct Checker<'g> {
    pub(crate) g: &'g Globals,
    pub(crate) file: u32,
    pub(crate) infer: Infer,
    pub(crate) scope: Scope,
    pub(crate) env: Env,
    pub(crate) diags: Vec<Diagnostic>,
    pub(crate) node_ty: Vec<Option<Ty>>,
    pub(crate) res: HashMap<NodeId, ResEntry>,
    pub(crate) pat_binds: HashMap<NodeId, BindId>,
    pub(crate) let_binds: HashMap<NodeId, BindId>,
    pub(crate) bind_arity: HashMap<BindId, u8>,
    pub(crate) calls: HashMap<NodeId, CallInfo>,
    pub(crate) inst: HashMap<(NodeId, usize), InstMember>,
    pub(crate) deps: HashSet<u32>,
    pub(crate) next_bind: u32,
    pub(crate) tvmap: HashMap<Sym, Ty>,
    pub(crate) ctx: Vec<ExpectCtx>,
    pub(crate) user_prefix: Vec<Sym>,
    pub(crate) in_ce: Vec<CeKind>,
    /// Names of all top-level bindings of this file (to explain use-before-definition errors).
    pub(crate) later_names: HashSet<Sym>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum CeKind {
    Async,
    Task,
    Promise,
}

pub fn check_file(g: &Globals, file_idx: u32, file: &File, stem: &str) -> Checked {
    let mut ck = Checker {
        g,
        file: file_idx,
        infer: Infer::new(),
        scope: Scope::default(),
        env: Env::default(),
        diags: Vec::new(),
        node_ty: vec![None; file.node_count as usize + 1],
        res: HashMap::new(),
        pat_binds: HashMap::new(),
        let_binds: HashMap::new(),
        bind_arity: HashMap::new(),
        calls: HashMap::new(),
        inst: HashMap::new(),
        deps: HashSet::new(),
        next_bind: 0,
        tvmap: HashMap::new(),
        ctx: Vec::new(),
        user_prefix: Vec::new(),
        in_ce: Vec::new(),
        later_names: HashSet::new(),
    };
    collect_top_names(&file.decls, &mut ck.later_names);
    let mut loose: Vec<&Decl> = Vec::new();
    for d in &file.decls {
        match d {
            Decl::Module(m) => {
                let full: Sym = m.name.name.clone();
                ck.decls(&m.decls, &full);
            }
            Decl::Namespace(ns) => {
                let full: Sym = ns.name.as_ref().map(|n| n.dotted()).unwrap_or_default().into();
                if !full.is_empty() {
                    let mut acc = String::new();
                    for part in full.split('.') {
                        if !acc.is_empty() {
                            acc.push('.');
                        }
                        acc.push_str(part);
                        ck.scope.opens.push(acc.as_str().into());
                        ck.touch_module(&acc);
                    }
                }
                ck.decls(&ns.decls, &full);
                ck.scope = Scope::default();
            }
            other => loose.push(other),
        }
    }
    if !loose.is_empty() {
        let decls: Vec<Decl> = loose.into_iter().cloned().collect();
        let full: Sym = stem.into();
        ck.decls(&decls, &full);
    }
    Checked {
        diags: ck.diags,
        infer: ck.infer,
        node_ty: ck.node_ty,
        res: ck.res,
        pat_binds: ck.pat_binds,
        let_binds: ck.let_binds,
        bind_arity: ck.bind_arity,
        calls: ck.calls,
        inst: ck.inst,
        deps: ck.deps,
    }
}

fn collect_top_names(decls: &[Decl], out: &mut HashSet<Sym>) {
    for d in decls {
        match d {
            Decl::Let(ld, _) => {
                for b in &ld.bindings {
                    if let BindHead::Fn(n) = &b.head {
                        out.insert(n.name.clone());
                    }
                }
            }
            Decl::Module(m) => collect_top_names(&m.decls, out),
            Decl::Namespace(ns) => collect_top_names(&ns.decls, out),
            _ => {}
        }
    }
}

impl<'g> Checker<'g> {
    pub(crate) fn touch_module(&mut self, full: &str) {
        if let Some(mi) = self.g.modules.get(full) {
            for f in &mi.files {
                if *f != self.file {
                    self.deps.insert(*f);
                }
            }
        }
    }

    pub(crate) fn new_bind(&mut self) -> BindId {
        let i = self.next_bind;
        self.next_bind += 1;
        i
    }

    pub(crate) fn set_ty(&mut self, id: NodeId, t: &Ty) {
        if let Some(slot) = self.node_ty.get_mut(id as usize) {
            *slot = Some(t.clone());
        }
    }

    pub(crate) fn err(&mut self, d: Diagnostic) {
        self.diags.push(d.in_file(self.file));
    }

    pub(crate) fn fresh(&mut self) -> Ty {
        self.infer.fresh()
    }

    pub(crate) fn show(&self, t: &Ty) -> String {
        Printer::new(Some(&self.infer)).show(t)
    }

    pub(crate) fn resolve_type_expr(&mut self, te: &TypeExpr) -> Ty {
        let mut tv = std::mem::take(&mut self.tvmap);
        let ty = {
            let mut cx = TyCtx { g: self.g, scope: &self.scope, diags: &mut self.diags };
            cx.resolve(te, &mut TvMode::Infer(&mut tv, &mut self.infer))
        };
        self.tvmap = tv;
        ty
    }

    // ------------------------------------------------------------------ declarations
    fn decls(&mut self, decls: &[Decl], container: &Sym) {
        for d in decls {
            match d {
                Decl::Open(p) => {
                    let parts: Vec<&str> = p.parts.iter().map(|x| &*x.name).collect();
                    // every namespace the path names is opened (see sigs.rs `open`)
                    for m in self.scope.find_module_paths(self.g, &parts).into_iter().rev() {
                        self.touch_module(&m);
                        self.scope.open_module(m);
                    }
                }
                Decl::Type(tds) => {
                    for td in tds {
                        let full: Sym = format!("{}.{}", container, td.name.name).into();
                        if let Some(tdef) = self.g.types.get(&full) {
                            self.deps_for_type(tdef.file);
                        }
                        // aliases have no TypeDef; register the name anyway
                        self.scope.types.insert(td.name.name.clone(), full.clone());
                        self.scope.add_type_names(self.g, &td.name.name, &full);
                    }
                }
                Decl::Let(ld, _) => self.check_let_decl(ld, true, container),
                Decl::Module(m) => {
                    let full: Sym = format!("{}.{}", container, m.name.name).into();
                    let saved_scope = self.scope.clone();
                    let mark = self.env.mark();
                    self.user_prefix.push(m.name.name.clone());
                    self.decls(&m.decls, &full);
                    self.user_prefix.pop();
                    self.env.restore(mark);
                    self.scope = saved_scope;
                    self.scope.modules.insert(m.name.name.clone(), full);
                }
                Decl::Namespace(_) => {}
                Decl::Do(e) => {
                    self.tvmap.clear();
                    self.infer.enter();
                    let t = self.fresh();
                    self.check(e, &t);
                    self.infer.apply_defaults();
                    self.infer.exit();
                }
            }
        }
    }

    fn deps_for_type(&mut self, file: u32) {
        if file != self.file {
            self.deps.insert(file);
        }
    }

    pub(crate) fn top_info(&self, container: &Sym, name: &str) -> Option<Arc<ValueInfo>> {
        self.g.modules.get(container).and_then(|m| m.values.get(name)).cloned()
    }

    fn check_let_decl(&mut self, ld: &LetDecl, top: bool, container: &Sym) {
        if ld.is_rec {
            self.check_rec_group(ld, top, container);
        } else {
            for b in &ld.bindings {
                self.check_binding(b, top, container);
            }
        }
    }

    fn fn_arity(b: &Binding) -> u8 {
        b.params.len() as u8
    }

    fn is_public_top(&self, b: &Binding, top: bool) -> bool {
        top && b.vis != Vis::Private
    }

    fn check_rec_group(&mut self, ld: &LetDecl, top: bool, container: &Sym) {
        if top {
            self.tvmap.clear();
        }
        self.infer.enter();
        let mut pre: Vec<(Option<Sym>, Ty, BindId)> = Vec::new();
        for b in &ld.bindings {
            let t = self.fresh();
            let id = self.new_bind();
            self.let_binds.insert(b.id, id);
            self.bind_arity.insert(id, Self::fn_arity(b));
            if let BindHead::Fn(n) = &b.head {
                let top_ref = if top { Some((self.user_prefix.clone(), n.name.clone())) } else { None };
                self.env.add(n.name.clone(), Var { id, scheme: Scheme::mono(t.clone()), arity: Self::fn_arity(b), top: top_ref, ext: None });
                pre.push((Some(n.name.clone()), t, id));
            } else {
                pre.push((None, t, id));
            }
        }
        let mut tys = Vec::new();
        for (b, (_, t, _)) in ld.bindings.iter().zip(pre.iter()) {
            let ty = self.check_binding_body(b);
            self.unify_at(b.span, t, &ty);
            tys.push(ty);
        }
        if top {
            self.infer.apply_defaults();
        }
        self.infer.exit();
        for (b, (name, t, id)) in ld.bindings.iter().zip(pre.iter()) {
            let scheme = if self.is_gen_binding(b) { self.infer.generalize(t) } else { Scheme::mono(t.clone()) };
            if let Some(n) = name {
                let scheme = if self.is_public_top(b, top) {
                    self.top_info(container, n).map(|i| i.scheme.clone()).unwrap_or(scheme)
                } else {
                    scheme
                };
                let top_ref = if top { Some((self.user_prefix.clone(), n.clone())) } else { None };
                self.env.replace_last(n, Var { id: *id, scheme, arity: Self::fn_arity(b), top: top_ref, ext: None });
            }
        }
    }

    fn is_gen_binding(&self, b: &Binding) -> bool {
        !b.params.is_empty() || self.is_gen_expr(&b.body)
    }

    pub(crate) fn is_gen_expr(&self, e: &Expr) -> bool {
        match &e.kind {
            ExprKind::Lambda(..) | ExprKind::Function(..) | ExprKind::Lit(_) | ExprKind::OpSection(_) => true,
            ExprKind::Ident(_) => true,
            ExprKind::Typed(inner, _) => self.is_gen_expr(inner),
            ExprKind::Tuple(items) => items.iter().all(|i| self.is_gen_expr(i)),
            ExprKind::List(items) | ExprKind::Array(items) => items.is_empty(),
            ExprKind::App(f, args) => {
                if let ExprKind::Ident(_) = &f.kind {
                    if let Some(ResEntry { res: Res::Case { .. }, .. }) = self.res.get(&f.id) {
                        return args.iter().all(|a| self.is_gen_expr(a));
                    }
                }
                false
            }
            ExprKind::Record(fs) => fs.iter().all(|f| self.is_gen_expr(&f.value)),
            _ => false,
        }
    }

    /// Check a non-recursive binding and add it to the environment.
    pub(crate) fn check_binding(&mut self, b: &Binding, top: bool, container: &Sym) {
        if top {
            self.tvmap.clear();
        }
        self.infer.enter();
        let ty = self.check_binding_body(b);
        if top {
            self.infer.apply_defaults();
        }
        self.infer.exit();
        match &b.head {
            BindHead::Fn(n) => {
                let id = self.new_bind();
                self.let_binds.insert(b.id, id);
                self.bind_arity.insert(id, Self::fn_arity(b));
                let scheme = if self.is_public_top(b, top) {
                    match self.top_info(container, &n.name) {
                        Some(info) => info.scheme.clone(),
                        None => self.generalize_binding(b, &ty),
                    }
                } else {
                    self.generalize_binding(b, &ty)
                };
                let top_ref = if top { Some((self.user_prefix.clone(), n.name.clone())) } else { None };
                let ext = if top && sigs::has_external_attr(&b.attrs) { self.top_info(container, &n.name) } else { None };
                self.env.add(n.name.clone(), Var { id, scheme, arity: Self::fn_arity(b), top: top_ref, ext });
            }
            BindHead::Pat(p) => {
                self.infer.lower_to_current(&ty);
                let mut binds = Vec::new();
                let sp = self.check_pat(p, &ty, &mut binds, None);
                let _ = sp;
                self.add_pat_binds(binds);
            }
        }
    }

    fn generalize_binding(&mut self, b: &Binding, ty: &Ty) -> Scheme {
        if self.is_gen_binding(b) {
            self.infer.generalize(ty)
        } else {
            self.infer.lower_to_current(ty);
            Scheme::mono(ty.clone())
        }
    }

    pub(crate) fn add_pat_binds(&mut self, binds: Vec<pat::PatBind>) {
        for pb in binds {
            self.env.add(pb.name, Var { id: pb.id, scheme: Scheme::mono(pb.ty), arity: 0, top: None, ext: None });
        }
    }

    /// Checks parameters + body; returns the binding's (monomorphic) type.
    pub(crate) fn check_binding_body(&mut self, b: &Binding) -> Ty {
        let mark = self.env.mark();
        // explicit type parameters `<'T>` share inference variables within the binding
        for tp in &b.ty_params {
            if !self.tvmap.contains_key(tp) {
                let v = self.fresh();
                self.tvmap.insert(tp.clone(), v);
            }
        }
        let mut ptys = Vec::new();
        for p in &b.params {
            let t = self.fresh();
            let mut binds = Vec::new();
            self.check_pat(p, &t, &mut binds, None);
            self.add_pat_binds(binds);
            ptys.push(t);
        }
        let ret = match &b.ret {
            Some(te) => self.resolve_type_expr(te),
            None => self.fresh(),
        };
        // explicit return annotation: drive body checking with it
        self.ctx.push(ExpectCtx::RetAnnot);
        let saved = self.ctx.len();
        self.check(&b.body, &ret);
        self.ctx.truncate(saved - 1);
        self.env.restore(mark);
        // F# constraints declared via `when` are only used by models; ignore here
        funs(&ptys, ret)
    }

    // ------------------------------------------------------------------ errors
    pub(crate) fn unify_at(&mut self, span: Span, expected: &Ty, actual: &Ty) -> bool {
        if self.infer.unify(actual, expected) {
            return true;
        }
        self.report_mismatch(span, expected, actual);
        false
    }

    pub(crate) fn report_mismatch(&mut self, span: Span, expected: &Ty, actual: &Ty) {
        let fail = self.infer.last_fail.clone();
        let mut pr = Printer::new(Some(&self.infer));
        let e = pr.show(expected);
        let a = pr.show(actual);
        let ectx = self.ctx.last().cloned().unwrap_or(ExpectCtx::General);
        let (head, detail): (String, String) = match &ectx {
            ExpectCtx::FnArg { name, idx } => (
                format!("The {} argument to `{}` is not what I expect:", ordinal(*idx), name),
                format!("This argument is `{}`, but `{}` needs the {} argument to be `{}`.", a, name, ordinal(*idx), e),
            ),
            ExpectCtx::IfCond => (
                "The condition of this `if` is not what I expect:".into(),
                format!("This is `{}`, but an `if` condition must be a `bool`.", a),
            ),
            ExpectCtx::IfBranch => (
                "The branches of this `if` do not agree:".into(),
                format!("This branch is `{}`, but the other branch is `{}`. Both branches must have the same type.", a, e),
            ),
            ExpectCtx::MatchArm => (
                "The branches of this `match` do not agree:".into(),
                format!("This branch is `{}`, but the earlier branches are `{}`. All branches must have the same type.", a, e),
            ),
            ExpectCtx::ListItem => (
                "The elements of this list do not agree:".into(),
                format!("This element is `{}`, but the earlier elements are `{}`. A list holds one type of element.", a, e),
            ),
            ExpectCtx::Guard => ("This `when` guard is not what I expect:".into(), format!("This is `{}`, but a guard must be a `bool`.", a)),
            ExpectCtx::RetAnnot => (
                "The value returned here does not match the declared type:".into(),
                format!("This is `{}`, but the type annotation says it should be `{}`.", a, e),
            ),
            ExpectCtx::LetAnnot => (
                "This value does not match its type annotation:".into(),
                format!("This is `{}`, but the annotation says `{}`.", a, e),
            ),
            ExpectCtx::General => ("I ran into a type mismatch here:".into(), format!("This expression is `{}`, but I need it to be `{}`.", a, e)),
        };
        let detail = match fail {
            Fail::Occurs => format!("{}\n\nThat would make an infinite type: a type that contains itself.", detail),
            Fail::Kind(k) => {
                let what = if k & 4 != 0 {
                    "arithmetic operators only work on `int` and `float`"
                } else if k & 8 != 0 {
                    "the `+` operator only works on `int`, `float` and `string`"
                } else if k & 2 != 0 {
                    "this type cannot be compared with `<`, `>` or `compare` (functions are not comparable)"
                } else {
                    "this type does not support equality (functions cannot be compared with `=`)"
                };
                format!("{}\n\nThe problem: {}.", detail, what)
            }
            Fail::Mismatch => detail,
        };
        let mut d = Diagnostic::error("type-mismatch", "Type mismatch", span, head).detail(detail);
        if let Some(h) = conversion_hint(&e, &a) {
            d = d.hint(h);
        }
        self.err(d);
    }
}

pub fn ordinal(n: usize) -> String {
    let n = n + 1;
    match n {
        1 => "1st".into(),
        2 => "2nd".into(),
        3 => "3rd".into(),
        _ => format!("{}th", n),
    }
}

fn conversion_hint(expected: &str, actual: &str) -> Option<String> {
    match (expected, actual) {
        ("int", "float") => Some("Convert with `int x` (truncates the decimals).".into()),
        ("float", "int") => Some("Convert with `float x`.".into()),
        ("string", "int") | ("string", "float") | ("string", "bool") => Some("Convert with `string x`, or use `sprintf` or `$\"...\"`.".into()),
        (e, a) if e == format!("{} option", a) => Some("Wrap the value in `Some`.".into()),
        (e, a) if a == format!("{} option", e) => Some("Unwrap the option with `match` or `Option.defaultValue`.".into()),
        _ => None,
    }
}
