//! Recursive-descent parser for the F# subset with F#'s offside rule applied via a context stack.
use crate::ast::*;
use crate::diag::Diagnostic;
use crate::lexer::{lex, lex_range, InterpPart, Kw, Name, Tok, Token};
use crate::span::Span;

pub struct Abort;
type PResult<T> = Result<T, Abort>;

#[derive(Clone, Copy)]
struct Ctx {
    col: u32,
    bracket: bool,
}

pub struct Parser<'a> {
    src: &'a str,
    toks: Vec<Token>,
    pos: usize,
    ctx: Vec<Ctx>,
    pub diags: Vec<Diagnostic>,
    next_id: u32,
    last_err_pos: usize,
}

pub fn parse_file(src: &str) -> (File, Vec<Diagnostic>) {
    let lexed = lex(src);
    let mut p = Parser {
        src,
        toks: lexed.tokens,
        pos: 0,
        ctx: Vec::new(),
        diags: lexed.diags,
        next_id: 0,
        last_err_pos: usize::MAX,
    };
    let decls = p.parse_file_decls();
    let file = File { decls, node_count: p.next_id };
    (file, p.diags)
}

fn binop_prec(op: &str) -> Option<(u8, bool)> {
    match op {
        "||" => Some((1, false)),
        "&&" => Some((2, false)),
        "|" | "->" | "<-" | ":>" | ":?>" | ":=" | "=>" => None,
        "::" => Some((5, true)),
        "**" => Some((8, true)),
        _ => {
            let c = op.as_bytes()[0];
            match c {
                b'<' | b'>' | b'=' | b'|' | b'&' | b'$' | b'!' => Some((3, false)),
                b'^' | b'@' => Some((4, true)),
                b'+' | b'-' => Some((6, false)),
                b'*' | b'/' | b'%' => Some((7, false)),
                _ => None,
            }
        }
    }
}

fn describe(t: &Tok) -> String {
    match t {
        Tok::Ident(n) => format!("the name `{}`", n),
        Tok::TypeVar(n) => format!("the type variable `{}`", n),
        Tok::Int(n) => format!("the number `{}`", n),
        Tok::Float(n) => format!("the number `{}`", n),
        Tok::Str(_) | Tok::Interp(_) => "a string".to_string(),
        Tok::Char(_) => "a character".to_string(),
        Tok::Kw(k) => format!("the keyword `{}`", kw_text(*k)),
        Tok::Op(o) => format!("the operator `{}`", o),
        Tok::LParen => "`(`".into(),
        Tok::RParen => "`)`".into(),
        Tok::LBracket => "`[`".into(),
        Tok::RBracket => "`]`".into(),
        Tok::LBrace => "`{`".into(),
        Tok::RBrace => "`}`".into(),
        Tok::LBrackBar => "`[|`".into(),
        Tok::BarRBrack => "`|]`".into(),
        Tok::LBraceBar => "`{|`".into(),
        Tok::BarRBrace => "`|}`".into(),
        Tok::LAttr => "`[<`".into(),
        Tok::RAttr => "`>]`".into(),
        Tok::Comma => "`,`".into(),
        Tok::Semi => "`;`".into(),
        Tok::Colon => "`:`".into(),
        Tok::Dot => "`.`".into(),
        Tok::DotDot => "`..`".into(),
        Tok::Underscore => "`_`".into(),
        Tok::Eof => "the end of the file".into(),
    }
}

fn kw_text(k: Kw) -> &'static str {
    match k {
        Kw::And => "and", Kw::As => "as", Kw::Begin => "begin", Kw::Do => "do", Kw::DoBang => "do!",
        Kw::Done => "done", Kw::Downto => "downto", Kw::Elif => "elif", Kw::Else => "else", Kw::End => "end",
        Kw::False => "false", Kw::Finally => "finally", Kw::For => "for", Kw::Fun => "fun",
        Kw::Function => "function", Kw::If => "if", Kw::In => "in", Kw::Inline => "inline",
        Kw::Internal => "internal", Kw::Let => "let", Kw::LetBang => "let!", Kw::Match => "match",
        Kw::MatchBang => "match!", Kw::Member => "member", Kw::Module => "module", Kw::Mutable => "mutable",
        Kw::Namespace => "namespace", Kw::New => "new", Kw::Null => "null", Kw::Of => "of", Kw::Open => "open",
        Kw::Private => "private", Kw::Public => "public", Kw::Rec => "rec", Kw::Return => "return",
        Kw::ReturnBang => "return!", Kw::Static => "static", Kw::Then => "then", Kw::To => "to",
        Kw::True => "true", Kw::Try => "try", Kw::Type => "type", Kw::Use => "use", Kw::UseBang => "use!",
        Kw::When => "when", Kw::While => "while", Kw::With => "with", Kw::Yield => "yield",
        Kw::YieldBang => "yield!", Kw::Unsupported => "<reserved>",
    }
}

impl<'a> Parser<'a> {
    // ---------------------------------------------------------------- token helpers
    fn t(&self) -> &Token {
        &self.toks[self.pos]
    }
    fn kind(&self) -> &Tok {
        &self.toks[self.pos].kind
    }
    fn peek_at(&self, n: usize) -> &Tok {
        let i = (self.pos + n).min(self.toks.len() - 1);
        &self.toks[i].kind
    }
    fn tok_at(&self, n: usize) -> &Token {
        let i = (self.pos + n).min(self.toks.len() - 1);
        &self.toks[i]
    }
    fn advance(&mut self) {
        if self.pos < self.toks.len() - 1 {
            self.pos += 1;
        }
    }
    fn prev_hi(&self) -> u32 {
        if self.pos == 0 { 0 } else { self.toks[self.pos - 1].hi }
    }
    fn is_kw(&self, k: Kw) -> bool {
        matches!(self.kind(), Tok::Kw(x) if *x == k)
    }
    fn is_op(&self, s: &str) -> bool {
        matches!(self.kind(), Tok::Op(o) if &**o == s)
    }
    fn eat_kw(&mut self, k: Kw) -> bool {
        if self.is_kw(k) {
            self.advance();
            true
        } else {
            false
        }
    }
    fn eat_op(&mut self, s: &str) -> bool {
        if self.is_op(s) {
            self.advance();
            true
        } else {
            false
        }
    }
    fn next_id(&mut self) -> u32 {
        let i = self.next_id;
        self.next_id += 1;
        i
    }
    fn mk(&mut self, kind: ExprKind, span: Span) -> Expr {
        Expr { kind, span, id: self.next_id() }
    }
    fn mkp(&mut self, kind: PatKind, span: Span) -> Pat {
        Pat { kind, span, id: self.next_id() }
    }

    fn error_at(&mut self, span: Span, title: &str, msg: String) -> Abort {
        if self.last_err_pos != self.pos {
            self.diags.push(Diagnostic::error("syntax", title, span, msg));
            self.last_err_pos = self.pos;
        }
        Abort
    }
    fn unexpected(&mut self, expecting: &str) -> Abort {
        let t = self.t().clone();
        let what = describe(&t.kind);
        let span = if matches!(t.kind, Tok::Eof) {
            let p = self.prev_hi();
            Span::new(p.saturating_sub(1), p)
        } else {
            t.span()
        };
        self.error_at(span, "Syntax problem", format!("I was expecting {}, but I found {} instead.", expecting, what))
    }
    fn unsupported(&mut self, span: Span, what: &str, hint: &str) -> Abort {
        self.last_err_pos = usize::MAX;
        self.diags.push(
            Diagnostic::error(
                "unsupported",
                "Not supported in elc",
                span,
                format!("{} is not supported by elc.", what),
            )
            .hint(hint),
        );
        Abort
    }
    fn expect_kw(&mut self, k: Kw, what: &str) -> PResult<()> {
        if self.eat_kw(k) {
            Ok(())
        } else {
            Err(self.unexpected(what))
        }
    }
    fn expect_tok(&mut self, t: Tok, what: &str) -> PResult<Token> {
        if *self.kind() == t {
            let tok = self.t().clone();
            self.advance();
            Ok(tok)
        } else {
            Err(self.unexpected(what))
        }
    }
    fn expect_op(&mut self, s: &str) -> PResult<()> {
        if self.eat_op(s) {
            Ok(())
        } else {
            Err(self.unexpected(&format!("`{}`", s)))
        }
    }
    fn ident(&mut self, what: &str) -> PResult<Ident> {
        if let Tok::Ident(n) = self.kind() {
            let id = Ident { name: n.clone(), span: self.t().span() };
            self.advance();
            Ok(id)
        } else {
            Err(self.unexpected(what))
        }
    }

    // ---------------------------------------------------------------- offside machinery
    fn top_col(&self) -> u32 {
        self.ctx.last().map_or(0, |c| c.col)
    }
    fn hard_col(&self) -> u32 {
        self.ctx.iter().rev().find(|c| !c.bracket).map_or(0, |c| c.col)
    }
    fn is_closer(t: &Tok) -> bool {
        matches!(t, Tok::RParen | Tok::RBracket | Tok::RBrace | Tok::BarRBrack | Tok::BarRBrace | Tok::RAttr)
    }
    fn infix_exempt(t: &Token, top: u32) -> bool {
        if let Tok::Op(o) = &t.kind {
            if o.as_ref() == "|" || o.as_ref() == "->" {
                return false;
            }
            return t.col + o.len() as u32 + 1 >= top;
        }
        false
    }
    fn cont_token(t: &Tok) -> bool {
        match t {
            Tok::Kw(k) => matches!(k, Kw::Then | Kw::Else | Kw::Elif | Kw::With | Kw::And | Kw::In | Kw::Of | Kw::Done | Kw::End | Kw::Finally),
            Tok::Op(o) => o.as_ref() == "|" || o.as_ref() == "->",
            _ => Self::is_closer(t),
        }
    }
    /// The next token is on a new line left of the current context (or EOF): the current expression ends.
    fn offside(&self) -> bool {
        let t = self.t();
        if matches!(t.kind, Tok::Eof) {
            return true;
        }
        if !t.nl {
            return false;
        }
        let top = self.top_col();
        if t.col < top {
            return !Self::infix_exempt(t, top);
        }
        if t.col == top {
            return !Self::infix_exempt(t, top) && !Self::cont_token(&t.kind);
        }
        false
    }
    /// At a new item of the current block (same column, new line).
    fn at_new_item(&self) -> bool {
        let t = self.t();
        t.nl && t.col == self.top_col() && !matches!(t.kind, Tok::Eof) && !Self::cont_token(&t.kind) && !Self::infix_exempt(t, self.top_col())
    }
    fn push_ctx(&mut self, bracket: bool) {
        let col = self.t().col;
        self.ctx.push(Ctx { col, bracket });
    }
    fn pop_ctx(&mut self) {
        self.ctx.pop();
    }

    // ---------------------------------------------------------------- file / declarations
    fn parse_file_decls(&mut self) -> Vec<Decl> {
        let mut decls = Vec::new();
        self.ctx.push(Ctx { col: 0, bracket: false });
        while !matches!(self.kind(), Tok::Eof) {
            match self.parse_top_decl(true) {
                Ok(Some(d)) => decls.push(d),
                Ok(None) => {}
                Err(Abort) => self.resync(0),
            }
        }
        decls
    }

    /// Skip tokens until the next token that starts a line at column <= `col` and could start a declaration.
    fn resync(&mut self, col: u32) {
        let start = self.pos;
        loop {
            if matches!(self.kind(), Tok::Eof) {
                break;
            }
            self.advance();
            let t = self.t();
            if matches!(t.kind, Tok::Eof) {
                break;
            }
            if t.nl && t.col <= col && self.pos > start {
                break;
            }
        }
    }

    fn parse_attrs(&mut self) -> PResult<Vec<Attr>> {
        let mut attrs = Vec::new();
        while matches!(self.kind(), Tok::LAttr) {
            self.advance();
            loop {
                let start = self.t().lo;
                let id = self.long_ident("an attribute name")?;
                let mut name = id.dotted();
                if let Some(s) = name.strip_suffix("Attribute") {
                    name = s.to_string();
                }
                let mut args = Vec::new();
                if matches!(self.kind(), Tok::LParen) {
                    let e = self.parse_atom()?;
                    match e.kind {
                        ExprKind::Tuple(items) => args = items,
                        ExprKind::Lit(Lit::Unit) => {}
                        _ => args.push(e),
                    }
                }
                attrs.push(Attr { name, args, span: Span::new(start, self.prev_hi()) });
                if matches!(self.kind(), Tok::Semi) {
                    self.advance();
                    continue;
                }
                break;
            }
            self.expect_tok(Tok::RAttr, "`>]` to close the attribute")?;
        }
        Ok(attrs)
    }

    fn long_ident(&mut self, what: &str) -> PResult<LongIdent> {
        let mut parts = vec![self.ident(what)?];
        while matches!(self.kind(), Tok::Dot) && matches!(self.peek_at(1), Tok::Ident(_)) && !self.t().sp_after {
            self.advance();
            parts.push(self.ident(what)?);
        }
        Ok(LongIdent { parts })
    }

    fn vis(&mut self) -> Vis {
        if self.eat_kw(Kw::Private) {
            Vis::Private
        } else if self.eat_kw(Kw::Internal) {
            Vis::Internal
        } else if self.eat_kw(Kw::Public) {
            Vis::Public
        } else {
            Vis::Public
        }
    }

    fn parse_decl_list(&mut self) -> PResult<Vec<Decl>> {
        // Parses declarations in an indented block (after `module X =`).
        let mut decls = Vec::new();
        if self.offside_for_block_start() {
            return Err(self.unexpected("an indented declaration"));
        }
        self.push_ctx(false);
        let col = self.top_col();
        loop {
            if matches!(self.kind(), Tok::Eof) || (self.t().nl && self.t().col < col) {
                break;
            }
            match self.parse_top_decl(false) {
                Ok(Some(d)) => decls.push(d),
                Ok(None) => {}
                Err(Abort) => self.resync(col),
            }
        }
        self.pop_ctx();
        Ok(decls)
    }

    fn offside_for_block_start(&self) -> bool {
        let t = self.t();
        matches!(t.kind, Tok::Eof) || (t.nl && t.col <= self.hard_col() && self.ctx.len() > 1)
    }

    fn parse_top_decl(&mut self, file_level: bool) -> PResult<Option<Decl>> {
        let attrs = self.parse_attrs()?;
        let start = self.t().lo;
        match self.kind().clone() {
            Tok::Kw(Kw::Module) => {
                self.advance();
                let vis = self.vis();
                let name_l = self.long_ident("a module name")?;
                let name = Ident { name: name_l.dotted().into(), span: name_l.span() };
                if self.eat_op("=") {
                    let decls = self.parse_decl_list()?;
                    Ok(Some(Decl::Module(ModuleDecl { name, decls, vis, attrs, span: Span::new(start, self.prev_hi()) })))
                } else if file_level {
                    // top-level module declaration: rest of file belongs to it
                    let mut decls = Vec::new();
                    while !matches!(self.kind(), Tok::Eof) {
                        match self.parse_top_decl(false) {
                            Ok(Some(d)) => decls.push(d),
                            Ok(None) => {}
                            Err(Abort) => self.resync(0),
                        }
                    }
                    Ok(Some(Decl::Module(ModuleDecl { name, decls, vis, attrs, span: Span::new(start, self.prev_hi()) })))
                } else {
                    Err(self.unexpected("`=` after the module name"))
                }
            }
            Tok::Kw(Kw::Namespace) => {
                self.advance();
                let name = if matches!(self.kind(), Tok::Kw(Kw::Unsupported)) {
                    // `namespace global`
                    self.advance();
                    None
                } else {
                    Some(self.long_ident("a namespace name")?)
                };
                let mut decls = Vec::new();
                while !matches!(self.kind(), Tok::Eof) && !self.is_kw(Kw::Namespace) {
                    match self.parse_top_decl(false) {
                        Ok(Some(d)) => decls.push(d),
                        Ok(None) => {}
                        Err(Abort) => self.resync(0),
                    }
                }
                Ok(Some(Decl::Namespace(NamespaceDecl { name, decls })))
            }
            Tok::Kw(Kw::Open) => {
                self.advance();
                let id = self.long_ident("a module or namespace name")?;
                Ok(Some(Decl::Open(id)))
            }
            Tok::Kw(Kw::Let) => {
                let d = self.parse_let_decl(attrs.clone(), true)?;
                Ok(Some(Decl::Let(d, attrs)))
            }
            Tok::Kw(Kw::Type) => {
                let decls = self.parse_type_decls(attrs)?;
                Ok(Some(Decl::Type(decls)))
            }
            Tok::Kw(Kw::Do) => {
                self.advance();
                let e = self.parse_block()?;
                Ok(Some(Decl::Do(e)))
            }
            Tok::Kw(Kw::Unsupported) => {
                let sp = self.t().span();
                let text = self.src[sp.lo as usize..sp.hi as usize].to_string();
                Err(self.unsupported(
                    sp,
                    &format!("`{}`", text),
                    "elc supports modules, records, unions and functions; classes, interfaces and similar constructs are not available.",
                ))
            }
            Tok::Eof => Ok(None),
            _ => {
                if !attrs.is_empty() {
                    return Err(self.unexpected("a declaration after the attribute"));
                }
                // top-level expression statement
                let e = self.parse_stmt_expr()?;
                Ok(Some(Decl::Do(e)))
            }
        }
    }

    // ---------------------------------------------------------------- let
    fn parse_let_decl(&mut self, attrs: Vec<Attr>, top: bool) -> PResult<LetDecl> {
        let start = self.t().lo;
        self.expect_kw(Kw::Let, "`let`")?;
        let is_rec = self.eat_kw(Kw::Rec);
        let mut bindings = Vec::new();
        bindings.push(self.parse_binding(attrs, top)?);
        while self.is_kw(Kw::And) {
            self.advance();
            bindings.push(self.parse_binding(Vec::new(), top)?);
        }
        Ok(LetDecl { is_rec, bindings, span: Span::new(start, self.prev_hi()) })
    }

    fn starts_pat_atom(&self) -> bool {
        let t = self.t();
        if t.nl && self.offside() {
            return false;
        }
        match &t.kind {
            Tok::Ident(_) | Tok::Underscore | Tok::LParen | Tok::LBracket | Tok::LBrackBar | Tok::LBrace => true,
            Tok::Int(_) | Tok::Float(_) | Tok::Str(_) | Tok::Char(_) => true,
            Tok::Kw(Kw::True) | Tok::Kw(Kw::False) | Tok::Kw(Kw::Null) => true,
            _ => false,
        }
    }

    fn parse_binding(&mut self, attrs: Vec<Attr>, _top: bool) -> PResult<Binding> {
        let start = self.t().lo;
        let mut inline = false;
        loop {
            if self.eat_kw(Kw::Inline) {
                inline = true;
            } else if self.is_kw(Kw::Mutable) {
                let sp = self.t().span();
                return Err(self.unsupported(sp, "`let mutable`", "Use immutable values and return updated copies (e.g. `{ model with ... }`)."));
            } else {
                break;
            }
        }
        let vis = self.vis();
        let mut inline_constraints: Vec<(Name, String)> = Vec::new();
        let op_head = matches!(self.kind(), Tok::LParen) && matches!(self.peek_at(1), Tok::Op(_)) && matches!(self.peek_at(2), Tok::RParen);
        // `let a, b = …`: a name directly followed by a comma starts a tuple pattern, not a function
        let tuple_head = matches!(self.kind(), Tok::Ident(_)) && matches!(self.peek_at(1), Tok::Comma);
        let (head, params, ty_params) = if op_head || (matches!(self.kind(), Tok::Ident(_)) && !tuple_head) {
            // function or value
            let is_fn_start = matches!(self.kind(), Tok::Ident(_));
            let _ = is_fn_start;
            let id = if op_head {
                let sp = self.t().span();
                self.advance();
                let name = if let Tok::Op(o) = self.kind().clone() { o } else { unreachable!() };
                self.advance();
                self.advance();
                Ident { name, span: sp }
            } else {
                self.ident("a name")?
            };
            let mut ty_params = Vec::new();
            if self.is_op("<") && !self.t().sp_before {
                self.advance();
                loop {
                    if let Tok::TypeVar(n) = self.kind().clone() {
                        ty_params.push(n);
                        self.advance();
                    } else {
                        return Err(self.unexpected("a type variable like `'T`"));
                    }
                    if !matches!(self.kind(), Tok::Comma) {
                        break;
                    }
                    self.advance();
                }
                inline_constraints = self.parse_constraints()?;
                self.eat_gt()?;
            }
            // a single lowercase identifier followed directly by `=`/`:` is a value; otherwise params
            let mut params = Vec::new();
            while self.starts_pat_atom() {
                params.push(self.parse_pat_atom()?);
            }
            (BindHead::Fn(id), params, ty_params)
        } else {
            let p = self.parse_pat_atom_or_tuple()?;
            (BindHead::Pat(p), Vec::new(), Vec::new())
        };
        let mut ret = None;
        if matches!(self.kind(), Tok::Colon) {
            self.advance();
            ret = Some(self.parse_type()?);
        }
        let mut constraints = inline_constraints;
        if self.is_kw(Kw::When) {
            self.advance();
            loop {
                let tv = match self.kind().clone() {
                    Tok::TypeVar(n) => n,
                    _ => return Err(self.unexpected("a type variable in the constraint")),
                };
                self.advance();
                self.expect_tok(Tok::Colon, "`:`")?;
                let c = self.ident("a constraint name")?;
                constraints.push((tv, c.name.to_string()));
                if self.eat_kw(Kw::And) {
                    continue;
                }
                break;
            }
        }
        self.expect_op("=").map_err(|_| Abort)?;
        let body = self.parse_block()?;
        let id = self.next_id();
        Ok(Binding { id, head, params, ret, body, vis, inline, ty_params, attrs, span: Span::new(start, self.prev_hi()), constraints })
    }

    /// `when 'a : comparison and 'b : equality` (inside `<...>` or after a signature)
    fn parse_constraints(&mut self) -> PResult<Vec<(Name, String)>> {
        let mut out = Vec::new();
        if !self.is_kw(Kw::When) {
            return Ok(out);
        }
        self.advance();
        loop {
            let tv = match self.kind().clone() {
                Tok::TypeVar(n) => n,
                _ => return Err(self.unexpected("a type variable in the constraint")),
            };
            self.advance();
            self.expect_tok(Tok::Colon, "`:`")?;
            let c = self.ident("a constraint name")?;
            out.push((tv, c.name.to_string()));
            if self.eat_kw(Kw::And) {
                continue;
            }
            break;
        }
        Ok(out)
    }

    fn eat_gt(&mut self) -> PResult<()> {
        let is_gt = match self.kind() {
            Tok::Op(o) if o.starts_with('>') => true,
            _ => false,
        };
        if !is_gt {
            return Err(self.unexpected("`>` to close the type arguments"));
        }
        let (rest, lo) = {
            let t = self.t();
            if let Tok::Op(o) = &t.kind {
                (o[1..].to_string(), t.lo)
            } else {
                unreachable!()
            }
        };
        if rest.is_empty() {
            self.advance();
        } else {
            let t = &mut self.toks[self.pos];
            t.kind = Tok::Op(rest.as_str().into());
            t.lo = lo + 1;
        }
        Ok(())
    }

    // ---------------------------------------------------------------- types
    fn parse_type_decls(&mut self, attrs: Vec<Attr>) -> PResult<Vec<TypeDecl>> {
        let mut out = Vec::new();
        let mut attrs = attrs;
        self.expect_kw(Kw::Type, "`type`")?;
        loop {
            let start = self.t().lo;
            let vis_pre = self.vis();
            let name = self.ident("a type name")?;
            let mut params = Vec::new();
            if self.is_op("<") && !self.t().sp_before {
                self.advance();
                loop {
                    if let Tok::TypeVar(n) = self.kind().clone() {
                        params.push(n);
                        self.advance();
                    } else {
                        return Err(self.unexpected("a type parameter like `'a`"));
                    }
                    if !matches!(self.kind(), Tok::Comma) {
                        break;
                    }
                    self.advance();
                }
                self.parse_constraints()?;
                self.eat_gt()?;
            }
            let vis = if vis_pre != Vis::Public { vis_pre } else { self.vis() };
            if matches!(self.kind(), Tok::LParen) {
                let sp = self.t().span();
                return Err(self.unsupported(sp, "classes (types with a constructor)", "Use a record (`type T = { ... }`) or a discriminated union instead."));
            }
            let kind = if self.eat_op("=") {
                self.parse_type_body()?
            } else {
                TypeKind::Opaque
            };
            out.push(TypeDecl { name, params, kind, attrs: std::mem::take(&mut attrs), vis, span: Span::new(start, self.prev_hi()) });
            if self.is_kw(Kw::And) {
                self.advance();
                attrs = self.parse_attrs()?;
                continue;
            }
            break;
        }
        Ok(out)
    }

    fn parse_type_body(&mut self) -> PResult<TypeKind> {
        self.push_ctx(false);
        let r = self.parse_type_body_inner();
        self.pop_ctx();
        r
    }

    fn parse_type_body_inner(&mut self) -> PResult<TypeKind> {
        // `type T = private | A`: the cases would be hidden from other files, which elc does not enforce
        let sp = self.t().span();
        if self.vis() != Vis::Public {
            return Err(self.unsupported(sp, "A `private` or `internal` representation", "Remove the modifier: the cases or fields of a type are visible wherever the type is."));
        }
        match self.kind().clone() {
            Tok::LBrace => {
                self.advance();
                self.push_ctx(true);
                let mut fields = Vec::new();
                loop {
                    if matches!(self.kind(), Tok::RBrace) {
                        break;
                    }
                    if self.is_kw(Kw::Mutable) {
                        let sp = self.t().span();
                        return Err(self.unsupported(sp, "`mutable` record fields", "Records are immutable; create updated copies with `{ r with ... }`."));
                    }
                    let name = self.ident("a field name")?;
                    self.expect_tok(Tok::Colon, "`:` after the field name")?;
                    let ty = self.parse_type()?;
                    fields.push(Field { name, ty });
                    if matches!(self.kind(), Tok::Semi) {
                        self.advance();
                        continue;
                    }
                    if self.at_new_item() {
                        continue;
                    }
                    break;
                }
                self.pop_ctx();
                self.expect_tok(Tok::RBrace, "`}` to close the record type")?;
                Ok(TypeKind::Record(fields))
            }
            Tok::Kw(Kw::Static) | Tok::Kw(Kw::Member) | Tok::LAttr => self.parse_members(),
            Tok::Ident(n) if &*n == "class" => Err(self.unsupported(self.t().span(), "`class`", "")),
            Tok::Kw(Kw::Unsupported) => {
                let sp = self.t().span();
                let text = self.src[sp.lo as usize..sp.hi as usize].to_string();
                if text == "class" && matches!(self.peek_at(1), Tok::Kw(Kw::End)) {
                    self.advance();
                    self.advance();
                    return Ok(TypeKind::Opaque);
                }
                Err(self.unsupported(sp, &format!("`{}` types", text), "Use records and discriminated unions instead."))
            }
            Tok::Op(o) if &*o == "|" => self.parse_union(),
            Tok::Ident(_) => {
                let is_union = matches!(self.peek_at(1), Tok::Kw(Kw::Of)) || matches!(self.peek_at(1), Tok::Op(o) if &**o == "|")
                    || (self.tok_at(1).nl && matches!(self.peek_at(1), Tok::Op(o) if &**o == "|"));
                if is_union {
                    self.parse_union()
                } else {
                    Ok(TypeKind::Alias(self.parse_type()?))
                }
            }
            _ => Ok(TypeKind::Alias(self.parse_type()?)),
        }
    }

    fn parse_union(&mut self) -> PResult<TypeKind> {
        let mut cases = Vec::new();
        self.eat_op("|");
        loop {
            let attrs = self.parse_attrs()?;
            let name = self.ident("a case name")?;
            let mut fields = Vec::new();
            if self.eat_kw(Kw::Of) {
                loop {
                    let mut fname = None;
                    if let (Tok::Ident(n), Tok::Colon) = (self.kind().clone(), self.peek_at(1).clone()) {
                        fname = Some(n);
                        self.advance();
                        self.advance();
                    }
                    let ty = self.parse_type_postfix()?;
                    fields.push((fname, ty));
                    if self.is_op("*") {
                        self.advance();
                        continue;
                    }
                    break;
                }
            }
            cases.push(Case { name, fields, attrs });
            if self.is_op("|") {
                self.advance();
                continue;
            }
            break;
        }
        Ok(TypeKind::Union(cases))
    }

    fn parse_members(&mut self) -> PResult<TypeKind> {
        let mut members = Vec::new();
        loop {
            let attrs = self.parse_attrs()?;
            let start = self.t().lo;
            let vis = if self.is_kw(Kw::Private) { self.advance(); Vis::Private } else { Vis::Public };
            let is_static = self.eat_kw(Kw::Static);
            if !self.is_kw(Kw::Member) {
                return Err(self.unexpected("`member`"));
            }
            if !is_static {
                let sp = self.t().span();
                return Err(self.unsupported(sp, "instance `member`s", "Only `static member` declarations (binding-style types) are supported."));
            }
            self.advance();
            self.eat_kw(Kw::Inline);
            let name = self.ident("a member name")?;
            let mut params = Vec::new();
            let mut is_property = true;
            if matches!(self.kind(), Tok::LParen) {
                is_property = false;
                self.advance();
                if !matches!(self.kind(), Tok::RParen) {
                    loop {
                        let optional = self.eat_op("?");
                        let pname = self.ident("a parameter name")?;
                        self.expect_tok(Tok::Colon, "`:` and the parameter type (public members must be annotated)")?;
                        let ty = self.parse_type()?;
                        params.push(Param { name: pname.name, ty, optional });
                        if matches!(self.kind(), Tok::Comma) {
                            self.advance();
                            continue;
                        }
                        break;
                    }
                }
                self.expect_tok(Tok::RParen, "`)`")?;
            }
            let mut ret = None;
            if matches!(self.kind(), Tok::Colon) {
                self.advance();
                ret = Some(self.parse_type()?);
            }
            let mut body = None;
            if self.eat_op("=") {
                body = Some(self.parse_block()?);
            }
            members.push(Member { name, is_static, params, is_property, ret, body, attrs, vis, span: Span::new(start, self.prev_hi()) });
            let t = self.t();
            if t.nl && t.col == self.top_col() && matches!(t.kind, Tok::Kw(Kw::Static) | Tok::Kw(Kw::Member) | Tok::LAttr | Tok::Kw(Kw::Private)) {
                continue;
            }
            break;
        }
        Ok(TypeKind::Members(members))
    }

    pub fn parse_type(&mut self) -> PResult<TypeExpr> {
        let first = self.parse_type_tuple()?;
        if self.is_op("->") {
            self.advance();
            let rest = self.parse_type()?;
            let span = first.span.to(rest.span);
            return Ok(TypeExpr { kind: TypeExprKind::Fun(Box::new(first), Box::new(rest)), span });
        }
        Ok(first)
    }

    fn parse_type_tuple(&mut self) -> PResult<TypeExpr> {
        let first = self.parse_type_postfix()?;
        if self.is_op("*") {
            let mut items = vec![first];
            while self.is_op("*") {
                self.advance();
                items.push(self.parse_type_postfix()?);
            }
            let span = items[0].span.to(items.last().unwrap().span);
            return Ok(TypeExpr { kind: TypeExprKind::Tuple(items), span });
        }
        Ok(first)
    }

    fn parse_type_postfix(&mut self) -> PResult<TypeExpr> {
        let mut t = self.parse_type_atom()?;
        loop {
            match self.kind().clone() {
                Tok::Ident(_) if !(self.t().nl && self.offside()) => {
                    let id = self.long_ident("a type name")?;
                    let span = t.span.to(id.span());
                    t = TypeExpr { kind: TypeExprKind::Named(id, vec![t]), span };
                }
                Tok::LBracket if !self.t().sp_before && matches!(self.peek_at(1), Tok::RBracket) => {
                    self.advance();
                    self.advance();
                    let span = Span::new(t.span.lo, self.prev_hi());
                    t = TypeExpr { kind: TypeExprKind::Array(Box::new(t)), span };
                }
                _ => break,
            }
        }
        Ok(t)
    }

    fn parse_type_atom(&mut self) -> PResult<TypeExpr> {
        let start = self.t().lo;
        match self.kind().clone() {
            Tok::TypeVar(n) => {
                self.advance();
                Ok(TypeExpr { kind: TypeExprKind::Var(n), span: Span::new(start, self.prev_hi()) })
            }
            Tok::Underscore => {
                self.advance();
                Ok(TypeExpr { kind: TypeExprKind::Wild, span: Span::new(start, self.prev_hi()) })
            }
            Tok::LParen => {
                self.advance();
                let t = self.parse_type()?;
                self.expect_tok(Tok::RParen, "`)`")?;
                Ok(t)
            }
            Tok::LBraceBar => {
                self.advance();
                // fields are separated by `;` or by a new line at the same column (like record declarations)
                self.push_ctx(true);
                let mut fields = Vec::new();
                let r: PResult<()> = (|| {
                    loop {
                        if matches!(self.kind(), Tok::BarRBrace) {
                            break;
                        }
                        let n = self.ident("a field name")?;
                        self.expect_tok(Tok::Colon, "`:`")?;
                        let ty = self.parse_type()?;
                        fields.push((n, ty));
                        if matches!(self.kind(), Tok::Semi) {
                            self.advance();
                            continue;
                        }
                        if self.at_new_item() {
                            continue;
                        }
                        break;
                    }
                    Ok(())
                })();
                self.pop_ctx();
                r?;
                self.expect_tok(Tok::BarRBrace, "`|}`")?;
                Ok(TypeExpr { kind: TypeExprKind::Anon(fields), span: Span::new(start, self.prev_hi()) })
            }
            Tok::Ident(_) => {
                let id = self.long_ident("a type name")?;
                let mut args = Vec::new();
                if self.is_op("<") && !self.t().sp_before {
                    self.advance();
                    loop {
                        args.push(self.parse_type()?);
                        if matches!(self.kind(), Tok::Comma) {
                            self.advance();
                            continue;
                        }
                        break;
                    }
                    self.eat_gt()?;
                }
                Ok(TypeExpr { kind: TypeExprKind::Named(id, args), span: Span::new(start, self.prev_hi()) })
            }
            _ => Err(self.unexpected("a type")),
        }
    }

    // ---------------------------------------------------------------- patterns
    fn parse_pattern(&mut self) -> PResult<Pat> {
        let mut p = self.parse_pat_or()?;
        while self.is_kw(Kw::As) {
            self.advance();
            let id = self.ident("a name after `as`")?;
            let span = p.span.to(id.span);
            p = self.mkp(PatKind::As(Box::new(p), id), span);
        }
        Ok(p)
    }

    fn parse_pat_or(&mut self) -> PResult<Pat> {
        let mut p = self.parse_pat_tuple()?;
        // `|` in patterns: only when followed by something that is not an arrow context. In match arms
        // the caller handles the leading `|`; here `a | b` means or-pattern.
        while self.is_op("|") && !self.offside_bar() {
            self.advance();
            let q = self.parse_pat_tuple()?;
            let span = p.span.to(q.span);
            p = self.mkp(PatKind::Or(Box::new(p), Box::new(q)), span);
        }
        Ok(p)
    }

    fn offside_bar(&self) -> bool {
        // A `|` at the start of a line is an arm separator, not an or-pattern... but F# allows
        //   | A
        //   | B -> ...
        // where the first line has no arrow. We look ahead: an or-pattern bar continues if there is
        // no `->` before the next newline-started `|`.
        if !self.t().nl {
            return false;
        }
        let mut i = self.pos + 1;
        while i < self.toks.len() {
            let t = &self.toks[i];
            if t.nl {
                return false;
            }
            if matches!(&t.kind, Tok::Op(o) if &**o == "->") {
                return true;
            }
            i += 1;
        }
        false
    }

    fn parse_pat_tuple(&mut self) -> PResult<Pat> {
        let first = self.parse_pat_cons()?;
        if matches!(self.kind(), Tok::Comma) {
            let mut items = vec![first];
            while matches!(self.kind(), Tok::Comma) {
                self.advance();
                items.push(self.parse_pat_cons()?);
            }
            let span = items[0].span.to(items.last().unwrap().span);
            return Ok(self.mkp(PatKind::Tuple(items), span));
        }
        Ok(first)
    }

    fn parse_pat_cons(&mut self) -> PResult<Pat> {
        let head = self.parse_pat_app()?;
        if self.is_op("::") {
            self.advance();
            let tail = self.parse_pat_cons()?;
            let span = head.span.to(tail.span);
            return Ok(self.mkp(PatKind::Cons(Box::new(head), Box::new(tail)), span));
        }
        Ok(head)
    }

    fn parse_pat_app(&mut self) -> PResult<Pat> {
        let start = self.t().lo;
        if let Tok::Ident(n) = self.kind().clone() {
            let is_ctor_start = n.chars().next().map_or(false, |c| c.is_uppercase()) || matches!(self.peek_at(1), Tok::Dot);
            if is_ctor_start {
                let id = self.long_ident("a pattern")?;
                let mut args = Vec::new();
                while self.starts_pat_atom() && !matches!(self.kind(), Tok::Op(_)) {
                    args.push(self.parse_pat_atom()?);
                }
                // Spread a single parenthesised tuple pattern argument is left to the checker.
                let span = Span::new(start, self.prev_hi());
                return Ok(self.mkp(PatKind::Ctor(id, args), span));
            }
        }
        self.parse_pat_atom()
    }

    fn parse_pattern_typed(&mut self) -> PResult<Pat> {
        let p = self.parse_pat_or()?;
        let mut p = if matches!(self.kind(), Tok::Colon) {
            self.advance();
            let ty = self.parse_type()?;
            let span = p.span.to(ty.span);
            self.mkp(PatKind::Typed(Box::new(p), ty), span)
        } else {
            p
        };
        while self.is_kw(Kw::As) {
            self.advance();
            let id = self.ident("a name after `as`")?;
            let span = p.span.to(id.span);
            p = self.mkp(PatKind::As(Box::new(p), id), span);
        }
        Ok(p)
    }

    fn parse_pat_atom_or_tuple(&mut self) -> PResult<Pat> {
        // used for `let` heads like `let a, b = ...` and `let (a, b) = ...`
        self.parse_pat_tuple()
    }

    fn parse_pat_atom(&mut self) -> PResult<Pat> {
        let start = self.t().lo;
        match self.kind().clone() {
            Tok::Underscore => {
                self.advance();
                Ok(self.mkp(PatKind::Wild, Span::new(start, self.prev_hi())))
            }
            Tok::Ident(n) => {
                let upper = n.chars().next().map_or(false, |c| c.is_uppercase());
                if upper || matches!(self.peek_at(1), Tok::Dot) {
                    let id = self.long_ident("a pattern")?;
                    let span = id.span();
                    return Ok(self.mkp(PatKind::Ctor(id, Vec::new()), span));
                }
                let id = self.ident("a name")?;
                let span = id.span;
                Ok(self.mkp(PatKind::Var(id), span))
            }
            Tok::Int(s) => {
                self.advance();
                let v = parse_int(&s);
                Ok(self.mkp(PatKind::Lit(Lit::Int(v)), Span::new(start, self.prev_hi())))
            }
            Tok::Float(f) => {
                self.advance();
                Ok(self.mkp(PatKind::Lit(Lit::Float(f)), Span::new(start, self.prev_hi())))
            }
            Tok::Str(s) => {
                self.advance();
                Ok(self.mkp(PatKind::Lit(Lit::Str(s)), Span::new(start, self.prev_hi())))
            }
            Tok::Char(c) => {
                self.advance();
                Ok(self.mkp(PatKind::Lit(Lit::Char(c)), Span::new(start, self.prev_hi())))
            }
            Tok::Op(o) if &*o == "-" && matches!(self.peek_at(1), Tok::Int(_) | Tok::Float(_)) => {
                self.advance();
                let lit = match self.kind().clone() {
                    Tok::Int(s) => Lit::Int(-parse_int(&s)),
                    Tok::Float(f) => Lit::Float(-f),
                    _ => unreachable!(),
                };
                self.advance();
                Ok(self.mkp(PatKind::Lit(lit), Span::new(start, self.prev_hi())))
            }
            Tok::Kw(Kw::True) => {
                self.advance();
                Ok(self.mkp(PatKind::Lit(Lit::Bool(true)), Span::new(start, self.prev_hi())))
            }
            Tok::Kw(Kw::False) => {
                self.advance();
                Ok(self.mkp(PatKind::Lit(Lit::Bool(false)), Span::new(start, self.prev_hi())))
            }
            Tok::LParen => {
                self.advance();
                if matches!(self.kind(), Tok::RParen) {
                    self.advance();
                    return Ok(self.mkp(PatKind::Unit, Span::new(start, self.prev_hi())));
                }
                self.push_ctx(true);
                let mut items = vec![self.parse_pattern_typed()?];
                while matches!(self.kind(), Tok::Comma) {
                    self.advance();
                    items.push(self.parse_pattern_typed()?);
                }
                let p = if items.len() == 1 {
                    items.pop().unwrap()
                } else {
                    let span = items[0].span.to(items.last().unwrap().span);
                    self.mkp(PatKind::Tuple(items), span)
                };
                self.pop_ctx();
                self.expect_tok(Tok::RParen, "`)` to close the pattern")?;
                let mut p = p;
                p.span = Span::new(start, self.prev_hi());
                Ok(p)
            }
            Tok::LBracket | Tok::LBrackBar => {
                let is_arr = matches!(self.kind(), Tok::LBrackBar);
                self.advance();
                self.push_ctx(true);
                let mut items = Vec::new();
                loop {
                    if matches!(self.kind(), Tok::RBracket | Tok::BarRBrack) {
                        break;
                    }
                    items.push(self.parse_pattern()?);
                    if matches!(self.kind(), Tok::Semi) {
                        self.advance();
                        continue;
                    }
                    if self.at_new_item() {
                        continue;
                    }
                    break;
                }
                self.pop_ctx();
                if is_arr {
                    self.expect_tok(Tok::BarRBrack, "`|]`")?;
                } else {
                    self.expect_tok(Tok::RBracket, "`]`")?;
                }
                let span = Span::new(start, self.prev_hi());
                Ok(self.mkp(if is_arr { PatKind::Array(items) } else { PatKind::List(items) }, span))
            }
            Tok::LBrace => {
                self.advance();
                self.push_ctx(true);
                let mut fields = Vec::new();
                loop {
                    if matches!(self.kind(), Tok::RBrace) {
                        break;
                    }
                    let f = self.long_ident("a field name")?;
                    self.expect_op("=")?;
                    let p = self.parse_pattern()?;
                    fields.push((f, p));
                    if matches!(self.kind(), Tok::Semi) {
                        self.advance();
                        continue;
                    }
                    if self.at_new_item() {
                        continue;
                    }
                    break;
                }
                self.pop_ctx();
                self.expect_tok(Tok::RBrace, "`}`")?;
                let span = Span::new(start, self.prev_hi());
                Ok(self.mkp(PatKind::Record(fields), span))
            }
            _ => Err(self.unexpected("a pattern")),
        }
    }

    // ---------------------------------------------------------------- expressions
    /// Parse an expression sequence as its own offside block (after `=`, `->`, `then`, `else`, ...).
    fn parse_block(&mut self) -> PResult<Expr> {
        if matches!(self.kind(), Tok::Eof) {
            return Err(self.unexpected("an expression"));
        }
        self.push_ctx(false);
        let r = self.parse_seq();
        self.pop_ctx();
        r
    }

    fn seq_end(&self) -> bool {
        let t = self.t();
        matches!(t.kind, Tok::Eof) || Self::is_closer(&t.kind) || self.offside()
    }

    fn parse_seq(&mut self) -> PResult<Expr> {
        let start = self.t().lo;
        let first = self.parse_stmt_expr()?;
        let mut items = vec![first];
        loop {
            if matches!(self.kind(), Tok::Semi) {
                self.advance();
                if self.seq_end() {
                    break;
                }
                items.push(self.parse_stmt_expr()?);
                continue;
            }
            if self.at_new_item() && !self.stmt_follows_blocked() {
                items.push(self.parse_stmt_expr()?);
                continue;
            }
            break;
        }
        if items.len() == 1 {
            return Ok(items.pop().unwrap());
        }
        let span = Span::new(start, self.prev_hi());
        Ok(self.mk(ExprKind::Seq(items), span))
    }

    fn stmt_follows_blocked(&self) -> bool {
        false
    }

    fn parse_stmt_expr(&mut self) -> PResult<Expr> {
        let start = self.t().lo;
        match self.kind().clone() {
            Tok::Kw(Kw::Let) => {
                let decl = self.parse_let_decl(Vec::new(), false)?;
                self.eat_kw(Kw::In);
                let body = if self.seq_end() && !self.at_new_item() {
                    return Err(self.unexpected("an expression after the `let` binding (a `let` cannot be the last line of a block)"));
                } else {
                    self.parse_seq()?
                };
                let span = Span::new(start, self.prev_hi());
                Ok(self.mk(ExprKind::Let(Box::new(decl), Box::new(body)), span))
            }
            Tok::Kw(Kw::LetBang) => {
                self.advance();
                let pat = self.parse_pattern()?;
                self.expect_op("=")?;
                let rhs = self.parse_block()?;
                self.eat_kw(Kw::In);
                if self.seq_end() && !self.at_new_item() {
                    return Err(self.unexpected("an expression after `let!`"));
                }
                let body = self.parse_seq()?;
                let span = Span::new(start, self.prev_hi());
                Ok(self.mk(ExprKind::LetBang(pat, Box::new(rhs), Box::new(body)), span))
            }
            Tok::Kw(Kw::DoBang) => {
                self.advance();
                let rhs = self.parse_block()?;
                let body = if self.at_new_item() { Some(Box::new(self.parse_seq()?)) } else { None };
                let span = Span::new(start, self.prev_hi());
                Ok(self.mk(ExprKind::DoBang(Box::new(rhs), body), span))
            }
            Tok::Kw(Kw::Use) | Tok::Kw(Kw::UseBang) => {
                let sp = self.t().span();
                Err(self.unsupported(sp, "`use`", "Resource disposal (IDisposable) is a .NET concept and is not available."))
            }
            Tok::Kw(Kw::Do) => {
                // `do expr` inside a block
                self.advance();
                self.parse_block()
            }
            _ => {
                let e = self.parse_expr()?;
                if self.is_op("<-") {
                    let sp = self.t().span();
                    return Err(self.unsupported(sp, "assignment with `<-`", "Values are immutable; return an updated copy instead."));
                }
                Ok(e)
            }
        }
    }

    /// Tuple-level expression.
    fn parse_expr(&mut self) -> PResult<Expr> {
        let first = self.parse_binary(1)?;
        if matches!(self.kind(), Tok::Comma) && !self.offside() {
            let mut items = vec![first];
            while matches!(self.kind(), Tok::Comma) && !self.offside() {
                self.advance();
                items.push(self.parse_binary(1)?);
            }
            let span = items[0].span.to(items.last().unwrap().span);
            return Ok(self.mk(ExprKind::Tuple(items), span));
        }
        Ok(first)
    }

    fn cur_binop(&self) -> Option<(Name, u8, bool)> {
        if self.offside() {
            return None;
        }
        match self.kind() {
            Tok::Op(o) => {
                let (p, r) = binop_prec(o)?;
                Some((o.clone(), p, r))
            }
            _ => None,
        }
    }

    fn parse_binary(&mut self, min_prec: u8) -> PResult<Expr> {
        let mut lhs = self.parse_unary()?;
        loop {
            let Some((op, prec, right)) = self.cur_binop() else { break };
            if prec < min_prec {
                break;
            }
            // `a -b` (space before, none after) inside application handled in parse_app; here binary.
            self.advance();
            let next_min = if right { prec } else { prec + 1 };
            // the rhs may start on the next line
            let rhs = self.parse_binary(next_min)?;
            let span = lhs.span.to(rhs.span);
            lhs = self.mk(ExprKind::BinOp(op, Box::new(lhs), Box::new(rhs)), span);
        }
        Ok(lhs)
    }

    fn parse_unary(&mut self) -> PResult<Expr> {
        let start = self.t().lo;
        if let Tok::Op(o) = self.kind().clone() {
            if (&*o == "-" || &*o == "+") && !self.t().sp_after {
                self.advance();
                let e = self.parse_unary()?;
                let span = Span::new(start, e.span.hi);
                return Ok(self.mk(ExprKind::UnOp(o, Box::new(e)), span));
            }
            if &*o == "!!" {
                self.advance();
                let e = self.parse_unary()?;
                let span = Span::new(start, e.span.hi);
                return Ok(self.mk(ExprKind::UnOp(o, Box::new(e)), span));
            }
            if &*o == "!" || &*o == "~~" || &*o == "~" {
                let sp = self.t().span();
                return Err(self.unsupported(sp, &format!("the operator `{}`", o), ""));
            }
        }
        self.parse_app()
    }

    fn starts_arg(&self) -> bool {
        let t = self.t();
        if t.nl && self.offside() {
            return false;
        }
        if matches!(t.kind, Tok::Eof) {
            return false;
        }
        match &t.kind {
            Tok::Ident(_) | Tok::Int(_) | Tok::Float(_) | Tok::Str(_) | Tok::Interp(_) | Tok::Char(_) => true,
            Tok::Kw(Kw::True) | Tok::Kw(Kw::False) | Tok::Kw(Kw::Null) | Tok::Kw(Kw::Begin) => true,
            Tok::LParen | Tok::LBracket | Tok::LBrackBar | Tok::LBrace | Tok::LBraceBar => true,
            Tok::Op(o) if (&**o == "-" || &**o == "+") && t.sp_before && !t.sp_after => true,
            _ => false,
        }
    }

    fn parse_app(&mut self) -> PResult<Expr> {
        let f = self.parse_operand()?;
        if !self.is_applicable(&f) {
            return Ok(f);
        }
        let mut args = Vec::new();
        while self.starts_arg() {
            // a `-` at arg position is a unary negation argument
            if let Tok::Op(o) = self.kind().clone() {
                let start = self.t().lo;
                self.advance();
                let e = self.parse_atom_postfix()?;
                let span = Span::new(start, e.span.hi);
                args.push(self.mk(ExprKind::UnOp(o, Box::new(e)), span));
                continue;
            }
            args.push(self.parse_atom_postfix()?);
        }
        if args.is_empty() {
            return Ok(f);
        }
        let span = f.span.to(args.last().unwrap().span);
        Ok(self.mk(ExprKind::App(Box::new(f), args), span))
    }

    fn is_applicable(&self, e: &Expr) -> bool {
        !matches!(
            e.kind,
            ExprKind::Lambda(..) | ExprKind::If(..) | ExprKind::Match(..) | ExprKind::Function(..) | ExprKind::Try(..)
                | ExprKind::TryFinally(..) | ExprKind::Return(..) | ExprKind::ReturnBang(..) | ExprKind::For(..)
                | ExprKind::Yield(..) | ExprKind::YieldBang(..)
        )
    }

    /// Expression operand: keyword-introduced expressions or an atom with postfix operators.
    fn parse_operand(&mut self) -> PResult<Expr> {
        let start = self.t().lo;
        match self.kind().clone() {
            Tok::Kw(Kw::Fun) => {
                self.advance();
                let mut pats = Vec::new();
                while self.starts_pat_atom() {
                    pats.push(self.parse_pat_atom()?);
                }
                if pats.is_empty() {
                    return Err(self.unexpected("a parameter after `fun`"));
                }
                self.expect_op("->")?;
                let body = self.parse_block()?;
                let span = Span::new(start, body.span.hi);
                Ok(self.mk(ExprKind::Lambda(pats, Box::new(body)), span))
            }
            Tok::Kw(Kw::Function) => {
                self.advance();
                let arms = self.parse_arms()?;
                let span = Span::new(start, self.prev_hi());
                Ok(self.mk(ExprKind::Function(arms), span))
            }
            Tok::Kw(Kw::If) => self.parse_if(),
            Tok::Kw(Kw::Match) => {
                self.advance();
                let scrut = self.parse_block_until_with()?;
                self.expect_kw(Kw::With, "`with` after the `match` expression")?;
                let arms = self.parse_arms()?;
                let span = Span::new(start, self.prev_hi());
                Ok(self.mk(ExprKind::Match(Box::new(scrut), arms), span))
            }
            Tok::Kw(Kw::Try) => {
                self.advance();
                let body = self.parse_block()?;
                if self.eat_kw(Kw::With) {
                    let arms = self.parse_arms()?;
                    let span = Span::new(start, self.prev_hi());
                    Ok(self.mk(ExprKind::Try(Box::new(body), arms), span))
                } else if self.eat_kw(Kw::Finally) {
                    let fin = self.parse_block()?;
                    let span = Span::new(start, self.prev_hi());
                    Ok(self.mk(ExprKind::TryFinally(Box::new(body), Box::new(fin)), span))
                } else {
                    Err(self.unexpected("`with` or `finally` after the `try` body"))
                }
            }
            Tok::Kw(Kw::For) => {
                self.advance();
                let pat = self.parse_pattern()?;
                self.expect_kw(Kw::In, "`in`")?;
                let mut seq = self.parse_block_until_do()?;
                if matches!(self.kind(), Tok::DotDot) {
                    self.advance();
                    let hi = self.parse_block_until_do()?;
                    let span = seq.span.to(hi.span);
                    seq = self.mk(ExprKind::Range(Box::new(seq), Box::new(hi)), span);
                }
                let body = if self.eat_op("->") {
                    let e = self.parse_block()?;
                    let span = e.span;
                    self.mk(ExprKind::Yield(Box::new(e)), span)
                } else {
                    self.expect_kw(Kw::Do, "`do` (or `->` in a list comprehension)")?;
                    self.parse_block()?
                };
                let span = Span::new(start, self.prev_hi());
                Ok(self.mk(ExprKind::For(pat, Box::new(seq), Box::new(body)), span))
            }
            Tok::Kw(Kw::While) => {
                let sp = self.t().span();
                Err(self.unsupported(sp, "`while` loops", "Loops need mutable state; use recursion or List functions."))
            }
            Tok::Kw(Kw::Return) => {
                self.advance();
                let e = self.parse_expr()?;
                let span = Span::new(start, e.span.hi);
                Ok(self.mk(ExprKind::Return(Box::new(e)), span))
            }
            Tok::Kw(Kw::ReturnBang) => {
                self.advance();
                let e = self.parse_expr()?;
                let span = Span::new(start, e.span.hi);
                Ok(self.mk(ExprKind::ReturnBang(Box::new(e)), span))
            }
            Tok::Kw(Kw::Yield) => {
                self.advance();
                let e = self.parse_expr()?;
                let span = Span::new(start, e.span.hi);
                Ok(self.mk(ExprKind::Yield(Box::new(e)), span))
            }
            Tok::Kw(Kw::YieldBang) => {
                self.advance();
                let e = self.parse_expr()?;
                let span = Span::new(start, e.span.hi);
                Ok(self.mk(ExprKind::YieldBang(Box::new(e)), span))
            }
            Tok::Kw(Kw::MatchBang) | Tok::Kw(Kw::New) => {
                let sp = self.t().span();
                let text = self.src[sp.lo as usize..sp.hi as usize].to_string();
                Err(self.unsupported(sp, &format!("`{}`", text), ""))
            }
            Tok::Kw(Kw::Unsupported) => {
                let sp = self.t().span();
                let text = self.src[sp.lo as usize..sp.hi as usize].to_string();
                Err(self.unsupported(sp, &format!("`{}`", text), ""))
            }
            _ => self.parse_atom_postfix(),
        }
    }

    fn parse_block_until_with(&mut self) -> PResult<Expr> {
        self.push_ctx(false);
        let r = self.parse_expr();
        self.pop_ctx();
        r
    }
    fn parse_block_until_do(&mut self) -> PResult<Expr> {
        self.push_ctx(false);
        let r = self.parse_expr();
        self.pop_ctx();
        r
    }

    fn parse_if(&mut self) -> PResult<Expr> {
        let start = self.t().lo;
        self.advance(); // if / elif
        self.push_ctx(false);
        let cond = self.parse_expr();
        self.pop_ctx();
        let cond = cond?;
        self.expect_kw(Kw::Then, "`then` after the `if` condition")?;
        let then_b = self.parse_block()?;
        let else_b = if self.is_kw(Kw::Elif) {
            Some(Box::new(self.parse_if()?))
        } else if self.eat_kw(Kw::Else) {
            Some(Box::new(self.parse_block()?))
        } else {
            None
        };
        let span = Span::new(start, self.prev_hi());
        Ok(self.mk(ExprKind::If(Box::new(cond), Box::new(then_b), else_b), span))
    }

    fn parse_arms(&mut self) -> PResult<Vec<Arm>> {
        let mut arms = Vec::new();
        self.eat_op("|");
        loop {
            let pat = self.parse_pattern()?;
            let guard = if self.eat_kw(Kw::When) {
                self.push_ctx(false);
                let g = self.parse_expr();
                self.pop_ctx();
                Some(g?)
            } else {
                None
            };
            self.expect_op("->").map_err(|_| Abort)?;
            let body = self.parse_block()?;
            arms.push(Arm { pat, guard, body });
            if self.is_op("|") && !(self.t().nl && self.t().col < self.top_col()) {
                self.advance();
                continue;
            }
            break;
        }
        Ok(arms)
    }

    // ---- atoms
    fn parse_atom_postfix(&mut self) -> PResult<Expr> {
        let mut e = self.parse_atom()?;
        loop {
            let t = self.t();
            match &t.kind {
                Tok::Dot if !self.offside() => {
                    match self.peek_at(1).clone() {
                        Tok::Ident(n) => {
                            let id_span = self.tok_at(1).span();
                            self.advance();
                            self.advance();
                            let id = Ident { name: n, span: id_span };
                            if let ExprKind::Ident(path) = &mut e.kind {
                                path.parts.push(id);
                                e.span = e.span.to(id_span);
                            } else {
                                let span = e.span.to(id_span);
                                e = self.mk(ExprKind::Field(Box::new(e), id), span);
                            }
                        }
                        Tok::LBracket => {
                            self.advance();
                            self.advance();
                            self.push_ctx(true);
                            let idx = self.parse_expr()?;
                            self.pop_ctx();
                            self.expect_tok(Tok::RBracket, "`]`")?;
                            let span = e.span.to(Span::new(self.prev_hi() - 1, self.prev_hi()));
                            e = self.mk(ExprKind::Index(Box::new(e), Box::new(idx)), span);
                        }
                        _ => return Err({
                            self.advance();
                            self.unexpected("a member name after `.`")
                        }),
                    }
                }
                Tok::LParen if !t.sp_before && !t.nl => {
                    // high-precedence application f(x)
                    let arg = self.parse_atom()?;
                    let span = e.span.to(arg.span);
                    e = self.mk(ExprKind::App(Box::new(e), vec![arg]), span);
                }
                Tok::LBracket if !t.sp_before && !t.nl && matches!(e.kind, ExprKind::Ident(_)) && !matches!(self.peek_at(1), Tok::RBracket) => {
                    self.advance();
                    self.push_ctx(true);
                    let idx = self.parse_expr()?;
                    self.pop_ctx();
                    self.expect_tok(Tok::RBracket, "`]`")?;
                    let span = e.span.to(Span::new(self.prev_hi() - 1, self.prev_hi()));
                    e = self.mk(ExprKind::Index(Box::new(e), Box::new(idx)), span);
                }
                Tok::Op(o) if &**o == "<" && !t.sp_before && matches!(e.kind, ExprKind::Ident(_)) => {
                    // possible explicit type application f<int>
                    let save = (self.pos, self.diags.len(), self.last_err_pos);
                    self.advance();
                    let mut args = Vec::new();
                    let mut ok = true;
                    loop {
                        match self.parse_type() {
                            Ok(t) => args.push(t),
                            Err(_) => {
                                ok = false;
                                break;
                            }
                        }
                        if matches!(self.kind(), Tok::Comma) {
                            self.advance();
                            continue;
                        }
                        break;
                    }
                    if ok && self.eat_gt().is_ok() && !matches!(self.kind(), Tok::Ident(_) | Tok::Int(_)) || (ok && self.t().nl) {
                        let span = Span::new(e.span.lo, self.prev_hi());
                        e = self.mk(ExprKind::TypeApp(Box::new(e), args), span);
                    } else {
                        self.pos = save.0;
                        self.diags.truncate(save.1);
                        self.last_err_pos = save.2;
                        break;
                    }
                }
                _ => break,
            }
        }
        Ok(e)
    }

    fn parse_atom(&mut self) -> PResult<Expr> {
        let start = self.t().lo;
        let tok = self.t().clone();
        match tok.kind.clone() {
            Tok::Int(s) => {
                self.advance();
                Ok(self.mk(ExprKind::Lit(Lit::Int(parse_int(&s))), tok.span()))
            }
            Tok::Float(f) => {
                self.advance();
                Ok(self.mk(ExprKind::Lit(Lit::Float(f)), tok.span()))
            }
            Tok::Str(s) => {
                self.advance();
                Ok(self.mk(ExprKind::Lit(Lit::Str(s)), tok.span()))
            }
            Tok::Char(c) => {
                self.advance();
                Ok(self.mk(ExprKind::Lit(Lit::Char(c)), tok.span()))
            }
            Tok::Kw(Kw::True) => {
                self.advance();
                Ok(self.mk(ExprKind::Lit(Lit::Bool(true)), tok.span()))
            }
            Tok::Kw(Kw::False) => {
                self.advance();
                Ok(self.mk(ExprKind::Lit(Lit::Bool(false)), tok.span()))
            }
            Tok::Kw(Kw::Null) => {
                let sp = tok.span();
                Err(self.unsupported(sp, "`null`", "Use `option` values instead of null."))
            }
            Tok::Interp(parts) => {
                self.advance();
                let mut out = Vec::new();
                for p in parts {
                    match p {
                        InterpPart::Lit(s) => out.push(InterpPartAst::Lit(s)),
                        InterpPart::Expr(lo, hi) => {
                            let e = self.parse_sub_expr(lo as usize, hi as usize)?;
                            out.push(InterpPartAst::Expr(e));
                        }
                    }
                }
                Ok(self.mk(ExprKind::Interp(out), tok.span()))
            }
            Tok::Ident(n) => {
                // computation expression builders
                if matches!(&*n, "async" | "task" | "promise") && matches!(self.peek_at(1), Tok::LBrace) {
                    self.advance();
                    self.advance();
                    self.push_ctx(true);
                    let body = if matches!(self.kind(), Tok::RBrace) {
                        let sp = self.t().span();
                        self.mk(ExprKind::Lit(Lit::Unit), sp)
                    } else {
                        self.push_ctx(false);
                        let b = self.parse_seq();
                        self.pop_ctx();
                        b?
                    };
                    self.pop_ctx();
                    self.expect_tok(Tok::RBrace, "`}` to close the computation expression")?;
                    let span = Span::new(start, self.prev_hi());
                    return Ok(self.mk(ExprKind::Ce(n, Box::new(body)), span));
                }
                self.advance();
                let id = Ident { name: n, span: tok.span() };
                Ok(self.mk(ExprKind::Ident(LongIdent { parts: vec![id] }), tok.span()))
            }
            Tok::LParen => {
                self.advance();
                if matches!(self.kind(), Tok::RParen) {
                    self.advance();
                    return Ok(self.mk(ExprKind::Lit(Lit::Unit), Span::new(start, self.prev_hi())));
                }
                // operator section (+)
                if let (Tok::Op(o), Tok::RParen) = (self.kind().clone(), self.peek_at(1).clone()) {
                    self.advance();
                    self.advance();
                    return Ok(self.mk(ExprKind::OpSection(o), Span::new(start, self.prev_hi())));
                }
                self.push_ctx(true);
                let inner = self.parse_seq()?;
                let inner = if matches!(self.kind(), Tok::Colon) {
                    self.advance();
                    let ty = self.parse_type()?;
                    let span = inner.span.to(ty.span);
                    self.mk(ExprKind::Typed(Box::new(inner), ty), span)
                } else {
                    inner
                };
                self.pop_ctx();
                if self.is_op(":>") || self.is_op(":?>") {
                    let sp = self.t().span();
                    return Err(self.unsupported(sp, "type casts (`:>`, `:?>`)", "Use `box`/`unbox` or `!!` for interop casts."));
                }
                self.expect_tok(Tok::RParen, "`)` to close the parenthesis")?;
                let mut inner = inner;
                inner.span = Span::new(start, self.prev_hi());
                Ok(inner)
            }
            Tok::Kw(Kw::Begin) => {
                self.advance();
                self.push_ctx(true);
                let e = self.parse_seq()?;
                self.pop_ctx();
                self.expect_kw(Kw::End, "`end`")?;
                Ok(e)
            }
            Tok::LBracket | Tok::LBrackBar => self.parse_list(),
            Tok::LBrace => self.parse_record(),
            Tok::LBraceBar => self.parse_anon_record(),
            _ => Err(self.unexpected("an expression")),
        }
    }

    fn parse_sub_expr(&mut self, lo: usize, hi: usize) -> PResult<Expr> {
        let lexed = lex_range(self.src, lo, hi);
        self.diags.extend(lexed.diags);
        let saved_toks = std::mem::replace(&mut self.toks, lexed.tokens);
        let saved_pos = std::mem::replace(&mut self.pos, 0);
        let saved_ctx = std::mem::take(&mut self.ctx);
        self.ctx.push(Ctx { col: 0, bracket: false });
        let r = self.parse_expr();
        let trailing = !matches!(self.kind(), Tok::Eof);
        let r = match r {
            Ok(e) if trailing => Err(self.unexpected("the end of the interpolated expression")).map(|_: ()| e),
            other => other,
        };
        self.toks = saved_toks;
        self.pos = saved_pos;
        self.ctx = saved_ctx;
        r
    }

    fn parse_list(&mut self) -> PResult<Expr> {
        let start = self.t().lo;
        let is_arr = matches!(self.kind(), Tok::LBrackBar);
        self.advance();
        let close = if is_arr { Tok::BarRBrack } else { Tok::RBracket };
        let mut items = Vec::new();
        if *self.kind() == close {
            self.advance();
            let span = Span::new(start, self.prev_hi());
            return Ok(self.mk(if is_arr { ExprKind::Array(items) } else { ExprKind::List(items) }, span));
        }
        if matches!(self.kind(), Tok::Kw(Kw::For) | Tok::Kw(Kw::Yield) | Tok::Kw(Kw::YieldBang)) {
            self.push_ctx(true);
            let body = self.parse_block();
            self.pop_ctx();
            let body = body?;
            if is_arr {
                self.expect_tok(Tok::BarRBrack, "`|]` to close the array")?;
            } else {
                self.expect_tok(Tok::RBracket, "`]` to close the list")?;
            }
            let span = Span::new(start, self.prev_hi());
            return Ok(self.mk(ExprKind::Comp(is_arr, Box::new(body)), span));
        }
        self.push_ctx(true);
        let r: PResult<Option<Expr>> = (|| {
            loop {
                if *self.kind() == close {
                    break;
                }
                let e = self.parse_expr()?;
                if matches!(self.kind(), Tok::DotDot) {
                    self.advance();
                    let hi = self.parse_expr()?;
                    let span = e.span.to(hi.span);
                    let range = self.mk(ExprKind::Range(Box::new(e), Box::new(hi)), span);
                    return Ok(Some(range));
                }
                items.push(e);
                if matches!(self.kind(), Tok::Semi) {
                    self.advance();
                    continue;
                }
                if self.at_new_item() {
                    continue;
                }
                break;
            }
            Ok(None)
        })();
        self.pop_ctx();
        let range = r?;
        if is_arr {
            self.expect_tok(Tok::BarRBrack, "`|]` to close the array")?;
        } else {
            self.expect_tok(Tok::RBracket, "`]` to close the list")?;
        }
        let span = Span::new(start, self.prev_hi());
        if let Some(r) = range {
            // [a..b] -> List(Range) ; arrays wrap the same way via ExprKind::Array
            let inner = vec![r];
            return Ok(self.mk(if is_arr { ExprKind::Array(inner) } else { ExprKind::List(inner) }, span));
        }
        Ok(self.mk(if is_arr { ExprKind::Array(items) } else { ExprKind::List(items) }, span))
    }

    fn parse_field_inits(&mut self, close: Tok) -> PResult<Vec<FieldInit>> {
        let mut fields = Vec::new();
        loop {
            if *self.kind() == close {
                break;
            }
            let name = self.long_ident("a field name")?;
            self.expect_op("=")?;
            self.push_ctx(false);
            let v = self.parse_expr();
            self.pop_ctx();
            fields.push(FieldInit { name, value: v? });
            if matches!(self.kind(), Tok::Semi) {
                self.advance();
                continue;
            }
            if self.at_new_item() {
                continue;
            }
            break;
        }
        Ok(fields)
    }

    fn parse_record(&mut self) -> PResult<Expr> {
        let start = self.t().lo;
        self.advance(); // {
        self.push_ctx(true);
        let r = self.parse_record_inner(start);
        self.pop_ctx();
        let e = r?;
        self.expect_tok(Tok::RBrace, "`}` to close the record")?;
        let mut e = e;
        e.span = Span::new(start, self.prev_hi());
        Ok(e)
    }

    fn parse_record_inner(&mut self, start: u32) -> PResult<Expr> {
        // `{ x with A = 1 }` or `{ A = 1; B = 2 }`
        let is_with = {
            // scan a dotted path then `with`
            let mut i = 0;
            loop {
                if !matches!(self.peek_at(i), Tok::Ident(_)) {
                    break false;
                }
                if matches!(self.peek_at(i + 1), Tok::Kw(Kw::With)) {
                    break true;
                }
                if matches!(self.peek_at(i + 1), Tok::Dot) {
                    i += 2;
                    continue;
                }
                break false;
            }
        };
        if is_with {
            let base = self.parse_atom_postfix()?;
            self.expect_kw(Kw::With, "`with`")?;
            self.push_ctx(true);
            let fields = self.parse_field_inits(Tok::RBrace);
            self.pop_ctx();
            let fields = fields?;
            let span = Span::new(start, self.prev_hi());
            return Ok(self.mk(ExprKind::RecordWith(Box::new(base), fields), span));
        }
        if !matches!(self.kind(), Tok::Ident(_)) {
            return Err(self.unexpected("a record field name"));
        }
        let fields = self.parse_field_inits(Tok::RBrace)?;
        let span = Span::new(start, self.prev_hi());
        Ok(self.mk(ExprKind::Record(fields), span))
    }

    fn parse_anon_record(&mut self) -> PResult<Expr> {
        let start = self.t().lo;
        self.advance(); // {|
        self.push_ctx(true);
        let mut fields = Vec::new();
        let r: PResult<()> = (|| {
            loop {
                if matches!(self.kind(), Tok::BarRBrace) {
                    break;
                }
                let name = self.ident("a field name")?;
                self.expect_op("=")?;
                self.push_ctx(false);
                let v = self.parse_expr();
                self.pop_ctx();
                fields.push((name, v?));
                if matches!(self.kind(), Tok::Semi) {
                    self.advance();
                    continue;
                }
                if self.at_new_item() {
                    continue;
                }
                break;
            }
            Ok(())
        })();
        self.pop_ctx();
        r?;
        self.expect_tok(Tok::BarRBrace, "`|}` to close the anonymous record")?;
        let span = Span::new(start, self.prev_hi());
        Ok(self.mk(ExprKind::AnonRecord(fields), span))
    }
}

fn parse_int(s: &str) -> i64 {
    let s = s.trim();
    if let Some(h) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        i64::from_str_radix(h, 16).unwrap_or(0)
    } else if let Some(b) = s.strip_prefix("0b").or_else(|| s.strip_prefix("0B")) {
        i64::from_str_radix(b, 2).unwrap_or(0)
    } else if let Some(o) = s.strip_prefix("0o").or_else(|| s.strip_prefix("0O")) {
        i64::from_str_radix(o, 8).unwrap_or(0)
    } else {
        s.parse().unwrap_or(0)
    }
}
