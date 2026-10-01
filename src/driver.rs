//! Build driver: parsing, signature collection, checking and code generation over a project.
use crate::ast::File;
use crate::check::{self, env::Globals, sigs};
use crate::diag::{Diagnostic, Severity, SourceFile};
use crate::parser;
use crate::span::LineIndex;
use rayon::prelude::*;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub const MODELS: &[(&str, &str)] = &[
    ("FSharpCore", include_str!("../models/FSharpCore.fs")),
    ("FableCore", include_str!("../models/FableCore.fs")),
    ("Browser", include_str!("../models/Browser.fs")),
    ("Feliz", include_str!("../models/Feliz.fs")),
    ("Promise", include_str!("../models/Promise.fs")),
    ("Elmish", include_str!("../models/Elmish.fs")),
];

pub struct Models {
    pub globals: Globals,
    pub count: u32,
}

/// Parse and collect signatures of the built-in API models. Done once per process.
pub fn load_models() -> Models {
    let mut g = Globals::default();
    let mut idx = 0u32;
    for (name, text) in MODELS {
        let (file, diags) = parser::parse_file(text);
        if !diags.is_empty() {
            let index = LineIndex::new(text);
            for d in &diags {
                let sf = SourceFile { path: name, text, index: &index };
                eprintln!("internal error in model {}:\n{}", name, crate::diag::render_terminal(d, Some(&sf), false));
            }
        }
        let r = sigs::collect(&mut g, idx, &file, true, name);
        for d in &r.diags {
            let index = LineIndex::new(text);
            let sf = SourceFile { path: name, text, index: &index };
            eprintln!("internal error in model {}:\n{}", name, crate::diag::render_terminal(d, Some(&sf), false));
        }
        idx += 1;
    }
    Models { globals: g, count: idx }
}

pub struct UserFile {
    pub path: PathBuf,
    pub display: String,
    pub text: Arc<String>,
    pub hash: u64,
    index: std::sync::OnceLock<LineIndex>,
    mtime: Option<(std::time::SystemTime, u64)>,
    pub stem: String,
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
    /// imports /_elc/react.js (Feliz DSL / Elmish / imported components)
    pub react: bool,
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
    pub models: Models,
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

impl Driver {
    pub fn new() -> Driver {
        Driver { models: load_models(), files: Vec::new(), cache: Vec::new(), sig_cache: Vec::new(), order_fp: 0, last_timings: Timings::default() }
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
                    new_files.push(UserFile { path: p.clone(), display, text: Arc::new(text), hash, index: Default::default(), mtime: meta, stem: module_stem(p), parsed: None });
                }
                continue;
            }
            let text = std::fs::read_to_string(p).unwrap_or_else(|e| {
                errors.push(format!("cannot read {}: {}", p.display(), e));
                String::new()
            });
            let hash = hash_str(&text);
            new_files.push(UserFile { path: p.clone(), display, text: Arc::new(text), hash, index: Default::default(), mtime: meta, stem: module_stem(p), parsed: None });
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
                let r = sigs::collect(&mut g, base + i as u32, &parsed.0, false, &f.stem);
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
        }
        let order_fp = order_fp.finish();
        if order_fp != self.order_fp || self.cache.len() != self.files.len() {
            self.cache = (0..self.files.len()).map(|_| None).collect();
            self.order_fp = order_fp;
        }
        let stems: Vec<String> = self.files.iter().map(|f| f.stem.clone()).collect();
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
                    let mut cg = crate::codegen::Codegen::new(&chk, &stems, base, base + i as u32);
                    cg.src_dir = Path::new(&f.display).parent().map(|p| p.to_string_lossy().replace('\\', "/")).unwrap_or_default();
                    let js = cg.gen_file(&parsed.0, &f.stem);
                    (Some(js), NpmUses { imports: std::mem::take(&mut cg.npm), css: std::mem::take(&mut cg.npm_css), react: cg.uses_react })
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

    /// Everything the compiled modules need from npm.
    pub fn npm_requirements(res: &BuildResult) -> crate::deps::Requirements {
        let mut r = crate::deps::Requirements::default();
        for o in &res.outputs {
            for (spec, sel) in &o.npm.imports {
                r.add(spec, sel);
            }
            r.css.extend(o.npm.css.iter().cloned());
            if o.npm.react {
                r.add_react_runtime();
            }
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
        for dir in [root.to_path_buf(), root.join("public")] {
            let Ok(rd) = std::fs::read_dir(&dir) else { continue };
            for e in rd.flatten() {
                let name = e.file_name().to_string_lossy().to_string();
                let lower = name.to_lowercase();
                let Some(stem) = lower.strip_suffix(".js") else { continue };
                let Some(f) = self.files.iter().find(|f| f.stem.to_lowercase() == stem) else { continue };
                if e.path().is_dir() {
                    continue;
                }
                let file = e.path().strip_prefix(root).map(|p| p.display().to_string()).unwrap_or(name);
                let msg = format!("The module `{}` ({}) is compiled to `/{}.js`, but the project also has the file `{}`, which a page loads from the same place.", f.stem, f.display, f.stem, file);
                out.push((None, Diagnostic::error("project", "FILE NAME COLLISION", Default::default(), msg).hint("Rename one of the two files.")));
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
