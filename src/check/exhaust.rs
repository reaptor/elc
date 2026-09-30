//! Pattern-match exhaustiveness and redundancy (Maranget's usefulness algorithm).
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq)]
pub enum CtorKey {
    Idx(u32),
    Lit(String),
    Single,
}

#[derive(Clone, Debug)]
pub struct Ctor {
    pub key: CtorKey,
    pub arity: usize,
    pub name: String,
    /// All constructors of the type (None for infinite domains such as int/string literals).
    pub siblings: Option<Arc<Vec<(CtorKey, String, usize)>>>,
    pub kind: CtorShape,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CtorShape {
    Union,
    Nil,
    Cons,
    Bool,
    Tuple,
    Other,
}

#[derive(Clone, Debug)]
pub enum SPat {
    Wild,
    Con(Ctor, Vec<SPat>),
    Or(Vec<SPat>),
}

fn expand(rows: &[Vec<SPat>]) -> Vec<Vec<SPat>> {
    let mut out = Vec::new();
    for r in rows {
        expand_row(r, &mut out);
    }
    out
}

fn expand_row(r: &[SPat], out: &mut Vec<Vec<SPat>>) {
    match r.first() {
        Some(SPat::Or(alts)) => {
            for a in alts {
                let mut nr = vec![a.clone()];
                nr.extend_from_slice(&r[1..]);
                expand_row(&nr, out);
            }
        }
        _ => out.push(r.to_vec()),
    }
}

fn specialize(rows: &[Vec<SPat>], c: &Ctor) -> Vec<Vec<SPat>> {
    let mut out = Vec::new();
    for r in rows {
        match &r[0] {
            SPat::Con(c2, args) if c2.key == c.key => {
                let mut nr = args.clone();
                nr.extend_from_slice(&r[1..]);
                out.push(nr);
            }
            SPat::Wild => {
                let mut nr = vec![SPat::Wild; c.arity];
                nr.extend_from_slice(&r[1..]);
                out.push(nr);
            }
            _ => {}
        }
    }
    out
}

fn default_rows(rows: &[Vec<SPat>]) -> Vec<Vec<SPat>> {
    rows.iter().filter(|r| matches!(r[0], SPat::Wild)).map(|r| r[1..].to_vec()).collect()
}

fn fmt_ctor(c: &Ctor, args: &[String]) -> String {
    match c.kind {
        CtorShape::Nil => "[]".into(),
        CtorShape::Cons => format!("{} :: {}", args[0], args[1]),
        CtorShape::Tuple => format!("({})", args.join(", ")),
        CtorShape::Bool | CtorShape::Union | CtorShape::Other => {
            if args.is_empty() {
                c.name.clone()
            } else if args.len() == 1 {
                format!("{} {}", c.name, args[0])
            } else {
                format!("{}({})", c.name, args.join(", "))
            }
        }
    }
}

fn sibling_to_ctor(c: &Ctor, key: &CtorKey, name: &str, arity: usize) -> Ctor {
    let kind = match (c.kind, name) {
        (CtorShape::Nil | CtorShape::Cons, "[]") => CtorShape::Nil,
        (CtorShape::Nil | CtorShape::Cons, _) => CtorShape::Cons,
        (k, _) => k,
    };
    Ctor { key: key.clone(), arity, name: name.to_string(), siblings: c.siblings.clone(), kind }
}

/// Returns a witness (one pattern string per column) of a value not matched by any row, if any.
pub fn missing(rows: &[Vec<SPat>], n: usize) -> Option<Vec<String>> {
    if n == 0 {
        return if rows.is_empty() { Some(vec![]) } else { None };
    }
    let rows = expand(rows);
    let mut heads: Vec<Ctor> = Vec::new();
    for r in &rows {
        if let SPat::Con(c, _) = &r[0] {
            if !heads.iter().any(|h| h.key == c.key) {
                heads.push(c.clone());
            }
        }
    }
    if let Some(first) = heads.first() {
        if let Some(sibs) = &first.siblings {
            // finite domain
            if heads.len() == sibs.len() {
                for (key, name, arity) in sibs.iter() {
                    let c = sibling_to_ctor(first, key, name, *arity);
                    let spec = specialize(&rows, &c);
                    if let Some(w) = missing(&spec, c.arity + n - 1) {
                        let (args, rest) = w.split_at(c.arity);
                        let mut out = vec![fmt_ctor(&c, args)];
                        out.extend_from_slice(rest);
                        return Some(out);
                    }
                }
                return None;
            } else {
                // some constructor unseen: default matrix decides
                let def = default_rows(&rows);
                if let Some(mut w) = missing(&def, n - 1) {
                    let (key, name, arity) = sibs.iter().find(|(k, _, _)| !heads.iter().any(|h| &h.key == k)).unwrap();
                    let c = sibling_to_ctor(first, key, name, *arity);
                    let args: Vec<String> = (0..c.arity).map(|_| "_".to_string()).collect();
                    let mut out = vec![fmt_ctor(&c, &args)];
                    out.append(&mut w);
                    return Some(out);
                }
                return None;
            }
        }
    }
    // infinite domain (literals) or all wild
    let def = default_rows(&rows);
    if let Some(mut w) = missing(&def, n - 1) {
        let mut out = vec!["_".to_string()];
        out.append(&mut w);
        return Some(out);
    }
    None
}

/// Is `pat` (single column) useful w.r.t. the earlier rows? (false => redundant)
pub fn is_useful(rows: &[Vec<SPat>], v: &[SPat]) -> bool {
    if v.is_empty() {
        return rows.is_empty();
    }
    let rows = expand(rows);
    match &v[0] {
        SPat::Or(alts) => alts.iter().any(|a| {
            let mut nv = vec![a.clone()];
            nv.extend_from_slice(&v[1..]);
            is_useful(&rows, &nv)
        }),
        SPat::Con(c, args) => {
            let spec = specialize(&rows, c);
            let mut nv = args.clone();
            nv.extend_from_slice(&v[1..]);
            is_useful(&spec, &nv)
        }
        SPat::Wild => {
            let mut heads: Vec<Ctor> = Vec::new();
            for r in &rows {
                if let SPat::Con(c, _) = &r[0] {
                    if !heads.iter().any(|h| h.key == c.key) {
                        heads.push(c.clone());
                    }
                }
            }
            if let Some(first) = heads.first() {
                if let Some(sibs) = &first.siblings {
                    if heads.len() == sibs.len() {
                        return sibs.iter().any(|(k, n, a)| {
                            let c = sibling_to_ctor(first, k, n, *a);
                            let spec = specialize(&rows, &c);
                            let mut nv = vec![SPat::Wild; c.arity];
                            nv.extend_from_slice(&v[1..]);
                            is_useful(&spec, &nv)
                        });
                    }
                }
            }
            is_useful(&default_rows(&rows), &v[1..])
        }
    }
}
