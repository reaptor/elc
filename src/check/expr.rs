//! Expression checking.
use super::env::*;
use super::exhaust::*;
use super::pat::PatBind;
use super::scope::suggest;
use super::types::*;
use super::*;
use crate::ast::*;
use crate::diag::{Diagnostic, Severity};
use std::sync::Arc;

pub(crate) enum Found {
    Value(Res, Scheme, usize),
    Methods(Vec<Arc<MemberSig>>, usize),
}

struct InstDef {
    name: &'static str,
    template: &'static str,
    is_method: bool,
    params: &'static [&'static str],
    ret: &'static str,
}

const STRING_MEMBERS: &[InstDef] = &[
    InstDef { name: "Length", template: "$0.length", is_method: false, params: &[], ret: "int" },
    InstDef { name: "Trim", template: "$0.trim()", is_method: true, params: &[], ret: "string" },
    InstDef { name: "TrimStart", template: "$0.trimStart()", is_method: true, params: &[], ret: "string" },
    InstDef { name: "TrimEnd", template: "$0.trimEnd()", is_method: true, params: &[], ret: "string" },
    InstDef { name: "ToUpper", template: "$0.toUpperCase()", is_method: true, params: &[], ret: "string" },
    InstDef { name: "ToLower", template: "$0.toLowerCase()", is_method: true, params: &[], ret: "string" },
    InstDef { name: "Contains", template: "$0.includes($1)", is_method: true, params: &["string"], ret: "bool" },
    InstDef { name: "StartsWith", template: "$0.startsWith($1)", is_method: true, params: &["string"], ret: "bool" },
    InstDef { name: "EndsWith", template: "$0.endsWith($1)", is_method: true, params: &["string"], ret: "bool" },
    InstDef { name: "IndexOf", template: "$0.indexOf($1)", is_method: true, params: &["string"], ret: "int" },
    InstDef { name: "Replace", template: "$0.split($1).join($2)", is_method: true, params: &["string", "string"], ret: "string" },
    InstDef { name: "Substring", template: "$0.substring($1)", is_method: true, params: &["int"], ret: "string" },
];

fn inst_ty(s: &str, args: &[Ty], whole: &Ty) -> Ty {
    let a0 = args.first().cloned().unwrap_or_else(err_ty);
    let a1 = args.get(1).cloned().unwrap_or_else(err_ty);
    match s {
        "int" | "string" | "bool" | "float" | "char" | "unit" => prim(s),
        "elem" => a0,
        "elem list" => list_of(a0),
        "elem option" => option_of(a0),
        "val" => a1,
        "val option" => option_of(a1),
        "self" => whole.clone(),
        _ => err_ty(),
    }
}

fn inst_table(head: &str) -> &'static [InstDef] {
    const ARRAY: &[InstDef] = &[InstDef { name: "Length", template: "$0.length", is_method: false, params: &[], ret: "int" }];
    const LIST: &[InstDef] = &[
        InstDef { name: "Length", template: "$.List.length($0)", is_method: false, params: &[], ret: "int" },
        InstDef { name: "IsEmpty", template: "($0 === null)", is_method: false, params: &[], ret: "bool" },
        InstDef { name: "Head", template: "$.List.head($0)", is_method: false, params: &[], ret: "elem" },
        InstDef { name: "Tail", template: "$.List.tail($0)", is_method: false, params: &[], ret: "elem list" },
    ];
    const OPTION: &[InstDef] = &[
        InstDef { name: "IsSome", template: "($0.$ === 1)", is_method: false, params: &[], ret: "bool" },
        InstDef { name: "IsNone", template: "($0.$ === 0)", is_method: false, params: &[], ret: "bool" },
        InstDef { name: "Value", template: "$.Option.get($0)", is_method: false, params: &[], ret: "elem" },
    ];
    const EXN: &[InstDef] = &[InstDef { name: "Message", template: "$.exnMessage($0)", is_method: false, params: &[], ret: "string" }];
    const MAP: &[InstDef] = &[
        InstDef { name: "Count", template: "$.Map.count($0)", is_method: false, params: &[], ret: "int" },
        InstDef { name: "IsEmpty", template: "$.Map.isEmpty($0)", is_method: false, params: &[], ret: "bool" },
        InstDef { name: "ContainsKey", template: "$.Map.containsKey($1, $0)", is_method: true, params: &["elem"], ret: "bool" },
        InstDef { name: "TryFind", template: "$.Map.tryFind($1, $0)", is_method: true, params: &["elem"], ret: "val option" },
        InstDef { name: "Add", template: "$.Map.add($1, $2, $0)", is_method: true, params: &["elem", "val"], ret: "self" },
        InstDef { name: "Remove", template: "$.Map.remove($1, $0)", is_method: true, params: &["elem"], ret: "self" },
    ];
    const SET: &[InstDef] = &[
        InstDef { name: "Count", template: "$.Set.count($0)", is_method: false, params: &[], ret: "int" },
        InstDef { name: "IsEmpty", template: "$.Set.isEmpty($0)", is_method: false, params: &[], ret: "bool" },
        InstDef { name: "Contains", template: "$.Set.contains($1, $0)", is_method: true, params: &["elem"], ret: "bool" },
        InstDef { name: "Add", template: "$.Set.add($1, $0)", is_method: true, params: &["elem"], ret: "self" },
        InstDef { name: "Remove", template: "$.Set.remove($1, $0)", is_method: true, params: &["elem"], ret: "self" },
    ];
    match head {
        "Map" => MAP,
        "Set" => SET,
        "exn" => EXN,
        "string" => STRING_MEMBERS,
        "array" => ARRAY,
        "list" => LIST,
        "option" => OPTION,
        _ => &[],
    }
}

pub fn call_items<'a>(args: &'a [Expr], names: &[Sym]) -> Vec<(Option<Sym>, &'a Expr)> {
    let flat: Vec<&Expr> = if args.len() == 1 {
        match &args[0].kind {
            ExprKind::Tuple(items) => items.iter().collect(),
            ExprKind::Lit(Lit::Unit) => vec![],
            _ => vec![&args[0]],
        }
    } else {
        args.iter().collect()
    };
    flat.into_iter()
        .map(|e| {
            if let ExprKind::BinOp(op, l, r) = &e.kind {
                if &**op == "=" {
                    if let ExprKind::Ident(p) = &l.kind {
                        if p.parts.len() == 1 && names.contains(&p.parts[0].name) {
                            return (Some(p.parts[0].name.clone()), &**r);
                        }
                    }
                }
            }
            (None, e)
        })
        .collect()
}

/// Arguments of the form `name = value` where `name` is not a parameter: F# reads them as named arguments.
pub fn unmatched_named<'a>(args: &'a [Expr], names: &[Sym]) -> Vec<&'a Expr> {
    let flat: Vec<&Expr> = if args.len() == 1 {
        match &args[0].kind {
            ExprKind::Tuple(items) => items.iter().collect(),
            _ => vec![&args[0]],
        }
    } else {
        args.iter().collect()
    };
    flat.into_iter()
        .filter(|e| {
            if let ExprKind::BinOp(op, l, _) = &e.kind {
                if &**op == "=" {
                    if let ExprKind::Ident(p) = &l.kind {
                        return p.parts.len() == 1 && !names.contains(&p.parts[0].name);
                    }
                }
            }
            false
        })
        .collect()
}

fn is_upper(s: &str) -> bool {
    s.chars().next().map_or(false, |c| c.is_uppercase())
}

impl<'g> Checker<'g> {
    pub(crate) fn case_scheme(&mut self, tfull: &Sym, idx: u32) -> (Ty, usize) {
        let td = self.g.types[tfull].clone();
        let TypeKindDef::Union(cases) = &td.kind else { return (err_ty(), 0) };
        let case = &cases[idx as usize];
        let params = self.instantiate_type_params(&td);
        let result: Ty = Arc::new(TyK::Con(tfull.clone(), params.clone()));
        let ftys: Vec<Ty> = case.fields.iter().map(|t| subst_gen(t, &params)).collect();
        let ty = match ftys.len() {
            0 => result,
            1 => fun(ftys[0].clone(), result),
            _ => fun(tuple(ftys), result),
        };
        (ty, case.fields.len())
    }

    fn value_scheme_ok(&mut self, info: &ValueInfo, span: Span, name: &str) -> bool {
        if let JsRef::User { file, .. } = &info.js {
            if *file > self.file {
                self.err(Diagnostic::error(
                    "not-yet-defined",
                    "Used before it is defined",
                    span,
                    format!("`{}` is defined in a file that comes after this one in the project's compile order.", name),
                ).hint("F# requires files to be listed in dependency order in the .fsproj; move the defining file before this one."));
                return false;
            }
            if *file != self.file {
                self.deps.insert(*file);
            }
        }
        true
    }

    pub(crate) fn resolve_path(&mut self, path: &LongIdent, span: Span) -> Option<Found> {
        let parts: Vec<&str> = path.parts.iter().map(|p| &*p.name).collect();
        let first = parts[0];
        // 1. local / top-level values of this file
        if let Some(v) = self.env.get(first) {
            if let Some(info) = &v.ext {
                return Some(Found::Value(Res::Value(info.clone()), info.scheme.clone(), 1));
            }
            let res = match &v.top {
                Some((prefix, name)) => Res::Top { prefix: prefix.clone(), name: name.clone(), arity: v.arity },
                None => Res::Local { id: v.id, arity: v.arity },
            };
            return Some(Found::Value(res, v.scheme.clone(), 1));
        }
        // 2. union cases (unqualified). In a dotted path a module or type of that name comes first, as in F#:
        // a case named like a module must not capture `Shape.area` (see the fallback after the type lookup)
        if is_upper(first) && parts.len() == 1 {
            if let Some((tfull, idx)) = self.scope.find_case(self.g, first) {
                self.note_type_dep(&tfull);
                let (ty, nf) = self.case_scheme(&tfull, idx);
                return Some(Found::Value(Res::Case { ty: tfull, idx, nfields: nf }, Scheme::mono(ty), 1));
            }
        }
        // 3. values of opened modules
        if let Some(info) = self.scope.find_value_in_opens(self.g, first) {
            if !self.value_scheme_ok(&info, span, first) {
                return None;
            }
            return Some(Found::Value(Res::Value(info.clone()), info.scheme.clone(), 1));
        }
        if first == "jsNative" {
            let info = Arc::new(ValueInfo { scheme: Scheme { kinds: vec![0], ty: Arc::new(TyK::Gen(0)) }, arity: 0, js: JsRef::Global("undefined".into()) });
            return Some(Found::Value(Res::Value(info.clone()), info.scheme.clone(), 1));
        }
        // 4. module paths (several modules may share a name: F# merges them)
        let mut module_err: Option<Diagnostic> = None;
        let mut cur: Vec<Sym> = self.scope.find_modules(self.g, first);
        if !cur.is_empty() {
            for m in cur.clone() {
                self.touch_module(&m);
            }
            let mut i = 1;
            loop {
                if i >= parts.len() {
                    self.err(Diagnostic::error("module-as-value", "Module used as a value", span, format!("`{}` is a module, not a value.", parts.join("."))));
                    return None;
                }
                let next = parts[i];
                for m in &cur {
                    let Some(mi) = self.g.modules.get(m) else { continue };
                    if let Some(info) = mi.values.get(next).cloned() {
                        if !self.value_scheme_ok(&info, span, next) {
                            return None;
                        }
                        return Some(Found::Value(Res::Value(info.clone()), info.scheme.clone(), i + 1));
                    }
                    if let Some((tfull, idx)) = mi.cases.get(next).cloned() {
                        let (ty, nf) = self.case_scheme(&tfull, idx);
                        return Some(Found::Value(Res::Case { ty: tfull, idx, nfields: nf }, Scheme::mono(ty), i + 1));
                    }
                }
                for m in &cur {
                    let Some(mi) = self.g.modules.get(m) else { continue };
                    if let Some(tfull) = mi.types.get(next).cloned() {
                        if let Some(r) = self.type_member_path(&tfull, &parts, i + 1, span) {
                            return r;
                        }
                    }
                }
                // descend into nested modules with that name
                let mut nexts: Vec<Sym> = Vec::new();
                for m in &cur {
                    if let Some(nm) = self.g.modules.get(m).and_then(|mi| mi.modules.get(next)) {
                        if !nexts.contains(nm) {
                            nexts.push(nm.clone());
                        }
                    }
                }
                if !nexts.is_empty() {
                    for m in nexts.clone() {
                        self.touch_module(&m);
                    }
                    cur = nexts;
                    i += 1;
                    continue;
                }
                // module found but not the item: fall through to a type of the same name
                let mut names: Vec<&str> = Vec::new();
                for m in &cur {
                    if let Some(mi) = self.g.modules.get(m) {
                        names.extend(mi.values.keys().map(|s| &**s));
                        names.extend(mi.modules.keys().map(|s| &**s));
                    }
                }
                let mut d = Diagnostic::error(
                    "unknown-value",
                    "Unknown name",
                    span,
                    format!("I cannot find `{}` in the module `{}`.", next, parts[..i].join(".")),
                );
                if let Some(s) = suggest(next, names.iter().copied()) {
                    d = d.hint(format!("Maybe you meant `{}.{}`?", parts[..i].join("."), s));
                }
                module_err = Some(d);
                break;
            }
        }
        // 5. type name: static members, qualified cases
        if let Some(tfull) = self.scope.find_type(self.g, first) {
            if let Some(r) = self.type_member_path(&tfull, &parts, 1, span) {
                return r;
            }
        }
        // 6. a union case followed by a member access (`Leaf.IsEmpty`-style paths are rare, but valid)
        if is_upper(first) {
            if let Some((tfull, idx)) = self.scope.find_case(self.g, first) {
                self.note_type_dep(&tfull);
                let (ty, nf) = self.case_scheme(&tfull, idx);
                return Some(Found::Value(Res::Case { ty: tfull, idx, nfields: nf }, Scheme::mono(ty), 1));
            }
        }
        if let Some(d) = module_err {
            self.err(d);
            return None;
        }
        self.unknown_name(first, span);
        None
    }

    /// `Type.member` / `Type.Case` given the type and the index of the part after the type name.
    fn type_member_path(&mut self, tfull: &Sym, parts: &[&str], next: usize, span: Span) -> Option<Option<Found>> {
        let td = self.g.types.get(tfull)?.clone();
        self.note_type_dep(tfull);
        if next >= parts.len() {
            return None;
        }
        let member = parts[next];
        match &td.kind {
            TypeKindDef::Members(map) => match map.get(member) {
                Some(c) => Some(Some(Found::Methods(c.clone(), next + 1))),
                None => {
                    let mut d = Diagnostic::error(
                        "unknown-value",
                        "Unknown member",
                        span,
                        format!("The type `{}` has no member named `{}` (in elc's model of it).", td.short, member),
                    );
                    if let Some(s) = suggest(member, map.keys().map(|s| &**s)) {
                        d = d.hint(format!("Maybe you meant `{}.{}`?", td.short, s));
                    } else {
                        d = d.hint("It may exist in the real library but has no elc model yet.");
                    }
                    self.err(d);
                    Some(None)
                }
            },
            TypeKindDef::Union(cases) => match cases.iter().position(|c| &*c.name == member) {
                Some(i) => {
                    let (ty, nf) = self.case_scheme(tfull, i as u32);
                    Some(Some(Found::Value(Res::Case { ty: tfull.clone(), idx: i as u32, nfields: nf }, Scheme::mono(ty), next + 1)))
                }
                None => None,
            },
            _ => None,
        }
    }

    fn unknown_name(&mut self, name: &str, span: Span) {
        let mut cands: Vec<String> = self.env.names().map(|s| s.to_string()).collect();
        let opens: Vec<Sym> = self.scope.opens.iter().chain(self.g.auto_open.iter()).cloned().collect();
        for m in &opens {
            if let Some(mi) = self.g.modules.get(m) {
                cands.extend(mi.values.keys().map(|s| s.to_string()));
                cands.extend(mi.modules.keys().map(|s| s.to_string()));
                cands.extend(mi.cases.keys().map(|s| s.to_string()));
                cands.extend(mi.types.keys().map(|s| s.to_string()));
            }
        }
        cands.extend(self.g.roots.keys().map(|s| s.to_string()));
        let mut d = Diagnostic::error("unknown-value", "Unknown name", span, format!("I cannot find a variable named `{}`.", name));
        if self.later_names.contains(name) {
            d = d.hint(format!("`{}` is defined later in this file. F# needs definitions to come before their use, so move it above this line (or use `let rec ... and ...` for mutual recursion).", name));
        } else if let Some(s) = suggest(name, cands.iter().map(|s| s.as_str())) {
            d = d.hint(format!("Maybe you meant `{}`?", s));
        } else if is_upper(name) {
            d = d.hint(format!("If `{}` comes from a library, is there an `open` for it at the top of the file?", name));
        }
        self.err(d);
    }

    pub(crate) fn field_access(&mut self, ty: &Ty, id: &Ident, node: NodeId, part_idx: usize) -> Ty {
        let t = self.infer.shallow(ty);
        match &*t {
            TyK::Err => err_ty(),
            TyK::Con(full, args) => {
                if let Some(td) = self.g.types.get(full).cloned() {
                    if let TypeKindDef::Record(fs) = &td.kind {
                        if let Some((_, fty)) = fs.iter().find(|(n, _)| *n == id.name) {
                            return subst_gen(fty, args);
                        }
                        let mut d = Diagnostic::error(
                            "unknown-field",
                            "Unknown field",
                            id.span,
                            format!("The record type `{}` has no field named `{}`.", td.short, id.name),
                        );
                        if let Some(s) = suggest(&id.name, fs.iter().map(|(n, _)| &**n)) {
                            d = d.hint(format!("Maybe you meant `{}`?", s));
                        } else {
                            d = d.hint(format!("Its fields are: {}.", fs.iter().map(|(n, _)| n.to_string()).collect::<Vec<_>>().join(", ")));
                        }
                        self.err(d);
                        return err_ty();
                    }
                }
                let head: &str = full.rsplit('.').next().unwrap_or(full);
                if let Some(def) = inst_table(head).iter().find(|d| d.name == &*id.name) {
                    self.inst.insert((node, part_idx), InstMember { template: def.template, is_method: def.is_method });
                    let ret = inst_ty(def.ret, args, &t);
                    if def.is_method {
                        let ps: Vec<Ty> = def.params.iter().map(|p| inst_ty(p, args, &t)).collect();
                        let ps = if ps.is_empty() { vec![unit_ty()] } else { ps };
                        // tupled-method call syntax is handled by the caller; expose as curried type here
                        return funs(&ps, ret);
                    }
                    return ret;
                }
                self.no_member(&t, id)
            }
            TyK::Anon(fs) => match fs.iter().find(|(n, _)| *n == id.name) {
                Some((_, fty)) => fty.clone(),
                None => {
                    let mut d = Diagnostic::error("unknown-field", "Unknown field", id.span, format!("This anonymous record has no field named `{}`.", id.name));
                    if let Some(s) = suggest(&id.name, fs.iter().map(|(n, _)| &**n)) {
                        d = d.hint(format!("Maybe you meant `{}`?", s));
                    }
                    self.err(d);
                    err_ty()
                }
            },
            TyK::Var(_) => {
                // F# resolves `x.Label` by record-label lookup when x's type is not yet known.
                let path = LongIdent { parts: vec![id.clone()] };
                if let Some(tfull) = self.lookup_label(&path) {
                    let td = self.g.types[&tfull].clone();
                    let params = self.instantiate_type_params(&td);
                    let rty: Ty = Arc::new(TyK::Con(tfull.clone(), params.clone()));
                    self.infer.unify(&t, &rty);
                    if let TypeKindDef::Record(fs) = &td.kind {
                        if let Some((_, fty)) = fs.iter().find(|(n, _)| *n == id.name) {
                            return subst_gen(fty, &params);
                        }
                    }
                }
                self.err(
                    Diagnostic::error(
                        "indeterminate-type",
                        "Type annotation needed",
                        id.span,
                        format!("I do not know what type this value has yet, so I cannot look up `.{}` on it.", id.name),
                    )
                    .hint("Add a type annotation to the value (for example `(x: Model)`), or use it in a way that fixes its type before this point."),
                );
                err_ty()
            }
            _ => self.no_member(&t, id),
        }
    }

    fn no_member(&mut self, t: &Ty, id: &Ident) -> Ty {
        let ts = self.show(t);
        self.err(Diagnostic::error(
            "unknown-field",
            "Unknown member",
            id.span,
            format!("A value of type `{}` has no member named `{}`.", ts, id.name),
        ));
        err_ty()
    }

    // ------------------------------------------------------------------ identifiers
    pub(crate) fn instantiate_found(&mut self, e: &Expr, path: &LongIdent, res: Res, scheme: Scheme, consumed: usize, targs: Option<&[Ty]>) -> Ty {
        let (mut t, gens) = self.infer.instantiate_with(&scheme);
        if let Some(ta) = targs {
            for (g, a) in gens.iter().zip(ta.iter()) {
                self.infer.unify(g, a);
            }
        }
        self.res.insert(e.id, ResEntry { res, consumed });
        for (i, part) in path.parts.iter().enumerate().skip(consumed) {
            t = self.field_access(&t, part, e.id, i);
        }
        t
    }

    fn check_ident(&mut self, e: &Expr, path: &LongIdent, expected: &Ty, targs: Option<&[Ty]>) {
        match self.resolve_path(path, e.span) {
            None => {}
            Some(Found::Value(res, scheme, consumed)) => {
                if let Res::Value(info) = &res {
                    if consumed == path.parts.len() {
                        if matches!(info.js, JsRef::Component { .. }) {
                            self.component_not_called(e.span, &path.dotted());
                        }
                        self.check_import_args(&info.js, &path.dotted(), &[], e.span);
                    }
                }
                let t = self.instantiate_found(e, path, res, scheme, consumed, targs);
                self.unify_at(e.span, expected, &t);
            }
            Some(Found::Methods(cands, consumed)) => {
                let name = path.dotted();
                self.method_as_value(e, &name, cands, consumed, expected);
            }
        }
    }

    // ------------------------------------------------------------------ main dispatch
    pub(crate) fn check(&mut self, e: &Expr, expected: &Ty) {
        self.set_ty(e.id, expected);
        match &e.kind {
            ExprKind::Lit(l) => {
                let t = match l {
                    Lit::Unit => unit_ty(),
                    Lit::Bool(_) => prim("bool"),
                    Lit::Int(_) => prim("int"),
                    Lit::Float(_) => prim("float"),
                    Lit::Str(_) => prim("string"),
                    Lit::Char(_) => prim("char"),
                };
                self.unify_at(e.span, expected, &t);
            }
            ExprKind::Ident(path) => self.check_ident(e, path, expected, None),
            ExprKind::TypeApp(inner, tys) => {
                let targs: Vec<Ty> = tys.iter().map(|t| self.resolve_type_expr(t)).collect();
                if let ExprKind::Ident(path) = &inner.kind {
                    self.set_ty(inner.id, expected);
                    // record the resolution on the inner node as well so codegen can look at either
                    self.check_ident(inner, path, expected, Some(&targs));
                    if let Some(r) = self.res.get(&inner.id).cloned() {
                        self.res.insert(e.id, r);
                    }
                } else {
                    self.check(inner, expected);
                }
            }
            ExprKind::OpSection(op) => {
                let t = self.op_section_type(op, e.span);
                self.unify_at(e.span, expected, &t);
            }
            ExprKind::App(f, args) => self.check_app(e, f, args, expected),
            ExprKind::Lambda(pats, body) => {
                let mut cur = expected.clone();
                let mut ptys = Vec::new();
                for _ in pats {
                    let cs = self.infer.shallow(&cur);
                    if let TyK::Fun(a, b) = &*cs {
                        ptys.push(a.clone());
                        cur = b.clone();
                    } else {
                        let a = self.fresh();
                        let b = self.fresh();
                        self.unify_at(e.span, &cur, &fun(a.clone(), b.clone()));
                        ptys.push(a);
                        cur = b;
                    }
                }
                let mark = self.env.mark();
                for (p, t) in pats.iter().zip(ptys.iter()) {
                    let mut binds = Vec::new();
                    self.check_pat(p, t, &mut binds, None);
                    self.add_pat_binds(binds);
                }
                self.ctx.push(ExpectCtx::General);
                self.check(body, &cur);
                self.ctx.pop();
                self.env.restore(mark);
            }
            ExprKind::Let(decl, body) => {
                let mark = self.env.mark();
                let dummy: Sym = "".into();
                self.check_let_decl_local(decl, &dummy);
                self.check(body, expected);
                self.env.restore(mark);
            }
            ExprKind::If(c, t, el) => {
                self.ctx.push(ExpectCtx::IfCond);
                self.check(c, &prim("bool"));
                self.ctx.pop();
                match el {
                    Some(el) => {
                        self.ctx.push(ExpectCtx::General);
                        self.check(t, expected);
                        self.ctx.pop();
                        self.ctx.push(ExpectCtx::IfBranch);
                        self.check(el, expected);
                        self.ctx.pop();
                    }
                    None => {
                        self.unify_at(e.span, expected, &unit_ty());
                        self.check(t, &unit_ty());
                    }
                }
            }
            ExprKind::Match(scrut, arms) => {
                let st = self.fresh();
                self.check(scrut, &st);
                self.check_arms(arms, &st, expected, scrut.span, "match");
            }
            ExprKind::Function(arms) => {
                let a = self.fresh();
                let r = self.fresh();
                self.unify_at(e.span, expected, &fun(a.clone(), r.clone()));
                self.check_arms(arms, &a, &r, e.span, "function");
            }
            ExprKind::Tuple(items) => {
                let es = self.infer.shallow(expected);
                let tys: Vec<Ty> = match &*es {
                    TyK::Tuple(ts) if ts.len() == items.len() => ts.clone(),
                    _ => items.iter().map(|_| self.fresh()).collect(),
                };
                self.unify_at(e.span, expected, &tuple(tys.clone()));
                for (it, t) in items.iter().zip(tys.iter()) {
                    self.check(it, t);
                }
            }
            ExprKind::List(items) | ExprKind::Array(items) => {
                let is_list = matches!(e.kind, ExprKind::List(_));
                let elem = self.fresh();
                let coll = if is_list { list_of(elem.clone()) } else { array_of(elem.clone()) };
                self.unify_at(e.span, expected, &coll);
                if let [Expr { kind: ExprKind::Range(a, b), .. }] = items.as_slice() {
                    self.unify_at(e.span, &elem, &prim("int"));
                    self.check(a, &prim("int"));
                    self.check(b, &prim("int"));
                    return;
                }
                self.ctx.push(ExpectCtx::ListItem);
                for it in items {
                    self.check(it, &elem);
                }
                self.ctx.pop();
            }
            ExprKind::Range(a, b) => {
                self.unify_at(e.span, expected, &list_of(prim("int")));
                self.check(a, &prim("int"));
                self.check(b, &prim("int"));
            }
            ExprKind::Comp(is_arr, body) => {
                let elem = self.fresh();
                let coll = if *is_arr { array_of(elem.clone()) } else { list_of(elem.clone()) };
                self.unify_at(e.span, expected, &coll);
                self.check_comp(body, &elem);
            }
            ExprKind::Yield(_) | ExprKind::YieldBang(_) => {
                self.err(Diagnostic::error(
                    "yield-outside",
                    "`yield` outside a list comprehension",
                    e.span,
                    "`yield` can only be used inside a list or array comprehension like `[ for x in xs -> x ]`.",
                ));
            }
            ExprKind::Record(fields) => self.check_record(e, None, fields, expected),
            ExprKind::RecordWith(base, fields) => self.check_record(e, Some(base), fields, expected),
            ExprKind::AnonRecord(fields) => {
                let es = self.infer.shallow(expected);
                let known: Option<Vec<(Sym, Ty)>> = match &*es {
                    TyK::Anon(fs) => Some(fs.clone()),
                    _ => None,
                };
                let mut out: Vec<(Sym, Ty)> = Vec::new();
                for (n, v) in fields {
                    let ft = known.as_ref().and_then(|k| k.iter().find(|(kn, _)| *kn == n.name).map(|(_, t)| t.clone())).unwrap_or_else(|| self.fresh());
                    self.check(v, &ft);
                    out.push((n.name.clone(), ft));
                }
                out.sort_by(|a, b| a.0.cmp(&b.0));
                self.unify_at(e.span, expected, &Arc::new(TyK::Anon(out)));
            }
            ExprKind::Field(inner, id) => {
                let t = self.fresh();
                self.check(inner, &t);
                let ft = self.field_access(&t, id, e.id, 0);
                self.unify_at(e.span, expected, &ft);
            }
            ExprKind::Index(inner, idx) => {
                let t = self.fresh();
                self.check(inner, &t);
                let ts = self.infer.shallow(&t);
                let elem = match &*ts {
                    TyK::Con(n, a) if &**n == "array" || &**n == "list" => a[0].clone(),
                    TyK::Con(n, _) if &**n == "string" => prim("char"),
                    TyK::Con(n, a) if &**n == "Map" => {
                        self.check(idx, &a[0]);
                        self.unify_at(e.span, expected, &a[1]);
                        return;
                    }
                    TyK::Err => err_ty(),
                    _ => {
                        let s = self.show(&ts);
                        self.err(Diagnostic::error("type-mismatch", "Cannot index", inner.span, format!("A value of type `{}` cannot be indexed with `.[ ]`.", s)));
                        err_ty()
                    }
                };
                self.check(idx, &prim("int"));
                self.unify_at(e.span, expected, &elem);
            }
            ExprKind::BinOp(op, l, r) => self.check_binop(e, op, l, r, expected),
            ExprKind::UnOp(op, inner) => match &**op {
                "!!" => {
                    let t = self.fresh();
                    self.check(inner, &t);
                }
                _ => {
                    let v = self.infer.fresh_kind(K_NUM);
                    self.check(inner, &v);
                    self.unify_at(e.span, expected, &v);
                }
            },
            ExprKind::Seq(items) => {
                for (i, it) in items.iter().enumerate() {
                    if i + 1 == items.len() {
                        self.check(it, expected);
                    } else {
                        let t = self.fresh();
                        self.check(it, &t);
                    }
                }
            }
            ExprKind::Typed(inner, te) => {
                let ty = self.resolve_type_expr(te);
                self.ctx.push(ExpectCtx::LetAnnot);
                self.unify_at(te.span, expected, &ty);
                self.ctx.pop();
                self.check(inner, &ty);
            }
            ExprKind::Interp(parts) => {
                for p in parts {
                    if let InterpPartAst::Expr(x) = p {
                        let t = self.fresh();
                        self.check(x, &t);
                    }
                }
                self.unify_at(e.span, expected, &prim("string"));
            }
            ExprKind::Try(body, arms) => {
                self.check(body, expected);
                let exn = prim("exn");
                for arm in arms {
                    let mark = self.env.mark();
                    let mut binds: Vec<PatBind> = Vec::new();
                    self.check_pat(&arm.pat, &exn, &mut binds, None);
                    self.add_pat_binds(binds);
                    if let Some(g) = &arm.guard {
                        self.ctx.push(ExpectCtx::Guard);
                        self.check(g, &prim("bool"));
                        self.ctx.pop();
                    }
                    self.check(&arm.body, expected);
                    self.env.restore(mark);
                }
            }
            ExprKind::TryFinally(body, fin) => {
                self.check(body, expected);
                let t = self.fresh();
                self.check(fin, &t);
            }
            ExprKind::For(pat, seq, body) => {
                let st = self.fresh();
                self.check(seq, &st);
                let s = self.infer.shallow(&st);
                let elem = match &*s {
                    TyK::Con(n, a) if &**n == "list" || &**n == "array" => a[0].clone(),
                    TyK::Err => err_ty(),
                    _ => {
                        let ts = self.show(&s);
                        self.err(Diagnostic::error("type-mismatch", "Cannot loop over this", seq.span, format!("`for ... in` needs a list or an array, but this is `{}`.", ts)));
                        err_ty()
                    }
                };
                let mark = self.env.mark();
                let mut binds = Vec::new();
                self.check_pat(pat, &elem, &mut binds, None);
                self.add_pat_binds(binds);
                let bt = self.fresh();
                self.check(body, &bt);
                self.env.restore(mark);
                self.unify_at(e.span, expected, &unit_ty());
            }
            ExprKind::Ce(builder, body) => self.check_ce(e, builder, body, expected),
            ExprKind::LetBang(..) | ExprKind::DoBang(..) | ExprKind::Return(_) | ExprKind::ReturnBang(_) => self.check_ce_stmt(e, expected),
            ExprKind::Unsupported => {}
        }
    }

    /// Body of a list/array comprehension: every yielded value must have type `elem`.
    pub(crate) fn check_comp(&mut self, e: &Expr, elem: &Ty) {
        self.set_ty(e.id, elem);
        match &e.kind {
            ExprKind::Yield(x) => self.check(x, elem),
            ExprKind::YieldBang(x) => self.check(x, &list_of(elem.clone())),
            ExprKind::For(pat, seq, body) => {
                let st = self.fresh();
                self.check(seq, &st);
                let s = self.infer.shallow(&st);
                let el = match &*s {
                    TyK::Con(n, a) if &**n == "list" || &**n == "array" => a[0].clone(),
                    TyK::Err => err_ty(),
                    _ => {
                        let ts = self.show(&s);
                        self.err(Diagnostic::error("type-mismatch", "Cannot loop over this", seq.span, format!("`for ... in` needs a list or an array, but this is `{}`.", ts)));
                        err_ty()
                    }
                };
                let mark = self.env.mark();
                let mut binds = Vec::new();
                self.check_pat(pat, &el, &mut binds, None);
                self.add_pat_binds(binds);
                self.check_comp(body, elem);
                self.env.restore(mark);
            }
            ExprKind::If(c, t, el) => {
                self.ctx.push(ExpectCtx::IfCond);
                self.check(c, &prim("bool"));
                self.ctx.pop();
                self.check_comp(t, elem);
                if let Some(el) = el {
                    self.check_comp(el, elem);
                }
            }
            ExprKind::Let(decl, body) => {
                let mark = self.env.mark();
                let dummy: Sym = "".into();
                self.check_let_decl_local(decl, &dummy);
                self.check_comp(body, elem);
                self.env.restore(mark);
            }
            ExprKind::Seq(items) => {
                for it in items {
                    self.check_comp(it, elem);
                }
            }
            ExprKind::Match(scrut, arms) => {
                let st = self.fresh();
                self.check(scrut, &st);
                for arm in arms {
                    let mark = self.env.mark();
                    let mut binds = Vec::new();
                    self.check_pat(&arm.pat, &st, &mut binds, None);
                    self.add_pat_binds(binds);
                    if let Some(g) = &arm.guard {
                        self.check(g, &prim("bool"));
                    }
                    self.check_comp(&arm.body, elem);
                    self.env.restore(mark);
                }
            }
            // a bare `()` yields nothing; any other plain expression is an implicit `yield`
            ExprKind::Lit(Lit::Unit) => {}
            _ => self.check(e, elem),
        }
    }

    fn check_let_decl_local(&mut self, decl: &LetDecl, container: &Sym) {
        self.check_let_decl_pub(decl, container);
    }

    fn check_arms(&mut self, arms: &[Arm], scrut_ty: &Ty, expected: &Ty, scrut_span: Span, what: &str) {
        self.check_arms_ce(arms, scrut_ty, expected, scrut_span, what, None)
    }

    pub(crate) fn check_arms_ce(&mut self, arms: &[Arm], scrut_ty: &Ty, expected: &Ty, scrut_span: Span, what: &str, ce: Option<CeKind>) {
        let mut rows: Vec<Vec<SPat>> = Vec::new();
        for (i, arm) in arms.iter().enumerate() {
            let mark = self.env.mark();
            let mut binds: Vec<PatBind> = Vec::new();
            let sp = self.check_pat(&arm.pat, scrut_ty, &mut binds, None);
            self.add_pat_binds(binds);
            if let Some(g) = &arm.guard {
                self.ctx.push(ExpectCtx::Guard);
                self.check(g, &prim("bool"));
                self.ctx.pop();
            }
            self.ctx.push(if i == 0 { ExpectCtx::General } else { ExpectCtx::MatchArm });
            match ce {
                Some(k) => self.check_ce_expr(&arm.body, k, expected),
                None => self.check(&arm.body, expected),
            }
            self.ctx.pop();
            self.env.restore(mark);
            if arm.guard.is_none() {
                if !rows.is_empty() && !is_useful(&rows, &[sp.clone()]) {
                    self.diags.push(
                        Diagnostic {
                            severity: Severity::Warning,
                            ..Diagnostic::error("redundant-pattern", "Rule never matched", arm.pat.span, "This rule will never be matched because earlier rules already cover it.")
                        }
                        .in_file(self.file),
                    );
                }
                rows.push(vec![sp]);
            }
        }
        if let Some(w) = missing(&rows, 1) {
            let ex = w.into_iter().next().unwrap_or_else(|| "_".into());
            self.err(
                Diagnostic::error(
                    "non-exhaustive",
                    "Missing patterns",
                    scrut_span,
                    format!("This `{}` does not cover all possible values:", what),
                )
                .detail(format!("For example, the value `{}` is not matched by any rule.", ex))
                .hint("Add a rule for it, or finish with a wildcard rule like `| _ -> ...`."),
            );
        }
    }

    fn check_record(&mut self, e: &Expr, base: Option<&Expr>, fields: &[FieldInit], expected: &Ty) {
        // Determine the record type.
        let mut rec_ty: Option<(Sym, Vec<Ty>)> = None;
        let mut base_ty: Option<Ty> = None;
        if let Some(b) = base {
            let bt = self.fresh();
            self.check(b, &bt);
            base_ty = Some(bt.clone());
            let bs = self.infer.shallow(&bt);
            if let TyK::Con(n, a) = &*bs {
                if matches!(self.g.types.get(n).map(|t| &t.kind), Some(TypeKindDef::Record(_))) {
                    rec_ty = Some((n.clone(), a.clone()));
                }
            }
        }
        if rec_ty.is_none() {
            let es = self.infer.shallow(expected);
            if let TyK::Con(n, a) = &*es {
                if matches!(self.g.types.get(n).map(|t| &t.kind), Some(TypeKindDef::Record(_))) {
                    rec_ty = Some((n.clone(), a.clone()));
                }
            }
        }
        if rec_ty.is_none() {
            if let Some(f) = fields.first() {
                match self.lookup_label(&f.name) {
                    Some(tfull) => {
                        let td = self.g.types[&tfull].clone();
                        let params = self.instantiate_type_params(&td);
                        rec_ty = Some((tfull, params));
                    }
                    None => {
                        let name = f.name.parts.last().unwrap().name.clone();
                        let labels = {
                            let mut v: Vec<Sym> = self.scope.labels.keys().cloned().collect();
                            for m in self.scope.opens.iter().chain(self.g.auto_open.iter()) {
                                if let Some(mi) = self.g.modules.get(m) {
                                    v.extend(mi.labels.keys().cloned());
                                }
                            }
                            v
                        };
                        let mut d = Diagnostic::error("unknown-field", "Unknown record field", f.name.span(), format!("I cannot find a record type with a field named `{}`.", name));
                        if let Some(s) = suggest(&name, labels.iter().map(|s| &**s)) {
                            d = d.hint(format!("Maybe you meant `{}`?", s));
                        }
                        self.err(d);
                        for f in fields {
                            let t = self.fresh();
                            self.check(&f.value, &t);
                        }
                        return;
                    }
                }
            }
        }
        let Some((tfull, params)) = rec_ty else { return };
        let td = self.g.types[&tfull].clone();
        self.note_type_dep(&tfull);
        let rty: Ty = Arc::new(TyK::Con(tfull.clone(), params.clone()));
        if let Some(bt) = &base_ty {
            self.unify_at(base.unwrap().span, &rty, bt);
        }
        self.unify_at(e.span, expected, &rty);
        let TypeKindDef::Record(rfields) = &td.kind else { return };
        let mut seen: Vec<Sym> = Vec::new();
        for f in fields {
            let fname = f.name.parts.last().unwrap().name.clone();
            match rfields.iter().find(|(n, _)| *n == fname) {
                Some((_, fty)) => {
                    let fty = subst_gen(fty, &params);
                    if seen.contains(&fname) {
                        self.err(Diagnostic::error("duplicate", "Duplicate field", f.name.span(), format!("The field `{}` is given more than once.", fname)));
                    }
                    seen.push(fname);
                    self.ctx.push(ExpectCtx::General);
                    self.check(&f.value, &fty);
                    self.ctx.pop();
                }
                None => {
                    let mut d = Diagnostic::error("unknown-field", "Unknown record field", f.name.span(), format!("The record type `{}` has no field named `{}`.", td.short, fname));
                    if let Some(s) = suggest(&fname, rfields.iter().map(|(n, _)| &**n)) {
                        d = d.hint(format!("Maybe you meant `{}`?", s));
                    }
                    self.err(d);
                    let t = self.fresh();
                    self.check(&f.value, &t);
                }
            }
        }
        if base.is_none() {
            let missing: Vec<String> = rfields.iter().filter(|(n, _)| !seen.contains(n)).map(|(n, _)| n.to_string()).collect();
            if !missing.is_empty() {
                self.err(
                    Diagnostic::error(
                        "missing-fields",
                        "Missing record fields",
                        e.span,
                        format!("This `{}` record is missing the field{}: {}.", td.short, if missing.len() > 1 { "s" } else { "" }, missing.join(", ")),
                    )
                    .hint("Give every field a value, or start from an existing record with `{ record with ... }`."),
                );
            }
        }
    }

    // ------------------------------------------------------------------ operators
    fn check_binop(&mut self, e: &Expr, op: &str, l: &Expr, r: &Expr, expected: &Ty) {
        match op {
            "|>" => {
                let a = self.fresh();
                self.check(l, &a);
                self.ctx.push(ExpectCtx::General);
                self.check(r, &fun(a, expected.clone()));
                self.ctx.pop();
            }
            "<|" => {
                let a = self.fresh();
                self.check(l, &fun(a.clone(), expected.clone()));
                self.ctx.push(ExpectCtx::FnArg { name: "the function".into(), idx: 0 });
                self.check(r, &a);
                self.ctx.pop();
            }
            ">>" | "<<" => {
                let (a, b, c) = (self.fresh(), self.fresh(), self.fresh());
                if op == ">>" {
                    self.check(l, &fun(a.clone(), b.clone()));
                    self.check(r, &fun(b, c.clone()));
                } else {
                    self.check(l, &fun(b.clone(), c.clone()));
                    self.check(r, &fun(a.clone(), b));
                }
                self.unify_at(e.span, expected, &fun(a, c));
            }
            "&&" | "||" => {
                let b = prim("bool");
                self.check(l, &b);
                self.check(r, &b);
                self.unify_at(e.span, expected, &b);
            }
            "=" | "<>" | "<" | ">" | "<=" | ">=" => {
                let kind = if op == "=" || op == "<>" { K_EQ } else { K_CMP };
                let v = self.infer.fresh_kind(kind);
                self.check(l, &v);
                self.check(r, &v);
                self.unify_at(e.span, expected, &prim("bool"));
            }
            "+" => {
                let v = self.infer.fresh_kind(K_ADD);
                self.check(l, &v);
                self.check(r, &v);
                self.unify_at(e.span, expected, &v);
            }
            "-" | "*" | "/" | "%" => {
                let v = self.infer.fresh_kind(K_NUM);
                self.check(l, &v);
                self.check(r, &v);
                self.unify_at(e.span, expected, &v);
            }
            "**" => {
                let f = prim("float");
                self.check(l, &f);
                self.check(r, &f);
                self.unify_at(e.span, expected, &f);
            }
            "^" => {
                let s = prim("string");
                self.check(l, &s);
                self.check(r, &s);
                self.unify_at(e.span, expected, &s);
            }
            "::" => {
                let a = self.fresh();
                self.check(l, &a);
                let lt = list_of(a);
                self.check(r, &lt);
                self.unify_at(e.span, expected, &lt);
            }
            "@" => {
                let a = self.fresh();
                let lt = list_of(a);
                self.check(l, &lt);
                self.check(r, &lt);
                self.unify_at(e.span, expected, &lt);
            }
            _ => {
                self.err(
                    Diagnostic::error("unsupported", "Not supported in elc", e.span, format!("The operator `{}` is not supported by elc.", op))
                        .hint("Supported operators: + - * / % ** = <> < > <= >= && || :: @ ^ |> <| >> <<"),
                );
            }
        }
    }

    fn op_section_type(&mut self, op: &str, span: Span) -> Ty {
        match op {
            "+" => {
                let v = self.infer.fresh_kind(K_ADD);
                funs(&[v.clone(), v.clone()], v)
            }
            "-" | "*" | "/" | "%" => {
                let v = self.infer.fresh_kind(K_NUM);
                funs(&[v.clone(), v.clone()], v)
            }
            "=" | "<>" => {
                let v = self.infer.fresh_kind(K_EQ);
                funs(&[v.clone(), v], prim("bool"))
            }
            "<" | ">" | "<=" | ">=" => {
                let v = self.infer.fresh_kind(K_CMP);
                funs(&[v.clone(), v], prim("bool"))
            }
            "&&" | "||" => funs(&[prim("bool"), prim("bool")], prim("bool")),
            "::" => {
                let a = self.fresh();
                funs(&[a.clone(), list_of(a.clone())], list_of(a))
            }
            "@" => {
                let a = list_of(self.fresh());
                funs(&[a.clone(), a.clone()], a)
            }
            "^" => funs(&[prim("string"), prim("string")], prim("string")),
            _ => {
                self.err(Diagnostic::error("unsupported", "Not supported in elc", span, format!("The operator section `({})` is not supported.", op)));
                err_ty()
            }
        }
    }
}
