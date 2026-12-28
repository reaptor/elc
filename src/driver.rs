//! Build driver: parsing, signature collection, checking and code generation over a project.
use crate::ast::File;
use crate::check::{self, env::Globals, sigs};
use crate::diag::{Diagnostic, Severity, SourceFile};
use crate::packages::Package;
use crate::parser;
use crate::project::Project;
use crate::span::LineIndex;
use rayon::prelude::*;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub const MODELS: &[(&str, &str)] = &[
    ("FSharpCore", include_str!("../models/FSharpCore.fs")),
    ("FableCore", include_str!("../models/FableCore.fs")),
    ("Promise", include_str!("../models/Promise.fs")),
];

pub struct Models {
    pub globals: Globals,
    pub count: u32,
}

/// Parse a model and collect its signatures into `g`. Returns its problems, rendered (a model has none unless
/// it is broken).
fn load_model(g: &mut Globals, idx: u32, name: &str, text: &str, origin: sigs::Origin, stem: &str) -> Vec<String> {
    let (file, mut diags) = parser::parse_file(text);
    diags.extend(sigs::collect(g, idx, &file, origin, stem).diags);
    let index = LineIndex::new(text);
    diags.iter().map(|d| crate::diag::render_terminal(d, Some(&SourceFile { path: name, text, index: &index }), false)).collect()
}

/// Parse and collect signatures of the built-in API models. Done once per process.
pub fn load_models() -> Models {
    let mut g = Globals::default();
    let mut idx = 0u32;
    for (name, text) in MODELS {
        for problem in load_model(&mut g, idx, name, text, sigs::Origin::Builtin, name) {
            eprintln!("internal error in model {}:\n{}", name, problem);
        }
        idx += 1;
    }
    Models { globals: g, count: idx }
}

/// What decides the packages' part of the models: which packages, and their model files as they are on disk.
fn packages_fingerprint(packages: &[Package]) -> u64 {
    let mut h = DefaultHasher::new();
    for p in packages {
        (&p.id, &p.version, &p.dir).hash(&mut h);
        for m in &p.models {
            m.hash(&mut h);
            std::fs::metadata(m).ok().and_then(|md| md.modified().ok().map(|t| (t, md.len()))).hash(&mut h);
        }
    }
    h.finish()
}

pub struct UserFile {
    pub path: PathBuf,
    pub display: String,
    pub text: Arc<String>,
    pub hash: u64,
    index: std::sync::OnceLock<LineIndex>,
    mtime: Option<(std::time::SystemTime, u64)>,
    /// Name of the implicit module of a file without a `module` header.
    pub stem: String,
    /// The compiled module is served and written as `/<id>.js` (see `module_ids`).
    pub id: String,
    pub parsed: Option<Arc<(File, Vec<Diagnostic>)>>,
}

impl UserFile {
    pub fn line_index(&self) -> &LineIndex {
        self.index.get_or_init(|| LineIndex::new(&self.text))
    }
}

pub struct FileOutput {
    pub diags: Vec<Diagnostic>,
    pub js: Option<String>,
    pub npm: Arc<NpmUses>,
}

/// What a module needs from npm (see src/deps.rs).
#[derive(Default, Debug)]
pub struct NpmUses {
    /// (bare specifier, selector); selector `""` = side-effect import
    pub imports: Vec<(String, String)>,
    pub css: Vec<String>,
    /// imports the JavaScript module of a package (a model's bindings, imported components)
    pub packages: bool,
}

pub struct BuildResult {
    pub outputs: Vec<FileOutput>,
    pub ok: bool,
    pub errors: usize,
    pub warnings: usize,
    /// Combined hash of all user type declarations.
    pub types_hash: u64,
}

/// Cached result of collecting one file's signatures (valid while the file and everything before it are unchanged).
struct SigCache {
    content_hash: u64,
    prefix_digest: u64,
    after: Globals,
    diags: Vec<Diagnostic>,
    sig_hash: u64,
    types_hash: u64,
}

/// Cached result of checking + generating one file.
struct FileCache {
    hash: u64,
    /// (file index, signature hash) of every other file this file's check depended on.
    deps: Vec<(u32, u64)>,
    diags: Vec<Diagnostic>,
    js: Option<String>,
    npm: Arc<NpmUses>,
}

#[derive(Default, Clone, Copy)]
pub struct Timings {
    pub parse_us: u128,
    pub sigs_us: u128,
    pub check_us: u128,
    pub rechecked: usize,
}

pub struct Driver {
    /// The built-in models, then the model files of the project's packages.
    pub models: Models,
    pub packages: Vec<Package>,
    packages_fp: u64,
    pub files: Vec<UserFile>,
    cache: Vec<Option<FileCache>>,
    sig_cache: Vec<Option<SigCache>>,
    order_fp: u64,
    pub last_timings: Timings,
}

fn hash_str(s: &str) -> u64 {
    let mut h = DefaultHasher::new();
    s.hash(&mut h);
    h.finish()
}

pub fn module_stem(path: &Path) -> String {
    let s = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => s,
    }
}

/// Output ids of the compiled modules, in file order. A file whose stem is unique is `/<Stem>.js`, as it always
/// was. Files that share a stem (`Page.fs` in several directories) get their path below the root instead
/// (`/src/Pages/Admin/Page.js`). The entry (last) file always keeps its stem, so a page's `<script src="/App.js">`
/// does not depend on what else is in the project.
pub fn module_ids(paths: &[PathBuf], root: &Path) -> Vec<String> {
    let stems: Vec<String> = paths.iter().map(|p| module_stem(p)).collect();
    let mut count: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    for s in &stems {
        *count.entry(s.to_lowercase()).or_default() += 1;
    }
    let last = paths.len().saturating_sub(1);
    let mut ids: Vec<String> = paths
        .iter()
        .enumerate()
        .map(|(i, p)| {
            if i == last || count[&stems[i].to_lowercase()] == 1 {
                return stems[i].clone();
            }
            match p.strip_prefix(root) {
                Ok(rel) => rel.with_extension("").to_string_lossy().replace('\\', "/"),
                // a referenced project outside the root has no path below it
                Err(_) => format!("_ref/{:x}/{}", hash_str(&p.parent().map(|d| d.to_string_lossy().to_string()).unwrap_or_default()), stems[i]),
            }
        })
        .collect();
    // ids that differ only in case are one file on macOS and Windows
    for i in 0..ids.len() {
        let lower = ids[i].to_lowercase();
        if i != last && ids.iter().enumerate().any(|(j, other)| j != i && other.to_lowercase() == lower) {
            ids[i] = format!("{}_{}", ids[i], i);
        }
    }
    ids
}

impl Driver {
    pub fn new() -> Driver {
        Driver { models: load_models(), packages: Vec::new(), packages_fp: packages_fingerprint(&[]), files: Vec::new(), cache: Vec::new(), sig_cache: Vec::new(), order_fp: 0, last_timings: Timings::default() }
    }

    /// Set the project to build: its packages' models and its files. Returns what could not be read or loaded.
    pub fn set_project(&mut self, proj: &Project) -> Vec<String> {
        let mut errors = self.set_packages(&proj.packages);
        errors.extend(self.set_files(&proj.files, &proj.root));
        errors
    }

    /// Load the model files of `packages` after the built-in models. Everything checked against the old models
    /// is forgotten when they change.
    fn set_packages(&mut self, packages: &[Package]) -> Vec<String> {
        let fp = packages_fingerprint(packages);
        if fp == self.packages_fp {
            return Vec::new();
        }
        let mut errors = Vec::new();
        let mut models = load_models();
        for p in packages {
            for m in &p.models {
                let name = m.display().to_string();
                let stem = module_stem(m);
                match std::fs::read_to_string(m) {
                    Ok(text) => {
                        let problems = load_model(&mut models.globals, models.count, &name, &text, sigs::Origin::Package(&p.module_key(m)), &stem);
                        errors.extend(problems.into_iter().map(|e| format!("the package `{}` {} has a problem in its model:\n{}", p.id, p.version, e)));
                    }
                    Err(e) => errors.push(format!("cannot read {}: {}", name, e)),
                }
                models.count += 1;
            }
        }
        self.models = models;
        self.packages = packages.to_vec();
        self.packages_fp = fp;
        self.cache.clear();
        self.sig_cache.clear();
        self.order_fp = 0;
        errors
    }

    /// Set the project's file list (compile order), reading any file whose content changed.
    pub fn set_files(&mut self, paths: &[PathBuf], root: &Path) -> Vec<String> {
        let mut errors = Vec::new();
        let mut old: std::collections::HashMap<PathBuf, UserFile> = std::mem::take(&mut self.files).into_iter().map(|f| (f.path.clone(), f)).collect();
        let mut new_files: Vec<UserFile> = Vec::with_capacity(paths.len());
        for p in paths {
            let meta = std::fs::metadata(p).ok().and_then(|m| m.modified().ok().map(|t| (t, m.len())));
            let display = p.strip_prefix(root).unwrap_or(p).to_string_lossy().to_string();
            if let Some(mut f) = old.remove(p) {
                if meta.is_some() && f.mtime == meta {
                    f.display = display;
                    new_files.push(f);
                    continue;
                }
                let text = std::fs::read_to_string(p).unwrap_or_else(|e| {
                    errors.push(format!("cannot read {}: {}", p.display(), e));
                    String::new()
                });
                let hash = hash_str(&text);
                if hash == f.hash {
                    f.mtime = meta;
                    f.display = display;
                    new_files.push(f);
                } else {
                    new_files.push(UserFile { path: p.clone(), display, text: Arc::new(text), hash, index: Default::default(), mtime: meta, stem: module_stem(p), id: String::new(), parsed: None });
                }
                continue;
            }
            let text = std::fs::read_to_string(p).unwrap_or_else(|e| {
                errors.push(format!("cannot read {}: {}", p.display(), e));
                String::new()
            });
            let hash = hash_str(&text);
            new_files.push(UserFile { path: p.clone(), display, text: Arc::new(text), hash, index: Default::default(), mtime: meta, stem: module_stem(p), id: String::new(), parsed: None });
        }
        for (f, id) in new_files.iter_mut().zip(module_ids(paths, root)) {
            f.id = id;
        }
        self.files = new_files;
        errors
    }

    pub fn build(&mut self) -> BuildResult {
        use std::time::Instant;
        let base = self.models.count;
        let t0 = Instant::now();
        // 1. parse (parallel; cached per unchanged file)
        self.files.par_iter_mut().for_each(|f| {
            if f.parsed.is_none() {
                f.parsed = Some(Arc::new(parser::parse_file(&f.text)));
            }
        });
        let t_parse = t0.elapsed();
        // 2. signatures (sequential, in file order)
        let t1 = Instant::now();
        let mut g = self.models.globals.clone();
        let mut sig_diags: Vec<Vec<Diagnostic>> = Vec::new();
        let mut sig_hashes: Vec<u64> = Vec::new();
        let mut types_hash = 0u64;
        if self.sig_cache.len() != self.files.len() {
            self.sig_cache = (0..self.files.len()).map(|_| None).collect();
        }
        let mut digest = 0u64;
        for (i, f) in self.files.iter().enumerate() {
            let reuse = matches!(&self.sig_cache[i], Some(c) if c.content_hash == f.hash && c.prefix_digest == digest);
            if !reuse {
                let parsed = f.parsed.as_ref().unwrap();
                let r = sigs::collect(&mut g, base + i as u32, &parsed.0, sigs::Origin::User, &f.stem);
                self.sig_cache[i] = Some(SigCache { content_hash: f.hash, prefix_digest: digest, after: g.clone(), diags: r.diags, sig_hash: r.sig_hash, types_hash: r.types_hash });
            } else {
                g = self.sig_cache[i].as_ref().unwrap().after.clone();
            }
            let c = self.sig_cache[i].as_ref().unwrap();
            types_hash = types_hash.wrapping_mul(31).wrapping_add(c.types_hash);
            digest = digest.wrapping_mul(1_000_003).wrapping_add(c.sig_hash).wrapping_add(i as u64);
            sig_hashes.push(c.sig_hash);
            sig_diags.push(c.diags.clone());
        }
        let t_sigs = t1.elapsed();
        // 3. bodies + codegen (parallel across files that need it)
        let t2 = Instant::now();
        let mut order_fp = DefaultHasher::new();
        for f in &self.files {
            f.path.hash(&mut order_fp);
            // an id changes when another file starts or stops sharing the stem; importers embed it
            f.id.hash(&mut order_fp);
        }
        let order_fp = order_fp.finish();
        if order_fp != self.order_fp || self.cache.len() != self.files.len() {
            self.cache = (0..self.files.len()).map(|_| None).collect();
            self.order_fp = order_fp;
        }
        let ids: Vec<String> = self.files.iter().map(|f| f.id.clone()).collect();
        let files = &self.files;
        let g = &g;
        let cache = &self.cache;
        let sig_hashes_ref = &sig_hashes;
        let results: Vec<Option<FileCache>> = files
            .par_iter()
            .enumerate()
            .map(|(i, f)| {
                // valid cache entry?
                if let Some(c) = &cache[i] {
                    let deps_ok = c.deps.iter().all(|(d, h)| sig_hashes_ref.get((*d - base) as usize) == Some(h));
                    if c.hash == f.hash && deps_ok {
                        return None;
                    }
                }
                let parsed = f.parsed.as_ref().unwrap();
                let chk = check::check_file(g, base + i as u32, &parsed.0, &f.stem);
                let has_err = chk.diags.iter().any(|d| d.severity == Severity::Error);
                let (js, npm) = if has_err {
                    (None, NpmUses::default())
                } else {
                    let mut cg = crate::codegen::Codegen::new(&chk, &ids, base, base + i as u32);
                    cg.component_module = g.component_module.as_ref().map(|m| m.to_string());
                    cg.src_dir = Path::new(&f.display).parent().map(|p| p.to_string_lossy().replace('\\', "/")).unwrap_or_default();
                    let js = cg.gen_file(&parsed.0, &f.id);
                    (Some(js), NpmUses { imports: std::mem::take(&mut cg.npm), css: std::mem::take(&mut cg.npm_css), packages: !cg.packages.is_empty() })
                };
                let deps: Vec<(u32, u64)> = chk.deps.iter().filter(|d| **d >= base && **d != base + i as u32).map(|d| (*d, sig_hashes_ref[(*d - base) as usize])).collect();
                Some(FileCache { hash: f.hash, deps, diags: chk.diags, js, npm: Arc::new(npm) })
            })
            .collect();
        let mut rechecked = 0;
        for (i, r) in results.into_iter().enumerate() {
            if let Some(c) = r {
                self.cache[i] = Some(c);
                rechecked += 1;
            }
        }
        let t_check = t2.elapsed();
        self.last_timings = Timings { parse_us: t_parse.as_micros(), sigs_us: t_sigs.as_micros(), check_us: t_check.as_micros(), rechecked };
        let mut outputs = Vec::new();
        let (mut errors, mut warnings) = (0, 0);
        for (i, f) in self.files.iter().enumerate() {
            let parsed = f.parsed.as_ref().unwrap();
            let c = self.cache[i].as_ref().unwrap();
            let mut diags: Vec<Diagnostic> = parsed.1.clone();
            diags.extend(sig_diags[i].iter().cloned());
            diags.extend(c.diags.iter().cloned());
            diags.sort_by_key(|d| d.span.lo);
            diags.dedup_by(|a, b| a.span == b.span && a.title == b.title && a.message == b.message);
            for d in &diags {
                match d.severity {
                    Severity::Error => errors += 1,
                    Severity::Warning => warnings += 1,
                }
            }
            let has_err = diags.iter().any(|d| d.severity == Severity::Error);
            outputs.push(FileOutput { diags, js: if has_err { None } else { c.js.clone() }, npm: c.npm.clone() });
        }
        BuildResult { ok: errors == 0, outputs, errors, warnings, types_hash }
    }

    /// Everything the compiled modules need bundled: the npm packages they import and, once one of them uses a
    /// package's JavaScript, the JavaScript of all the project's packages (they import each other).
    pub fn npm_requirements(&self, res: &BuildResult) -> crate::deps::Requirements {
        let mut r = crate::deps::Requirements::default();
        for o in &res.outputs {
            for (spec, sel) in &o.npm.imports {
                r.add(spec, sel);
            }
            r.css.extend(o.npm.css.iter().cloned());
        }
        if res.outputs.iter().any(|o| o.npm.packages) {
            r.packages = self.packages.iter().filter(|p| !p.models.is_empty()).map(crate::deps::PackageJs::of).collect();
        }
        r
    }

    /// Where a string literal `"needle"` first appears in the sources (to point npm problems at the import).
    pub fn locate_literal(&self, needle: &str) -> Option<(usize, crate::span::Span)> {
        let quoted = format!("\"{}\"", needle);
        for (i, f) in self.files.iter().enumerate() {
            if let Some(pos) = f.text.find(&quoted) {
                return Some((i, crate::span::Span::new(pos as u32, (pos + quoted.len()) as u32)));
            }
        }
        None
    }

    /// Diagnostics for npm dependency problems, with the file they point into (if any).
    pub fn deps_diagnostics(&self, errs: &[crate::deps::DepsError]) -> Vec<(Option<usize>, Diagnostic)> {
        errs.iter()
            .map(|e| {
                let loc = e.needle.as_deref().and_then(|n| self.locate_literal(n));
                let mut d = Diagnostic::error("npm", e.title, loc.map(|l| l.1).unwrap_or_default(), e.message.clone());
                if let Some(h) = &e.hint {
                    d = d.hint(h.clone());
                }
                if let Some(t) = &e.detail {
                    d = d.detail(t.clone());
                }
                (loc.map(|l| l.0), d)
            })
            .collect()
    }

    /// Compiled modules are served and written as `/<Module>.js`, next to the project's own files (the root and
    /// `public/`): a JavaScript file with a module's name there would be shadowed by it. Names that differ only in case
    /// count, as they are one file on macOS and Windows. Same shape as `deps_diagnostics`.
    pub fn output_collisions(&self, root: &Path) -> Vec<(Option<usize>, Diagnostic)> {
        let mut out = Vec::new();
        for f in &self.files {
            let (sub, name) = match f.id.rsplit_once('/') {
                Some((dir, name)) => (Some(dir), name),
                None => (None, f.id.as_str()),
            };
            let wanted = format!("{}.js", name.to_lowercase());
            for base in [root.to_path_buf(), root.join("public")] {
                let dir = match sub {
                    Some(d) => base.join(d),
                    None => base,
                };
                let Ok(rd) = std::fs::read_dir(&dir) else { continue };
                for e in rd.flatten() {
                    let name = e.file_name().to_string_lossy().to_string();
                    if name.to_lowercase() != wanted || e.path().is_dir() {
                        continue;
                    }
                    let file = e.path().strip_prefix(root).map(|p| p.display().to_string()).unwrap_or(name);
                    let msg = format!("The module `{}` ({}) is compiled to `/{}.js`, but the project also has the file `{}`, which a page loads from the same place.", f.stem, f.display, f.id, file);
                    out.push((None, Diagnostic::error("project", "FILE NAME COLLISION", Default::default(), msg).hint("Rename one of the two files.")));
                }
            }
        }
        out
    }

    /// Render diagnostics from `deps_diagnostics` for the terminal.
    pub fn render_deps(&self, ds: &[(Option<usize>, Diagnostic)], color: bool) -> String {
        let mut out = String::new();
        for (fi, d) in ds {
            match fi.and_then(|i| self.files.get(i)) {
                Some(f) => {
                    let sf = SourceFile { path: &f.display, text: &f.text, index: f.line_index() };
                    out.push_str(&crate::diag::render_terminal(d, Some(&sf), color));
                }
                None => out.push_str(&crate::diag::render_terminal(d, None, color)),
            }
        }
        out
    }

    /// Every diagnostic of a build, resolved against its file.
    pub fn views(&self, res: &BuildResult) -> Vec<crate::diag::DiagView> {
        let mut out = Vec::new();
        for (f, o) in self.files.iter().zip(res.outputs.iter()) {
            for d in &o.diags {
                let sf = SourceFile { path: &f.display, text: &f.text, index: f.line_index() };
                out.push(crate::diag::view(d, Some(&sf)));
            }
        }
        out
    }

    /// `deps_diagnostics` / `output_collisions` results, resolved against their files.
    pub fn views_of(&self, ds: &[(Option<usize>, Diagnostic)]) -> Vec<crate::diag::DiagView> {
        ds.iter()
            .map(|(fi, d)| match fi.and_then(|i| self.files.get(i)) {
                Some(f) => crate::diag::view(d, Some(&SourceFile { path: &f.display, text: &f.text, index: f.line_index() })),
                None => crate::diag::view(d, None),
            })
            .collect()
    }

    pub fn render_all(&self, res: &BuildResult, color: bool) -> String {
        let mut out = String::new();
        for (f, o) in self.files.iter().zip(res.outputs.iter()) {
            for d in &o.diags {
                let sf = SourceFile { path: &f.display, text: &f.text, index: f.line_index() };
                out.push_str(&crate::diag::render_terminal(d, Some(&sf), color));
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(paths: &[&str]) -> Vec<String> {
        let root = Path::new("/p");
        module_ids(&paths.iter().map(|p| root.join(p)).collect::<Vec<_>>(), root)
    }

    #[test]
    fn unique_stems_keep_their_short_id() {
        assert_eq!(ids(&["src/types.fs", "src/App.fs"]), vec!["Types", "App"]);
    }

    #[test]
    fn files_that_share_a_stem_get_their_path() {
        assert_eq!(
            ids(&["gen/Base/Page.fs", "src/Pages/Page.fs", "src/Pages/Admin/Page.fs", "src/Shared.fs", "gen/App/App.fs"]),
            vec!["gen/Base/Page", "src/Pages/Page", "src/Pages/Admin/Page", "Shared", "App"]
        );
    }

    #[test]
    fn the_entry_keeps_its_stem() {
        assert_eq!(ids(&["src/App.fs", "gen/App.fs"]), vec!["src/App", "App"]);
    }

    #[test]
    fn a_file_outside_the_root_still_gets_a_unique_id() {
        let root = Path::new("/p");
        let got = module_ids(&[PathBuf::from("/other/lib/Page.fs"), root.join("src/Page.fs"), root.join("App.fs")], root);
        assert!(got[0].starts_with("_ref/") && got[0].ends_with("/Page"), "{:?}", got);
        assert_eq!(&got[1..], ["src/Page", "App"]);
    }
}
