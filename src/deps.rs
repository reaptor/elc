//! npm dependencies: the packages that compiled modules import (and React, for the Feliz/Elmish runtime) are pre-bundled
//! into browser-ready ES modules with Rolldown, the bundler Vite uses. Like Vite's dependency pre-bundling, one Rolldown
//! run bundles a generated entry stub per package specifier, so shared code (React) ends up in one shared chunk. The result
//! is cached in `.elc/deps/<hash>/` until the imports, package.json, the lockfile, Rolldown's version or the mode change.
//!
//! Compiled modules import `/_elc/npm/<specifier>.js`; each stub re-exports exactly the selectors that are used (`default`,
//! names, and `$all` for a namespace import). Rolldown does not bundle CSS: an inline plugin records the stylesheets that
//! packages import (and `importSideEffects "pkg/x.css"`), and elc copies them next to the bundle and links them in order.
//!
//! `elc build` runs Rolldown a second time (`bundle_app`): the compiled modules and the elc runtime become one minified
//! module that imports those stubs.
use std::collections::hash_map::DefaultHasher;
use std::collections::{BTreeMap, BTreeSet};
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::process::Command;

/// Bump when the generated stubs/config change shape, so old caches are not reused.
const FORMAT: u32 = 1;
/// Input name of the stub that imports the npm stylesheets (`importSideEffects "pkg/x.css"`).
const CSS_ENTRY: &str = "$css";

#[derive(Default, Clone, PartialEq, Debug)]
pub struct Requirements {
    /// specifier -> selectors (`default`, `*`, a name, or `""` for a side-effect import)
    pub js: BTreeMap<String, BTreeSet<String>>,
    /// stylesheets from npm packages
    pub css: BTreeSet<String>,
}

impl Requirements {
    pub fn is_empty(&self) -> bool {
        self.js.is_empty() && self.css.is_empty()
    }
    pub fn add(&mut self, spec: &str, selector: &str) {
        self.js.entry(spec.to_string()).or_default().insert(selector.to_string());
    }
    /// What runtime/react.js imports.
    pub fn add_react_runtime(&mut self) {
        self.add("react", "createElement");
        self.add("react", "Fragment");
        self.add("react-dom/client", "createRoot");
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

fn on_path(exe: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path).map(|d| d.join(exe)).find(|p| p.is_file())
}

fn is_js_ident(s: &str) -> bool {
    let mut cs = s.chars();
    matches!(cs.next(), Some(c) if c.is_alphabetic() || c == '_' || c == '$') && cs.all(|c| c.is_alphanumeric() || c == '_' || c == '$')
}

fn js_str(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_default()
}

fn install_hint(pkgs: &str, dev: bool) -> String {
    let d = if dev { " -d" } else { "" };
    let n = if dev { " -D" } else { "" };
    format!("Run `bun add{} {}` (or `npm install{} {}`) in the project directory.", d, pkgs, n, pkgs)
}

/// The project's Rolldown and the JavaScript runtime that runs its command line.
struct Rolldown {
    runner: PathBuf,
    cli: PathBuf,
    version: String,
}

/// The script a package's `bin` field names for the command `name`.
fn bin_script(package_json: &serde_json::Value, name: &str) -> Option<String> {
    match &package_json["bin"] {
        serde_json::Value::String(s) => Some(s.clone()),
        serde_json::Value::Object(m) => m.get(name).or_else(|| m.values().next()).and_then(|v| v.as_str()).map(String::from),
        _ => None,
    }
}

/// `job` is what Rolldown is needed for ("elc bundles ... with Rolldown").
fn locate_rolldown(nms: &[PathBuf], job: &str) -> Result<Rolldown, Vec<DepsError>> {
    let mut errs = Vec::new();
    let pkg = find_package(nms, "rolldown");
    if pkg.is_none() {
        errs.push(DepsError::new("ROLLDOWN NOT INSTALLED", format!("{} with Rolldown, but it is not installed in node_modules.", job)).hint(install_hint("rolldown", true)));
    }
    let runner = on_path("node").or_else(|| on_path("bun"));
    if runner.is_none() {
        errs.push(DepsError::new("NO JAVASCRIPT RUNTIME", "Rolldown's command line needs `node` or `bun`, and neither is on the PATH.").hint("Install Node.js or Bun."));
    }
    let (Some(pkg), Some(runner)) = (pkg, runner) else { return Err(errs) };
    let json = std::fs::read_to_string(pkg.join("package.json")).ok().and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok()).unwrap_or_default();
    let version = json["version"].as_str().unwrap_or_default().to_string();
    // Not `node_modules/.bin/rolldown`: that is a link to this script under bun/npm/yarn, but a shell wrapper under pnpm
    // (and on Windows), which node cannot run.
    let cli = pkg.join(bin_script(&json, "rolldown").unwrap_or_else(|| "bin/cli.mjs".into()));
    Ok(Rolldown { runner, cli, version })
}

/// Run Rolldown with a generated config; a failed run becomes diagnostics titled `title` ("could not bundle `what`").
fn run_rolldown(rd: &Rolldown, root: &Path, config: &Path, reqs: &Requirements, title: &'static str, what: &str) -> Result<(), Vec<DepsError>> {
    let res = Command::new(&rd.runner).arg(&rd.cli).arg("-c").arg(config).current_dir(root).env("NO_COLOR", "1").env("FORCE_COLOR", "0").output();
    let output = match res {
        Ok(o) => o,
        Err(e) => return Err(vec![DepsError::new("CANNOT RUN ROLLDOWN", format!("I could not run `{} {}`: {}", rd.runner.display(), rd.cli.display(), e))]),
    };
    if !output.status.success() {
        let text = clean_output(&format!("{}{}", String::from_utf8_lossy(&output.stderr), String::from_utf8_lossy(&output.stdout)));
        return Err(bundle_errors(&text, reqs, title, what));
    }
    Ok(())
}

/// Make sure `.elc/deps/<hash>/` holds the bundle for `reqs`, running Rolldown if needed.
pub fn ensure(root: &Path, reqs: &Requirements, mode: Mode) -> Result<DepsOut, Vec<DepsError>> {
    let root = &root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    let nms = node_modules_dirs(root);
    if nms.is_empty() && root.join("package.json").is_file() {
        return Err(vec![DepsError::new("NPM PACKAGES NOT INSTALLED", "This project's npm packages (React, Rolldown, ...) are not installed yet: there is no node_modules directory.")
            .hint("Run `bun install` (or `npm install`) in the project directory.")]);
    }
    let mut errs = Vec::new();
    // 1. every imported package must be installed
    let mut pkgs: BTreeSet<&str> = reqs.js.keys().map(|s| package_name(s)).collect();
    pkgs.extend(reqs.css.iter().map(|s| package_name(s)));
    let react_missing = ["react", "react-dom"].iter().filter(|p| pkgs.contains(**p) && find_package(&nms, p).is_none()).count();
    if react_missing > 0 {
        errs.push(
            DepsError::new("REACT NOT INSTALLED", "The Feliz/Elmish runtime renders with React, but `react` and `react-dom` are not installed in node_modules.")
                .hint(install_hint("react react-dom", false)),
        );
    }
    for p in &pkgs {
        if matches!(*p, "react" | "react-dom") || find_package(&nms, p).is_some() {
            continue;
        }
        errs.push(
            DepsError::new("PACKAGE NOT INSTALLED", format!("The npm package `{}` is imported here, but it is not installed in node_modules.", p))
                .at(reqs.js.keys().chain(reqs.css.iter()).find(|s| package_name(s) == *p).map(|s| s.as_str()).unwrap_or(p))
                .hint(install_hint(p, false)),
        );
    }
    // 2. the bundler and something to run it with
    let rolldown = match locate_rolldown(&nms, "elc bundles npm packages (including React)") {
        Ok(rd) => Some(rd),
        Err(e) => {
            errs.extend(e);
            None
        }
    };
    if !errs.is_empty() {
        return Err(errs);
    }
    let rolldown = rolldown.unwrap();

    // 3. cache key
    let mut h = DefaultHasher::new();
    FORMAT.hash(&mut h);
    reqs.js.hash(&mut h);
    reqs.css.hash(&mut h);
    rolldown.version.hash(&mut h);
    (mode == Mode::Prod).hash(&mut h);
    let mut dirs: Vec<PathBuf> = vec![root.to_path_buf()];
    dirs.extend(nms.iter().filter_map(|nm| nm.parent().map(Path::to_path_buf)));
    for d in &dirs {
        for f in ["package.json", "package-lock.json", "bun.lock", "bun.lockb", "yarn.lock", "pnpm-lock.yaml"] {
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

    // 4. stubs + config
    let src = root.join(".elc").join("deps-src").join(&tag);
    let _ = std::fs::remove_dir_all(&src);
    let mut input = serde_json::Map::new();
    let mut write = |name: &str, code: String| -> std::io::Result<()> {
        let p = src.join(format!("{}.js", name));
        std::fs::create_dir_all(p.parent().unwrap())?;
        std::fs::write(&p, code)?;
        input.insert(name.to_string(), serde_json::Value::String(p.to_string_lossy().to_string()));
        Ok(())
    };
    let io = |e: std::io::Error| vec![DepsError::new("CANNOT WRITE", format!("I could not write to {}: {}", src.display(), e))];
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
        write(spec, code).map_err(io)?;
    }
    if !reqs.css.is_empty() {
        let code: String = reqs.css.iter().map(|c| format!("import {};\n", js_str(c))).collect();
        write(CSS_ENTRY, code).map_err(io)?;
    }
    let tmp = deps_root.join(format!("{}.tmp{}", tag, std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).map_err(io)?;
    let config = CONFIG
        .replace("__INPUT__", &serde_json::Value::Object(input).to_string())
        .replace("__OUT__", &js_str(&tmp.to_string_lossy()))
        .replace("__CSS_ENTRY__", &js_str(CSS_ENTRY))
        .replace("__NODE_ENV__", if mode == Mode::Prod { "\"production\"" } else { "\"development\"" })
        .replace("__MINIFY__", if mode == Mode::Prod { "true" } else { "false" });
    let config_path = src.join("rolldown.config.mjs");
    std::fs::write(&config_path, config).map_err(io)?;

    // 5. run Rolldown
    if let Err(errs) = run_rolldown(&rolldown, root, &config_path, reqs, "NPM BUNDLING FAILED", "the npm imports") {
        let _ = std::fs::remove_dir_all(&tmp);
        return Err(errs);
    }
    // 6. stylesheets
    let css_files: Vec<String> = std::fs::read_to_string(tmp.join("css.json")).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
    let mut links = Vec::new();
    let mut copied = BTreeSet::new();
    for f in &css_files {
        let file = PathBuf::from(f);
        match rel_to_node_modules(&nms, &file) {
            Some(rel) => {
                copy_css(&file, &tmp.join("_css").join(&rel), &mut copied);
                links.push(format!("/_elc/npm/_css/{}", rel.to_string_lossy().replace('\\', "/")));
            }
            None => {
                return Err(vec![DepsError::new("UNSUPPORTED STYLESHEET", format!("The stylesheet {} is outside node_modules, so elc cannot serve it.", file.display()))]);
            }
        }
    }
    let _ = std::fs::write(tmp.join("css-links.json"), serde_json::to_string(&links).unwrap_or_default());
    let _ = std::fs::write(tmp.join(".done"), "");
    // 7. publish atomically; drop older bundles of the same mode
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

/// Strip colours and Node stack frames from Rolldown's output.
fn clean_output(s: &str) -> String {
    let mut out = String::new();
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            while let Some(n) = chars.next() {
                if n.is_ascii_alphabetic() {
                    break;
                }
            }
        } else {
            out.push(c);
        }
    }
    out.lines().filter(|l| !l.trim_start().starts_with("at ")).collect::<Vec<_>>().join("\n").trim().to_string()
}

/// Turn a failed Rolldown run into diagnostics, pointing at the package (or imported name) each error is about.
fn bundle_errors(text: &str, reqs: &Requirements, title: &'static str, what: &str) -> Vec<DepsError> {
    let blocks: Vec<&str> = text.split("\n\n").filter(|b| b.trim_start().starts_with('[') || b.contains("] ")).collect();
    let mut errs = Vec::new();
    for b in &blocks {
        let first = b.lines().next().unwrap_or("").trim();
        let spec = reqs.js.keys().chain(reqs.css.iter()).find(|s| b.contains(&format!("\"{}\"", s)) || b.contains(&format!("'{}'", s)));
        let rest: String = b.trim().lines().skip(1).collect::<Vec<_>>().join("\n");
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
        errs.push(DepsError::new(title, format!("Rolldown could not bundle {}.", what)).detail(text.to_string()));
    }
    errs
}

/// The minified production bundle of the compiled modules (`elc build`).
pub struct AppBundle {
    /// Holds `m/<entry>.js` (and `m/chunks/`), to be copied into the output directory.
    pub dir: PathBuf,
    /// Size of `m/<entry>.js`.
    pub bytes: u64,
}

/// Bundle the compiled modules (`(stem, js)`) and the elc runtime into one minified `m/<entry>.js` with Rolldown.
/// The pre-bundled npm stubs (`/_elc/npm/*`, see `ensure`) stay external; local JS modules that `[<Import>]`s name
/// are bundled in.
pub fn bundle_app(root: &Path, modules: &[(&str, &str)], entry: &str) -> Result<AppBundle, Vec<DepsError>> {
    let root = &root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    let rolldown = locate_rolldown(&node_modules_dirs(root), "`elc build` bundles and minifies the compiled modules").map_err(|errs| {
        let or = "Or pass `--no-minify` to `elc build` to write the modules unbundled.";
        errs.into_iter()
            .map(|mut e| {
                e.hint = Some(match e.hint.take() {
                    Some(h) => format!("{} {}", h, or),
                    None => or.to_string(),
                });
                e
            })
            .collect::<Vec<_>>()
    })?;
    let src = root.join(".elc").join("build-src");
    let out = root.join(".elc").join("build-out");
    let io = |e: std::io::Error| vec![DepsError::new("CANNOT WRITE", format!("I could not write to {}: {}", src.display(), e))];
    let _ = std::fs::remove_dir_all(&src);
    let _ = std::fs::remove_dir_all(&out);
    std::fs::create_dir_all(src.join("m")).map_err(io)?;
    std::fs::create_dir_all(src.join("_elc")).map_err(io)?;
    for (stem, js) in modules {
        std::fs::write(src.join("m").join(format!("{}.js", stem)), js).map_err(io)?;
    }
    // client.js is the dev overlay
    for (name, text) in crate::assets::RUNTIME_FILES.iter().filter(|(n, _)| *n != "client.js") {
        std::fs::write(src.join("_elc").join(name), text).map_err(io)?;
    }
    let url_path = |p: &Path| p.to_string_lossy().replace('\\', "/");
    let mut input = serde_json::Map::new();
    input.insert(entry.to_string(), serde_json::Value::String(format!("{}/m/{}.js", url_path(&src), entry)));
    let config = APP_CONFIG
        .replace("__INPUT__", &serde_json::Value::Object(input).to_string())
        .replace("__STAGE__", &js_str(&url_path(&src)))
        .replace("__ROOT__", &js_str(&url_path(root)))
        .replace("__OUT__", &js_str(&url_path(&out)));
    let config_path = src.join("rolldown.config.mjs");
    std::fs::write(&config_path, config).map_err(io)?;
    run_rolldown(&rolldown, root, &config_path, &Requirements::default(), "BUNDLING FAILED", "the compiled modules")?;
    let bytes = match std::fs::metadata(out.join("m").join(format!("{}.js", entry))) {
        Ok(m) => m.len(),
        Err(e) => return Err(vec![DepsError::new("BUNDLING FAILED", format!("Rolldown did not write m/{}.js: {}", entry, e))]),
    };
    Ok(AppBundle { dir: out, bytes })
}

const CONFIG: &str = r#"// Generated by elc: pre-bundles the npm packages the compiled modules import (see src/deps.rs).
import { writeFileSync } from "node:fs";
const out = __OUT__;
export default {
  input: __INPUT__,
  platform: "browser",
  preserveEntrySignatures: "strict",
  transform: { define: { "process.env.NODE_ENV": JSON.stringify(__NODE_ENV__) } },
  onLog(level, log, handler) {
    if (log.code === "UNRESOLVED_IMPORT") handler("error", log);
    else if (level !== "warn") handler(level, log);
  },
  plugins: [{
    name: "elc-css",
    // Rolldown does not bundle CSS: keep stylesheets as empty modules and report them in evaluation order.
    load(id) { if (/\.css($|\?)/.test(id)) return { code: "", moduleType: "js", moduleSideEffects: true }; },
    generateBundle() {
      const css = [], seen = new Set();
      const visit = id => {
        if (seen.has(id)) return;
        seen.add(id);
        const info = this.getModuleInfo(id);
        if (!info) return;
        for (const d of info.importedIds) visit(d);
        if (/\.css($|\?)/.test(id)) css.push(id.replace(/\?.*$/, ""));
      };
      const entries = [...this.getModuleIds()].filter(id => this.getModuleInfo(id)?.isEntry);
      const cssEntry = entries.filter(id => id.endsWith("/" + __CSS_ENTRY__ + ".js"));
      for (const e of [...entries.filter(id => !cssEntry.includes(id)), ...cssEntry]) visit(e);
      writeFileSync(out + "/css.json", JSON.stringify(css));
    },
  }],
  output: { dir: out, format: "es", entryFileNames: "[name].js", chunkFileNames: "chunks/[name]-[hash].js", minify: __MINIFY__ },
};
"#;

const APP_CONFIG: &str = r#"// Generated by elc: bundles and minifies the compiled modules and the elc runtime for `elc build` (see src/deps.rs).
const stage = __STAGE__, root = __ROOT__;
export default {
  input: __INPUT__,
  platform: "browser",
  // The pre-bundled npm stubs, URLs and bare specifiers (left to the page's import map) stay as they are written.
  external: (id, importer, isResolved) => !isResolved && (id.startsWith("/_elc/npm/") || /^[a-z][a-z0-9+.-]+:/i.test(id) || !/^[./]/.test(id)),
  onLog(level, log, handler) {
    if (log.code === "UNRESOLVED_IMPORT") handler("error", log);
    else if (level !== "warn") handler(level, log);
  },
  plugins: [{
    name: "elc-app",
    // Compiled modules import by URL: /m/<Module>.js, /_elc/<runtime>.js, and project files by their root-absolute path.
    resolveId(id) {
      if (id.startsWith(root + "/")) return null;
      if (id.startsWith("/m/") || id.startsWith("/_elc/")) return stage + id;
      if (id.startsWith("/")) return root + id;
    },
  }],
  output: { dir: __OUT__, format: "es", entryFileNames: "m/[name].js", chunkFileNames: "m/chunks/[name]-[hash].js", minify: true },
};
"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bin_scripts() {
        let v = |s: &str| serde_json::from_str::<serde_json::Value>(s).unwrap();
        assert_eq!(bin_script(&v(r#"{"bin": {"rolldown": "./bin/cli.mjs"}}"#), "rolldown").as_deref(), Some("./bin/cli.mjs"));
        assert_eq!(bin_script(&v(r#"{"bin": "cli.js"}"#), "rolldown").as_deref(), Some("cli.js"));
        assert_eq!(bin_script(&v(r#"{"name": "x"}"#), "rolldown"), None);
    }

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
