//! Type representation and unification (levels-based, with simple kind constraints).
use std::fmt::Write;
use std::sync::Arc;

pub type Sym = Arc<str>;
pub type Ty = Arc<TyK>;

#[derive(Debug, PartialEq)]
pub enum TyK {
    Var(u32),
    Gen(u32),
    Con(Sym, Vec<Ty>),
    Fun(Ty, Ty),
    Tuple(Vec<Ty>),
    /// Anonymous record; fields sorted by name.
    Anon(Vec<(Sym, Ty)>),
    Err,
}

pub fn con(name: &str, args: Vec<Ty>) -> Ty {
    Arc::new(TyK::Con(name.into(), args))
}
pub fn prim(name: &str) -> Ty {
    con(name, Vec::new())
}
pub fn fun(a: Ty, b: Ty) -> Ty {
    Arc::new(TyK::Fun(a, b))
}
pub fn funs(params: &[Ty], ret: Ty) -> Ty {
    params.iter().rev().fold(ret, |acc, p| fun(p.clone(), acc))
}
pub fn list_of(t: Ty) -> Ty {
    con("list", vec![t])
}
pub fn array_of(t: Ty) -> Ty {
    con("array", vec![t])
}
pub fn option_of(t: Ty) -> Ty {
    con("option", vec![t])
}
pub fn tuple(ts: Vec<Ty>) -> Ty {
    Arc::new(TyK::Tuple(ts))
}
pub fn err_ty() -> Ty {
    Arc::new(TyK::Err)
}
pub fn unit_ty() -> Ty {
    prim("unit")
}

// Kind flags on inference variables.
pub const K_EQ: u8 = 1;
pub const K_CMP: u8 = 2 | 1;
pub const K_NUM: u8 = 4 | 2 | 1;
pub const K_ADD: u8 = 8;

#[derive(Clone, Debug)]
pub struct Scheme {
    /// Kind flags of each quantified variable `Gen(i)`.
    pub kinds: Vec<u8>,
    pub ty: Ty,
}

impl Scheme {
    pub fn mono(ty: Ty) -> Scheme {
        Scheme { kinds: Vec::new(), ty }
    }
}

#[derive(Clone)]
struct VarInfo {
    link: Option<Ty>,
    level: u32,
    kind: u8,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Fail {
    Mismatch,
    Occurs,
    Kind(u8),
}

pub struct Infer {
    vars: Vec<VarInfo>,
    trail: Vec<u32>,
    pub level: u32,
    pub last_fail: Fail,
    /// Variables carrying NUM/ADD kinds, to be defaulted to `int` at the end of a top-level binding.
    pub pending_default: Vec<u32>,
}

impl Infer {
    pub fn new() -> Infer {
        Infer { vars: Vec::new(), trail: Vec::new(), level: 0, last_fail: Fail::Mismatch, pending_default: Vec::new() }
    }

    pub fn fresh(&mut self) -> Ty {
        let id = self.vars.len() as u32;
        self.vars.push(VarInfo { link: None, level: self.level, kind: 0 });
        Arc::new(TyK::Var(id))
    }

    pub fn fresh_kind(&mut self, kind: u8) -> Ty {
        let id = self.vars.len() as u32;
        self.vars.push(VarInfo { link: None, level: self.level, kind });
        if kind & (K_ADD | 4) != 0 {
            self.pending_default.push(id);
        }
        Arc::new(TyK::Var(id))
    }

    pub fn enter(&mut self) {
        self.level += 1;
    }
    pub fn exit(&mut self) {
        self.level -= 1;
    }

    pub fn snapshot(&self) -> usize {
        self.trail.len()
    }

    pub fn rollback(&mut self, snap: usize) {
        while self.trail.len() > snap {
            let v = self.trail.pop().unwrap();
            self.vars[v as usize].link = None;
        }
    }

    /// Follow variable links at the head.
    pub fn shallow(&self, t: &Ty) -> Ty {
        let mut cur = t.clone();
        loop {
            match &*cur {
                TyK::Var(v) => match &self.vars[*v as usize].link {
                    Some(n) => {
                        let n = n.clone();
                        cur = n;
                    }
                    None => return cur,
                },
                _ => return cur,
            }
        }
    }

    pub fn zonk(&self, t: &Ty) -> Ty {
        let t = self.shallow(t);
        match &*t {
            TyK::Con(n, args) if !args.is_empty() => Arc::new(TyK::Con(n.clone(), args.iter().map(|a| self.zonk(a)).collect())),
            TyK::Fun(a, b) => fun(self.zonk(a), self.zonk(b)),
            TyK::Tuple(ts) => tuple(ts.iter().map(|a| self.zonk(a)).collect()),
            TyK::Anon(fs) => Arc::new(TyK::Anon(fs.iter().map(|(n, t)| (n.clone(), self.zonk(t))).collect())),
            _ => t,
        }
    }

    pub fn var_kind(&self, v: u32) -> u8 {
        self.vars[v as usize].kind
    }

    fn check_kind(&mut self, kind: u8, t: &Ty) -> bool {
        let t = self.shallow(t);
        match &*t {
            TyK::Err | TyK::Gen(_) => true,
            TyK::Var(v) => {
                let vi = &mut self.vars[*v as usize];
                let newk = vi.kind | kind;
                if newk != vi.kind {
                    vi.kind = newk;
                    if newk & (K_ADD | 4) != 0 {
                        self.pending_default.push(*v);
                    }
                }
                true
            }
            TyK::Con(n, args) => {
                let name: &str = n;
                if kind & 4 != 0 && !matches!(name, "int" | "float") {
                    self.last_fail = Fail::Kind(K_NUM);
                    return false;
                }
                if kind & 8 != 0 && !matches!(name, "int" | "float" | "string") {
                    self.last_fail = Fail::Kind(K_ADD);
                    return false;
                }
                if kind & 3 != 0 {
                    let k = kind & 3;
                    for a in args.clone() {
                        if !self.check_kind(k, &a) {
                            return false;
                        }
                    }
                }
                true
            }
            TyK::Fun(..) => {
                if kind & 3 != 0 {
                    self.last_fail = Fail::Kind(kind & 3);
                    false
                } else {
                    kind == 0
                }
            }
            TyK::Tuple(ts) => {
                if kind & (4 | 8) != 0 {
                    self.last_fail = Fail::Kind(kind & (4 | 8));
                    return false;
                }
                for a in ts.clone() {
                    if !self.check_kind(kind & 3, &a) {
                        return false;
                    }
                }
                true
            }
            TyK::Anon(fs) => {
                if kind & (4 | 8) != 0 {
                    self.last_fail = Fail::Kind(kind & (4 | 8));
                    return false;
                }
                for (_, a) in fs.clone() {
                    if !self.check_kind(kind & 3, &a) {
                        return false;
                    }
                }
                true
            }
        }
    }

    /// Adjust levels of variables inside `t` to at most `level`; fail on occurs.
    fn adjust(&mut self, var: u32, level: u32, t: &Ty) -> bool {
        let t = self.shallow(t);
        match &*t {
            TyK::Var(v) => {
                if *v == var {
                    self.last_fail = Fail::Occurs;
                    return false;
                }
                let vi = &mut self.vars[*v as usize];
                if vi.level > level {
                    vi.level = level;
                }
                true
            }
            TyK::Con(_, args) => args.clone().iter().all(|a| self.adjust(var, level, a)),
            TyK::Fun(a, b) => self.adjust(var, level, &a.clone()) && self.adjust(var, level, &b.clone()),
            TyK::Tuple(ts) => ts.clone().iter().all(|a| self.adjust(var, level, a)),
            TyK::Anon(fs) => fs.clone().iter().all(|(_, a)| self.adjust(var, level, a)),
            _ => true,
        }
    }

    fn bind(&mut self, v: u32, t: &Ty) -> bool {
        let (level, kind) = {
            let vi = &self.vars[v as usize];
            (vi.level, vi.kind)
        };
        if !self.adjust(v, level, t) {
            return false;
        }
        if kind != 0 && !self.check_kind(kind, t) {
            return false;
        }
        self.vars[v as usize].link = Some(t.clone());
        self.trail.push(v);
        true
    }

    pub fn unify(&mut self, a: &Ty, b: &Ty) -> bool {
        let a = self.shallow(a);
        let b = self.shallow(b);
        if Arc::ptr_eq(&a, &b) {
            return true;
        }
        match (&*a, &*b) {
            (TyK::Err, _) | (_, TyK::Err) => true,
            (TyK::Var(x), TyK::Var(y)) => {
                if x == y {
                    return true;
                }
                // merge kinds into the surviving variable (bind x -> y)
                let kx = self.vars[*x as usize].kind;
                if kx != 0 {
                    self.check_kind(kx, &b);
                }
                self.bind(*x, &b)
            }
            (TyK::Var(x), _) => self.bind(*x, &b),
            (_, TyK::Var(y)) => self.bind(*y, &a),
            (TyK::Con(n1, a1), TyK::Con(n2, a2)) => {
                if n1 != n2 || a1.len() != a2.len() {
                    self.last_fail = Fail::Mismatch;
                    return false;
                }
                for (x, y) in a1.iter().zip(a2.iter()) {
                    if !self.unify(x, y) {
                        return false;
                    }
                }
                true
            }
            (TyK::Fun(p1, r1), TyK::Fun(p2, r2)) => self.unify(p1, p2) && self.unify(r1, r2),
            (TyK::Tuple(t1), TyK::Tuple(t2)) => {
                if t1.len() != t2.len() {
                    self.last_fail = Fail::Mismatch;
                    return false;
                }
                for (x, y) in t1.iter().zip(t2.iter()) {
                    if !self.unify(x, y) {
                        return false;
                    }
                }
                true
            }
            (TyK::Anon(f1), TyK::Anon(f2)) => {
                if f1.len() != f2.len() || f1.iter().zip(f2.iter()).any(|(x, y)| x.0 != y.0) {
                    self.last_fail = Fail::Mismatch;
                    return false;
                }
                for (x, y) in f1.iter().zip(f2.iter()) {
                    if !self.unify(&x.1, &y.1) {
                        return false;
                    }
                }
                true
            }
            _ => {
                self.last_fail = Fail::Mismatch;
                false
            }
        }
    }

    /// Replace variables deeper than the current level by `Gen` indices. Returns (type, kinds).
    pub fn generalize(&mut self, t: &Ty) -> Scheme {
        let mut map: Vec<(u32, u32)> = Vec::new();
        let mut kinds = Vec::new();
        let ty = self.gen_rec(t, &mut map, &mut kinds);
        Scheme { kinds, ty }
    }

    fn gen_rec(&mut self, t: &Ty, map: &mut Vec<(u32, u32)>, kinds: &mut Vec<u8>) -> Ty {
        let t = self.shallow(t);
        match &*t {
            TyK::Var(v) => {
                let vi = self.vars[*v as usize].clone();
                if vi.level > self.level && vi.kind & (4 | 8) != 0 {
                    // numeric/`+`-constrained variables are never generalized (F# defaults them to int)
                    self.vars[*v as usize].level = self.level;
                    t
                } else if vi.level > self.level {
                    if let Some((_, g)) = map.iter().find(|(x, _)| x == v) {
                        return Arc::new(TyK::Gen(*g));
                    }
                    let g = map.len() as u32;
                    map.push((*v, g));
                    kinds.push(vi.kind);
                    Arc::new(TyK::Gen(g))
                } else {
                    t
                }
            }
            TyK::Con(n, args) if !args.is_empty() => {
                let args2: Vec<Ty> = args.clone().iter().map(|a| self.gen_rec(a, map, kinds)).collect();
                Arc::new(TyK::Con(n.clone(), args2))
            }
            TyK::Fun(a, b) => {
                let (a, b) = (a.clone(), b.clone());
                fun(self.gen_rec(&a, map, kinds), self.gen_rec(&b, map, kinds))
            }
            TyK::Tuple(ts) => {
                let ts = ts.clone();
                tuple(ts.iter().map(|a| self.gen_rec(a, map, kinds)).collect())
            }
            TyK::Anon(fs) => {
                let fs = fs.clone();
                Arc::new(TyK::Anon(fs.iter().map(|(n, a)| (n.clone(), self.gen_rec(a, map, kinds))).collect()))
            }
            _ => t,
        }
    }

    pub fn instantiate(&mut self, s: &Scheme) -> Ty {
        if s.kinds.is_empty() {
            return s.ty.clone();
        }
        let fresh: Vec<Ty> = s.kinds.iter().map(|k| if *k == 0 { self.fresh() } else { self.fresh_kind(*k) }).collect();
        subst_gen(&s.ty, &fresh)
    }

    pub fn instantiate_with(&mut self, s: &Scheme) -> (Ty, Vec<Ty>) {
        let fresh: Vec<Ty> = s.kinds.iter().map(|k| if *k == 0 { self.fresh() } else { self.fresh_kind(*k) }).collect();
        (subst_gen(&s.ty, &fresh), fresh)
    }

    /// Prevent generalization of `t`'s free variables by lowering their level to the current one.
    pub fn lower_to_current(&mut self, t: &Ty) {
        let level = self.level;
        self.lower_rec(t, level);
    }
    fn lower_rec(&mut self, t: &Ty, level: u32) {
        let t = self.shallow(t);
        match &*t {
            TyK::Var(v) => {
                let vi = &mut self.vars[*v as usize];
                if vi.level > level {
                    vi.level = level;
                }
            }
            TyK::Con(_, args) => args.clone().iter().for_each(|a| self.lower_rec(a, level)),
            TyK::Fun(a, b) => {
                let (a, b) = (a.clone(), b.clone());
                self.lower_rec(&a, level);
                self.lower_rec(&b, level);
            }
            TyK::Tuple(ts) => ts.clone().iter().for_each(|a| self.lower_rec(a, level)),
            TyK::Anon(fs) => fs.clone().iter().for_each(|(_, a)| self.lower_rec(a, level)),
            _ => {}
        }
    }

    /// Bind remaining numeric-constrained variables to `int`.
    pub fn apply_defaults(&mut self) {
        let pend = std::mem::take(&mut self.pending_default);
        for v in pend {
            if self.vars[v as usize].link.is_none() {
                let kind = self.vars[v as usize].kind;
                if kind & (K_ADD | 4) != 0 {
                    let t = Arc::new(TyK::Var(v));
                    let int = prim("int");
                    self.unify(&t, &int);
                }
            }
        }
    }

    pub fn is_unresolved(&self, t: &Ty) -> bool {
        matches!(&*self.shallow(t), TyK::Var(_))
    }

    /// Does `t` contain any unresolved type variable?
    pub fn has_vars(&self, t: &Ty) -> bool {
        let t = self.shallow(t);
        match &*t {
            TyK::Var(_) => true,
            TyK::Con(_, a) => a.iter().any(|x| self.has_vars(x)),
            TyK::Fun(a, b) => self.has_vars(a) || self.has_vars(b),
            TyK::Tuple(ts) => ts.iter().any(|x| self.has_vars(x)),
            TyK::Anon(fs) => fs.iter().any(|(_, x)| self.has_vars(x)),
            _ => false,
        }
    }
}

pub fn subst_gen(t: &Ty, args: &[Ty]) -> Ty {
    match &**t {
        TyK::Gen(i) => args.get(*i as usize).cloned().unwrap_or_else(err_ty),
        TyK::Con(n, a) if !a.is_empty() => Arc::new(TyK::Con(n.clone(), a.iter().map(|x| subst_gen(x, args)).collect())),
        TyK::Fun(a, b) => fun(subst_gen(a, args), subst_gen(b, args)),
        TyK::Tuple(ts) => tuple(ts.iter().map(|x| subst_gen(x, args)).collect()),
        TyK::Anon(fs) => Arc::new(TyK::Anon(fs.iter().map(|(n, x)| (n.clone(), subst_gen(x, args))).collect())),
        _ => t.clone(),
    }
}

/// Pretty printer with F#-style type variable names.
pub struct Printer<'a> {
    pub infer: Option<&'a Infer>,
    names: Vec<u32>,
}

fn short(name: &str) -> &str {
    name.rsplit('.').next().unwrap_or(name)
}

impl<'a> Printer<'a> {
    pub fn new(infer: Option<&'a Infer>) -> Printer<'a> {
        Printer { infer, names: Vec::new() }
    }

    pub fn show(&mut self, t: &Ty) -> String {
        let mut s = String::new();
        self.go(t, 0, &mut s);
        s
    }

    fn var_name(&mut self, id: u32) -> String {
        let idx = match self.names.iter().position(|x| *x == id) {
            Some(i) => i,
            None => {
                self.names.push(id);
                self.names.len() - 1
            }
        };
        let letter = (b'a' + (idx % 26) as u8) as char;
        if idx >= 26 {
            format!("'{}{}", letter, idx / 26)
        } else {
            format!("'{}", letter)
        }
    }

    // prec: 0 = top, 1 = function argument side, 2 = tuple element / postfix arg
    fn go(&mut self, t: &Ty, prec: u8, out: &mut String) {
        let t = match self.infer {
            Some(i) => i.shallow(t),
            None => t.clone(),
        };
        match &*t {
            TyK::Var(v) => {
                let n = self.var_name(1000 + *v);
                out.push_str(&n);
            }
            TyK::Gen(g) => {
                let n = self.var_name(*g);
                out.push_str(&n);
            }
            TyK::Err => out.push_str("?"),
            TyK::Con(n, args) => {
                let name = short(n);
                if args.is_empty() {
                    out.push_str(name);
                } else if matches!(name, "list" | "option" | "array") && args.len() == 1 {
                    self.go(&args[0], 2, out);
                    let _ = write!(out, " {}", name);
                } else {
                    out.push_str(name);
                    out.push('<');
                    for (i, a) in args.iter().enumerate() {
                        if i > 0 {
                            out.push_str(", ");
                        }
                        self.go(a, 0, out);
                    }
                    out.push('>');
                }
            }
            TyK::Fun(a, b) => {
                if prec > 0 {
                    out.push('(');
                }
                self.go(a, 1, out);
                out.push_str(" -> ");
                self.go(b, 0, out);
                if prec > 0 {
                    out.push(')');
                }
            }
            TyK::Tuple(ts) => {
                if prec > 1 {
                    out.push('(');
                }
                for (i, a) in ts.iter().enumerate() {
                    if i > 0 {
                        out.push_str(" * ");
                    }
                    self.go(a, 2, out);
                }
                if prec > 1 {
                    out.push(')');
                }
            }
            TyK::Anon(fs) => {
                out.push_str("{| ");
                for (i, (n, a)) in fs.iter().enumerate() {
                    if i > 0 {
                        out.push_str("; ");
                    }
                    let _ = write!(out, "{}: ", n);
                    self.go(a, 0, out);
                }
                out.push_str(" |}");
            }
        }
    }
}
