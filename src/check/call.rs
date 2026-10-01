//! Function application, method groups / overload resolution, printf-style formats.
use super::env::*;
use super::expr::{call_items, unmatched_named, Found};
use super::types::*;
use super::*;
use crate::ast::*;
use crate::diag::Diagnostic;
use std::sync::Arc;

fn viable(sig: &MemberSig, items: &[(Option<Sym>, &Expr)]) -> Option<Vec<Option<usize>>> {
    let np = sig.params.len();
    if sig.is_property && !items.is_empty() {
        return None;
    }
    let mut slots: Vec<Option<usize>> = vec![None; np];
    let mut pos = 0;
    for (i, (name, _)) in items.iter().enumerate() {
        if name.is_none() {
            if pos >= np {
                return None;
            }
            slots[pos] = Some(i);
            pos += 1;
        }
    }
    for (i, (name, _)) in items.iter().enumerate() {
        if let Some(n) = name {
            let j = sig.params.iter().position(|p| &p.name == n)?;
            if slots[j].is_some() {
                return None;
            }
            slots[j] = Some(i);
        }
    }
    for (j, p) in sig.params.iter().enumerate() {
        if slots[j].is_none() && !p.optional {
            return None;
        }
    }
    Some(slots)
}

#[derive(Clone, Copy)]
enum PfArg {
    Int,
    Float,
    Str,
    Bool,
    Char,
    Any,
}

fn parse_format(fmt: &str) -> Result<Vec<PfArg>, String> {
    let mut out = Vec::new();
    let b: Vec<char> = fmt.chars().collect();
    let mut i = 0;
    while i < b.len() {
        if b[i] != '%' {
            i += 1;
            continue;
        }
        i += 1;
        if i >= b.len() {
            return Err("the format string ends with a lone `%`".into());
        }
        if b[i] == '%' {
            i += 1;
            continue;
        }
        while i < b.len() && matches!(b[i], '0' | '-' | '+' | ' ' | '#') {
            i += 1;
        }
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        if i < b.len() && b[i] == '.' {
            i += 1;
            while i < b.len() && b[i].is_ascii_digit() {
                i += 1;
            }
        }
        if i >= b.len() {
            return Err("the format string ends inside a `%` specifier".into());
        }
        out.push(match b[i] {
            'd' | 'i' | 'x' | 'X' | 'o' | 'u' => PfArg::Int,
            'f' | 'F' | 'e' | 'E' | 'g' | 'G' | 'M' => PfArg::Float,
            's' => PfArg::Str,
            'b' => PfArg::Bool,
            'c' => PfArg::Char,
            'O' | 'A' => PfArg::Any,
            c => return Err(format!("the format specifier `%{}` is not supported", c)),
        });
        i += 1;
    }
    Ok(out)
}

impl<'g> Checker<'g> {
    pub(crate) fn check_let_decl_pub(&mut self, decl: &LetDecl, container: &Sym) {
        self.check_let_decl(decl, false, container);
    }

    fn inst_sig(&mut self, sig: &MemberSig) -> (Vec<Ty>, Ty) {
        let fresh: Vec<Ty> = (0..sig.ngen).map(|_| self.fresh()).collect();
        let ps = sig.params.iter().map(|p| subst_gen(&p.ty, &fresh)).collect();
        (ps, subst_gen(&sig.ret, &fresh))
    }

    fn sig_string(&self, name: &str, sig: &MemberSig) -> String {
        let mut pr = Printer::new(None);
        let ps: Vec<String> = sig
            .params
            .iter()
            .map(|p| format!("{}{}: {}", if p.optional { "?" } else { "" }, p.name, pr.show(&p.ty)))
            .collect();
        format!("{}({})", name, ps.join(", "))
    }

    pub(crate) fn method_as_value(&mut self, e: &Expr, name: &str, cands: Vec<Arc<MemberSig>>, consumed: usize, expected: &Ty) {
        if cands.iter().any(|c| matches!(c.js, JsRef::Component { .. })) {
            self.component_not_called(e.span, name);
            return;
        }
        let pick = cands.iter().find(|c| c.is_property).or_else(|| if cands.len() == 1 { cands.first() } else { None });
        match pick {
            Some(sig) if sig.is_property || (sig.params.len() == 1 && !sig.params[0].optional) => {
                let (ps, ret) = self.inst_sig(sig);
                let t = if sig.is_property { ret } else { fun(ps[0].clone(), ret) };
                self.res.insert(e.id, ResEntry { res: Res::Method(sig.clone()), consumed });
                self.unify_at(e.span, expected, &t);
            }
            _ => {
                let opts: Vec<String> = cands.iter().map(|c| format!("  {}", self.sig_string(name, c))).collect();
                self.err(
                    Diagnostic::error(
                        "overload",
                        "Method used without arguments",
                        e.span,
                        format!("`{}` is a method that needs its arguments, but none were given.", name),
                    )
                    .hint(format!("It can be called like:\n{}", opts.join("\n"))),
                );
            }
        }
    }

    pub(crate) fn check_app(&mut self, e: &Expr, f: &Expr, args: &[Expr], expected: &Ty) {
        let mut fname = "this function".to_string();
        let fty: Ty;
        let mut inst_last: Option<usize> = None;
        if let ExprKind::Ident(path) = &f.kind {
            fname = path.dotted();
            match self.resolve_path(path, f.span) {
                None => {
                    for a in args {
                        let t = self.fresh();
                        self.check(a, &t);
                    }
                    return;
                }
                Some(Found::Methods(cands, consumed)) => {
                    if consumed != path.parts.len() {
                        self.err(Diagnostic::error("unsupported", "Not supported in elc", f.span, "Members of method results cannot be accessed directly."));
                        return;
                    }
                    self.check_method_call(e, f, &fname, cands, args, expected);
                    return;
                }
                Some(Found::Value(res, scheme, consumed)) => {
                    if let Res::Value(info) = &res {
                        if consumed == path.parts.len() {
                            if matches!(info.js, JsRef::Component { .. }) && args.len() != info.arity as usize {
                                self.component_not_called(e.span, &fname);
                            }
                            self.check_import_args(&info.js, &fname, args, e.span);
                        }
                    }
                    let pf = match &res {
                        Res::Value(info) if consumed == path.parts.len() => match &info.js {
                            JsRef::Model(p) if p.len() == 1 && matches!(&*p[0], "sprintf" | "printfn" | "failwithf") => Some(p[0].clone()),
                            _ => None,
                        },
                        _ => None,
                    };
                    if let Some(kind) = pf {
                        self.res.insert(f.id, ResEntry { res: res.clone(), consumed });
                        fty = self.printf_type(&kind, args, e.span);
                    } else {
                        fty = self.instantiate_found(f, path, res, scheme, consumed, None);
                        if path.parts.len() > consumed {
                            inst_last = Some(path.parts.len() - 1);
                        }
                    }
                }
            }
        } else {
            fty = self.fresh();
            self.check(f, &fty);
            if matches!(f.kind, ExprKind::Field(..)) {
                inst_last = Some(0);
            }
        }
        self.set_ty(f.id, &fty);
        // `s.Replace("a", "b")`-style tupled arguments to built-in instance methods
        let mut arg_list: Vec<&Expr> = args.iter().collect();
        if let (Some(idx), 1) = (inst_last, args.len()) {
            if self.inst.get(&(f.id, idx)).map_or(false, |m| m.is_method) {
                if let ExprKind::Tuple(items) = &args[0].kind {
                    arg_list = items.iter().collect();
                }
            }
        }
        let mut cur = fty;
        let mut broken = false;
        for (i, a) in arg_list.iter().enumerate() {
            if broken {
                let t = self.fresh();
                self.check(a, &t);
                continue;
            }
            let cs = self.infer.shallow(&cur);
            match &*cs {
                TyK::Fun(p, r) => {
                    self.ctx.push(ExpectCtx::FnArg { name: fname.clone(), idx: i });
                    self.check(a, p);
                    self.ctx.pop();
                    cur = r.clone();
                }
                TyK::Var(_) => {
                    let p = self.fresh();
                    let r = self.fresh();
                    self.infer.unify(&cs, &fun(p.clone(), r.clone()));
                    self.ctx.push(ExpectCtx::FnArg { name: fname.clone(), idx: i });
                    self.check(a, &p);
                    self.ctx.pop();
                    cur = r;
                }
                TyK::Err => {
                    let t = self.fresh();
                    self.check(a, &t);
                    cur = err_ty();
                }
                _ => {
                    let ts = self.show(&cs);
                    self.err(
                        Diagnostic::error(
                            "not-a-function",
                            "Too many arguments",
                            a.span,
                            format!("`{}` is not a function (it has type `{}`) or has already received all of its arguments, so it cannot be applied to this.", fname, ts),
                        )
                        .hint("Did you pass too many arguments, or forget an operator or parentheses?"),
                    );
                    let t = self.fresh();
                    self.check(a, &t);
                    broken = true;
                }
            }
        }
        if !broken {
            self.unify_at(e.span, expected, &cur);
        }
    }

    pub(crate) fn component_not_called(&mut self, span: Span, name: &str) {
        self.err(
            Diagnostic::error("unsupported", "Not supported in elc", span, format!("`{}` is an imported React component; it can only be called with all of its arguments.", name))
                .hint("Feliz turns each call into `createElement(...)`; wrap it in a lambda if you need a function value."),
        );
    }

    /// Fable's `import`/`importDefault`/`importAll`/`importSideEffects` compile to static imports, so their arguments must
    /// be string literals and the call must be complete.
    pub(crate) fn check_import_args(&mut self, js: &JsRef, name: &str, args: &[Expr], span: Span) {
        let JsRef::Model(p) = js else { return };
        if !(p.len() == 2 && &*p[0] == "JsInterop" && matches!(&*p[1], "import" | "importDefault" | "importAll" | "importSideEffects")) {
            return;
        }
        let want = if &*p[1] == "import" { 2 } else { 1 };
        let bad = args.iter().find(|a| !matches!(a.kind, ExprKind::Lit(Lit::Str(_))));
        if args.len() != want || bad.is_some() {
            self.err(
                Diagnostic::error("unsupported", "Not supported in elc", bad.map_or(span, |a| a.span), format!("The arguments of `{}` must be string literals.", name))
                    .hint("Imports are resolved when compiling (as in Fable), e.g. `importDefault \"some-package\"` or `import \"Button\" \"some-package\"`."),
            );
        }
    }

    fn printf_type(&mut self, kind: &str, args: &[Expr], span: Span) -> Ty {
        let ret = match kind {
            "sprintf" => prim("string"),
            "printfn" => unit_ty(),
            _ => self.fresh(),
        };
        match args.first().map(|a| &a.kind) {
            Some(ExprKind::Lit(Lit::Str(fmt))) => match parse_format(fmt) {
                Ok(specs) => {
                    let mut ps = vec![prim("string")];
                    for s in specs {
                        ps.push(match s {
                            PfArg::Int => prim("int"),
                            PfArg::Float => prim("float"),
                            PfArg::Str => prim("string"),
                            PfArg::Bool => prim("bool"),
                            PfArg::Char => prim("char"),
                            PfArg::Any => self.fresh(),
                        });
                    }
                    funs(&ps, ret)
                }
                Err(msg) => {
                    self.err(Diagnostic::error("format", "Bad format string", args[0].span, format!("I cannot use this format string: {}.", msg)));
                    err_ty()
                }
            },
            Some(_) => {
                self.err(
                    Diagnostic::error("format", "Bad format string", args[0].span, format!("The first argument of `{}` must be a string literal so I can check the other arguments.", kind))
                        .hint("Use a literal like \"Count: %d\", or string interpolation $\"Count: {n}\"."),
                );
                err_ty()
            }
            None => {
                let _ = span;
                funs(&[prim("string")], ret)
            }
        }
    }

    pub(crate) fn check_method_call(&mut self, e: &Expr, f: &Expr, name: &str, cands: Vec<Arc<MemberSig>>, args: &[Expr], expected: &Ty) {
        let mut names: Vec<Sym> = Vec::new();
        for c in &cands {
            for p in &c.params {
                if !names.contains(&p.name) {
                    names.push(p.name.clone());
                }
            }
        }
        let items = call_items(args, &names);
        for bad in unmatched_named(args, &names) {
            self.err(
                Diagnostic::error(
                    "named-argument",
                    "Named argument does not exist",
                    bad.span,
                    format!("In a call to `{}`, `x = y` is read as a named argument, but this method has no parameter with that name.", name),
                )
                .hint("To compare two values, compute the comparison first (`let same = a = b`) or wrap it in an extra pair of parentheses."),
            );
        }
        let consumed = if let ExprKind::Ident(p) = &f.kind { p.parts.len() } else { 1 };
        let viable_cands: Vec<(Arc<MemberSig>, Vec<Option<usize>>)> =
            cands.iter().filter_map(|c| viable(c, &items).map(|s| (c.clone(), s))).collect();
        if viable_cands.is_empty() {
            let opts: Vec<String> = cands.iter().map(|c| format!("  {}", self.sig_string(name, c))).collect();
            self.err(
                Diagnostic::error(
                    "overload",
                    "No matching overload",
                    e.span,
                    format!("`{}` cannot be called with {} argument{}.", name, items.len(), if items.len() == 1 { "" } else { "s" }),
                )
                .hint(format!("It can be called like:\n{}", opts.join("\n"))),
            );
            for (_, a) in &items {
                let t = self.fresh();
                self.check(a, &t);
            }
            return;
        }
        if viable_cands.len() == 1 {
            let (sig, slots) = viable_cands.into_iter().next().unwrap();
            let (ptys, ret) = self.inst_sig(&sig);
            for (j, s) in slots.iter().enumerate() {
                if let Some(i) = s {
                    self.ctx.push(ExpectCtx::FnArg { name: name.to_string(), idx: j });
                    self.check(items[*i].1, &ptys[j]);
                    self.ctx.pop();
                }
            }
            self.finish_call(e, f, consumed, sig, slots, ret, expected);
            return;
        }
        // several candidates: infer the arguments once, then select by trial unification
        let arg_tys: Vec<Ty> = items.iter().map(|_| self.fresh()).collect();
        for ((_, a), t) in items.iter().zip(arg_tys.iter()) {
            self.check(a, t);
        }
        let mut ok: Vec<usize> = Vec::new();
        for (ci, (sig, slots)) in viable_cands.iter().enumerate() {
            let snap = self.infer.snapshot();
            let (ptys, _) = self.inst_sig(sig);
            let mut good = true;
            for (j, s) in slots.iter().enumerate() {
                if let Some(i) = s {
                    if !self.infer.unify(&arg_tys[*i], &ptys[j]) {
                        good = false;
                        break;
                    }
                }
            }
            self.infer.rollback(snap);
            if good {
                ok.push(ci);
            }
        }
        if ok.len() > 1 {
            let non_low: Vec<usize> = ok.iter().copied().filter(|i| !viable_cands[*i].0.low_priority).collect();
            if !non_low.is_empty() {
                ok = non_low;
            }
        }
        if ok.len() > 1 {
            let full: Vec<usize> = ok.iter().copied().filter(|i| viable_cands[*i].1.iter().all(|s| s.is_some())).collect();
            if !full.is_empty() {
                ok = full;
            }
        }
        match ok.len() {
            1 => {
                let (sig, slots) = viable_cands[ok[0]].clone();
                let (ptys, ret) = self.inst_sig(&sig);
                for (j, s) in slots.iter().enumerate() {
                    if let Some(i) = s {
                        self.unify_at(items[*i].1.span, &ptys[j], &arg_tys[*i]);
                    }
                }
                self.finish_call(e, f, consumed, sig, slots, ret, expected);
            }
            0 => {
                let actual: Vec<String> = arg_tys.iter().map(|t| format!("`{}`", self.show(t))).collect();
                let opts: Vec<String> = viable_cands.iter().map(|(c, _)| format!("  {}", self.sig_string(name, c))).collect();
                self.err(
                    Diagnostic::error(
                        "overload",
                        "No matching overload",
                        e.span,
                        format!("None of the overloads of `{}` accept {}.", name, if actual.is_empty() { "no arguments".to_string() } else { format!("an argument of type {}", actual.join(", ")) }),
                    )
                    .hint(format!("The overloads are:\n{}", opts.join("\n"))),
                );
            }
            _ => {
                let opts: Vec<String> = ok.iter().map(|i| format!("  {}", self.sig_string(name, &viable_cands[*i].0))).collect();
                self.err(
                    Diagnostic::error(
                        "overload",
                        "Ambiguous overload",
                        e.span,
                        format!("I cannot tell which overload of `{}` you mean, because the argument's type is not known well enough yet.", name),
                    )
                    .hint(format!("Add a type annotation to the argument (for example `fun (s: string) -> ...`). Candidates:\n{}", opts.join("\n"))),
                );
            }
        }
    }

    fn finish_call(&mut self, e: &Expr, f: &Expr, consumed: usize, sig: Arc<MemberSig>, slots: Vec<Option<usize>>, ret: Ty, expected: &Ty) {
        self.res.insert(f.id, ResEntry { res: Res::Method(sig.clone()), consumed });
        self.calls.insert(e.id, CallInfo { sig, slots });
        self.unify_at(e.span, expected, &ret);
    }

    // ------------------------------------------------------------------ computation expressions
    fn ce_type(&self, kind: CeKind, t: &Ty) -> Ty {
        match kind {
            CeKind::Async => con("Async", vec![t.clone()]),
            CeKind::Task => con("System.Threading.Tasks.Task", vec![t.clone()]),
            CeKind::Promise => con("Fable.Core.JS.Promise", vec![t.clone()]),
        }
    }

    pub(crate) fn check_ce(&mut self, e: &Expr, builder: &str, body: &Expr, expected: &Ty) {
        let kind = match builder {
            "async" => CeKind::Async,
            "task" => CeKind::Task,
            _ => CeKind::Promise,
        };
        let t = self.fresh();
        let mty = self.ce_type(kind, &t);
        self.unify_at(e.span, expected, &mty);
        self.in_ce.push(kind);
        self.check_ce_expr(body, kind, &t);
        self.in_ce.pop();
    }

    pub(crate) fn check_ce_expr(&mut self, e: &Expr, kind: CeKind, t: &Ty) {
        self.set_ty(e.id, t);
        match &e.kind {
            ExprKind::LetBang(p, rhs, body) => {
                let a = self.fresh();
                let m = self.ce_type(kind, &a);
                self.check(rhs, &m);
                let mark = self.env.mark();
                let mut binds = Vec::new();
                self.check_pat(p, &a, &mut binds, None);
                self.add_pat_binds(binds);
                self.check_ce_expr(body, kind, t);
                self.env.restore(mark);
            }
            ExprKind::DoBang(rhs, rest) => {
                let m = self.ce_type(kind, &unit_ty());
                self.check(rhs, &m);
                match rest {
                    Some(r) => self.check_ce_expr(r, kind, t),
                    None => {
                        self.unify_at(e.span, t, &unit_ty());
                    }
                }
            }
            ExprKind::Return(x) => self.check(x, t),
            ExprKind::ReturnBang(x) => {
                let m = self.ce_type(kind, t);
                self.check(x, &m);
            }
            ExprKind::Let(decl, body) => {
                let mark = self.env.mark();
                let dummy: Sym = "".into();
                self.check_let_decl_pub(decl, &dummy);
                self.check_ce_expr(body, kind, t);
                self.env.restore(mark);
            }
            ExprKind::Seq(items) => {
                for (i, it) in items.iter().enumerate() {
                    if i + 1 == items.len() {
                        self.check_ce_expr(it, kind, t);
                    } else {
                        self.check_ce_expr(it, kind, &unit_ty());
                    }
                }
            }
            ExprKind::If(c, th, el) => {
                self.ctx.push(ExpectCtx::IfCond);
                self.check(c, &prim("bool"));
                self.ctx.pop();
                self.check_ce_expr(th, kind, t);
                match el {
                    Some(el) => self.check_ce_expr(el, kind, t),
                    None => {
                        self.unify_at(e.span, t, &unit_ty());
                    }
                }
            }
            ExprKind::Match(scrut, arms) => {
                let st = self.fresh();
                self.check(scrut, &st);
                self.check_arms_ce(arms, &st, t, scrut.span, "match", Some(kind));
            }
            ExprKind::Try(body, arms) => {
                self.check_ce_expr(body, kind, t);
                let exn = prim("exn");
                for arm in arms {
                    let mark = self.env.mark();
                    let mut binds = Vec::new();
                    self.check_pat(&arm.pat, &exn, &mut binds, None);
                    self.add_pat_binds(binds);
                    self.check_ce_expr(&arm.body, kind, t);
                    self.env.restore(mark);
                }
            }
            ExprKind::TryFinally(body, fin) => {
                self.check_ce_expr(body, kind, t);
                let ft = self.fresh();
                self.check(fin, &ft);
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
                self.check_ce_expr(body, kind, &unit_ty());
                self.env.restore(mark);
                self.unify_at(e.span, t, &unit_ty());
            }
            _ => self.check(e, t),
        }
    }

    pub(crate) fn check_ce_stmt(&mut self, e: &Expr, _expected: &Ty) {
        self.err(
            Diagnostic::error(
                "ce-outside",
                "Only valid inside async/task/promise",
                e.span,
                "`let!`, `do!`, `return` and `return!` can only be used directly inside an `async { }`, `task { }` or `promise { }` block (not inside a lambda or nested function).",
            ),
        );
    }
}
