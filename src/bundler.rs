//! The bundler: Rolldown (the bundler Vite uses), linked in as a Rust crate, so elc needs neither node nor an npm
//! `rolldown` package. This is the only file that uses Rolldown's Rust API. That API has no semver contract ("breaking
//! changes may be introduced freely in any version"), so Cargo.toml pins the crates to one exact version; to upgrade,
//! bump those pins and `VERSION` together and fix what no longer compiles here.
//!
//! Two builds, which `deps.rs` prepares the inputs for: `bundle_npm` (the npm packages, one entry stub per specifier:
//! the dev server and `elc build --no-minify`) and `bundle_app` (`elc build`: the compiled modules, the elc runtime and
//! the npm packages they import as one minified, tree-shaken module).
use std::borrow::Cow;
use std::collections::HashSet;
use std::future::Future;
use std::path::Path;
use std::pin::Pin;
use std::sync::{Arc, Mutex, OnceLock};

use rolldown::plugin::{
    HookGenerateBundleArgs, HookLoadArgs, HookLoadOutput, HookLoadReturn, HookNoopReturn, HookResolveIdArgs, HookResolveIdOutput, HookResolveIdReturn, HookUsage, Plugin,
    PluginContext, Pluginable, SharedLoadPluginContext,
};
use rolldown::{Bundler, BundlerOptions, InputItem, IsExternal, ModuleType, OutputFormat, Platform, PreserveEntrySignatures, RawMinifyOptions};
use rolldown_common::side_effects::HookSideEffects;
use rolldown_common::ResolvedExternal;
use rolldown_error::{BuildDiagnostic, DiagnosticOptions, EventKind};

/// The pinned Rolldown version (part of the npm bundle's cache key).
pub const VERSION: &str = "1.2.12";

/// Rolldown is async and needs a tokio runtime. Builds are driven with `block_on` from the thread that asks for them (the
/// main thread, or the dev server's watcher thread), never from a rayon job: Rolldown fans out into the same rayon pool.
fn runtime() -> &'static tokio::runtime::Runtime {
    static RUNTIME: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
    RUNTIME.get_or_init(|| tokio::runtime::Builder::new_multi_thread().worker_threads(2).thread_name("elc-bundler").enable_time().build().expect("the bundler's runtime starts"))
}

/// Run one build. A failed build gives one rendered message per problem: `[CODE] message`, then Rolldown's code frame
/// (paths relative to `root`).
fn run(root: &Path, options: BundlerOptions, plugins: Vec<Arc<Pluginable>>) -> Result<(), Vec<String>> {
    let opts = DiagnosticOptions { cwd: root.to_path_buf() };
    let render = |ds: &[BuildDiagnostic]| ds.iter().map(|d| d.to_diagnostic_with(&opts).to_string()).collect::<Vec<_>>();
    runtime().block_on(async {
        // a new bundler per build: nothing (the resolver's cache) outlives a change of node_modules in the dev server
        let mut bundler = Bundler::with_plugins(options, plugins).map_err(|e| render(&e))?;
        let res = bundler.write().await;
        let _ = bundler.close().await;
        match res {
            Ok(out) => {
                // Rolldown only warns about an import it cannot resolve (and leaves it in the output); other warnings are dropped
                let unresolved: Vec<BuildDiagnostic> = out.warnings.into_iter().filter(|w| matches!(w.kind(), EventKind::UnresolvedImport)).collect();
                if unresolved.is_empty() { Ok(()) } else { Err(render(&unresolved)) }
            }
            Err(e) => Err(render(&e)),
        }
    })
}

fn is_css(id: &str) -> bool {
    id.ends_with(".css") || id.contains(".css?")
}

/// Rolldown does not bundle CSS: keep stylesheets as empty modules and report them in evaluation order.
#[derive(Debug)]
struct CssPlugin {
    /// Name of the stub that imports the stylesheets the F# code names. As an input of its own (`bundle_npm`) it is
    /// taken last: those stylesheets come after the packages' own. (`bundle_app`'s entry imports it last instead.)
    css_entry: String,
    found: Arc<Mutex<Vec<String>>>,
}

impl CssPlugin {
    fn visit(ctx: &PluginContext, id: &str, seen: &mut HashSet<String>, css: &mut Vec<String>) {
        if !seen.insert(id.to_string()) {
            return;
        }
        let Some(info) = ctx.get_module_info(id) else { return };
        for d in &info.imported_ids {
            Self::visit(ctx, d.as_str(), seen, css);
        }
        if is_css(id) {
            css.push(id.split('?').next().unwrap_or(id).to_string());
        }
    }
}

impl Plugin for CssPlugin {
    fn name(&self) -> Cow<'static, str> {
        Cow::Borrowed("elc-css")
    }

    fn register_hook_usage(&self) -> HookUsage {
        HookUsage::Load | HookUsage::GenerateBundle
    }

    async fn load(&self, _ctx: SharedLoadPluginContext, args: &HookLoadArgs<'_>) -> HookLoadReturn {
        if !is_css(args.id) {
            return Ok(None);
        }
        Ok(Some(HookLoadOutput { code: "".into(), module_type: Some(ModuleType::Js), side_effects: Some(HookSideEffects::True), ..Default::default() }))
    }

    async fn generate_bundle(&self, ctx: &PluginContext, _args: &mut HookGenerateBundleArgs<'_>) -> HookNoopReturn {
        let ids = ctx.get_module_ids();
        let entries: Vec<&str> = ids.iter().map(|id| id.as_str()).filter(|id| ctx.get_module_info(id).is_some_and(|m| m.is_entry)).collect();
        let css_entry = format!("/{}.js", self.css_entry);
        let (last, first): (Vec<&str>, Vec<&str>) = entries.into_iter().partition(|id| id.ends_with(&css_entry));
        let (mut seen, mut css) = (HashSet::new(), Vec::new());
        for e in first.into_iter().chain(last) {
            Self::visit(ctx, e, &mut seen, &mut css);
        }
        *self.found.lock().unwrap() = css;
        Ok(())
    }
}

/// URL of the runtime that compiled modules import; a package's JavaScript names it `elc:runtime`.
const RUNTIME_URL: &str = "/_elc/runtime.js";

/// Where an `elc:` specifier of a package's JavaScript points: the runtime, or a file of a package
/// (`elc:<PackageId>/<file>`), which is staged under `packages`.
enum ElcImport {
    Runtime,
    File(String),
}

fn elc_import(specifier: &str, packages: &str) -> Option<ElcImport> {
    let rest = specifier.strip_prefix("elc:")?;
    Some(if rest == "runtime" { ElcImport::Runtime } else { ElcImport::File(format!("{}/{}", packages, rest)) })
}

/// Resolves the `elc:` imports of the packages' JavaScript in the pre-bundle. The runtime stays an import: the
/// dev server serves it, and the page must have one copy of it.
#[derive(Debug)]
struct PackagePlugin {
    /// Directory the packages' JavaScript is staged in (`<dir>/<PackageId>/…`), written with `/`.
    packages: String,
}

impl Plugin for PackagePlugin {
    fn name(&self) -> Cow<'static, str> {
        Cow::Borrowed("elc-packages")
    }

    fn register_hook_usage(&self) -> HookUsage {
        HookUsage::ResolveId
    }

    async fn resolve_id(&self, _ctx: &PluginContext, args: &HookResolveIdArgs<'_>) -> HookResolveIdReturn {
        Ok(match elc_import(args.specifier, &self.packages) {
            Some(ElcImport::Runtime) => Some(HookResolveIdOutput { id: RUNTIME_URL.into(), external: Some(ResolvedExternal::Absolute), normalize_external_id: Some(false), ..Default::default() }),
            Some(ElcImport::File(path)) => Some(HookResolveIdOutput::from_id(path)),
            None => None,
        })
    }
}

/// Pre-bundle npm packages and the JavaScript of the NuGet packages staged in `packages`: `inputs` are
/// `(name, entry module)`, written to `out` as `<name>.js` (+ shared `chunks/`).
/// Returns the stylesheets the packages import, in evaluation order (absolute paths).
pub fn bundle_npm(root: &Path, inputs: &[(String, String)], packages: &Path, out: &Path, prod: bool, css_entry: &str) -> Result<Vec<String>, Vec<String>> {
    let found = Arc::new(Mutex::new(Vec::new()));
    let node_env = if prod { "\"production\"" } else { "\"development\"" };
    let options = BundlerOptions {
        input: Some(inputs.iter().map(|(name, path)| InputItem { name: Some(name.clone()), import: path.clone() }).collect()),
        cwd: Some(root.to_path_buf()),
        platform: Some(Platform::Browser),
        format: Some(OutputFormat::Esm),
        preserve_entry_signatures: Some(PreserveEntrySignatures::Strict),
        define: Some(std::iter::once(("process.env.NODE_ENV".to_string(), node_env.to_string())).collect()),
        dir: Some(out.to_string_lossy().into_owned()),
        entry_filenames: Some("[name].js".to_string().into()),
        chunk_filenames: Some("chunks/[name]-[hash].js".to_string().into()),
        minify: Some(RawMinifyOptions::Bool(prod)),
        ..Default::default()
    };
    let plugins = vec![
        Plugin::new_shared(PackagePlugin { packages: packages.to_string_lossy().replace('\\', "/") }),
        Plugin::new_shared(CssPlugin { css_entry: css_entry.to_string(), found: found.clone() }),
    ];
    run(root, options, plugins)?;
    Ok(std::mem::take(&mut *found.lock().unwrap()))
}

/// Compiled modules import by URL: /<Module>.js, /_elc/<runtime>.js, /_elc/npm/<specifier>.js (the staged entry stubs),
/// and project files by their root-absolute path.
#[derive(Debug)]
struct AppPlugin {
    root: String,
    stage: String,
    /// URLs of the compiled modules (`/<Module>.js`), which are staged, not project files
    modules: HashSet<String>,
}

impl Plugin for AppPlugin {
    fn name(&self) -> Cow<'static, str> {
        Cow::Borrowed("elc-app")
    }

    fn register_hook_usage(&self) -> HookUsage {
        HookUsage::ResolveId
    }

    async fn resolve_id(&self, _ctx: &PluginContext, args: &HookResolveIdArgs<'_>) -> HookResolveIdReturn {
        let id = args.specifier;
        // a package's JavaScript: the runtime and the other packages are staged with everything else
        match elc_import(id, &format!("{}/_elc/npm/{}", self.stage, crate::codegen::PACKAGE_DIR)) {
            Some(ElcImport::Runtime) => return Ok(Some(HookResolveIdOutput::from_id(format!("{}{}", self.stage, RUNTIME_URL)))),
            Some(ElcImport::File(path)) => return Ok(Some(HookResolveIdOutput::from_id(path))),
            None => {}
        }
        // already a file of the project (the entry, or a path this hook returned)
        if id.strip_prefix(self.root.as_str()).is_some_and(|rest| rest.starts_with('/')) {
            return Ok(None);
        }
        if id.starts_with("/_elc/") || self.modules.contains(id) {
            return Ok(Some(HookResolveIdOutput::from_id(format!("{}{}", self.stage, id))));
        }
        if id.starts_with('/') {
            return Ok(Some(HookResolveIdOutput::from_id(format!("{}{}", self.root, id))));
        }
        Ok(None)
    }
}

/// `scheme:` at the start of a specifier (`https://…`, `data:…`, `node:fs`): `^[a-z][a-z0-9+.-]+:`, ignoring case.
fn has_url_scheme(id: &str) -> bool {
    let Some(colon) = id.find(':') else { return false };
    let scheme = id[..colon].as_bytes();
    scheme.len() >= 2 && scheme[0].is_ascii_alphabetic() && scheme[1..].iter().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'.' | b'-'))
}

/// One of the project's own files (a local JS module), as opposed to what elc stages under `.elc/` and to packages.
fn is_project_file(id: &str, root: &str) -> bool {
    id.strip_prefix(root).is_some_and(|rest| rest.starts_with('/') && !rest.starts_with("/.elc/") && !rest.contains("/node_modules/"))
}

/// URLs stay as they are written. A bare specifier is a package: it is bundled from node_modules when the npm entry
/// stubs, the runtime or another package import it, and left to the page's import map (as in the dev server, which
/// serves those files as they are) when one of the project's own JS files does.
fn is_external(id: &str, importer: Option<&str>, is_resolved: bool, root: &str) -> bool {
    if is_resolved || id.starts_with("elc:") {
        return false;
    }
    let bare = !(id.starts_with('.') || id.starts_with('/'));
    has_url_scheme(id) || (bare && importer.is_some_and(|i| is_project_file(i, root)))
}

/// Bundle and minify `<stage>/<entry>.js` and what it imports, npm packages included, into `<out>/<entry>.js` (code
/// that a package splits off with `import()` goes to `<out>/_elc/chunks/`). `modules` are the stems of the compiled
/// modules staged as `<stage>/<stem>.js`; `root`, `stage` and `out` are absolute paths written with `/`. Returns the
/// stylesheets that are imported, in evaluation order (absolute paths).
pub fn bundle_app(root: &str, stage: &str, modules: &[&str], entry: &str, out: &str, css_entry: &str) -> Result<Vec<String>, Vec<String>> {
    let found = Arc::new(Mutex::new(Vec::new()));
    let project = root.to_string();
    let external = move |id: &str, importer: Option<&str>, is_resolved: bool| -> Pin<Box<dyn Future<Output = anyhow::Result<bool>> + Send + 'static>> {
        let external = is_external(id, importer, is_resolved, &project);
        Box::pin(async move { Ok(external) })
    };
    let options = BundlerOptions {
        input: Some(vec![InputItem { name: Some(entry.to_string()), import: format!("{}/{}.js", stage, entry) }]),
        cwd: Some(root.into()),
        platform: Some(Platform::Browser),
        format: Some(OutputFormat::Esm),
        external: Some(IsExternal::Fn(Some(Arc::new(external)))),
        define: Some(std::iter::once(("process.env.NODE_ENV".to_string(), "\"production\"".to_string())).collect()),
        dir: Some(out.to_string()),
        entry_filenames: Some("[name].js".to_string().into()),
        chunk_filenames: Some("_elc/chunks/[name]-[hash].js".to_string().into()),
        minify: Some(RawMinifyOptions::Bool(true)),
        ..Default::default()
    };
    let modules = modules.iter().map(|stem| format!("/{}.js", stem)).collect();
    let plugins = vec![
        Plugin::new_shared(AppPlugin { root: root.to_string(), stage: stage.to_string(), modules }),
        Plugin::new_shared(CssPlugin { css_entry: css_entry.to_string(), found: found.clone() }),
    ];
    run(Path::new(root), options, plugins)?;
    Ok(std::mem::take(&mut *found.lock().unwrap()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_matches_the_pinned_crate() {
        assert!(include_str!("../Cargo.toml").contains(&format!("rolldown = \"={}\"", VERSION)), "bundler::VERSION must be the rolldown version pinned in Cargo.toml");
    }

    #[test]
    fn externals() {
        let own = Some("/p/greet.js");
        for importer in [own, Some("/p/.elc/build-src/App.js"), Some("/p/node_modules/a/index.js"), None] {
            for id in ["https://esm.sh/x", "data:text/javascript,1", "node:fs"] {
                assert!(is_external(id, importer, false, "/p"), "{} stays an import", id);
            }
            for id in ["/App.js", "/_elc/runtime.js", "/_elc/npm/react.js", "/greet.js", "./feliz.js", "../x.js"] {
                assert!(!is_external(id, importer, false, "/p"), "{} is bundled", id);
            }
        }
        // packages: bundled for the npm entry stubs, the runtime and other packages (also outside the project: a
        // hoisted or linked package), left to the import map in the project's own JS files
        for id in ["lodash", "@scope/pkg/sub"] {
            assert!(is_external(id, own, false, "/p") && is_external(id, Some("/p/src/js/x.js"), false, "/p"), "{} in a project file stays an import", id);
            for importer in ["/p/.elc/build-src/_elc/npm/lodash.js", "/p/.elc/build-src/_elc/npm/_pkg/Elc.Feliz/Feliz.js", "/p/node_modules/a/index.js", "/node_modules/a/index.js", "/px/a.js"] {
                assert!(!is_external(id, Some(importer), false, "/p"), "{} imported by {} is bundled", id, importer);
            }
        }
        assert!(!is_external("lodash", own, true, "/p"), "only specifiers as written are checked");
        // a package's JavaScript names the runtime and other packages with `elc:`; the plugins resolve those
        assert!(!is_external("elc:runtime", Some("/p/.elc/build-src/_elc/npm/_pkg/Elc.Feliz/Feliz.js"), false, "/p"));
    }

    #[test]
    fn elc_imports() {
        assert!(matches!(elc_import("elc:runtime", "/s"), Some(ElcImport::Runtime)));
        assert!(matches!(elc_import("elc:Elc.Elmish/Elmish.js", "/s"), Some(ElcImport::File(p)) if p == "/s/Elc.Elmish/Elmish.js"));
        assert!(elc_import("react", "/s").is_none() && elc_import("./elc:runtime", "/s").is_none());
    }

    #[test]
    fn stylesheet_ids() {
        assert!(is_css("/nm/pkg/a.css") && is_css("/nm/pkg/a.css?inline"));
        assert!(!is_css("/nm/pkg/a.css.js") && !is_css("/nm/pkg/css.js"));
    }
}
