//! The bundler: Rolldown (the bundler Vite uses), linked in as a Rust crate, so elc needs neither node nor an npm
//! `rolldown` package. This is the only file that uses Rolldown's Rust API. That API has no semver contract ("breaking
//! changes may be introduced freely in any version"), so Cargo.toml pins the crates to one exact version; to upgrade,
//! bump those pins and `VERSION` together and fix what no longer compiles here.
//!
//! Two builds, which `deps.rs` prepares the inputs for: `bundle_npm` (the npm packages, one entry stub per specifier) and
//! `bundle_app` (`elc build`: the compiled modules and the elc runtime as one minified module).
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
    /// Input name of the stub that imports the stylesheets the F# code names; it is evaluated after the packages.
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

/// Pre-bundle npm packages: `inputs` are `(name, entry stub)`, written to `out` as `<name>.js` (+ shared `chunks/`).
/// Returns the stylesheets the packages import, in evaluation order (absolute paths).
pub fn bundle_npm(root: &Path, inputs: &[(String, String)], out: &Path, prod: bool, css_entry: &str) -> Result<Vec<String>, Vec<String>> {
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
    run(root, options, vec![Plugin::new_shared(CssPlugin { css_entry: css_entry.to_string(), found: found.clone() })])?;
    Ok(std::mem::take(&mut *found.lock().unwrap()))
}

/// Compiled modules import by URL: /<Module>.js, /_elc/<runtime>.js, and project files by their root-absolute path.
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

/// The pre-bundled npm stubs, URLs and bare specifiers (left to the page's import map) stay as they are written.
fn is_external(id: &str, is_resolved: bool) -> bool {
    !is_resolved && (id.starts_with("/_elc/npm/") || has_url_scheme(id) || !(id.starts_with('.') || id.starts_with('/')))
}

fn external(id: &str, _importer: Option<&str>, is_resolved: bool) -> Pin<Box<dyn Future<Output = anyhow::Result<bool>> + Send + 'static>> {
    let external = is_external(id, is_resolved);
    Box::pin(async move { Ok(external) })
}

/// Bundle and minify `<stage>/<entry>.js` and what it imports into `<out>/<entry>.js` (code that is split off goes to
/// `<out>/_elc/chunks/`). `modules` are the stems of the compiled modules staged as `<stage>/<stem>.js`; `root`, `stage`
/// and `out` are absolute paths written with `/`.
pub fn bundle_app(root: &str, stage: &str, modules: &[&str], entry: &str, out: &str) -> Result<(), Vec<String>> {
    let options = BundlerOptions {
        input: Some(vec![InputItem { name: Some(entry.to_string()), import: format!("{}/{}.js", stage, entry) }]),
        cwd: Some(root.into()),
        platform: Some(Platform::Browser),
        format: Some(OutputFormat::Esm),
        external: Some(IsExternal::Fn(Some(Arc::new(external)))),
        dir: Some(out.to_string()),
        entry_filenames: Some("[name].js".to_string().into()),
        chunk_filenames: Some("_elc/chunks/[name]-[hash].js".to_string().into()),
        minify: Some(RawMinifyOptions::Bool(true)),
        ..Default::default()
    };
    let modules = modules.iter().map(|stem| format!("/{}.js", stem)).collect();
    run(Path::new(root), options, vec![Plugin::new_shared(AppPlugin { root: root.to_string(), stage: stage.to_string(), modules })])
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
        for id in ["/_elc/npm/react.js", "https://esm.sh/x", "data:text/javascript,1", "node:fs", "lodash", "@scope/pkg/sub"] {
            assert!(is_external(id, false), "{} stays an import", id);
        }
        for id in ["/App.js", "/_elc/runtime.js", "/greet.js", "./feliz.js", "../x.js"] {
            assert!(!is_external(id, false), "{} is bundled", id);
        }
        assert!(!is_external("lodash", true), "only specifiers as written are checked");
    }

    #[test]
    fn stylesheet_ids() {
        assert!(is_css("/nm/pkg/a.css") && is_css("/nm/pkg/a.css?inline"));
        assert!(!is_css("/nm/pkg/a.css.js") && !is_css("/nm/pkg/css.js"));
    }
}
