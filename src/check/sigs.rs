//! Phase A: collect type declarations and the annotated public signatures of a file into `Globals`.
use super::env::*;
use super::scope::*;
use super::types::*;
use crate::ast::*;
use crate::diag::Diagnostic;
use crate::span::Span;
use std::collections::hash_map::DefaultHasher;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

pub struct SigResult {
    pub diags: Vec<Diagnostic>,
    pub sig_hash: u64,
    /// Hash of the type declarations only (used to decide whether running state can survive a hot swap).
    pub types_hash: u64,
    /// Full names of the top-level modules/namespaces declared by the file.
    pub containers: Vec<Sym>,
    /// Modules declared in this file that other files may `open` (for dependency tracking).
    pub declared: Vec<Sym>,
}

/// First character of the first segment of a `JsRef::Model` path that lives in a package's JavaScript module
/// (`@<PackageId>/<Stem>`) instead of /_elc/runtime.js.
pub const PACKAGE_MODULE: char = '@';

/// Where a file comes from, which decides what its `jsNative` bindings mean.
#[derive(Clone, Copy, Debug)]
pub enum Origin<'a> {
    /// A model built into elc: bindings are members of the runtime (`$`).
    Builtin,
    /// A model file of a package: bindings are members of its JavaScript module `<PackageId>/<Stem>`.
    Package(&'a str),
    /// A source file: bindings need `[<Emit>]`, `[<Import>]` or `[<Global>]`.
    User,
}

pub fn attr<'a>(attrs: &'a [Attr], name: &str) -> Option<&'a Attr> {
    attrs.iter().find(|a| a.name == name)
}

pub fn has_external_attr(attrs: &[Attr]) -> bool {
    attrs.iter().any(|a| matches!(a.name.as_str(), "Emit" | "Import" | "ImportDefault" | "ImportAll" | "Global")) || component_import(attrs).is_some()
}

/// `[<ReactComponent("Name", "pkg")>]` or `[<ReactComponent(import = "Name", from = "pkg")>]` (Feliz 3 imported component):
/// (selector, path, attribute span). `[<ReactComponent>]` / `[<ReactComponent(true)>]` are not imports (and are ignored).
pub fn component_import(attrs: &[Attr]) -> Option<(String, String, Span)> {
    let a = attr(attrs, "ReactComponent")?;
    let named = |key: &str| {
        a.args.iter().find_map(|e| match &e.kind {
            ExprKind::BinOp(op, l, r) if &**op == "=" => match (&l.kind, &r.kind) {
                (ExprKind::Ident(id), ExprKind::Lit(Lit::Str(s))) if id.parts.len() == 1 && &*id.parts[0].name == key => Some(s.clone()),
                _ => None,
            },
            _ => None,
        })
    };
    if let (Some(sel), Some(path)) = (named("import"), named("from")) {
        return Some((sel, path, a.span));
    }
    match (attr_str(a, 0), attr_str(a, 1)) {
        (Some(sel), Some(path)) if a.args.len() == 2 => Some((sel, path, a.span)),
        _ => None,
    }
}

/// The body Feliz requires for an imported component binding: `React.Imported()`.
fn is_react_imported(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::App(f, args) => {
            let head_ok = match &f.kind {
                ExprKind::Ident(p) => {
                    let parts: Vec<&str> = p.parts.iter().map(|x| &*x.name).collect();
                    parts == ["React", "Imported"] || parts == ["Feliz", "React", "Imported"]
                }
                _ => false,
            };
            head_ok && args.len() == 1 && matches!(args[0].kind, ExprKind::Lit(Lit::Unit))
        }
        ExprKind::Typed(inner, _) => is_react_imported(inner),
        _ => false,
    }
}

const REACT_ELEMENT: &str = "Feliz.ReactElement";

fn is_react_element(t: &Ty) -> bool {
    matches!(&**t, TyK::Con(n, a) if &**n == REACT_ELEMENT && a.is_empty())
}

/// How a component parameter of type `t` is passed to JavaScript (Fable's interop conventions), or why it cannot be.
/// Fable passes an F# list object as is; only as `children` does React treat it like an array, so other list props are
/// rejected (an array means the same thing in both compilers).
fn prop_kind(name: &str, t: &Ty) -> Result<PropKind, String> {
    match &**t {
        TyK::Con(n, a) if &**n == "list" && a.len() == 1 => {
            if name == "children" && is_react_element(&a[0]) {
                Ok(PropKind::ElemList)
            } else {
                Err("a list".into())
            }
        }
        TyK::Con(n, a) if &**n == "option" && a.len() == 1 => Ok(PropKind::OptErase),
        TyK::Fun(_, r) => {
            let mut n = 1u8;
            let mut cur = r.clone();
            while let TyK::Fun(_, r2) = &*cur.clone() {
                n += 1;
                cur = r2.clone();
            }
            if n > 5 {
                Err("a function with more than 5 parameters".into())
            } else if n >= 2 {
                Ok(PropKind::Uncurry(n))
            } else {
                Ok(PropKind::Plain)
            }
        }
        _ => Ok(PropKind::Plain),
    }
}

pub fn attr_str(a: &Attr, idx: usize) -> Option<String> {
    match a.args.get(idx).map(|e| &e.kind) {
        Some(ExprKind::Lit(Lit::Str(s))) => Some(s.clone()),
        _ => None,
    }
}

pub struct SigCtx<'a> {
    pub g: &'a mut Globals,
    pub scope: Scope,
    pub file: u32,
    pub builtin: bool,
    pub diags: Vec<Diagnostic>,
    lines: Vec<String>,
    js_path: Vec<Sym>,
    user_prefix: Vec<Sym>,
    declared: Vec<Sym>,
}

pub fn collect(g: &mut Globals, file_idx: u32, file: &File, origin: Origin, stem: &str) -> SigResult {
    let builtin = !matches!(origin, Origin::User);
    let mut cx = SigCtx {
        g,
        scope: Scope::default(),
        file: file_idx,
        builtin,
        diags: Vec::new(),
        lines: Vec::new(),
        js_path: match origin {
            Origin::Package(module) => vec![format!("{}{}", PACKAGE_MODULE, module).into()],
            _ => Vec::new(),
        },
        user_prefix: Vec::new(),
        declared: Vec::new(),
    };
    let mut containers = Vec::new();
    let mut loose: Vec<&Decl> = Vec::new();
    for d in &file.decls {
        match d {
            Decl::Module(m) => {
                cx.auto_open_check(m);
                let full: Sym = m.name.name.clone();
                cx.ensure_module(&full);
                if builtin && &*full == "FSharpCore" {
                    cx.g.auto_open.push(full.clone());
                } else {
                    // a top-level module may be accessed by its own name from later files
                }
                containers.push(full.clone());
                cx.declared.push(full.clone());
                cx.scope.opens.push(full.clone());
                let push_js = builtin && &*full != "FSharpCore";
                if push_js {
                    cx.js_path.push(full.clone());
                }
                cx.decls(&m.decls, &full);
                if push_js {
                    cx.js_path.pop();
                }
            }
            Decl::Namespace(ns) => {
                let full: Sym = match &ns.name {
                    Some(n) => n.dotted().into(),
                    None => "".into(),
                };
                if !full.is_empty() {
                    cx.ensure_module(&full);
                    // enclosing namespaces are implicitly opened
                    let mut acc = String::new();
                    for part in full.split('.') {
                        if !acc.is_empty() {
                            acc.push('.');
                        }
                        acc.push_str(part);
                        cx.scope.opens.push(acc.as_str().into());
                    }
                    containers.push(full.clone());
                    cx.declared.push(full.clone());
                }
                cx.decls(&ns.decls, &full);
                cx.scope = Scope::default();
            }
            other => loose.push(other),
        }
    }
    if !loose.is_empty() {
        let full: Sym = stem.into();
        cx.ensure_module(&full);
        containers.push(full.clone());
        cx.declared.push(full.clone());
        let decls: Vec<Decl> = loose.into_iter().cloned().collect();
        cx.decls(&decls, &full);
    }
    // imported components are created by the module that declares Feliz's element type
    if let Origin::Package(module) = origin {
        if cx.g.types.get(REACT_ELEMENT).is_some_and(|t| t.file == file_idx) {
            cx.g.component_module = Some(module.into());
        }
    }
    let mut h = DefaultHasher::new();
    cx.lines.hash(&mut h);
    let mut th = DefaultHasher::new();
    for l in &cx.lines {
        if l.starts_with("record ") || l.starts_with("union ") || l.starts_with("alias ") {
            l.hash(&mut th);
        }
    }
    SigResult { diags: cx.diags, sig_hash: h.finish(), types_hash: th.finish(), containers, declared: cx.declared }
}

impl<'a> SigCtx<'a> {
    pub fn ensure_module(&mut self, full: &str) {
        let parts: Vec<&str> = full.split('.').collect();
        let mut acc = String::new();
        for (i, p) in parts.iter().enumerate() {
            let parent = acc.clone();
            if !acc.is_empty() {
                acc.push('.');
            }
            acc.push_str(p);
            let f = self.file;
            let mi = self.g.module_mut(&acc);
            if !mi.files.contains(&f) {
                mi.files.push(f);
            }
            if i == 0 {
                self.g.roots.insert((*p).into(), acc.as_str().into());
            } else {
                self.g.module_mut(&parent).modules.insert((*p).into(), acc.as_str().into());
            }
        }
    }

    /// `[<AutoOpen>]` would have to open the module in every file that opens its parent; elc does not, and
    /// ignoring the attribute would silently change what names mean.
    fn auto_open_check(&mut self, m: &ModuleDecl) {
        if let Some(a) = attr(&m.attrs, "AutoOpen") {
            self.diags.push(
                Diagnostic::error("unsupported", "Not supported in elc", a.span, "`[<AutoOpen>]` is not supported by elc.")
                    .hint(format!("Remove the attribute and `open` the module `{}` where its contents are used.", m.name.name)),
            );
        }
    }

    fn type_full(&self, container: &Sym, short: &Sym) -> Sym {
        if self.builtin && &**container == "FSharpCore" {
            short.clone()
        } else {
            format!("{}.{}", container, short).into()
        }
    }

    fn decls(&mut self, decls: &[Decl], container: &Sym) {
        for d in decls {
            match d {
                Decl::Open(p) => self.open(p),
                Decl::Type(tds) => self.type_group(tds, container),
                Decl::Let(ld, _) => {
                    for b in &ld.bindings {
                        self.binding(b, container);
                    }
                }
                Decl::Module(m) => {
                    self.auto_open_check(m);
                    let full: Sym = format!("{}.{}", container, m.name.name).into();
                    self.ensure_module(&full);
                    self.g.module_mut(container).modules.insert(m.name.name.clone(), full.clone());
                    self.declared.push(full.clone());
                    let saved = self.scope.clone();
                    self.scope.opens.push(full.clone());
                    let pushed_js = !(self.builtin && false);
                    if pushed_js {
                        self.js_path.push(m.name.name.clone());
                        self.user_prefix.push(m.name.name.clone());
                    }
                    self.decls(&m.decls, &full);
                    if pushed_js {
                        self.js_path.pop();
                        self.user_prefix.pop();
                    }
                    self.scope = saved;
                    self.scope.modules.insert(m.name.name.clone(), full);
                }
                Decl::Namespace(_) => {}
                Decl::Do(_) => {}
            }
        }
    }

    fn open(&mut self, p: &LongIdent) {
        let parts: Vec<&str> = p.parts.iter().map(|x| &*x.name).collect();
        // A path can name several namespaces (the root `App` and an `App` below an opened namespace); F# opens
        // all of them. The first candidate is opened last, so it wins when both declare a name.
        let found = self.scope.find_module_paths(self.g, &parts);
        match found.is_empty() {
            false => found.into_iter().rev().for_each(|m| self.scope.open_module(m)),
            true => {
                let mut d = Diagnostic::error(
                    "unknown-module",
                    "Unknown module or namespace",
                    p.span(),
                    format!("I cannot find a module or namespace named `{}`.", p.dotted()),
                );
                if let Some(s) = suggest(&p.dotted(), self.g.roots.keys().map(|s| &**s)) {
                    d = d.hint(format!("Maybe you meant `{}`?", s));
                }
                self.diags.push(d);
            }
        }
    }

    fn dup_check(&mut self, container: &Sym, name: &Ident, what: &str) -> bool {
        if let Some(mi) = self.g.modules.get(container) {
            let dup = match what {
                "type" => mi.types.contains_key(&name.name),
                _ => mi.values.contains_key(&name.name),
            };
            if dup {
                self.diags.push(Diagnostic::error(
                    "duplicate",
                    "Duplicate definition",
                    name.span,
                    format!("`{}` is already defined in this module.", name.name),
                ));
                return true;
            }
        }
        false
    }

    fn type_group(&mut self, tds: &[TypeDecl], container: &Sym) {
        // pre-register names so that recursive groups resolve
        let mut fulls = Vec::new();
        for td in tds {
            if self.dup_check(container, &td.name, "type") {
                fulls.push(self.type_full(container, &td.name.name));
                continue;
            }
            let full = self.type_full(container, &td.name.name);
            self.scope.types.insert(td.name.name.clone(), full.clone());
            self.g.module_mut(container).types.insert(td.name.name.clone(), full.clone());
            fulls.push(full);
        }
        for (td, full) in tds.iter().zip(fulls.iter()) {
            self.type_decl(td, full, container);
        }
    }

    fn type_decl(&mut self, td: &TypeDecl, full: &Sym, container: &Sym) {
        let params: Vec<Sym> = td.params.clone();
        let nparams = params.len();
        let mut diags = Vec::new();
        let kind = match &td.kind {
            TypeKind::Alias(te) => {
                let ty = {
                    let mut cx = TyCtx { g: self.g, scope: &self.scope, diags: &mut diags };
                    cx.resolve(te, &mut TvMode::Fixed(&params))
                };
                self.g.aliases.insert(full.clone(), (nparams, ty.clone()));
                self.lines.push(format!("alias {} = {:?}", full, ty));
                self.diags.extend(diags);
                return;
            }
            TypeKind::Opaque => TypeKindDef::Opaque,
            TypeKind::Record(fields) => {
                let mut fs = Vec::new();
                for f in fields {
                    let ty = {
                        let mut cx = TyCtx { g: self.g, scope: &self.scope, diags: &mut diags };
                        cx.resolve(&f.ty, &mut TvMode::Fixed(&params))
                    };
                    fs.push((f.name.name.clone(), ty));
                }
                TypeKindDef::Record(fs)
            }
            TypeKind::Union(cases) => {
                let mut cs = Vec::new();
                for c in cases {
                    let mut ftys = Vec::new();
                    let mut names = Vec::new();
                    for (n, te) in &c.fields {
                        let ty = {
                            let mut cx = TyCtx { g: self.g, scope: &self.scope, diags: &mut diags };
                            cx.resolve(te, &mut TvMode::Fixed(&params))
                        };
                        ftys.push(ty);
                        names.push(n.clone());
                    }
                    cs.push(CaseDef { name: c.name.name.clone(), fields: ftys, field_names: names });
                }
                TypeKindDef::Union(cs)
            }
            TypeKind::Members(ms) => {
                let mut map: HashMap<Sym, Vec<Arc<MemberSig>>> = HashMap::new();
                for m in ms {
                    if let Some(sig) = self.member(m, td, &mut diags) {
                        map.entry(m.name.name.clone()).or_default().push(Arc::new(sig));
                    }
                }
                TypeKindDef::Members(map)
            }
        };
        self.diags.extend(diags);
        // sig line
        let line = match &kind {
            TypeKindDef::Record(fs) => format!("record {} {}", full, fs.iter().map(|(n, t)| format!("{}:{:?}", n, t)).collect::<Vec<_>>().join(";")),
            TypeKindDef::Union(cs) => format!("union {} {}", full, cs.iter().map(|c| format!("{}({:?})", c.name, c.fields)).collect::<Vec<_>>().join("|")),
            TypeKindDef::Opaque => format!("opaque {}", full),
            TypeKindDef::Members(m) => {
                let mut v: Vec<String> = m.iter().flat_map(|(k, xs)| xs.iter().map(move |x| format!("{}({:?}):{:?} {:?}", k, x.params.iter().map(|p| (&p.ty, p.optional)).collect::<Vec<_>>(), x.ret, x.js))).collect();
                v.sort();
                format!("members {} {}", full, v.join(";"))
            }
        };
        let rqa = attr(&td.attrs, "RequireQualifiedAccess").is_some();
        self.lines.push(if rqa { format!("rqa {}", line) } else { line });
        let def = Arc::new(TypeDef { full: full.clone(), short: td.name.name.clone(), nparams, kind, file: self.file, rqa });
        self.g.types.insert(full.clone(), def.clone());
        // export names
        let mi = self.g.module_mut(container);
        match &def.kind {
            _ if rqa => {}
            TypeKindDef::Union(cases) => {
                for (i, c) in cases.iter().enumerate() {
                    mi.cases.insert(c.name.clone(), (full.clone(), i as u32));
                }
            }
            TypeKindDef::Record(fields) => {
                for (n, _) in fields {
                    mi.labels.insert(n.clone(), full.clone());
                }
            }
            _ => {}
        }
        let short = td.name.name.clone();
        self.scope.add_type_names(self.g, &short, full);
    }

    fn js_ref_from_attrs(&self, attrs: &[Attr], default: JsRef) -> JsRef {
        if let Some(a) = attr(attrs, "Emit") {
            if let Some(t) = attr_str(a, 0) {
                return JsRef::Emit(t);
            }
        }
        if let Some(a) = attr(attrs, "Import") {
            if let (Some(sel), Some(path)) = (attr_str(a, 0), attr_str(a, 1)) {
                return JsRef::Import { selector: sel, path };
            }
        }
        if let Some(a) = attr(attrs, "ImportDefault") {
            if let Some(path) = attr_str(a, 0) {
                return JsRef::Import { selector: "default".into(), path };
            }
        }
        if let Some(a) = attr(attrs, "ImportAll") {
            if let Some(path) = attr_str(a, 0) {
                return JsRef::Import { selector: "*".into(), path };
            }
        }
        if attr(attrs, "Global").is_some() {
            return JsRef::Global(String::new());
        }
        default
    }

    /// Validate an imported component binding and describe its props (problems are reported, and the binding is still
    /// registered so that its call sites do not produce follow-up errors). `params` are (name, type, arg index, element).
    #[allow(clippy::too_many_arguments)]
    fn component_props(&self, name: &Ident, body: Option<&Expr>, ret: &Ty, params: &[(Sym, Ty, u8, Option<u8>)], span: Span, aspan: Span, diags: &mut Vec<Diagnostic>) -> Vec<PropParam> {
        if !body.map_or(false, is_react_imported) {
            diags.push(
                Diagnostic::error("unsupported", "Not supported in elc", body.map_or(span, |b| b.span), format!("The imported component `{}` must have `React.Imported()` as its body.", name.name))
                    .hint("With `[<ReactComponent(\"Name\", \"package\")>]`, calls are replaced by `createElement(Name, props)`, so the body is never run. Feliz uses `= React.Imported()`."),
            );
        }
        if !is_react_element(ret) && !matches!(&**ret, TyK::Err) {
            diags.push(Diagnostic::error("unsupported", "Not supported in elc", span, format!("The imported component `{}` must return `ReactElement`.", name.name)).hint("Annotate it as `... : ReactElement = React.Imported()`."));
        }
        let mut props = Vec::new();
        let spread = params.len() == 1 && matches!(&*params[0].1, TyK::Anon(_));
        for (pname, t, arg, elem) in params {
            let kind = if spread {
                PropKind::Spread
            } else {
                match prop_kind(pname, t) {
                    Ok(k) => k,
                    Err(what) => {
                        diags.push(
                            Diagnostic::error("unsupported", "Not supported in elc", span, format!("The prop `{}` of the imported component `{}` is {}, which has no JavaScript equivalent here.", pname, name.name, what))
                                .hint("Use an array (e.g. `string[]`) for JavaScript props. Only a `children: ReactElement list` prop can be a list."),
                        );
                        PropKind::Plain
                    }
                }
            };
            props.push(PropParam { name: pname.clone(), kind, arg: *arg, elem: *elem });
        }
        let _ = aspan;
        props
    }

    fn member(&mut self, m: &Member, td: &TypeDecl, diags: &mut Vec<Diagnostic>) -> Option<MemberSig> {
        let mut gens: Vec<Sym> = td.params.clone();
        let mut params = Vec::new();
        for p in &m.params {
            let ty = {
                let mut cx = TyCtx { g: self.g, scope: &self.scope, diags };
                cx.resolve(&p.ty, &mut TvMode::Gen(&mut gens))
            };
            params.push(MemberParam { name: p.name.clone(), ty, optional: p.optional });
        }
        let ret = match &m.ret {
            Some(te) => {
                let mut cx = TyCtx { g: self.g, scope: &self.scope, diags };
                cx.resolve(te, &mut TvMode::Gen(&mut gens))
            }
            None => {
                diags.push(
                    Diagnostic::error("missing-annotation", "Missing type annotation", m.name.span, format!("The member `{}` needs a return type annotation.", m.name.name))
                        .hint(format!("Write it like `static member {} (...) : <type> = ...`.", m.name.name)),
                );
                return None;
            }
        };
        if let Some((selector, path, aspan)) = component_import(&m.attrs) {
            let named: Vec<(Sym, Ty, u8, Option<u8>)> = m.params.iter().zip(params.iter()).enumerate().map(|(i, (p, mp))| (p.name.clone(), mp.ty.clone(), i as u8, None)).collect();
            let props = self.component_props(&m.name, m.body.as_ref(), &ret, &named, m.span, aspan, diags);
            return Some(MemberSig {
                name: m.name.name.clone(),
                params,
                ret,
                is_property: m.is_property,
                js: JsRef::Component { selector, path, props: Arc::new(props) },
                low_priority: false,
                ngen: gens.len() as u32,
            });
        }
        let jsname: Sym = attr(&m.attrs, "CompiledName").and_then(|a| attr_str(a, 0)).map(|s| s.into()).unwrap_or_else(|| m.name.name.clone());
        let mut path = self.js_path.clone();
        path.push(td.name.name.clone());
        path.push(jsname);
        let default = if self.builtin {
            JsRef::Model(path)
        } else {
            JsRef::Global(String::new())
        };
        let js = self.js_ref_from_attrs(&m.attrs, default);
        if !self.builtin && matches!(js, JsRef::Global(ref s) if s.is_empty()) && attr(&m.attrs, "Global").is_none() {
            diags.push(
                Diagnostic::error(
                    "unsupported",
                    "Not supported in elc",
                    m.span,
                    format!("The member `{}` does not say which JavaScript value it binds to.", m.name.name),
                )
                .hint("Add `[<Emit(\"...\")>]` or `[<Import(\"name\", \"./module.js\")>]` to it, with `= jsNative` as the body."),
            );
            return None;
        }
        let js = match (js, attr(&m.attrs, "Global")) {
            (JsRef::Global(_), Some(a)) => JsRef::Global(attr_str(a, 0).unwrap_or_else(|| m.name.name.to_string())),
            (j, _) => j,
        };
        Some(MemberSig {
            name: m.name.name.clone(),
            params,
            ret,
            is_property: m.is_property,
            js,
            low_priority: attr(&m.attrs, "LowPriority").is_some(),
            ngen: gens.len() as u32,
        })
    }

    /// Type of a parameter pattern that is fully annotated (`(x: int)`, `()`, `(a: int, b: string)`).
    fn annotated_pat_ty(&mut self, p: &Pat, gens: &mut Vec<Sym>, diags: &mut Vec<Diagnostic>) -> Option<Ty> {
        match &p.kind {
            PatKind::Unit => Some(unit_ty()),
            PatKind::Typed(_, te) => {
                let mut cx = TyCtx { g: self.g, scope: &self.scope, diags };
                Some(cx.resolve(te, &mut TvMode::Gen(gens)))
            }
            PatKind::Tuple(items) => {
                let mut tys = Vec::new();
                for it in items {
                    tys.push(self.annotated_pat_ty(it, gens, diags)?);
                }
                Some(tuple(tys))
            }
            _ => None,
        }
    }

    fn binding(&mut self, b: &Binding, container: &Sym) {
        if b.vis == Vis::Private && !has_external_attr(&b.attrs) {
            return;
        }
        let name = match &b.head {
            BindHead::Fn(id) => id.clone(),
            BindHead::Pat(p) => {
                self.diags.push(
                    Diagnostic::error(
                        "missing-annotation",
                        "Missing type annotation",
                        p.span,
                        "Public top-level bindings must be named and fully annotated; destructuring patterns are not allowed here.",
                    )
                    .hint("Make it `private`, or bind a single name with a type annotation: `let x : int * int = ...`."),
                );
                return;
            }
        };
        if self.dup_check(container, &name, "value") {
            return;
        }
        // annotation rule
        let mut missing = Vec::new();
        let mut gens: Vec<Sym> = b.ty_params.clone();
        let mut ptys = Vec::new();
        let mut diags = Vec::new();
        for p in &b.params {
            match self.annotated_pat_ty(p, &mut gens, &mut diags) {
                Some(ty) => ptys.push(ty),
                None => {
                    missing.push(p.span);
                    ptys.push(err_ty());
                }
            }
        }
        let ret = match &b.ret {
            Some(te) => {
                let mut cx = TyCtx { g: self.g, scope: &self.scope, diags: &mut diags };
                cx.resolve(te, &mut TvMode::Gen(&mut gens))
            }
            None => {
                missing.push(name.span);
                err_ty()
            }
        };
        self.diags.extend(diags);
        if !missing.is_empty() || b.ret.is_none() {
            let mut tmpl = format!("let {}", name.name);
            for p in &b.params {
                match &p.kind {
                    PatKind::Var(id) => tmpl.push_str(&format!(" ({}: ?)", id.name)),
                    PatKind::Typed(..) | PatKind::Unit => tmpl.push_str(&format!(" {}", &"(...)"[..0])),
                    _ => tmpl.push_str(" (? : ?)"),
                }
            }
            let detail = if b.params.is_empty() {
                format!("The public value `{}` needs a type annotation.", name.name)
            } else {
                format!("The public function `{}` needs a complete type signature: every parameter and the return type must be annotated.", name.name)
            };
            let hint = if b.params.is_empty() {
                format!("Write it like `let {} : <type> = ...`.", name.name)
            } else {
                let mut t = format!("let {}", name.name);
                for p in &b.params {
                    match &p.kind {
                        PatKind::Var(id) => t.push_str(&format!(" ({}: <type>)", id.name)),
                        PatKind::Typed(..) => t.push_str(" (...)"),
                        PatKind::Unit => t.push_str(" ()"),
                        _ => t.push_str(" (<pattern>: <type>)"),
                    }
                }
                t.push_str(" : <return type> =");
                format!("Write it like `{}`. (Private functions can leave types out.)", t)
            };
            let _ = tmpl;
            let span = missing.first().copied().unwrap_or(name.span);
            self.diags.push(Diagnostic::error("missing-annotation", "Missing type annotation", span, detail).hint(hint));
            return;
        }
        let ty = funs(&ptys, ret.clone());
        let mut kinds = vec![0u8; gens.len()];
        for (tv, cname) in &b.constraints {
            if let Some(i) = gens.iter().position(|g| g == tv) {
                kinds[i] |= match cname.as_str() {
                    "equality" => K_EQ,
                    "comparison" => K_CMP,
                    "numeric" => K_NUM,
                    _ => 0,
                };
            }
        }
        let default_js = if self.builtin {
            let mut p = self.js_path.clone();
            p.push(name.name.clone());
            JsRef::Model(p)
        } else {
            let mut n = String::new();
            for p in &self.user_prefix {
                n.push_str(&js_ident(p));
                n.push('$');
            }
            n.push_str(&js_ident(&name.name));
            JsRef::User { file: self.file, export: n.into() }
        };
        let js = self.js_ref_from_attrs(&b.attrs, default_js);
        let js = match (js, attr(&b.attrs, "Global")) {
            (JsRef::Global(_), Some(a)) => JsRef::Global(attr_str(a, 0).unwrap_or_else(|| name.name.to_string())),
            (j, _) => j,
        };
        let js = match component_import(&b.attrs) {
            Some((selector, path, aspan)) => {
                let mut named: Vec<(Sym, Ty, u8, Option<u8>)> = Vec::new();
                let mut bad = None;
                for (i, (p, t)) in b.params.iter().zip(ptys.iter()).enumerate() {
                    match (&p.kind, &**t) {
                        (PatKind::Unit, _) => {}
                        (PatKind::Typed(inner, _), _) if matches!(inner.kind, PatKind::Var(_)) => {
                            if let PatKind::Var(id) = &inner.kind {
                                named.push((id.name.clone(), t.clone(), i as u8, None));
                            }
                        }
                        (PatKind::Tuple(items), TyK::Tuple(ts)) => {
                            for (j, (it, et)) in items.iter().zip(ts.iter()).enumerate() {
                                match &it.kind {
                                    PatKind::Typed(inner, _) if matches!(inner.kind, PatKind::Var(_)) => {
                                        if let PatKind::Var(id) = &inner.kind {
                                            named.push((id.name.clone(), et.clone(), i as u8, Some(j as u8)));
                                        }
                                    }
                                    _ => bad = Some(it.span),
                                }
                            }
                        }
                        _ => bad = Some(p.span),
                    }
                }
                if let Some(sp) = bad {
                    self.diags.push(
                        Diagnostic::error("unsupported", "Not supported in elc", sp, "Each parameter of an imported component must be a single named, annotated parameter such as `(value: string)`.")
                            .hint("The parameter names become the prop names of the React component."),
                    );
                    return;
                }
                let mut diags = Vec::new();
                let props = self.component_props(&name, Some(&b.body), &ret, &named, b.span, aspan, &mut diags);
                self.diags.extend(diags);
                JsRef::Component { selector, path, props: Arc::new(props) }
            }
            None => js,
        };
        let scheme = Scheme { kinds, ty };
        let mut pr = Printer::new(None);
        // the JS reference is part of the signature: files that call an external binding compile to its import
        self.lines.push(format!("val {}.{} : {} [{}] {:?} {:?}", container, name.name, pr.show(&scheme.ty), b.params.len(), scheme.kinds, js));
        let info = ValueInfo { scheme, arity: b.params.len() as u8, js };
        self.g.module_mut(container).values.insert(name.name.clone(), Arc::new(info));
    }
}

#[allow(dead_code)]
pub fn unused(_: Span) {}
