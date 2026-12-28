//! Global (cross-file) environment: modules, types, and exported value signatures.
use super::types::*;
use std::collections::HashMap;
use std::sync::Arc;

pub const RESERVED: &[&str] = &[
    "break", "case", "catch", "class", "const", "continue", "debugger", "default", "delete", "do", "else", "enum", "export", "extends",
    "false", "finally", "for", "function", "if", "import", "in", "instanceof", "new", "null", "return", "super", "switch", "this",
    "throw", "true", "try", "typeof", "var", "void", "while", "with", "yield", "let", "static", "implements", "interface", "package",
    "private", "protected", "public", "await", "async", "arguments", "eval", "undefined", "NaN", "Infinity", "Object", "Array", "Math",
    "String", "Number", "Error", "Promise", "globalThis", "window", "document", "console", "JSON", "Symbol", "Map", "Set",
];

/// Turn an F# identifier into a valid, non-reserved JS identifier.
pub fn js_ident(name: &str) -> String {
    let mut s: String = name.chars().map(|c| if c == '\'' { '$' } else if c.is_alphanumeric() || c == '_' || c == '$' { c } else { '_' }).collect();
    if RESERVED.contains(&s.as_str()) {
        s.push('$');
    }
    s
}

#[derive(Clone, Debug)]
pub enum JsRef {
    /// `$.path.to.fn` in the runtime (built-in model), or a member of a package's JavaScript module when the first
    /// segment is `@<PackageId>/<Stem>`.
    Model(Vec<Sym>),
    /// Export named `export` from the user module of file `file`.
    User { file: u32, export: Sym },
    /// Inline JS template (`[<Emit("...")>]`).
    Emit(String),
    /// `[<Import(selector, path)>]`
    Import { selector: String, path: String },
    /// `[<Global>]` / `[<Import("*","...")>]` etc: global JS name.
    Global(String),
    /// `[<ReactComponent("Name", "pkg")>]` (Feliz 3 imported component): a call becomes
    /// `createElement(<import>, {param: arg, ...})`, like the Feliz compiler plugin emits.
    Component { selector: String, path: String, props: Arc<Vec<PropParam>> },
}

/// One parameter of an imported React component binding and how its value is passed to JavaScript.
#[derive(Clone, Debug)]
pub struct PropParam {
    pub name: Sym,
    pub kind: PropKind,
    /// Index of the argument that supplies it (method parameter, or curried `let` parameter).
    pub arg: u8,
    /// Element index when a `let` parameter is a tuple pattern (`(a: int, b: string)`).
    pub elem: Option<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PropKind {
    Plain,
    /// `ReactElement list` -> JS array
    ElemList,
    /// curried F# function of this arity -> n-ary JS function
    Uncurry(u8),
    /// `'a option` -> value or undefined (Fable erases options)
    OptErase,
    /// the single anonymous-record parameter is the props object itself
    Spread,
}

#[derive(Clone, Debug)]
pub struct ValueInfo {
    pub scheme: Scheme,
    /// Number of syntactic parameters (0 for plain values).
    pub arity: u8,
    pub js: JsRef,
}

#[derive(Clone, Debug)]
pub struct MemberParam {
    pub name: Sym,
    pub ty: Ty,
    pub optional: bool,
}

#[derive(Clone, Debug)]
pub struct MemberSig {
    pub name: Sym,
    pub params: Vec<MemberParam>,
    pub ret: Ty,
    pub is_property: bool,
    pub js: JsRef,
    pub low_priority: bool,
    /// Number of generic parameters `Gen(0..n)` in params/ret.
    pub ngen: u32,
}

#[derive(Clone, Debug)]
pub struct CaseDef {
    pub name: Sym,
    pub fields: Vec<Ty>,
    pub field_names: Vec<Option<Sym>>,
}

#[derive(Clone, Debug)]
pub enum TypeKindDef {
    Record(Vec<(Sym, Ty)>),
    Union(Vec<CaseDef>),
    Opaque,
    Members(HashMap<Sym, Vec<Arc<MemberSig>>>),
}

#[derive(Clone, Debug)]
pub struct TypeDef {
    pub full: Sym,
    pub short: Sym,
    pub nparams: usize,
    pub kind: TypeKindDef,
    pub file: u32,
    /// `[<RequireQualifiedAccess>]`: cases and labels are only reachable as `Type.Case` / `Type.Label`.
    pub rqa: bool,
}

#[derive(Clone, Debug, Default)]
pub struct ModuleInfo {
    pub full: Sym,
    pub values: HashMap<Sym, Arc<ValueInfo>>,
    pub types: HashMap<Sym, Sym>,
    pub cases: HashMap<Sym, (Sym, u32)>,
    pub labels: HashMap<Sym, Sym>,
    pub modules: HashMap<Sym, Sym>,
    /// Files that contributed declarations to this module/namespace.
    pub files: Vec<u32>,
}

impl ModuleInfo {
    pub fn new(full: &str) -> ModuleInfo {
        ModuleInfo { full: full.into(), ..Default::default() }
    }
}

#[derive(Clone, Default)]
pub struct Globals {
    pub modules: HashMap<Sym, Arc<ModuleInfo>>,
    pub types: HashMap<Sym, Arc<TypeDef>>,
    pub aliases: HashMap<Sym, (usize, Ty)>,
    /// Modules/namespaces opened implicitly in every file.
    pub auto_open: Vec<Sym>,
    /// Root namespaces/modules by simple name (visible without `open`).
    pub roots: HashMap<Sym, Sym>,
    /// The package module (`<PackageId>/<Stem>`) whose `component` creates `[<ReactComponent("X", "pkg")>]` elements.
    pub component_module: Option<Sym>,
}

impl Globals {
    pub fn module_mut(&mut self, full: &str) -> &mut ModuleInfo {
        Arc::make_mut(self.modules.entry(full.into()).or_insert_with(|| Arc::new(ModuleInfo::new(full))))
    }
}
