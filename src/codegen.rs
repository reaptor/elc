//! JavaScript (ES module) generation from the checked AST.
use crate::ast::*;
use crate::check::env::*;
use crate::check::types::*;
use crate::check::*;
use std::collections::{BTreeMap, HashMap, HashSet};


#[derive(Default)]
struct Block {
    lines: Vec<String>,
}

impl Block {
    fn push(&mut self, s: impl Into<String>) {
        self.lines.push(s.into());
    }
    fn extend(&mut self, other: Block) {
        self.lines.extend(other.lines);
    }
    fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }
    fn render(&self, indent: usize) -> String {
        let pad = "  ".repeat(indent);
        let mut s = String::new();
        for l in &self.lines {
            for sub in l.split('\n') {
                s.push_str(&pad);
                s.push_str(sub);
                s.push('\n');
            }
        }
        s
    }
}

struct Tco {
    self_js: String,
    params: Vec<String>,
    used: bool,
}

#[derive(Clone)]
enum Dest {
    Return,
    Var(String),
    Stmt,
    /// Push the value onto the accumulator array of a list comprehension.
    Comp(String),
}

pub struct Codegen<'a> {
    chk: &'a Checked,
    /// Output id of every user file (`/<id>.js`), see `driver::module_ids`.
    ids: &'a [String],
    base: u32,
    cur_file: u32,
    names: HashMap<BindId, String>,
    used: HashMap<String, u32>,
    local_used: HashSet<String>,
    tmp: u32,
    file_imports: BTreeMap<u32, String>,
    extra_imports: Vec<String>,
    label: u32,
    ce_kinds: Vec<&'static str>,
    tco: Option<Tco>,
    /// Directory of the source file relative to the project root (for resolving `./x.js` imports).
    pub src_dir: String,
    /// npm packages this module imports: (bare specifier, selector); selector `""` = side-effect import.
    pub npm: Vec<(String, String)>,
    /// Stylesheets from npm packages (`importSideEffects "pkg/x.css"`).
    pub npm_css: Vec<String>,
    /// Package modules (`<PackageId>/<Stem>`) this module uses, with their import aliases.
    pub packages: BTreeMap<String, String>,
    /// The package module whose `component` creates imported components (`Globals::component_module`).
    pub component_module: Option<String>,
}

/// `react`, `@scope/pkg/sub`: a package import (resolved from node_modules by the deps step), not a path or URL.
pub fn is_bare_specifier(path: &str) -> bool {
    !(path.is_empty() || path.starts_with('.') || path.starts_with('/') || path.contains(':') || path.contains('\\'))
        && path.split('/').all(|seg| !seg.is_empty() && seg != "." && seg != "..")
}

/// URL of the pre-bundled entry stub of a bare specifier.
pub fn npm_stub_url(spec: &str) -> String {
    format!("/_elc/npm/{}.js", spec)
}

/// Directory, below what is served as /_elc/npm/, that holds the packages' JavaScript (`_pkg/<PackageId>/…`).
pub const PACKAGE_DIR: &str = "_pkg";

/// URL of a package's JavaScript module (`<PackageId>/<Stem>`). It is bundled with the npm packages, so that the
/// two share one React.
pub fn package_module_url(module: &str) -> String {
    format!("/_elc/npm/{}/{}.js", PACKAGE_DIR, module)
}

fn is_trivial(s: &str) -> bool {
    s == "undefined" || s == "null" || s == "true" || s == "false"
        || s.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '$' || c == '.')
        || (s.starts_with('"') && s.ends_with('"') && !s[1..s.len() - 1].contains('"'))
}

fn js_str(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_else(|_| "\"\"".into())
}

fn prop_key(name: &str) -> String {
    if name.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '$') && !name.starts_with(|c: char| c.is_ascii_digit()) {
        name.to_string()
    } else {
        js_str(name)
    }
}

#[derive(PartialEq, Clone, Copy)]
enum Head {
    Int,
    Float,
    Str,
    Bool,
    Char,
    Other,
}

impl<'a> Codegen<'a> {
    pub fn new(chk: &'a Checked, ids: &'a [String], base: u32, cur_file: u32) -> Codegen<'a> {
        Codegen {
            chk,
            ids,
            base,
            cur_file,
            names: HashMap::new(),
            used: RESERVED.iter().map(|s| (s.to_string(), 1)).collect(),
            local_used: HashSet::new(),
            tmp: 0,
            file_imports: BTreeMap::new(),
            extra_imports: Vec::new(),
            label: 0,
            ce_kinds: Vec::new(),
            tco: None,
            src_dir: String::new(),
            npm: Vec::new(),
            npm_css: Vec::new(),
            packages: BTreeMap::new(),
            component_module: None,
        }
    }

    // ------------------------------------------------------------------ helpers
    fn tmp(&mut self) -> String {
        self.tmp += 1;
        format!("$t{}", self.tmp)
    }

    fn fresh_name(&mut self, base: &str) -> String {
        let base: String = base.chars().map(|c| if c.is_alphanumeric() || c == '_' || c == '$' { c } else if c == '\'' { '$' } else { '_' }).collect();
        let mut name = base.clone();
        let mut n = 0;
        while self.used.contains_key(&name) || self.local_used.contains(&name) {
            n += 1;
            name = format!("{}${}", base, n);
        }
        self.local_used.insert(name.clone());
        name
    }

    fn bind_name(&mut self, id: BindId, base: &str) -> String {
        if let Some(n) = self.names.get(&id) {
            return n.clone();
        }
        let n = self.fresh_name(base);
        self.names.insert(id, n.clone());
        n
    }

    fn ty_head(&self, id: NodeId) -> Head {
        let Some(Some(t)) = self.chk.node_ty.get(id as usize) else { return Head::Other };
        let t = self.chk.infer.zonk(t);
        match &*t {
            TyK::Con(n, _) => match &**n {
                "int" => Head::Int,
                "float" => Head::Float,
                "string" => Head::Str,
                "bool" => Head::Bool,
                "char" => Head::Char,
                _ => Head::Other,
            },
            TyK::Var(_) => Head::Int,
            _ => Head::Other,
        }
    }

    fn ty_is_unit(&self, id: NodeId) -> bool {
        match self.chk.node_ty.get(id as usize) {
            Some(Some(t)) => matches!(&*self.chk.infer.zonk(t), TyK::Con(n, a) if &**n == "unit" && a.is_empty()),
            _ => false,
        }
    }

    fn lit(&self, l: &Lit) -> String {
        match l {
            Lit::Unit => "undefined".into(),
            Lit::Bool(b) => b.to_string(),
            Lit::Int(i) => {
                if *i < 0 {
                    format!("({})", i)
                } else {
                    i.to_string()
                }
            }
            Lit::Float(f) => {
                let s = if f.fract() == 0.0 && f.abs() < 1e15 { format!("{}", *f as i64) } else { format!("{}", f) };
                if *f < 0.0 {
                    format!("({})", s)
                } else {
                    s
                }
            }
            Lit::Str(s) => js_str(s),
            Lit::Char(c) => js_str(&c.to_string()),
        }
    }

    fn user_import(&mut self, file: u32) -> String {
        let id = &self.ids[(file - self.base) as usize];
        // an id with a path (`src/Pages/Page`) is not an identifier; the file index keeps the alias unique
        let alias = if id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$') {
            format!("$m_{}", id)
        } else {
            format!("$m_{}_{}", id.chars().map(|c| if c.is_ascii_alphanumeric() || c == '$' { c } else { '_' }).collect::<String>(), file - self.base)
        };
        self.file_imports.entry(file).or_insert_with(|| alias.clone());
        alias
    }

    fn js_ref(&mut self, js: &JsRef) -> String {
        match js {
            JsRef::Model(p) => {
                let (mut out, rest) = match p.first().and_then(|x| x.strip_prefix(crate::check::sigs::PACKAGE_MODULE)) {
                    Some(module) => (self.package_import(module), &p[1..]),
                    None => (String::from("$"), &p[..]),
                };
                for part in rest {
                    if part.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '$') {
                        out.push('.');
                        out.push_str(part);
                    } else {
                        out.push_str(&format!("[{}]", js_str(part)));
                    }
                }
                out
            }
            JsRef::User { file, export } => {
                if *file == self.cur_file {
                    export.to_string()
                } else {
                    format!("{}.{}", self.user_import(*file), export)
                }
            }
            JsRef::Global(n) => n.clone(),
            JsRef::Import { selector, path } | JsRef::Component { selector, path, .. } => self.import_alias(selector, path),
            JsRef::Emit(t) => t.clone(),
        }
    }

    /// Alias of a package's JavaScript module, imported as a namespace.
    fn package_import(&mut self, module: &str) -> String {
        let alias = format!("$p_{}", module.chars().map(|c| if c.is_ascii_alphanumeric() || c == '$' { c } else { '_' }).collect::<String>());
        self.packages.entry(module.to_string()).or_insert(alias).clone()
    }

    /// Hoisted `import { sel as $iN } from "path"` (deduplicated); returns the alias.
    /// A bare package specifier imports the pre-bundled entry stub, whose exports are exactly the selectors used
    /// (`default`, names, and `$all` for the namespace), recorded in `self.npm` for the deps step.
    fn import_alias(&mut self, selector: &str, path: &str) -> String {
        let bare = is_bare_specifier(path);
        let url = if bare { npm_stub_url(path) } else { self.resolve_import_path(path) };
        if bare && !self.npm.iter().any(|(p, s)| p == path && s == selector) {
            self.npm.push((path.to_string(), selector.to_string()));
        }
        let alias = format!("$i{}", self.extra_imports.len());
        let line = match (selector, bare) {
            ("default", _) => format!("import {} from {};", alias, js_str(&url)),
            ("*", false) => format!("import * as {} from {};", alias, js_str(&url)),
            ("*", true) => format!("import {{ $all as {} }} from {};", alias, js_str(&url)),
            (sel, _) => format!("import {{ {} as {} }} from {};", sel, alias, js_str(&url)),
        };
        if let Some(pos) = self.extra_imports.iter().position(|l| *l == line) {
            return format!("$i{}", pos);
        }
        self.extra_imports.push(line);
        alias
    }

    /// `importSideEffects path`: a stylesheet is linked (npm ones by the dev server / build), anything else imported.
    fn side_effect_import(&mut self, path: &str) -> String {
        let bare = is_bare_specifier(path);
        if path.ends_with(".css") {
            if bare {
                if !self.npm_css.iter().any(|p| p == path) {
                    self.npm_css.push(path.to_string());
                }
                return "undefined".into();
            }
            let url = if path.starts_with("./") || path.starts_with("../") { self.resolve_import_path(path) } else { path.to_string() };
            return format!("$.importCss({})", js_str(&url));
        }
        let url = if bare {
            if !self.npm.iter().any(|(p, s)| p == path && s.is_empty()) {
                self.npm.push((path.to_string(), String::new()));
            }
            npm_stub_url(path)
        } else {
            self.resolve_import_path(path)
        };
        let line = format!("import {};", js_str(&url));
        if !self.extra_imports.contains(&line) {
            self.extra_imports.push(line);
        }
        "undefined".into()
    }

    /// `createElement(Imported, {prop: value, ...})` for a `[<ReactComponent("X", "pkg")>]` binding; `vals[i]` is the
    /// generated value of `props[i]` (None = optional argument not given).
    fn component_call(&mut self, js: &JsRef, props: &[PropParam], vals: Vec<Option<String>>) -> String {
        let comp = self.js_ref(js);
        // the binding returns `ReactElement`, so the package that declares it is referenced
        let create = match self.component_module.clone() {
            Some(module) => format!("{}.component", self.package_import(&module)),
            None => "(() => { throw new Error(\"elc: no referenced package declares Feliz.ReactElement\"); })".to_string(),
        };
        if let (Some(p), Some(Some(v))) = (props.first(), vals.first()) {
            if p.kind == PropKind::Spread {
                return format!("{}({}, {})", create, comp, v);
            }
        }
        let mut fields = Vec::new();
        for (p, v) in props.iter().zip(vals) {
            let Some(v) = v else { continue };
            let v = match p.kind {
                PropKind::Plain | PropKind::Spread => v,
                PropKind::ElemList => format!("$.listToArray({})", v),
                PropKind::Uncurry(n) => format!("$.u{}({})", n, v),
                PropKind::OptErase => format!("$.optErase({})", v),
            };
            fields.push(format!("{}: {}", prop_key(&p.name), v));
            // Feliz's compiler plugin passes a `key` prop twice: as React's key and as `$key`
            if &*p.name == "key" {
                fields.push(format!("$key: {}", fields.last().unwrap().split_once(": ").unwrap().1));
            }
        }
        format!("{}({}, {{{}}})", create, comp, fields.join(", "))
    }

    /// `./x.js` / `../x.js` are relative to the source file; they are served from the project root.
    fn resolve_import_path(&self, path: &str) -> String {
        if !(path.starts_with("./") || path.starts_with("../")) {
            return path.to_string();
        }
        let mut parts: Vec<&str> = self.src_dir.split('/').filter(|p| !p.is_empty() && *p != ".").collect();
        for seg in path.split('/') {
            match seg {
                "." | "" => {}
                ".." => {
                    parts.pop();
                }
                s => parts.push(s),
            }
        }
        format!("/{}", parts.join("/"))
    }

    fn curry_wrap(&self, f: String, arity: u8) -> String {
        if arity >= 2 {
            format!("$.c{}({})", arity.min(5), f)
        } else {
            f
        }
    }

    // ------------------------------------------------------------------ entry
    pub fn gen_file(&mut self, file: &File, id: &str) -> String {
        // reserve all top-level names so locals never shadow them
        self.reserve_top_names(&file.decls, &mut Vec::new());
        let mut body = Block::default();
        let mut loose: Vec<&Decl> = Vec::new();
        for d in &file.decls {
            match d {
                Decl::Module(m) => self.decls(&m.decls, &mut Vec::new(), &mut body),
                Decl::Namespace(ns) => self.decls(&ns.decls, &mut Vec::new(), &mut body),
                other => loose.push(other),
            }
        }
        if !loose.is_empty() {
            let v: Vec<Decl> = loose.into_iter().cloned().collect();
            self.decls(&v, &mut Vec::new(), &mut body);
        }
        let mut out = String::new();
        out.push_str(&format!("// {}\nimport * as $ from \"/_elc/runtime.js\";\n", id));
        for (module, alias) in &self.packages {
            out.push_str(&format!("import * as {} from {};\n", alias, js_str(&package_module_url(module))));
        }
        for (f, alias) in &self.file_imports {
            out.push_str(&format!("import * as {} from \"/{}.js\";\n", alias, self.ids[(*f - self.base) as usize]));
        }
        for l in &self.extra_imports {
            out.push_str(l);
            out.push('\n');
        }
        out.push_str(&body.render(0));
        out
    }

    fn reserve_top_names(&mut self, decls: &[Decl], prefix: &mut Vec<Sym>) {
        for d in decls {
            match d {
                Decl::Let(ld, _) => {
                    for b in &ld.bindings {
                        if let BindHead::Fn(n) = &b.head {
                            let full = self.top_name(prefix, &n.name);
                            self.used.insert(full, 1);
                        }
                    }
                }
                Decl::Module(m) => {
                    prefix.push(m.name.name.clone());
                    self.reserve_top_names(&m.decls, prefix);
                    prefix.pop();
                }
                Decl::Namespace(ns) => self.reserve_top_names(&ns.decls, prefix),
                _ => {}
            }
        }
        if prefix.is_empty() {
            for d in decls {
                if let Decl::Module(m) = d {
                    self.reserve_top_names(&m.decls, prefix);
                }
            }
        }
    }

    fn top_name(&self, prefix: &[Sym], name: &str) -> String {
        let mut s = String::new();
        for p in prefix {
            s.push_str(&js_ident(p));
            s.push('$');
        }
        s.push_str(&js_ident(name));
        s
    }

    fn decls(&mut self, decls: &[Decl], prefix: &mut Vec<Sym>, out: &mut Block) {
        for d in decls {
            match d {
                Decl::Let(ld, _) => {
                    for b in &ld.bindings {
                        self.top_binding(b, prefix, out);
                    }
                }
                Decl::Module(m) => {
                    prefix.push(m.name.name.clone());
                    self.decls(&m.decls, prefix, out);
                    prefix.pop();
                }
                Decl::Do(e) => {
                    self.local_used.clear();
                    let mut b = Block::default();
                    self.into(e, &mut b, &Dest::Stmt);
                    out.extend(b);
                }
                _ => {}
            }
        }
    }

    fn is_external(attrs: &[Attr]) -> bool {
        crate::check::sigs::has_external_attr(attrs)
    }

    fn top_binding(&mut self, b: &Binding, prefix: &[Sym], out: &mut Block) {
        if Self::is_external(&b.attrs) {
            return;
        }
        self.local_used.clear();
        let export = if b.vis != Vis::Private { "export " } else { "" };
        match &b.head {
            BindHead::Fn(n) => {
                let name = self.top_name(prefix, &n.name);
                if !b.params.is_empty() {
                    let f = self.function(&name, &b.params, &b.body, None);
                    out.push(format!("{}{}", export, f));
                } else {
                    let mut blk = Block::default();
                    let v = self.expr(&b.body, &mut blk);
                    out.extend(blk);
                    out.push(format!("{}const {} = {};", export, name, v));
                }
            }
            BindHead::Pat(p) => {
                let mut blk = Block::default();
                let v = self.expr(&b.body, &mut blk);
                out.extend(blk);
                let t = self.tmp();
                out.push(format!("const {} = {};", t, v));
                self.destructure(p, &t, out);
                // module-level names stay reserved for the rest of the file
                let names: Vec<String> = self.local_used.iter().cloned().collect();
                for n in names {
                    self.used.insert(n, 1);
                }
            }
        }
    }

    // ------------------------------------------------------------------ functions
    /// `function name(params) { body }`
    fn function(&mut self, name: &str, params: &[Pat], body: &Expr, self_id: Option<BindId>) -> String {
        let _ = self_id;
        let mut pnames = Vec::new();
        let mut pre = Block::default();
        for (i, p) in params.iter().enumerate() {
            pnames.push(self.param_name(p, i, &mut pre));
        }
        let simple_params = pre.is_empty();
        let saved = self.tco.take();
        let can_tco = simple_params && !params.is_empty() && !contains_closure(body);
        if can_tco {
            self.tco = Some(Tco { self_js: name.to_string(), params: pnames.clone(), used: false });
        }
        let mut blk = pre;
        self.into(body, &mut blk, &Dest::Return);
        let used = self.tco.as_ref().map_or(false, |t| t.used);
        self.tco = saved;
        if used {
            format!("function {}({}) {{\n  $tco: while (true) {{\n{}  }}\n}}", name, pnames.join(", "), blk.render(2))
        } else {
            format!("function {}({}) {{\n{}}}", name, pnames.join(", "), blk.render(1))
        }
    }

    /// Self-recursive call in tail position becomes a jump back to the top of the function.
    fn try_tail_call(&mut self, e: &Expr, b: &mut Block) -> bool {
        let (f, args) = match &e.kind {
            ExprKind::App(f, args) => (f, args),
            _ => return false,
        };
        let Some(tco) = &self.tco else { return false };
        let ExprKind::Ident(path) = &f.kind else { return false };
        if path.parts.len() != 1 || self.chk.calls.contains_key(&e.id) {
            return false;
        }
        let Some(entry) = self.chk.res.get(&f.id).cloned() else { return false };
        let callee_js = match &entry.res {
            Res::Top { prefix, name, arity } if *arity as usize == args.len() => self.top_name(prefix, name),
            Res::Local { id, arity } if *arity as usize == args.len() => match self.names.get(id) {
                Some(n) => n.clone(),
                None => return false,
            },
            _ => return false,
        };
        if callee_js != tco.self_js || tco.params.len() != args.len() {
            return false;
        }
        let params = tco.params.clone();
        let refs: Vec<&Expr> = args.iter().collect();
        let vs = self.exprs(&refs, b);
        if params.len() == 1 {
            b.push(format!("{} = {};", params[0], vs[0]));
        } else {
            let temps: Vec<String> = vs.iter().map(|_| self.tmp()).collect();
            for (t, v) in temps.iter().zip(vs.iter()) {
                b.push(format!("const {} = {};", t, v));
            }
            for (p, t) in params.iter().zip(temps.iter()) {
                b.push(format!("{} = {};", p, t));
            }
        }
        b.push("continue $tco;");
        if let Some(t) = self.tco.as_mut() {
            t.used = true;
        }
        true
    }

    fn param_name(&mut self, p: &Pat, idx: usize, pre: &mut Block) -> String {
        match &p.kind {
            PatKind::Var(id) => {
                let bid = self.chk.pat_binds[&p.id];
                self.bind_name(bid, &id.name)
            }
            PatKind::Typed(inner, _) => self.param_name(inner, idx, pre),
            PatKind::Wild | PatKind::Unit => self.fresh_name("$u"),
            _ => {
                let n = self.fresh_name(&format!("$p{}", idx));
                self.destructure(p, &n, pre);
                n
            }
        }
    }

    fn lambda(&mut self, pats: &[Pat], body: &Expr) -> String {
        let mut names = Vec::new();
        let mut pre = Block::default();
        for (i, p) in pats.iter().enumerate() {
            names.push(self.param_name(p, i, &mut pre));
        }
        let mut blk = pre;
        let simple_body = {
            let mut sub = Block::default();
            let v = self.expr(body, &mut sub);
            if sub.is_empty() && blk.is_empty() {
                Some(v)
            } else {
                // regenerate through statements so temporaries are scoped inside the function
                None
            }
        };
        let body_js = match simple_body {
            Some(v) => {
                if v.starts_with('{') {
                    format!("({})", v)
                } else {
                    v
                }
            }
            None => {
                self.into(body, &mut blk, &Dest::Return);
                format!("{{\n{}}}", blk.render(1))
            }
        };
        let mut s = String::new();
        let n = names.len();
        for (i, nm) in names.iter().enumerate() {
            s.push_str(&format!("({}) => ", nm));
            let _ = i;
        }
        let _ = n;
        s.push_str(&body_js);
        // wrap so curried chain parses as arrow chain
        format!("({})", s)
    }

    // ------------------------------------------------------------------ patterns
    fn destructure(&mut self, p: &Pat, acc: &str, out: &mut Block) {
        let mut pc = PatCode::default();
        self.pat(p, acc, &mut pc);
        for d in &pc.decls {
            out.push(d.clone());
        }
        for (n, a) in &pc.binds {
            out.push(format!("const {} = {};", n, a));
        }
    }

    fn pat(&mut self, p: &Pat, acc: &str, pc: &mut PatCode) {
        match &p.kind {
            PatKind::Wild | PatKind::Unit => {}
            PatKind::Var(id) => {
                let bid = self.chk.pat_binds[&p.id];
                let n = self.bind_name(bid, &id.name);
                pc.binds.push((n, acc.to_string()));
            }
            PatKind::Lit(l) => {
                let v = self.lit(l);
                pc.tests.push(format!("{} === {}", acc, v));
            }
            PatKind::Tuple(ps) => {
                for (i, sp) in ps.iter().enumerate() {
                    self.pat(sp, &format!("{}[{}]", acc, i), pc);
                }
            }
            PatKind::List(ps) => {
                let mut cur = acc.to_string();
                for sp in ps {
                    pc.tests.push(format!("{} !== null", cur));
                    self.pat(sp, &format!("{}.h", cur), pc);
                    cur = format!("{}.t", cur);
                }
                pc.tests.push(format!("{} === null", cur));
            }
            PatKind::Array(ps) => {
                pc.tests.push(format!("{}.length === {}", acc, ps.len()));
                for (i, sp) in ps.iter().enumerate() {
                    self.pat(sp, &format!("{}[{}]", acc, i), pc);
                }
            }
            PatKind::Cons(h, t) => {
                pc.tests.push(format!("{} !== null", acc));
                self.pat(h, &format!("{}.h", acc), pc);
                self.pat(t, &format!("{}.t", acc), pc);
            }
            PatKind::Ctor(_, args) => {
                let Some(ResEntry { res: Res::Case { ty: _, idx, nfields }, .. }) = self.chk.res.get(&p.id).cloned() else { return };
                pc.tests.push(format!("{}.$ === {}", acc, idx));
                let k = nfields;
                let sub: Vec<Option<&Pat>> = if args.len() == k {
                    args.iter().map(Some).collect()
                } else if args.len() == 1 && k > 1 {
                    match &args[0].kind {
                        PatKind::Tuple(items) if items.len() == k => items.iter().map(Some).collect(),
                        _ => vec![None; k],
                    }
                } else {
                    vec![None; k]
                };
                for (i, sp) in sub.iter().enumerate() {
                    if let Some(sp) = sp {
                        self.pat(sp, &format!("{}._{}", acc, i), pc);
                    }
                }
            }
            PatKind::Record(fields) => {
                for (f, sp) in fields {
                    let n = &f.parts.last().unwrap().name;
                    self.pat(sp, &format!("{}.{}", acc, prop_key(n)), pc);
                }
            }
            PatKind::Or(a, b) => {
                let mut pa = PatCode::default();
                let mut pb = PatCode::default();
                self.pat(a, acc, &mut pa);
                self.pat(b, acc, &mut pb);
                if pa.binds.is_empty() && pb.binds.is_empty() {
                    let ta = pa.test_expr();
                    let tb = pb.test_expr();
                    pc.tests.push(match (ta, tb) {
                        (Some(x), Some(y)) => format!("(({}) || ({}))", x, y),
                        _ => "true".into(),
                    });
                } else {
                    // bindings on both sides: declare the variables and assign in the test expression
                    let names: Vec<String> = pa.binds.iter().map(|(n, _)| n.clone()).collect();
                    pc.decls.push(format!("let {};", names.join(", ")));
                    pc.decls.extend(pa.decls.clone());
                    pc.decls.extend(pb.decls.clone());
                    let alt = |x: &PatCode| -> String {
                        let assigns: Vec<String> = x.binds.iter().map(|(n, a)| format!("{} = {}", n, a)).collect();
                        let mut parts = Vec::new();
                        if let Some(t) = x.test_expr() {
                            parts.push(format!("({})", t));
                        }
                        parts.push(format!("({}, true)", assigns.join(", ")));
                        format!("({})", parts.join(" && "))
                    };
                    pc.tests.push(format!("({} || {})", alt(&pa), alt(&pb)));
                }
            }
            PatKind::As(inner, id) => {
                self.pat(inner, acc, pc);
                let bid = self.chk.pat_binds[&p.id];
                let n = self.bind_name(bid, &id.name);
                pc.binds.push((n, acc.to_string()));
            }
            PatKind::Typed(inner, _) => self.pat(inner, acc, pc),
        }
    }

    // ------------------------------------------------------------------ statements
    fn finish(&mut self, v: String, b: &mut Block, dest: &Dest) {
        match dest {
            Dest::Return => b.push(format!("return {};", v)),
            Dest::Var(n) => b.push(format!("{} = {};", n, v)),
            Dest::Comp(acc) => b.push(format!("{}.push({});", acc, v)),
            Dest::Stmt => {
                if !is_trivial(&v) {
                    b.push(format!("{};", if v.starts_with('{') || v.starts_with("function") { format!("({})", v) } else { v }));
                }
            }
        }
    }

    fn let_bindings(&mut self, ld: &LetDecl, b: &mut Block) {
        for bd in &ld.bindings {
            match &bd.head {
                BindHead::Fn(n) => {
                    let id = self.chk.let_binds[&bd.id];
                    let name = self.bind_name(id, &n.name);
                    if Self::is_external(&bd.attrs) {
                        continue;
                    }
                    if !bd.params.is_empty() {
                        let f = self.function(&name, &bd.params, &bd.body, Some(id));
                        b.push(f);
                    } else {
                        let v = self.expr(&bd.body, b);
                        b.push(format!("const {} = {};", name, v));
                    }
                }
                BindHead::Pat(p) => {
                    let v = self.expr(&bd.body, b);
                    let t = if is_trivial(&v) && !v.contains('.') { v } else {
                        let t = self.tmp();
                        b.push(format!("const {} = {};", t, v));
                        t
                    };
                    self.destructure(p, &t, b);
                }
            }
        }
    }

    fn into(&mut self, e: &Expr, b: &mut Block, dest: &Dest) {
        match &e.kind {
            ExprKind::Let(ld, body) => {
                self.let_bindings(ld, b);
                self.into(body, b, dest);
            }
            ExprKind::Seq(items) => {
                for (i, it) in items.iter().enumerate() {
                    if i + 1 == items.len() || matches!(dest, Dest::Comp(_)) {
                        self.into(it, b, dest);
                    } else {
                        self.into(it, b, &Dest::Stmt);
                    }
                }
            }
            ExprKind::Yield(x) => {
                let v = self.expr(x, b);
                self.finish(v, b, dest);
            }
            ExprKind::Lit(Lit::Unit) if matches!(dest, Dest::Comp(_)) => {}
            ExprKind::YieldBang(x) => {
                let v = self.expr(x, b);
                if let Dest::Comp(acc) = dest {
                    b.push(format!("{}.push(...$.listToArray({}));", acc, v));
                }
            }
            ExprKind::If(c, t, el) => {
                let cond = self.expr(c, b);
                let mut tb = Block::default();
                self.into(t, &mut tb, dest);
                let mut s = format!("if ({}) {{\n{}}}", cond, tb.render(1));
                match el {
                    Some(el) => {
                        let mut eb = Block::default();
                        self.into(el, &mut eb, dest);
                        s.push_str(&format!(" else {{\n{}}}", eb.render(1)));
                    }
                    None => {
                        if let Dest::Return = dest {
                            // `if` without else in tail position yields unit
                            s.push_str("\nreturn undefined;");
                        } else if let Dest::Var(n) = dest {
                            s.push_str(&format!(" else {{\n  {} = undefined;\n}}", n));
                        }
                    }
                }
                b.push(s);
            }
            ExprKind::Match(scrut, arms) => {
                let sv = self.expr(scrut, b);
                let s = if is_trivial(&sv) && !sv.contains('.') {
                    sv
                } else {
                    let t = self.tmp();
                    b.push(format!("const {} = {};", t, sv));
                    t
                };
                self.arms(&s, arms, b, dest);
            }
            ExprKind::Function(_) => {
                // as a value this is a lambda; `into` only reaches here when value-producing
                let v = self.expr(e, b);
                self.finish(v, b, dest);
            }
            ExprKind::Try(body, arms) => {
                let (dv, post) = self.dest_var(dest, b);
                let mut tb = Block::default();
                self.into(body, &mut tb, &dv);
                let ev = self.fresh_name("$e");
                let mut cb = Block::default();
                self.arms_catch(&ev, arms, &mut cb, &dv);
                b.push(format!("try {{\n{}}} catch ({}) {{\n{}}}", tb.render(1), ev, cb.render(1)));
                post(b);
            }
            ExprKind::TryFinally(body, fin) => {
                let mut tb = Block::default();
                self.into(body, &mut tb, dest);
                let mut fb = Block::default();
                self.into(fin, &mut fb, &Dest::Stmt);
                b.push(format!("try {{\n{}}} finally {{\n{}}}", tb.render(1), fb.render(1)));
            }
            ExprKind::For(pat, seq, body) => {
                let sv = self.expr(seq, b);
                let is_list = self.seq_is_list(seq.id);
                let mut lb = Block::default();
                let item = if is_list { "$c.h".to_string() } else { self.fresh_name("$i") };
                let c = self.fresh_name("$c");
                if is_list {
                    self.destructure(pat, &format!("{}.h", c), &mut lb);
                } else {
                    self.destructure(pat, &item, &mut lb);
                }
                let body_dest = if matches!(dest, Dest::Comp(_)) { dest.clone() } else { Dest::Stmt };
                self.into(body, &mut lb, &body_dest);
                if is_list {
                    b.push(format!("for (let {c} = {sv}; {c} !== null; {c} = {c}.t) {{\n{}}}", lb.render(1), c = c, sv = sv));
                } else {
                    b.push(format!("for (const {} of {}) {{\n{}}}", item, sv, lb.render(1)));
                }
                if let Dest::Return = dest {
                    b.push("return undefined;");
                } else if let Dest::Var(n) = dest {
                    b.push(format!("{} = undefined;", n));
                }
            }
            ExprKind::LetBang(p, rhs, body) => {
                let r = self.expr(rhs, b);
                let awaited = self.await_expr(&r);
                match &p.kind {
                    PatKind::Var(_) | PatKind::Typed(..) if matches!(&p.kind, PatKind::Var(_)) => {
                        let n = self.param_name(p, 0, b);
                        b.push(format!("const {} = {};", n, awaited));
                    }
                    PatKind::Wild | PatKind::Unit => b.push(format!("{};", awaited)),
                    _ => {
                        let t = self.tmp();
                        b.push(format!("const {} = {};", t, awaited));
                        self.destructure(p, &t, b);
                    }
                }
                self.into(body, b, dest);
            }
            ExprKind::DoBang(rhs, rest) => {
                let r = self.expr(rhs, b);
                let awaited = self.await_expr(&r);
                b.push(format!("{};", awaited));
                match rest {
                    Some(r) => self.into(r, b, dest),
                    None => self.finish("undefined".into(), b, dest),
                }
            }
            ExprKind::Return(x) => {
                let v = self.expr(x, b);
                self.finish(v, b, dest);
            }
            ExprKind::ReturnBang(x) => {
                let v = self.expr(x, b);
                let a = self.await_expr(&v);
                self.finish(a, b, dest);
            }
            _ => {
                if matches!(dest, Dest::Return) && self.try_tail_call(e, b) {
                    return;
                }
                let v = self.expr(e, b);
                self.finish(v, b, dest);
            }
        }
    }

    fn await_expr(&self, v: &str) -> String {
        if self.ce_kinds.last() == Some(&"async") {
            format!("(await {}())", if is_trivial(v) { v.to_string() } else { format!("({})", v) })
        } else {
            format!("(await {})", v)
        }
    }

    fn seq_is_list(&self, id: NodeId) -> bool {
        match self.chk.node_ty.get(id as usize) {
            Some(Some(t)) => matches!(&*self.chk.infer.zonk(t), TyK::Con(n, _) if &**n == "list"),
            _ => true,
        }
    }

    /// For statement-forms that need a variable destination (try/catch): returns dest usable in both branches.
    fn dest_var(&mut self, dest: &Dest, b: &mut Block) -> (Dest, Box<dyn Fn(&mut Block)>) {
        let _ = b;
        (dest.clone(), Box::new(|_b: &mut Block| {}))
    }

    fn arms(&mut self, scrut: &str, arms: &[Arm], b: &mut Block, dest: &Dest) {
        let use_label = !matches!(dest, Dest::Return);
        let label = if use_label {
            self.label += 1;
            Some(format!("$m{}", self.label))
        } else {
            None
        };
        let mut inner = Block::default();
        let mut irrefutable = false;
        for arm in arms {
            let mut pc = PatCode::default();
            self.pat(&arm.pat, scrut, &mut pc);
            for d in &pc.decls {
                inner.push(d.clone());
            }
            let test = pc.test_expr();
            let mut ab = Block::default();
            for (n, a) in &pc.binds {
                ab.push(format!("const {} = {};", n, a));
            }
            let has_guard = arm.guard.is_some();
            if let Some(g) = &arm.guard {
                let gv = self.expr(g, &mut ab);
                let mut body = Block::default();
                self.into(&arm.body, &mut body, dest);
                if let Some(l) = &label {
                    body.push(format!("break {};", l));
                }
                ab.push(format!("if ({}) {{\n{}}}", gv, body.render(1)));
            } else {
                self.into(&arm.body, &mut ab, dest);
                if let Some(l) = &label {
                    ab.push(format!("break {};", l));
                }
            }
            match test {
                Some(t) => inner.push(format!("if ({}) {{\n{}}}", t, ab.render(1))),
                None => {
                    if !has_guard {
                        inner.push(format!("{{\n{}}}", ab.render(1)));
                        irrefutable = true;
                        break;
                    } else {
                        inner.push(format!("{{\n{}}}", ab.render(1)));
                    }
                }
            }
        }
        if !irrefutable {
            inner.push("throw $.matchFail();");
        }
        match label {
            Some(l) => b.push(format!("{}: {{\n{}}}", l, inner.render(1))),
            None => b.extend(inner),
        }
    }

    fn arms_catch(&mut self, ex: &str, arms: &[Arm], b: &mut Block, dest: &Dest) {
        let label = match dest {
            Dest::Return => None,
            _ => {
                self.label += 1;
                Some(format!("$m{}", self.label))
            }
        };
        let mut inner = Block::default();
        let mut irrefutable = false;
        for arm in arms {
            let mut pc = PatCode::default();
            self.pat(&arm.pat, ex, &mut pc);
            let test = pc.test_expr();
            let mut ab = Block::default();
            for (n, a) in &pc.binds {
                ab.push(format!("const {} = {};", n, a));
            }
            self.into(&arm.body, &mut ab, dest);
            if let Some(l) = &label {
                ab.push(format!("break {};", l));
            }
            match test {
                Some(t) => inner.push(format!("if ({}) {{\n{}}}", t, ab.render(1))),
                None => {
                    inner.push(format!("{{\n{}}}", ab.render(1)));
                    irrefutable = true;
                    break;
                }
            }
        }
        if !irrefutable {
            inner.push(format!("throw {};", ex));
        }
        match label {
            Some(l) => b.push(format!("{}: {{\n{}}}", l, inner.render(1))),
            None => b.extend(inner),
        }
    }

    // ------------------------------------------------------------------ expressions
    fn exprs(&mut self, es: &[&Expr], b: &mut Block) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for e in es {
            let mut sub = Block::default();
            let s = self.expr(e, &mut sub);
            if !sub.is_empty() {
                for o in out.iter_mut() {
                    if !is_trivial(o) {
                        let t = self.tmp();
                        b.push(format!("const {} = {};", t, o));
                        *o = t;
                    }
                }
                b.extend(sub);
            }
            out.push(s);
        }
        out
    }

    fn via_temp(&mut self, e: &Expr, b: &mut Block) -> String {
        let t = self.tmp();
        b.push(format!("let {};", t));
        self.into(e, b, &Dest::Var(t.clone()));
        t
    }

    fn expr(&mut self, e: &Expr, b: &mut Block) -> String {
        match &e.kind {
            ExprKind::Lit(l) => self.lit(l),
            ExprKind::Ident(path) => self.ident(e, path, b),
            ExprKind::TypeApp(inner, _) => self.expr(inner, b),
            ExprKind::OpSection(op) => self.op_section(e, op),
            ExprKind::App(f, args) => self.app(e, f, args, b),
            ExprKind::Lambda(pats, body) => self.lambda(pats, body),
            ExprKind::Function(arms) => {
                let p = self.fresh_name("$f");
                let mut blk = Block::default();
                self.arms(&p, arms, &mut blk, &Dest::Return);
                format!("(({}) => {{\n{}}})", p, blk.render(1))
            }
            ExprKind::Let(..) | ExprKind::Match(..) | ExprKind::Try(..) | ExprKind::TryFinally(..) | ExprKind::For(..) => self.via_temp(e, b),
            ExprKind::Seq(items) => {
                for (i, it) in items.iter().enumerate() {
                    if i + 1 == items.len() {
                        return self.expr(it, b);
                    }
                    self.into(it, b, &Dest::Stmt);
                }
                "undefined".into()
            }
            ExprKind::If(c, t, el) => {
                let cond = self.expr(c, b);
                if let Some(el) = el {
                    let mut tb = Block::default();
                    let tv = self.expr(t, &mut tb);
                    let mut eb = Block::default();
                    let ev = self.expr(el, &mut eb);
                    if tb.is_empty() && eb.is_empty() {
                        let wrap = |s: String| if s.contains(',') && !s.starts_with('(') { format!("({})", s) } else { s };
                        return format!("({} ? {} : {})", cond, wrap(tv), wrap(ev));
                    }
                }
                let tmp = self.tmp();
                b.push(format!("let {};", tmp));
                // regenerate as statement (cond already evaluated: bind it)
                let cv = if is_trivial(&cond) { cond } else {
                    let c2 = self.tmp();
                    b.push(format!("const {} = {};", c2, cond));
                    c2
                };
                let mut tb = Block::default();
                self.into(t, &mut tb, &Dest::Var(tmp.clone()));
                let mut s = format!("if ({}) {{\n{}}}", cv, tb.render(1));
                match el {
                    Some(el) => {
                        let mut eb = Block::default();
                        self.into(el, &mut eb, &Dest::Var(tmp.clone()));
                        s.push_str(&format!(" else {{\n{}}}", eb.render(1)));
                    }
                    None => {}
                }
                b.push(s);
                tmp
            }
            ExprKind::Tuple(items) => {
                let refs: Vec<&Expr> = items.iter().collect();
                let vs = self.exprs(&refs, b);
                format!("[{}]", vs.join(", "))
            }
            ExprKind::List(items) => {
                if let [Expr { kind: ExprKind::Range(a, z), .. }] = items.as_slice() {
                    let vs = self.exprs(&[a, z], b);
                    return format!("$.range({}, {})", vs[0], vs[1]);
                }
                if items.is_empty() {
                    return "null".into();
                }
                let refs: Vec<&Expr> = items.iter().collect();
                let vs = self.exprs(&refs, b);
                format!("$.listOfArray([{}])", vs.join(", "))
            }
            ExprKind::Array(items) => {
                if let [Expr { kind: ExprKind::Range(a, z), .. }] = items.as_slice() {
                    let vs = self.exprs(&[a, z], b);
                    return format!("$.listToArray($.range({}, {}))", vs[0], vs[1]);
                }
                let refs: Vec<&Expr> = items.iter().collect();
                let vs = self.exprs(&refs, b);
                format!("[{}]", vs.join(", "))
            }
            ExprKind::Range(a, z) => {
                let vs = self.exprs(&[a, z], b);
                format!("$.range({}, {})", vs[0], vs[1])
            }
            ExprKind::Comp(is_arr, body) => {
                let acc = self.fresh_name("$acc");
                let mut blk = Block::default();
                blk.push(format!("const {} = [];", acc));
                self.into(body, &mut blk, &Dest::Comp(acc.clone()));
                blk.push(if *is_arr { format!("return {};", acc) } else { format!("return $.listOfArray({});", acc) });
                format!("(() => {{\n{}}})()", blk.render(1))
            }
            ExprKind::Yield(_) | ExprKind::YieldBang(_) => "undefined".into(),
            ExprKind::Record(fields) => {
                let refs: Vec<&Expr> = fields.iter().map(|f| &f.value).collect();
                let vs = self.exprs(&refs, b);
                let parts: Vec<String> = fields.iter().zip(vs).map(|(f, v)| format!("{}: {}", prop_key(&f.name.parts.last().unwrap().name), v)).collect();
                format!("{{{}}}", parts.join(", "))
            }
            ExprKind::RecordWith(base, fields) => {
                let mut refs: Vec<&Expr> = vec![&**base];
                refs.extend(fields.iter().map(|f| &f.value));
                let vs = self.exprs(&refs, b);
                let parts: Vec<String> = fields.iter().zip(vs.iter().skip(1)).map(|(f, v)| format!("{}: {}", prop_key(&f.name.parts.last().unwrap().name), v)).collect();
                format!("{{...{}, {}}}", vs[0], parts.join(", "))
            }
            ExprKind::AnonRecord(fields) => {
                let refs: Vec<&Expr> = fields.iter().map(|(_, v)| v).collect();
                let vs = self.exprs(&refs, b);
                let parts: Vec<String> = fields.iter().zip(vs).map(|((n, _), v)| format!("{}: {}", prop_key(&n.name), v)).collect();
                format!("{{{}}}", parts.join(", "))
            }
            ExprKind::Field(inner, id) => {
                let v = self.expr(inner, b);
                if let Some(im) = self.chk.inst.get(&(e.id, 0)) {
                    return im.template.replace("$0", &v);
                }
                format!("{}.{}", v, prop_key(&id.name))
            }
            ExprKind::Index(inner, idx) => {
                let vs = self.exprs(&[inner, idx], b);
                if self.is_map_ty(inner.id) {
                    format!("$.Map.find({}, {})", vs[1], vs[0])
                } else if self.seq_is_list(inner.id) && self.is_list_ty(inner.id) {
                    format!("$.List.item({}, {})", vs[1], vs[0])
                } else {
                    format!("{}[{}]", vs[0], vs[1])
                }
            }
            ExprKind::BinOp(op, l, r) => self.binop(e, op, l, r, b),
            ExprKind::UnOp(op, inner) => {
                let v = self.expr(inner, b);
                if &**op == "!!" {
                    return v;
                }
                match self.ty_head(e.id) {
                    Head::Int if &**op == "-" => format!("(-{} | 0)", v),
                    _ if &**op == "-" => format!("(-{})", v),
                    _ => v,
                }
            }
            ExprKind::Typed(inner, _) => self.expr(inner, b),
            ExprKind::Interp(parts) => {
                let mut s = String::from("`");
                for p in parts {
                    match p {
                        InterpPartAst::Lit(l) => {
                            for c in l.chars() {
                                match c {
                                    '`' => s.push_str("\\`"),
                                    '\\' => s.push_str("\\\\"),
                                    '$' => s.push_str("\\$"),
                                    '\n' => s.push_str("\\n"),
                                    c => s.push(c),
                                }
                            }
                        }
                        InterpPartAst::Expr(x) => {
                            let v = self.expr(x, b);
                            if self.ty_head(x.id) == Head::Str {
                                s.push_str(&format!("${{{}}}", v));
                            } else {
                                s.push_str(&format!("${{$.string({})}}", v));
                            }
                        }
                    }
                }
                s.push('`');
                s
            }
            ExprKind::Ce(builder, body) => {
                let kind: &'static str = match &**builder {
                    "async" => "async",
                    "task" => "task",
                    _ => "promise",
                };
                self.ce_kinds.push(kind);
                let mut blk = Block::default();
                self.into(body, &mut blk, &Dest::Return);
                self.ce_kinds.pop();
                let f = format!("async () => {{\n{}}}", blk.render(1));
                if kind == "async" {
                    format!("$.asyncCold({})", f)
                } else {
                    format!("({})()", f)
                }
            }
            ExprKind::LetBang(..) | ExprKind::DoBang(..) | ExprKind::Return(_) | ExprKind::ReturnBang(_) | ExprKind::Unsupported => "undefined".into(),
        }
    }

    fn is_map_ty(&self, id: NodeId) -> bool {
        match self.chk.node_ty.get(id as usize) {
            Some(Some(t)) => matches!(&*self.chk.infer.zonk(t), TyK::Con(n, _) if &**n == "Map"),
            _ => false,
        }
    }

    fn is_list_ty(&self, id: NodeId) -> bool {
        match self.chk.node_ty.get(id as usize) {
            Some(Some(t)) => matches!(&*self.chk.infer.zonk(t), TyK::Con(n, _) if &**n == "list"),
            _ => false,
        }
    }

    fn head_ops(&self, head: Head, op: &str, a: &str, b: &str) -> String {
        match (head, op) {
            (Head::Int, "+") => format!("({} + {} | 0)", a, b),
            (Head::Int, "-") => format!("({} - {} | 0)", a, b),
            (Head::Int, "*") => format!("$.imul({}, {})", a, b),
            (Head::Int, "/") => format!("$.idiv({}, {})", a, b),
            (Head::Int, "%") => format!("$.imod({}, {})", a, b),
            (_, "+") | (_, "-") | (_, "*") | (_, "/") | (_, "%") => format!("({} {} {})", a, op, b),
            _ => format!("({} {} {})", a, op, b),
        }
    }

    fn binop(&mut self, e: &Expr, op: &str, l: &Expr, r: &Expr, b: &mut Block) -> String {
        match op {
            "|>" | "<|" => {
                let (f, x) = if op == "|>" { (r, l) } else { (l, r) };
                let rhs_pure = match &f.kind {
                    ExprKind::App(g, args) => pure_expr(g) && args.iter().all(pure_expr),
                    _ => pure_expr(f),
                };
                // evaluate the piped value first
                let xv = self.expr(x, b);
                let xv = if is_trivial(&xv) || rhs_pure {
                    xv
                } else {
                    let t = self.tmp();
                    b.push(format!("const {} = {};", t, xv));
                    t
                };
                return self.apply_values(f, vec![xv], b);
            }
            ">>" | "<<" => {
                let (first, second) = if op == ">>" { (l, r) } else { (r, l) };
                let vs = self.exprs(&[first, second], b);
                return format!("$.compose({}, {})", vs[0], vs[1]);
            }
            "&&" | "||" => {
                let lv = self.expr(l, b);
                let mut rb = Block::default();
                let rv = self.expr(r, &mut rb);
                if rb.is_empty() {
                    return format!("({} {} {})", lv, op, rv);
                }
                let t = self.tmp();
                b.push(format!("let {} = {};", t, lv));
                let cond = if op == "&&" { t.clone() } else { format!("!{}", t) };
                rb.push(format!("{} = {};", t, rv));
                b.push(format!("if ({}) {{\n{}}}", cond, rb.render(1)));
                return t;
            }
            "::" => {
                let vs = self.exprs(&[l, r], b);
                return format!("{{h: {}, t: {}}}", vs[0], vs[1]);
            }
            "@" => {
                let vs = self.exprs(&[l, r], b);
                return format!("$.List.append({}, {})", vs[0], vs[1]);
            }
            "^" => {
                let vs = self.exprs(&[l, r], b);
                return format!("({} + {})", vs[0], vs[1]);
            }
            "**" => {
                let vs = self.exprs(&[l, r], b);
                return format!("({} ** {})", vs[0], vs[1]);
            }
            _ => {}
        }
        let vs = self.exprs(&[l, r], b);
        let head = self.ty_head(l.id);
        let prim = head != Head::Other;
        match op {
            "=" => if prim { format!("({} === {})", vs[0], vs[1]) } else { format!("$.equals({}, {})", vs[0], vs[1]) },
            "<>" => if prim { format!("({} !== {})", vs[0], vs[1]) } else { format!("!$.equals({}, {})", vs[0], vs[1]) },
            "<" | ">" | "<=" | ">=" => {
                if prim {
                    format!("({} {} {})", vs[0], op, vs[1])
                } else {
                    format!("($.compare({}, {}) {} 0)", vs[0], vs[1], op)
                }
            }
            _ => {
                let h = self.ty_head(e.id);
                self.head_ops(h, op, &vs[0], &vs[1])
            }
        }
    }

    fn op_section(&mut self, e: &Expr, op: &str) -> String {
        let head = match self.chk.node_ty.get(e.id as usize) {
            Some(Some(t)) => match &*self.chk.infer.zonk(t) {
                TyK::Fun(a, _) => match &*self.chk.infer.zonk(a) {
                    TyK::Con(n, _) => match &**n {
                        "int" => Head::Int,
                        "float" => Head::Float,
                        "string" => Head::Str,
                        _ => Head::Other,
                    },
                    _ => Head::Other,
                },
                _ => Head::Other,
            },
            _ => Head::Int,
        };
        let (a, b) = ("$a", "$b");
        let body = match op {
            "=" => format!("$.equals({}, {})", a, b),
            "<>" => format!("!$.equals({}, {})", a, b),
            "<" | ">" | "<=" | ">=" => format!("($.compare({}, {}) {} 0)", a, b, op),
            "&&" | "||" => format!("({} {} {})", a, op, b),
            "::" => format!("{{h: {}, t: {}}}", a, b),
            "@" => format!("$.List.append({}, {})", a, b),
            "^" => format!("({} + {})", a, b),
            _ => self.head_ops(head, op, a, b),
        };
        format!("(({}) => ({}) => {})", a, b, body)
    }

    // ------------------------------------------------------------------ identifiers & application
    fn ident_base(&mut self, e: &Expr, path: &LongIdent) -> Option<(String, u8, usize)> {
        let entry = self.chk.res.get(&e.id)?.clone();
        let consumed = entry.consumed;
        let (js, arity) = match &entry.res {
            Res::Local { id, arity } => {
                let n = self.bind_name(*id, &path.parts[0].name);
                (n, *arity)
            }
            Res::Top { prefix, name, arity } => (self.top_name(prefix, name), *arity),
            Res::Value(info) => {
                let js = match &info.js {
                    JsRef::Emit(t) if info.arity == 0 => t.clone(),
                    j => self.js_ref(j),
                };
                (js, info.arity)
            }
            Res::Case { idx, nfields, .. } => (self.case_ctor_value(*idx, *nfields), 0),
            Res::Method(sig) => {
                let js = self.js_ref(&sig.js);
                (js, if sig.is_property { 0 } else { sig.params.len() as u8 })
            }
        };
        Some((js, arity, consumed))
    }

    fn case_ctor_value(&self, idx: u32, nfields: usize) -> String {
        match nfields {
            0 => format!("{{$: {}}}", idx),
            1 => format!("(($a0) => ({{$: {}, _0: $a0}}))", idx),
            n => {
                let fields: Vec<String> = (0..n).map(|i| format!("_{}: $a[{}]", i, i)).collect();
                format!("(($a) => ({{$: {}, {}}}))", idx, fields.join(", "))
            }
        }
    }

    fn ident(&mut self, e: &Expr, path: &LongIdent, _b: &mut Block) -> String {
        let Some((js, arity, consumed)) = self.ident_base(e, path) else { return "undefined".into() };
        let is_case = matches!(self.chk.res.get(&e.id).map(|r| &r.res), Some(Res::Case { .. }));
        let mut s = if is_case { js } else { self.curry_wrap(js, arity) };
        for (i, part) in path.parts.iter().enumerate().skip(consumed) {
            if let Some(im) = self.chk.inst.get(&(e.id, i)) {
                if !im.is_method {
                    s = im.template.replace("$0", &s);
                    continue;
                }
                // method used as a value: (args) => template
                let t = im.template.replace("$0", &s).replace("$1", "$a1").replace("$2", "$a2");
                s = format!("(($a1) => ($a2) => {})", t);
                continue;
            }
            s = format!("{}.{}", s, prop_key(&part.name));
        }
        s
    }

    fn app(&mut self, e: &Expr, f: &Expr, args: &[Expr], b: &mut Block) -> String {
        // method-group call (overload resolved by the checker)
        if let Some(call) = self.chk.calls.get(&e.id).cloned() {
            let names: Vec<Sym> = call.sig.params.iter().map(|p| p.name.clone()).collect();
            let items = crate::check::expr::call_items(args, &names);
            let refs: Vec<&Expr> = items.iter().map(|(_, x)| *x).collect();
            let vs = self.exprs(&refs, b);
            let mut ordered: Vec<String> = call.slots.iter().map(|s| s.map(|i| vs[i].clone()).unwrap_or_else(|| "undefined".into())).collect();
            while ordered.last().map_or(false, |s| s == "undefined") && ordered.len() > 0 {
                let last_required = call.sig.params.len() - ordered.len();
                let _ = last_required;
                ordered.pop();
            }
            if let JsRef::Component { props, .. } = &call.sig.js {
                let vals = props.iter().map(|p| ordered.get(p.arg as usize).filter(|v| *v != "undefined").cloned()).collect();
                return self.component_call(&call.sig.js, props, vals);
            }
            return match &call.sig.js {
                JsRef::Emit(t) => self.emit_template(t, &ordered),
                j => {
                    let callee = self.js_ref(j);
                    format!("{}({})", callee, ordered.join(", "))
                }
            };
        }
        let mut arg_list: Vec<&Expr> = args.iter().collect();
        if args.len() == 1 {
            if let ExprKind::Tuple(items) = &args[0].kind {
                let inst_method = match &f.kind {
                    ExprKind::Ident(path) if path.parts.len() > 1 => self.chk.inst.get(&(f.id, path.parts.len() - 1)).map_or(false, |m| m.is_method),
                    ExprKind::Field(..) => self.chk.inst.get(&(f.id, 0)).map_or(false, |m| m.is_method),
                    _ => false,
                };
                if inst_method {
                    arg_list = items.iter().collect();
                }
            }
        }
        // `int 'a'` is the character code in F#; chars are one-character strings in JS
        if let (ExprKind::Ident(path), 1) = (&f.kind, arg_list.len()) {
            if path.parts.len() == 1 && &*path.parts[0].name == "int" && self.ty_head(arg_list[0].id) == Head::Char {
                if let Some(ResEntry { res: Res::Value(info), .. }) = self.chk.res.get(&f.id) {
                    if matches!(&info.js, JsRef::Model(p) if p.len() == 1 && &*p[0] == "int") {
                        let v = self.expr(arg_list[0], b);
                        return format!("{}.charCodeAt(0)", if is_trivial(&v) { v } else { format!("({})", v) });
                    }
                }
            }
        }
        self.apply_expr(f, arg_list, b)
    }

    fn emit_template(&self, t: &str, args: &[String]) -> String {
        let mut out = String::new();
        let chars: Vec<char> = t.chars().collect();
        let mut i = 0;
        while i < chars.len() {
            if chars[i] == '$' && i + 1 < chars.len() && chars[i + 1].is_ascii_digit() {
                let mut j = i + 1;
                let mut n = 0usize;
                while j < chars.len() && chars[j].is_ascii_digit() {
                    n = n * 10 + chars[j].to_digit(10).unwrap() as usize;
                    j += 1;
                }
                out.push('(');
                out.push_str(args.get(n).map(|s| s.as_str()).unwrap_or("undefined"));
                out.push(')');
                i = j;
            } else {
                out.push(chars[i]);
                i += 1;
            }
        }
        format!("({})", out)
    }

    /// Apply callee `f` to already-generated argument expressions appended after the syntactic args of `f`.
    fn apply_values(&mut self, f: &Expr, extra: Vec<String>, b: &mut Block) -> String {
        match &f.kind {
            ExprKind::App(g, args) if !self.chk.calls.contains_key(&f.id) => {
                let refs: Vec<&Expr> = args.iter().collect();
                let mut vs = self.exprs(&refs, b);
                vs.extend(extra);
                self.apply_strs(g, vs, b)
            }
            _ => self.apply_strs(f, extra, b),
        }
    }

    fn apply_expr(&mut self, f: &Expr, args: Vec<&Expr>, b: &mut Block) -> String {
        if let (ExprKind::Ident(path), Some(ResEntry { res: Res::Value(info), consumed })) = (&f.kind, self.chk.res.get(&f.id).cloned()) {
            if consumed == path.parts.len() {
                // `import "x" "pkg"` / `importDefault` / `importAll` / `importSideEffects`: static imports (literal arguments)
                if let JsRef::Model(p) = &info.js {
                    let lits: Vec<String> = args.iter().filter_map(|a| if let ExprKind::Lit(Lit::Str(s)) = &a.kind { Some(s.clone()) } else { None }).collect();
                    if p.len() == 2 && &*p[0] == "JsInterop" && lits.len() == args.len() {
                        match (&*p[1], lits.as_slice()) {
                            ("import", [sel, path]) => return self.import_alias(sel, path),
                            ("importDefault", [path]) => return self.import_alias("default", path),
                            ("importAll", [path]) => return self.import_alias("*", path),
                            ("importSideEffects", [path]) => return self.side_effect_import(path),
                            _ => {}
                        }
                    }
                }
                // imported React component bound with `let`: one argument per curried parameter
                if let JsRef::Component { props, .. } = &info.js {
                    let mut vals = Vec::new();
                    let mut tuples: HashMap<u8, String> = HashMap::new();
                    for p in props.iter() {
                        let Some(a) = args.get(p.arg as usize) else { vals.push(None); continue };
                        let v = match p.elem {
                            None => self.expr(a, b),
                            Some(j) => match &a.kind {
                                ExprKind::Tuple(items) if (j as usize) < items.len() => self.expr(&items[j as usize], b),
                                _ => {
                                    let t = match tuples.get(&p.arg) {
                                        Some(t) => t.clone(),
                                        None => {
                                            let v = self.expr(a, b);
                                            let t = self.tmp();
                                            b.push(format!("const {} = {};", t, v));
                                            tuples.insert(p.arg, t.clone());
                                            t
                                        }
                                    };
                                    format!("{}[{}]", t, j)
                                }
                            },
                        };
                        vals.push(Some(v));
                    }
                    return self.component_call(&info.js, props, vals);
                }
            }
        }
        // union case constructor applied to (possibly tupled) arguments
        if let ExprKind::Ident(path) = &f.kind {
            if let Some(ResEntry { res: Res::Case { idx, nfields, .. }, consumed }) = self.chk.res.get(&f.id).cloned() {
                if consumed == path.parts.len() && args.len() == 1 {
                    if nfields >= 2 {
                        if let ExprKind::Tuple(items) = &args[0].kind {
                            let refs: Vec<&Expr> = items.iter().collect();
                            let vs = self.exprs(&refs, b);
                            let fields: Vec<String> = vs.iter().enumerate().map(|(i, v)| format!("_{}: {}", i, v)).collect();
                            return format!("{{$: {}, {}}}", idx, fields.join(", "));
                        }
                        let v = self.expr(args[0], b);
                        let t = if is_trivial(&v) { v } else {
                            let t = self.tmp();
                            b.push(format!("const {} = {};", t, v));
                            t
                        };
                        let fields: Vec<String> = (0..nfields).map(|i| format!("_{}: {}[{}]", i, t, i)).collect();
                        return format!("{{$: {}, {}}}", idx, fields.join(", "));
                    } else if nfields == 1 {
                        let v = self.expr(args[0], b);
                        return format!("{{$: {}, _0: {}}}", idx, v);
                    }
                }
            }
        }
        let vs = {
            let refs: Vec<&Expr> = args.clone();
            self.exprs(&refs, b)
        };
        self.apply_strs(f, vs, b)
    }

    fn apply_strs(&mut self, f: &Expr, args: Vec<String>, b: &mut Block) -> String {
        // known-arity function applied by name
        if let ExprKind::Ident(path) = &f.kind {
            if let Some((js, arity, consumed)) = self.ident_base(f, path) {
                let res = self.chk.res.get(&f.id).map(|r| r.res.clone());
                // instance method call: receiver.path...method(args)
                if consumed < path.parts.len() {
                    let last = path.parts.len() - 1;
                    if let Some(im) = self.chk.inst.get(&(f.id, last)).copied() {
                        let mut recv = js;
                        for (i, part) in path.parts.iter().enumerate().skip(consumed).take(last - consumed) {
                            if let Some(pi) = self.chk.inst.get(&(f.id, i)) {
                                recv = pi.template.replace("$0", &recv);
                            } else {
                                recv = format!("{}.{}", recv, prop_key(&part.name));
                            }
                        }
                        let mut t = im.template.replace("$0", &recv);
                        for (i, a) in args.iter().enumerate() {
                            t = t.replace(&format!("${}", i + 1), a);
                        }
                        return t;
                    }
                }
                let mut callee = js;
                for (i, part) in path.parts.iter().enumerate().skip(consumed) {
                    if let Some(im) = self.chk.inst.get(&(f.id, i)) {
                        callee = im.template.replace("$0", &callee);
                    } else {
                        callee = format!("{}.{}", callee, prop_key(&part.name));
                    }
                }
                let direct = consumed == path.parts.len() && arity > 0 && !matches!(res, Some(Res::Case { .. }));
                if direct {
                    let n = arity as usize;
                    // emit-template values
                    if let Some(Res::Value(info)) = &res {
                        if let JsRef::Emit(t) = &info.js {
                            let (head, rest) = args.split_at(n.min(args.len()));
                            let mut s = self.emit_template(t, head);
                            for r in rest {
                                s = format!("{}({})", s, r);
                            }
                            return s;
                        }
                    }
                    if args.len() == n {
                        return format!("{}({})", callee, args.join(", "));
                    }
                    if args.len() > n {
                        let (head, rest) = args.split_at(n);
                        let mut s = format!("{}({})", callee, head.join(", "));
                        for r in rest {
                            s = format!("{}({})", s, r);
                        }
                        return s;
                    }
                    // partial application
                    let mut pre = Vec::new();
                    for a in &args {
                        if is_trivial(a) {
                            pre.push(a.clone());
                        } else {
                            let t = self.tmp();
                            b.push(format!("const {} = {};", t, a));
                            pre.push(t);
                        }
                    }
                    let rest: Vec<String> = (0..n - args.len()).map(|i| format!("$r{}", i)).collect();
                    let mut all = pre;
                    all.extend(rest.iter().cloned());
                    let mut s = String::new();
                    for r in &rest {
                        s.push_str(&format!("({}) => ", r));
                    }
                    s.push_str(&format!("{}({})", callee, all.join(", ")));
                    return format!("({})", s);
                }
                // value callee: curried application
                let is_case = matches!(res, Some(Res::Case { .. }));
                let mut s = if is_case {
                    callee
                } else if arity > 0 && consumed == path.parts.len() {
                    self.curry_wrap(callee, arity)
                } else {
                    callee
                };
                for a in &args {
                    s = format!("{}({})", s, a);
                }
                return s;
            }
        }
        if let ExprKind::Field(inner, _) = &f.kind {
            if let Some(im) = self.chk.inst.get(&(f.id, 0)).copied() {
                if im.is_method {
                    let recv = self.expr(inner, b);
                    let mut t = im.template.replace("$0", &recv);
                    for (i, a) in args.iter().enumerate() {
                        t = t.replace(&format!("${}", i + 1), a);
                    }
                    return t;
                }
            }
        }
        let fv = self.expr(f, b);
        let mut s = fv;
        if s.starts_with("(") || is_trivial(&s) {
        } else {
            s = format!("({})", s);
        }
        for a in &args {
            s = format!("{}({})", s, a);
        }
        s
    }
}

#[derive(Default)]
struct PatCode {
    tests: Vec<String>,
    binds: Vec<(String, String)>,
    decls: Vec<String>,
}

impl PatCode {
    fn test_expr(&self) -> Option<String> {
        if self.tests.is_empty() {
            None
        } else {
            Some(self.tests.join(" && "))
        }
    }
}

#[allow(dead_code)]
fn unused(_: &HashSet<u32>) {}

/// Does the expression create closures (lambdas, inner functions, computation expressions)?
fn contains_closure(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Lambda(..) | ExprKind::Function(_) | ExprKind::Ce(..) | ExprKind::OpSection(_) | ExprKind::Comp(..) => true,
        ExprKind::Yield(x) | ExprKind::YieldBang(x) => contains_closure(x),
        ExprKind::Lit(_) | ExprKind::Ident(_) | ExprKind::Unsupported => false,
        ExprKind::App(f, args) => contains_closure(f) || args.iter().any(contains_closure),
        ExprKind::Let(ld, body) => ld.bindings.iter().any(|b| !b.params.is_empty() || contains_closure(&b.body)) || contains_closure(body),
        ExprKind::If(c, t, el) => contains_closure(c) || contains_closure(t) || el.as_ref().map_or(false, |x| contains_closure(x)),
        ExprKind::Match(s, arms) => contains_closure(s) || arms.iter().any(|a| a.guard.as_ref().map_or(false, contains_closure) || contains_closure(&a.body)),
        ExprKind::Tuple(xs) | ExprKind::List(xs) | ExprKind::Array(xs) | ExprKind::Seq(xs) => xs.iter().any(contains_closure),
        ExprKind::Range(a, b) | ExprKind::BinOp(_, a, b) | ExprKind::Index(a, b) => contains_closure(a) || contains_closure(b),
        ExprKind::Record(fs) => fs.iter().any(|f| contains_closure(&f.value)),
        ExprKind::RecordWith(b, fs) => contains_closure(b) || fs.iter().any(|f| contains_closure(&f.value)),
        ExprKind::AnonRecord(fs) => fs.iter().any(|(_, v)| contains_closure(v)),
        ExprKind::Field(x, _) | ExprKind::UnOp(_, x) | ExprKind::Typed(x, _) | ExprKind::TypeApp(x, _) => contains_closure(x),
        ExprKind::Interp(parts) => parts.iter().any(|p| matches!(p, InterpPartAst::Expr(x) if contains_closure(x))),
        ExprKind::Try(b, arms) => contains_closure(b) || arms.iter().any(|a| contains_closure(&a.body)),
        ExprKind::TryFinally(a, b) => contains_closure(a) || contains_closure(b),
        ExprKind::For(_, s, b) => contains_closure(s) || contains_closure(b),
        ExprKind::LetBang(..) | ExprKind::DoBang(..) | ExprKind::Return(_) | ExprKind::ReturnBang(_) => true,
    }
}

/// Expressions whose evaluation has no side effects and needs no hoisted statements.
fn pure_expr(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Lit(_) | ExprKind::Ident(_) | ExprKind::Lambda(..) | ExprKind::OpSection(_) => true,
        ExprKind::Tuple(xs) | ExprKind::List(xs) => xs.iter().all(pure_expr),
        ExprKind::Field(x, _) | ExprKind::Typed(x, _) | ExprKind::TypeApp(x, _) => pure_expr(x),
        _ => false,
    }
}
