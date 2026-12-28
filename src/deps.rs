//! npm dependencies: the packages that compiled modules import, and the JavaScript of the project's NuGet packages
//! (`packages.rs`) with the npm packages it imports, are bundled with Rolldown, the bundler Vite uses, which is linked
//! into elc (`bundler.rs`).
//!
//! Compiled modules import `/_elc/npm/<specifier>.js`: a generated entry stub per package specifier, which re-exports
//! exactly the selectors that are used (`default`, names, and `$all` for a namespace import). A model of a package
//! is imported as `/_elc/npm/_pkg/<PackageId>/<Stem>.js`: the package's own module, bundled in the same run so that
//! it shares React with everything else. Rolldown does not bundle
//! CSS: a plugin records the stylesheets that packages import (and `importSideEffects "pkg/x.css"`), and elc copies them
//! to `/_elc/npm/_css/` and links them in order.
//!
//! The dev server (and `elc build --no-minify`) pre-bundles (`ensure`), like Vite's dependency pre-bundling: one Rolldown
//! run over the stubs gives a browser-ready ES module per specifier, with shared code (React) in one shared chunk. The
//! result is cached in `.elc/deps/<hash>/` until the imports, package.json, the lockfile, Rolldown's version or the mode
//! change.
//!
//! `elc build` does not pre-bundle (`bundle_app`): the stubs are staged with the compiled modules and the elc runtime,
//! and one Rolldown run turns all of it, packages included, into one minified, tree-shaken module.
use std::collections::hash_map::DefaultHasher;
use std::collections::{BTreeMap, BTreeSet};
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};

use crate::bundler;
use crate::codegen::PACKAGE_DIR;
use crate::packages::Package;

/// Bump when the generated stubs or the bundler's options change shape, so old caches are not reused.
const FORMAT: u32 = 3;
/// Input name of the stub that imports the npm stylesheets (`importSideEffects "pkg/x.css"`).
const CSS_ENTRY: &str = "$css";

/// The JavaScript of a NuGet package: the modules behind its models and what they import.
#[derive(Clone, PartialEq, Debug, Hash)]
pub struct PackageJs {
    pub id: String,
    /// The package's `elc/` folder.
    pub dir: PathBuf,
    /// Stems of the model files: `<Stem>.js` is a module that compiled code imports.
    pub entries: Vec<String>,
    /// npm packages the JavaScript imports.
    pub npm: Vec<String>,
    /// Changes when a file of the folder does, so a package edited in place is bundled again.
    pub fingerprint: u64,
}

impl PackageJs {
    pub fn of(p: &Package) -> PackageJs {
        let mut h = DefaultHasher::new();
        p.version.hash(&mut h);
        for f in package_files(&p.dir) {
            f.hash(&mut h);
            std::fs::metadata(p.dir.join(&f)).ok().and_then(|m| m.modified().ok().map(|t| (t, m.len()))).hash(&mut h);
        }
        PackageJs {
            id: p.id.clone(),
            dir: p.dir.clone(),
            entries: p.models.iter().filter_map(|m| m.file_stem().map(|s| s.to_string_lossy().to_string())).collect(),
            npm: p.npm.iter().map(|d| d.name.clone()).collect(),
            fingerprint: h.finish(),
        }
    }
}

/// The files of a package's `elc/` folder that are not F#, relative to it, in name order.
fn package_files(dir: &Path) -> Vec<PathBuf> {
    fn walk(base: &Path, dir: &Path, out: &mut Vec<PathBuf>) {
        let Ok(rd) = std::fs::read_dir(dir) else { return };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(base, &p, out);
            } else if !p.extension().is_some_and(|x| x == "fs" || x == "fsproj") {
                out.extend(p.strip_prefix(base).ok().map(Path::to_path_buf));
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, dir, &mut out);
    out.sort();
    out
}

#[derive(Default, Clone, PartialEq, Debug)]
pub struct Requirements {
    /// specifier -> selectors (`default`, `*`, a name, or `""` for a side-effect import)
    pub js: BTreeMap<String, BTreeSet<String>>,
    /// stylesheets from npm packages
    pub css: BTreeSet<String>,
    /// the JavaScript of the project's NuGet packages
    pub packages: Vec<PackageJs>,
}

impl Requirements {
    pub fn is_empty(&self) -> bool {
        self.js.is_empty() && self.css.is_empty() && self.packages.is_empty()
    }
    pub fn add(&mut self, spec: &str, selector: &str) {
        self.js.entry(spec.to_string()).or_default().insert(selector.to_string());
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Mode {
    Dev,
    Prod,
}

pub struct DepsOut {
    /// Directory served as /_elc/npm/
    pub dir: PathBuf,
    pub hash: u64,
    /// Stylesheet URLs to link, in order.
    pub css: Vec<String>,
    /// Rolldown ran (false = cache hit).
    pub bundled: bool,
}

/// A problem with the npm dependencies. `needle` is a string literal to point at in the F# sources (a package name or
/// an imported name), when the problem comes from an import there.
#[derive(Debug)]
pub struct DepsError {
    pub needle: Option<String>,
    pub title: &'static str,
    pub message: String,
    pub hint: Option<String>,
    pub detail: Option<String>,
}

impl DepsError {
    fn new(title: &'static str, message: impl Into<String>) -> DepsError {
        DepsError { needle: None, title, message: message.into(), hint: None, detail: None }
    }
    fn at(mut self, needle: &str) -> DepsError {
        self.needle = Some(needle.to_string());
        self
    }
    fn hint(mut self, h: impl Into<String>) -> DepsError {
        self.hint = Some(h.into());
        self
    }
    fn detail(mut self, d: impl Into<String>) -> DepsError {
        self.detail = Some(d.into());
        self
    }
}

/// `@scope/pkg/sub` -> `@scope/pkg`; `pkg/sub` -> `pkg`.
pub fn package_name(spec: &str) -> &str {
    let mut it = spec.match_indices('/');
    let cut = if spec.starts_with('@') { it.nth(1) } else { it.next() };
    match cut {
        Some((i, _)) => &spec[..i],
        None => spec,
    }
}

/// The `node_modules` directories Node would search from `root` (nearest first).
fn node_modules_dirs(root: &Path) -> Vec<PathBuf> {
    root.ancestors().map(|d| d.join("node_modules")).filter(|d| d.is_dir()).collect()
}

fn find_package(nms: &[PathBuf], name: &str) -> Option<PathBuf> {
    nms.iter().map(|nm| nm.join(name)).find(|d| d.join("package.json").is_file())
}

fn is_js_ident(s: &str) -> bool {
    let mut cs = s.chars();
    matches!(cs.next(), Some(c) if c.is_alphabetic() || c == '_' || c == '$') && cs.all(|c| c.is_alphanumeric() || c == '_' || c == '$')
}

fn js_str(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_default()
}

fn install_hint(pkgs: &str) -> String {
    format!("Run `bun add {}` (or `npm install {}`) in the project directory.", pkgs, pkgs)
}

/// Every package that `reqs` names must be installed in one of `nms`.
fn check_installed(root: &Path, nms: &[PathBuf], reqs: &Requirements) -> Result<(), Vec<DepsError>> {
    if nms.is_empty() && (root.join("package.json").is_file() || reqs.packages.iter().any(|p| !p.npm.is_empty())) {
        return Err(vec![DepsError::new("NPM PACKAGES NOT INSTALLED", "This project's npm packages (React, ...) are not installed yet: there is no node_modules directory.")
            .hint(format!("Run `{}` in the project directory (or `npm install` / `bun install`, if you use one of them).", crate::packages::restore_command()))]);
    }
    let mut errs = Vec::new();
    // what a NuGet package needs is `elc restore`'s to install
    for p in &reqs.packages {
        let missing: Vec<&str> = p.npm.iter().map(|n| n.as_str()).filter(|n| find_package(nms, n).is_none()).collect();
        if !missing.is_empty() {
            errs.push(
                DepsError::new("NPM PACKAGE NOT INSTALLED", format!("The package `{}` needs the npm package{} {}, which {} not in node_modules.", p.id, if missing.len() == 1 { "" } else { "s" }, missing.iter().map(|m| format!("`{}`", m)).collect::<Vec<_>>().join(", "), if missing.len() == 1 { "is" } else { "are" }))
                    .hint(format!("Run `{}` in the project directory.", crate::packages::restore_command())),
            );
        }
    }
    let mut pkgs: BTreeSet<&str> = reqs.js.keys().map(|s| package_name(s)).collect();
    pkgs.extend(reqs.css.iter().map(|s| package_name(s)));
    for p in &pkgs {
        if find_package(nms, p).is_some() {
            continue;
        }
        errs.push(
            DepsError::new("PACKAGE NOT INSTALLED", format!("The npm package `{}` is imported here, but it is not installed in node_modules.", p))
                .at(reqs.js.keys().chain(reqs.css.iter()).find(|s| package_name(s) == *p).map(|s| s.as_str()).unwrap_or(p))
                .hint(install_hint(p)),
        );
    }
    if errs.is_empty() { Ok(()) } else { Err(errs) }
}

/// Write the entry stubs into `dir`: `<specifier>.js` re-exports the selectors that are used from the package, and
/// `$css.js` imports the stylesheets the F# code names. Returns `(name, path)` of each stub, sorted.
fn write_stubs(dir: &Path, reqs: &Requirements) -> std::io::Result<Vec<(String, String)>> {
    let mut stubs: Vec<(String, String)> = Vec::new();
    let mut write = |name: &str, code: String| -> std::io::Result<()> {
        let p = dir.join(format!("{}.js", name));
        std::fs::create_dir_all(p.parent().unwrap())?;
        std::fs::write(&p, code)?;
        stubs.push((name.to_string(), p.to_string_lossy().to_string()));
        Ok(())
    };
    for (spec, sels) in &reqs.js {
        let s = js_str(spec);
        let mut code = String::new();
        let names: Vec<&str> = sels.iter().map(|x| x.as_str()).filter(|x| is_js_ident(x) && *x != "default").collect();
        if !names.is_empty() {
            code.push_str(&format!("export {{ {} }} from {};\n", names.join(", "), s));
        }
        for sel in sels.iter().filter(|x| !x.is_empty() && *x != "*" && *x != "default" && !is_js_ident(x)) {
            code.push_str(&format!("export {{ {} }} from {};\n", js_str(sel), s));
        }
        if sels.contains("default") {
            code.push_str(&format!("export {{ default }} from {};\n", s));
        }
        if sels.contains("*") {
            code.push_str(&format!("import * as $all from {};\nexport {{ $all }};\n", s));
        }
        if sels.contains("") && code.is_empty() {
            code.push_str(&format!("import {};\n", s));
        }
        write(spec, code)?;
    }
    if !reqs.css.is_empty() {
        let code: String = reqs.css.iter().map(|c| format!("import {};\n", js_str(c))).collect();
        write(CSS_ENTRY, code)?;
    }
    stubs.sort();
    Ok(stubs)
}

/// Copy the JavaScript of the packages into `dir/<PackageId>/`. Returns `(name, path)` of each module that compiled
/// code imports, as bundler inputs named like the URL they are served at.
fn stage_packages(dir: &Path, packages: &[PackageJs]) -> std::io::Result<Vec<(String, String)>> {
    let mut entries = Vec::new();
    for p in packages {
        let dest = dir.join(&p.id);
        for f in package_files(&p.dir) {
            let to = dest.join(&f);
            std::fs::create_dir_all(to.parent().unwrap_or(&dest))?;
            std::fs::copy(p.dir.join(&f), to)?;
        }
        for stem in &p.entries {
            entries.push((format!("{}/{}/{}", PACKAGE_DIR, p.id, stem), dest.join(format!("{}.js", stem)).to_string_lossy().to_string()));
        }
    }
    Ok(entries)
}

/// Copy the stylesheets that a bundle imports (absolute paths, in evaluation order) into `<dest>/_css/`, where `dest`
/// is what is served as /_elc/npm/. Returns their URLs, to link in that order.
fn publish_css(nms: &[PathBuf], css_files: &[String], dest: &Path) -> Result<Vec<String>, Vec<DepsError>> {
    let mut links = Vec::new();
    let mut copied = BTreeSet::new();
    for f in css_files {
        let file = PathBuf::from(f);
        match rel_to_node_modules(nms, &file) {
            Some(rel) => {
                copy_css(&file, &dest.join("_css").join(&rel), &mut copied);
                links.push(format!("/_elc/npm/_css/{}", rel.to_string_lossy().replace('\\', "/")));
            }
            None => {
                return Err(vec![DepsError::new("UNSUPPORTED STYLESHEET", format!("The stylesheet {} is outside node_modules, so elc cannot serve it.", file.display()))]);
            }
        }
    }
    Ok(links)
}

/// Make sure `.elc/deps/<hash>/` holds the bundle for `reqs`, running Rolldown if needed.
pub fn ensure(root: &Path, reqs: &Requirements, mode: Mode) -> Result<DepsOut, Vec<DepsError>> {
    let root = &root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    let nms = node_modules_dirs(root);
    // 1. every imported package must be installed
    check_installed(root, &nms, reqs)?;

    // 2. cache key
    let mut h = DefaultHasher::new();
    FORMAT.hash(&mut h);
    reqs.js.hash(&mut h);
    reqs.css.hash(&mut h);
    reqs.packages.hash(&mut h);
    bundler::VERSION.hash(&mut h);
    (mode == Mode::Prod).hash(&mut h);
    let mut dirs: Vec<PathBuf> = vec![root.to_path_buf()];
    dirs.extend(nms.iter().filter_map(|nm| nm.parent().map(Path::to_path_buf)));
    for d in &dirs {
        for f in ["package.json", crate::restore::LOCK_FILE].into_iter().chain(crate::restore::PACKAGE_MANAGER_LOCKS.iter().map(|(f, _)| *f)) {
            if let Ok(bytes) = std::fs::read(d.join(f)) {
                f.hash(&mut h);
                bytes.hash(&mut h);
            }
        }
    }
    let hash = h.finish();
    let tag = format!("{:016x}-{}", hash, if mode == Mode::Prod { "prod" } else { "dev" });
    let deps_root = root.join(".elc").join("deps");
    let out = deps_root.join(&tag);
    if out.join(".done").is_file() {
        let css = read_css_links(&out);
        return Ok(DepsOut { dir: out, hash, css, bundled: false });
    }

    // 3. entry stubs
    let src = root.join(".elc").join("deps-src").join(&tag);
    let _ = std::fs::remove_dir_all(&src);
    let io = |e: std::io::Error| vec![DepsError::new("CANNOT WRITE", format!("I could not write to {}: {}", src.display(), e))];
    let mut input = write_stubs(&src, reqs).map_err(io)?;
    let pkg_src = src.join(PACKAGE_DIR);
    input.extend(stage_packages(&pkg_src, &reqs.packages).map_err(io)?);
    let tmp = deps_root.join(format!("{}.tmp{}", tag, std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).map_err(io)?;

    // 4. run Rolldown
    let css_files = match bundler::bundle_npm(root, &input, &pkg_src, &tmp, mode == Mode::Prod, CSS_ENTRY) {
        Ok(css) => css,
        Err(failures) => {
            let _ = std::fs::remove_dir_all(&tmp);
            return Err(bundle_errors(&failures, reqs, "NPM BUNDLING FAILED", "the npm imports"));
        }
    };
    // 5. stylesheets
    let links = publish_css(&nms, &css_files, &tmp)?;
    let _ = std::fs::write(tmp.join("css-links.json"), serde_json::to_string(&links).unwrap_or_default());
    let _ = std::fs::write(tmp.join(".done"), "");
    // 6. publish atomically; drop older bundles of the same mode
    let _ = std::fs::remove_dir_all(&out);
    if let Err(e) = std::fs::rename(&tmp, &out) {
        return Err(vec![DepsError::new("CANNOT WRITE", format!("I could not move the bundle into {}: {}", out.display(), e))]);
    }
    let suffix = if mode == Mode::Prod { "-prod" } else { "-dev" };
    if let Ok(rd) = std::fs::read_dir(&deps_root) {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if name != tag && name.ends_with(suffix) {
                let _ = std::fs::remove_dir_all(e.path());
            }
        }
    }
    if let Ok(rd) = std::fs::read_dir(root.join(".elc").join("deps-src")) {
        for e in rd.flatten() {
            if e.file_name().to_string_lossy() != tag && e.file_name().to_string_lossy().ends_with(suffix) {
                let _ = std::fs::remove_dir_all(e.path());
            }
        }
    }
    Ok(DepsOut { dir: out, hash, css: links, bundled: true })
}

fn read_css_links(dir: &Path) -> Vec<String> {
    std::fs::read_to_string(dir.join("css-links.json")).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

fn rel_to_node_modules(nms: &[PathBuf], file: &Path) -> Option<PathBuf> {
    let file = file.canonicalize().unwrap_or_else(|_| file.to_path_buf());
    for nm in nms {
        let nm = nm.canonicalize().unwrap_or_else(|_| nm.clone());
        if let Ok(rel) = file.strip_prefix(&nm) {
            return Some(rel.to_path_buf());
        }
    }
    None
}

/// Copy a stylesheet and the files it references relatively (`@import`, `url(...)`), keeping the layout, so relative URLs
/// keep working when it is served from /_elc/npm/_css/.
fn copy_css(src: &Path, dest: &Path, done: &mut BTreeSet<PathBuf>) {
    if !done.insert(dest.to_path_buf()) {
        return;
    }
    if let Some(p) = dest.parent() {
        let _ = std::fs::create_dir_all(p);
    }
    if std::fs::copy(src, dest).is_err() {
        return;
    }
    if src.extension().map_or(true, |e| e != "css") {
        return;
    }
    let Ok(text) = std::fs::read_to_string(src) else { return };
    for r in css_refs(&text) {
        let r = r.split(['?', '#']).next().unwrap_or("");
        if r.is_empty() || r.starts_with('/') || r.contains(':') {
            continue;
        }
        let (Some(sd), Some(dd)) = (src.parent(), dest.parent()) else { continue };
        let s2 = sd.join(r);
        let d2 = dd.join(r);
        // stay inside the copied tree
        if r.split('/').filter(|s| *s == "..").count() > 3 || !s2.is_file() {
            continue;
        }
        copy_css(&s2, &d2, done);
    }
}

/// Relative references in a stylesheet: `@import "x"`, `@import url(x)`, `url(x)`.
fn css_refs(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let b = text.as_bytes();
    let mut i = 0;
    while i < b.len() {
        let rest = &text[i..];
        let (skip, target) = if rest.starts_with("url(") {
            (4, ")")
        } else if rest.starts_with("@import") {
            (7, ";")
        } else {
            i += text[i..].chars().next().map_or(1, |c| c.len_utf8());
            continue;
        };
        let start = i + skip;
        let Some(end) = text[start..].find(target) else { break };
        let mut v = text[start..start + end].trim();
        if let Some(inner) = v.strip_prefix("url(") {
            v = inner.trim_end_matches(')').trim();
        }
        let v = v.split_whitespace().next().unwrap_or("").trim_matches(|c| c == '"' || c == '\'');
        if !v.is_empty() {
            out.push(v.to_string());
        }
        i = start + end;
    }
    out
}

/// Turn a failed Rolldown run (one rendered message per problem: `[CODE] message`, then a code frame) into diagnostics
/// titled `title` ("could not bundle `what`"), pointing at the package (or imported name) each error is about.
fn bundle_errors(failures: &[String], reqs: &Requirements, title: &'static str, what: &str) -> Vec<DepsError> {
    let mut errs = Vec::new();
    for b in failures {
        let b = b.trim();
        let first = b.lines().next().unwrap_or("").trim();
        let spec = reqs.js.keys().chain(reqs.css.iter()).find(|s| b.contains(&format!("\"{}\"", s)) || b.contains(&format!("'{}'", s)));
        // the code frame, without the blank line that follows the message
        let rest: String = b.lines().skip(1).skip_while(|l| l.trim().is_empty()).collect::<Vec<_>>().join("\n");
        let mut e = DepsError::new(title, format!("Rolldown could not bundle {}: {}", what, first));
        if !rest.trim().is_empty() {
            e = e.detail(rest);
        }
        // `"Nope" is not exported by ...`: point at the imported name
        if let Some(name) = first.split('"').nth(1).filter(|_| first.contains("is not exported")) {
            e = e.at(name).hint("Check the export's spelling and the package's documentation.");
        } else if let Some(s) = spec {
            e = e.at(s);
        }
        errs.push(e);
    }
    if errs.is_empty() {
        errs.push(DepsError::new(title, format!("Rolldown could not bundle {}.", what)));
    }
    errs
}

/// The minified production bundle of the compiled modules (`elc build`).
pub struct AppBundle {
    /// Holds `<entry>.js` (and `_elc/chunks/`, `_elc/npm/_css/`), to be copied into the output directory.
    pub dir: PathBuf,
    /// Size of `<entry>.js`.
    pub bytes: u64,
    /// Stylesheet URLs to link, in order.
    pub css: Vec<String>,
}

/// Bundle the compiled modules (`(stem, js)`), the elc runtime and the npm packages they import (`reqs`) into one
/// minified, tree-shaken `<entry>.js` with Rolldown. The modules import `/_elc/npm/<specifier>.js` as in the dev
/// server; here those are the entry stubs themselves, staged next to the runtime, so the packages are bundled from
/// node_modules in the same run (no pre-bundle, see `ensure`). Local JS modules that `[<Import>]`s name are bundled in.
pub fn bundle_app(root: &Path, modules: &[(&str, &str)], entry: &str, reqs: &Requirements) -> Result<AppBundle, Vec<DepsError>> {
    let root = &root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    let nms = node_modules_dirs(root);
    if !reqs.is_empty() {
        check_installed(root, &nms, reqs)?;
    }
    let src = root.join(".elc").join("build-src");
    let out = root.join(".elc").join("build-out");
    let io = |e: std::io::Error| vec![DepsError::new("CANNOT WRITE", format!("I could not write to {}: {}", src.display(), e))];
    let _ = std::fs::remove_dir_all(&src);
    let _ = std::fs::remove_dir_all(&out);
    std::fs::create_dir_all(src.join("_elc")).map_err(io)?;
    for (stem, js) in modules {
        // the stylesheets the F# code names are imported last: they come after the packages' own
        let css = if *stem == entry && !reqs.css.is_empty() { format!("\nimport \"/_elc/npm/{}.js\";\n", CSS_ENTRY) } else { String::new() };
        let dest = src.join(format!("{}.js", stem));
        std::fs::create_dir_all(dest.parent().unwrap_or(&src)).map_err(io)?;
        std::fs::write(dest, format!("{}{}", js, css)).map_err(io)?;
    }
    // client.js is the dev overlay
    for (name, text) in crate::assets::RUNTIME_FILES.iter().filter(|(n, _)| *n != "client.js") {
        std::fs::write(src.join("_elc").join(name), text).map_err(io)?;
    }
    write_stubs(&src.join("_elc").join("npm"), reqs).map_err(io)?;
    stage_packages(&src.join("_elc").join("npm").join(PACKAGE_DIR), &reqs.packages).map_err(io)?;
    let url_path = |p: &Path| p.to_string_lossy().replace('\\', "/");
    let stems: Vec<&str> = modules.iter().map(|(stem, _)| *stem).collect();
    let css_files = bundler::bundle_app(&url_path(root), &url_path(&src), &stems, entry, &url_path(&out), CSS_ENTRY)
        .map_err(|failures| bundle_errors(&failures, reqs, "BUNDLING FAILED", "the app"))?;
    let css = publish_css(&nms, &css_files, &out.join("_elc").join("npm"))?;
    let bytes = match std::fs::metadata(out.join(format!("{}.js", entry))) {
        Ok(m) => m.len(),
        Err(e) => return Err(vec![DepsError::new("BUNDLING FAILED", format!("Rolldown did not write {}.js: {}", entry, e))]),
    };
    Ok(AppBundle { dir: out, bytes, css })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn package_names() {
        assert_eq!(package_name("react"), "react");
        assert_eq!(package_name("react-dom/client"), "react-dom");
        assert_eq!(package_name("@mui/material"), "@mui/material");
        assert_eq!(package_name("@mui/material/Button"), "@mui/material");
    }

    #[test]
    fn stylesheet_references() {
        let r = css_refs("@import \"./a.css\"; @import url(b.css); .x { background: url('img/x.png') } .y{src:url(data:abc)}");
        assert_eq!(r, vec!["./a.css", "b.css", "img/x.png", "data:abc"]);
    }
}
