use crate::lexer::Name;
use crate::span::Span;

#[derive(Clone, Debug)]
pub struct Ident {
    pub name: Name,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct LongIdent {
    pub parts: Vec<Ident>,
}

impl LongIdent {
    pub fn span(&self) -> Span {
        self.parts[0].span.to(self.parts.last().unwrap().span)
    }
    pub fn dotted(&self) -> String {
        self.parts.iter().map(|p| &*p.name).collect::<Vec<_>>().join(".")
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Lit {
    Unit,
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(String),
    Char(char),
}

#[derive(Clone, Debug)]
pub struct Attr {
    pub name: String,
    pub args: Vec<Expr>,
    pub span: Span,
}

pub type NodeId = u32;

#[derive(Clone, Debug)]
pub struct Expr {
    pub kind: ExprKind,
    pub span: Span,
    pub id: NodeId,
}

#[derive(Clone, Debug)]
pub struct Arm {
    pub pat: Pat,
    pub guard: Option<Expr>,
    pub body: Expr,
}

#[derive(Clone, Debug)]
pub struct FieldInit {
    pub name: LongIdent,
    pub value: Expr,
}

#[derive(Clone, Debug)]
pub enum InterpPartAst {
    Lit(String),
    Expr(Expr),
}

#[derive(Clone, Debug)]
pub enum ExprKind {
    Lit(Lit),
    Ident(LongIdent),
    /// `(+)` style operator used as a function value.
    OpSection(Name),
    App(Box<Expr>, Vec<Expr>),
    Lambda(Vec<Pat>, Box<Expr>),
    Let(Box<LetDecl>, Box<Expr>),
    If(Box<Expr>, Box<Expr>, Option<Box<Expr>>),
    Match(Box<Expr>, Vec<Arm>),
    Function(Vec<Arm>),
    Tuple(Vec<Expr>),
    List(Vec<Expr>),
    Array(Vec<Expr>),
    /// `[a .. b]`
    Range(Box<Expr>, Box<Expr>),
    Record(Vec<FieldInit>),
    RecordWith(Box<Expr>, Vec<FieldInit>),
    AnonRecord(Vec<(Ident, Expr)>),
    Field(Box<Expr>, Ident),
    Index(Box<Expr>, Box<Expr>),
    BinOp(Name, Box<Expr>, Box<Expr>),
    UnOp(Name, Box<Expr>),
    Seq(Vec<Expr>),
    Typed(Box<Expr>, TypeExpr),
    Interp(Vec<InterpPartAst>),
    Try(Box<Expr>, Vec<Arm>),
    TryFinally(Box<Expr>, Box<Expr>),
    /// `async { ... }`, `task { ... }`, `promise { ... }`
    Ce(Name, Box<Expr>),
    LetBang(Pat, Box<Expr>, Box<Expr>),
    DoBang(Box<Expr>, Option<Box<Expr>>),
    Return(Box<Expr>),
    ReturnBang(Box<Expr>),
    For(Pat, Box<Expr>, Box<Expr>),
    /// `[ for .. -> .. ]` / `[| yield .. |]` comprehension (bool = array).
    Comp(bool, Box<Expr>),
    Yield(Box<Expr>),
    YieldBang(Box<Expr>),
    /// Explicit type application `f<int>`.
    TypeApp(Box<Expr>, Vec<TypeExpr>),
    /// Something the parser recognised but elc does not support; diagnostic already emitted.
    Unsupported,
}

#[derive(Clone, Debug)]
pub struct Pat {
    pub kind: PatKind,
    pub span: Span,
    pub id: NodeId,
}

#[derive(Clone, Debug)]
pub enum PatKind {
    Wild,
    Var(Ident),
    Lit(Lit),
    Tuple(Vec<Pat>),
    List(Vec<Pat>),
    Array(Vec<Pat>),
    Cons(Box<Pat>, Box<Pat>),
    /// Union case (or active identifier) applied to zero or more argument patterns.
    Ctor(LongIdent, Vec<Pat>),
    Record(Vec<(LongIdent, Pat)>),
    Or(Box<Pat>, Box<Pat>),
    As(Box<Pat>, Ident),
    Typed(Box<Pat>, TypeExpr),
    Unit,
}

#[derive(Clone, Debug)]
pub struct TypeExpr {
    pub kind: TypeExprKind,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum TypeExprKind {
    Named(LongIdent, Vec<TypeExpr>),
    Var(Name),
    Fun(Box<TypeExpr>, Box<TypeExpr>),
    Tuple(Vec<TypeExpr>),
    Array(Box<TypeExpr>),
    Anon(Vec<(Ident, TypeExpr)>),
    /// `_`
    Wild,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Vis {
    Public,
    Private,
    Internal,
}

#[derive(Clone, Debug)]
pub enum BindHead {
    /// `let f a b = ...` or `let x = ...` (no params).
    Fn(Ident),
    /// `let (a, b) = ...`
    Pat(Pat),
}

#[derive(Clone, Debug)]
pub struct Binding {
    pub id: NodeId,
    pub head: BindHead,
    pub params: Vec<Pat>,
    pub ret: Option<TypeExpr>,
    pub body: Expr,
    pub vis: Vis,
    pub inline: bool,
    pub ty_params: Vec<Name>,
    pub attrs: Vec<Attr>,
    pub span: Span,
    /// `when 'a : comparison` style constraints: (type var, constraint name)
    pub constraints: Vec<(Name, String)>,
}

#[derive(Clone, Debug)]
pub struct LetDecl {
    pub is_rec: bool,
    pub bindings: Vec<Binding>,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct Field {
    pub name: Ident,
    pub ty: TypeExpr,
}

#[derive(Clone, Debug)]
pub struct Case {
    pub name: Ident,
    pub fields: Vec<(Option<Name>, TypeExpr)>,
    pub attrs: Vec<Attr>,
}

#[derive(Clone, Debug)]
pub struct Param {
    pub name: Name,
    pub ty: TypeExpr,
    pub optional: bool,
}

#[derive(Clone, Debug)]
pub struct Member {
    pub name: Ident,
    pub is_static: bool,
    /// Tupled parameters (`static member f (a: int, ?b: bool)`); empty for properties.
    pub params: Vec<Param>,
    pub is_property: bool,
    pub ret: Option<TypeExpr>,
    pub body: Option<Expr>,
    pub attrs: Vec<Attr>,
    pub vis: Vis,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum TypeKind {
    Record(Vec<Field>),
    Union(Vec<Case>),
    Alias(TypeExpr),
    /// `type T` / `type T = class end`
    Opaque,
    /// `type T = static member ...` (binding-style types)
    Members(Vec<Member>),
}

#[derive(Clone, Debug)]
pub struct TypeDecl {
    pub name: Ident,
    pub params: Vec<Name>,
    pub kind: TypeKind,
    pub attrs: Vec<Attr>,
    pub vis: Vis,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum Decl {
    Module(ModuleDecl),
    Namespace(NamespaceDecl),
    Open(LongIdent),
    Let(LetDecl, Vec<Attr>),
    Type(Vec<TypeDecl>),
    Do(Expr),
}

#[derive(Clone, Debug)]
pub struct ModuleDecl {
    pub name: Ident,
    pub decls: Vec<Decl>,
    pub vis: Vis,
    pub attrs: Vec<Attr>,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct NamespaceDecl {
    pub name: Option<LongIdent>,
    pub decls: Vec<Decl>,
}

#[derive(Debug)]
pub struct File {
    pub decls: Vec<Decl>,
    pub node_count: u32,
}
