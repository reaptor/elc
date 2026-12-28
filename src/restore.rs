//! `elc restore`: fetch what a project needs, so that `dev`, `build` and `check` never have to. This is the only
//! code that uses the network.
//!
//! NuGet packages: the `.nupkg` comes from nuget.org's flat container and only its `elc/` folder is unpacked, into
//! the cache `packages.rs` reads (`~/.elc/packages/<id>/<version>/`).
//!
//! npm packages: what the NuGet packages' manifests ask for (`<NpmDependencies>`) and the project's own
//! `package.json` `dependencies`. When a package manager owns the folder (its lockfile is there), elc installs
//! nothing: it checks what the NuGet packages need and says what to run. Otherwise it resolves the ranges against
//! the registry (highest version that satisfies everyone, dependencies and peers included, one version per
//! package) and unpacks the tarballs flat into `node_modules/`. No install scripts are run.
//!
//! `elc.lock.json`, next to the project, records what was resolved: while it satisfies the requirements nothing
//! is resolved again, so two machines build from the same bytes.
use crate::diag::{self, Diagnostic};
use crate::packages::{self, Package, PackageRef, Sources};
use crate::project::{self, ProjectSpec};
use base64::Engine;
use nodejs_semver::{Range, Version};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha512};
use std::collections::{BTreeMap, HashMap};
use std::io::Read;
use std::path::{Component, Path, PathBuf};

pub const LOCK_FILE: &str = "elc.lock.json";
pub const NUGET_URL: &str = "https://api.nuget.org/v3-flatcontainer";
pub const NPM_URL: &str = "https://registry.npmjs.org";

/// The lockfiles of the package managers, at the web root: where one is, that tool installs the npm packages.
pub const PACKAGE_MANAGER_LOCKS: &[(&str, &str)] = &[("package-lock.json", "npm"), ("bun.lock", "bun"), ("bun.lockb", "bun"), ("yarn.lock", "yarn"), ("pnpm-lock.yaml", "pnpm")];

#[derive(Debug)]
pub enum FetchError {
    /// The server answered that there is no such thing.
    NotFound,
    /// The request did not get an answer worth having (no connection, a proxy, a server error).
    Failed(String),
}

/// The network. Tests answer from memory.
pub trait Remote {
    fn get(&self, url: &str, accept: Option<&str>) -> Result<Vec<u8>, FetchError>;
}

/// HTTPS with the system's trust store; a proxy is taken from `HTTPS_PROXY` / `ALL_PROXY`.
pub struct Http {
    agent: ureq::Agent,
}

impl Http {
    pub fn new() -> Http {
        let tls = ureq::tls::TlsConfig::builder().root_certs(ureq::tls::RootCerts::PlatformVerifier).build();
        let config = ureq::Agent::config_builder()
            .tls_config(tls)
            .timeout_global(Some(std::time::Duration::from_secs(120)))
            .user_agent(concat!("elc/", env!("CARGO_PKG_VERSION")))
            .build();
        Http { agent: config.new_agent() }
    }
}

impl Default for Http {
    fn default() -> Self {
        Http::new()
    }
}

impl Remote for Http {
    fn get(&self, url: &str, accept: Option<&str>) -> Result<Vec<u8>, FetchError> {
        let mut req = self.agent.get(url);
        if let Some(a) = accept {
            req = req.header("Accept", a);
        }
        match req.call() {
            // packages are a few megabytes; the limit only stops a runaway answer
            Ok(mut res) => res.body_mut().with_config().limit(512 * 1024 * 1024).read_to_vec().map_err(|e| FetchError::Failed(e.to_string())),
            Err(ureq::Error::StatusCode(404)) => Err(FetchError::NotFound),
            Err(e) => Err(FetchError::Failed(e.to_string())),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct RestoreError {
    pub title: &'static str,
    pub message: String,
    pub hint: Option<String>,
    /// The network failed, as opposed to the project asking for something that cannot be had.
    pub network: bool,
}

impl RestoreError {
    fn new(title: &'static str, message: impl Into<String>) -> RestoreError {
        RestoreError { title, message: message.into(), hint: None, network: false }
    }
    fn hint(mut self, h: impl Into<String>) -> RestoreError {
        self.hint = Some(h.into());
        self
    }
    fn fetch(what: &str, url: &str, e: FetchError, not_found: RestoreError) -> RestoreError {
        match e {
            FetchError::NotFound => not_found,
            FetchError::Failed(why) => RestoreError { network: true, ..RestoreError::new("DOWNLOAD FAILED", format!("I could not download {} from {}:\n{}", what, url, why)) }
                .hint(format!("Check the network connection (a proxy is read from HTTPS_PROXY), then run `{}` again.", packages::restore_command())),
        }
    }
    /// Elm-style, like a compile error.
    pub fn render(&self, color: bool) -> String {
        let mut d = Diagnostic::error("restore", self.title, Default::default(), self.message.clone());
        if let Some(h) = &self.hint {
            d = d.hint(h.clone());
        }
        diag::render_terminal(&d, None, color)
    }
}

impl From<String> for RestoreError {
    fn from(message: String) -> RestoreError {
        RestoreError::new("PACKAGE PROBLEM", message)
    }
}

pub struct Options<'a> {
    pub remote: &'a dyn Remote,
    pub nuget_url: String,
    pub npm_url: String,
}

impl<'a> Options<'a> {
    /// nuget.org and the npm registry, or the mirrors named by `ELC_NUGET_URL` (a flat container) and `ELC_NPM_URL`.
    pub fn new(remote: &'a dyn Remote) -> Options<'a> {
        let url = |var: &str, default: &str| std::env::var(var).ok().filter(|v| !v.is_empty()).map(|v| v.trim_end_matches('/').to_string()).unwrap_or_else(|| default.to_string());
        Options { remote, nuget_url: url("ELC_NUGET_URL", NUGET_URL), npm_url: url("ELC_NPM_URL", NPM_URL) }
    }
}

/// What a restore did.
#[derive(Debug, Default)]
pub struct Report {
    /// The NuGet packages of the project, dependencies first.
    pub packages: Vec<Package>,
    /// (id, version) of the NuGet packages downloaded by this run.
    pub fetched: Vec<(String, String)>,
    /// (name, version) of the npm packages the project uses, when elc resolved them.
    pub npm: Vec<(String, String)>,
    /// (name, version) of the npm packages unpacked into node_modules by this run.
    pub installed: Vec<(String, String)>,
    /// The package manager whose lockfile is in the folder: it installs the npm packages, elc only checked them.
    pub package_manager: Option<&'static str>,
}

impl Report {
    /// What happened, one line each, for the terminal.
    pub fn summary(&self) -> String {
        let mut out = String::new();
        for (id, version) in &self.fetched {
            out.push_str(&format!("downloaded {} {}\n", id, version));
        }
        for (name, version) in &self.installed {
            out.push_str(&format!("installed {} {} into node_modules\n", name, version));
        }
        let count = |n: usize, what: &str| format!("{} {}{}", n, what, if n == 1 { "" } else { "s" });
        let npm = match self.package_manager {
            Some(tool) => format!("npm packages are {}'s: they are as the NuGet packages need them", tool),
            None => count(self.npm.len(), "npm package"),
        };
        out.push_str(&format!("\x1b[32m✓\x1b[0m restored: {}, {}\n", count(self.packages.len(), "NuGet package"), npm));
        out
    }
}

// ------------------------------------------------------------------ the lock file

#[derive(Clone, Debug, Default, PartialEq)]
struct NpmLock {
    version: String,
    resolved: String,
    integrity: String,
    /// What it needs in turn (name -> range), peers included: enough to resolve again without the registry.
    dependencies: BTreeMap<String, String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
struct Lock {
    /// id -> (version, sha512 of the .nupkg)
    nuget: BTreeMap<String, (String, String)>,
    npm: BTreeMap<String, NpmLock>,
}

impl Lock {
    fn read(root: &Path) -> Lock {
        let Some(v) = std::fs::read_to_string(root.join(LOCK_FILE)).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok()) else { return Lock::default() };
        let text = |v: &Value, key: &str| v.get(key).and_then(Value::as_str).unwrap_or_default().to_string();
        let mut lock = Lock::default();
        for (id, e) in v.get("nuget").and_then(Value::as_object).into_iter().flatten() {
            lock.nuget.insert(id.clone(), (text(e, "version"), text(e, "sha512")));
        }
        for (name, e) in v.get("npm").and_then(Value::as_object).into_iter().flatten() {
            let dependencies = e.get("dependencies").and_then(Value::as_object).into_iter().flatten().filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_string()))).collect();
            lock.npm.insert(name.clone(), NpmLock { version: text(e, "version"), resolved: text(e, "resolved"), integrity: text(e, "integrity"), dependencies });
        }
        lock
    }

    fn to_json(&self) -> String {
        let nuget: Map<String, Value> = self.nuget.iter().map(|(id, (version, sha512))| (id.clone(), json!({ "version": version, "sha512": sha512 }))).collect();
        let npm: Map<String, Value> = self
            .npm
            .iter()
            .map(|(name, e)| {
                let mut entry = json!({ "version": e.version, "resolved": e.resolved, "integrity": e.integrity });
                if !e.dependencies.is_empty() {
                    entry["dependencies"] = json!(e.dependencies);
                }
                (name.clone(), entry)
            })
            .collect();
        let mut doc = Map::new();
        doc.insert("version".into(), json!(1));
        doc.insert("nuget".into(), Value::Object(nuget));
        // absent when a package manager owns node_modules: its own lockfile is the record
        if !npm.is_empty() {
            doc.insert("npm".into(), Value::Object(npm));
        }
        format!("{}\n", serde_json::to_string_pretty(&Value::Object(doc)).unwrap_or_default())
    }

    /// Written only when it changes: the dev server watches the file.
    fn write(&self, root: &Path) -> Result<(), RestoreError> {
        let path = root.join(LOCK_FILE);
        let text = self.to_json();
        if std::fs::read_to_string(&path).is_ok_and(|old| old == text) || (self.nuget.is_empty() && self.npm.is_empty() && !path.exists()) {
            return Ok(());
        }
        std::fs::write(&path, text).map_err(|e| cannot_write(&path, e))
    }
}

fn cannot_write(path: &Path, e: std::io::Error) -> RestoreError {
    RestoreError::new("CANNOT WRITE", format!("I could not write {}: {}", path.display(), e))
}

fn sha512(bytes: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(Sha512::digest(bytes))
}

/// A relative path that stays inside the directory it is joined to.
fn safe_path(p: &Path) -> bool {
    p.components().next().is_some() && p.components().all(|c| matches!(c, Component::Normal(_)))
}

/// Move a finished directory into place, replacing what was there.
fn publish(tmp: &Path, dest: &Path) -> std::io::Result<()> {
    let _ = std::fs::remove_dir_all(dest);
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::rename(tmp, dest)
}

// ------------------------------------------------------------------ NuGet

const HASH_FILE: &str = ".sha512";

/// Download a package and unpack its `elc/` folder into the cache.
fn fetch_nuget(opts: &Options, sources: &Sources, lock: &Lock, r: &PackageRef, version: &str) -> Result<(), RestoreError> {
    let (id, ver) = (r.id.to_lowercase(), version.to_lowercase());
    let url = format!("{}/{}/{}/{}.{}.nupkg", opts.nuget_url, id, ver, id, ver);
    let referenced = r.from.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let not_found = RestoreError::new("PACKAGE NOT FOUND", format!("{} references the package `{}` {}, but nuget.org has no such package or version.", referenced, r.id, version))
        .hint("Check the spelling of the id and the version number.");
    let bytes = opts.remote.get(&url, None).map_err(|e| RestoreError::fetch(&format!("the package `{}` {}", r.id, version), &url, e, not_found))?;
    let hash = sha512(&bytes);
    if let Some((_, expected)) = lock.nuget.iter().find(|(lid, (lv, _))| lid.eq_ignore_ascii_case(&r.id) && lv == version).map(|(_, e)| e) {
        if *expected != hash {
            return Err(RestoreError::new("PACKAGE CHANGED", format!("The package `{}` {} that nuget.org serves is not the one {} records: its hash differs.", r.id, version, LOCK_FILE))
                .hint(format!("A published version never changes, so this deserves a look. If you trust the new content, remove the entry from {} and restore again.", LOCK_FILE)));
        }
    }
    let bad = |e: String| RestoreError::new("BROKEN PACKAGE", format!("The package `{}` {} could not be unpacked: {}", r.id, version, e));
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(&bytes[..])).map_err(|e| bad(e.to_string()))?;
    let dest = sources.cached_version(&r.id, version);
    let tmp = dest.with_file_name(format!("{}.tmp{}", ver, std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let mut files = 0;
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).map_err(|e| bad(e.to_string()))?;
        let Some(path) = entry.enclosed_name().filter(|p| p.starts_with("elc") && safe_path(p)) else { continue };
        if entry.is_dir() {
            continue;
        }
        let to = tmp.join(&path);
        std::fs::create_dir_all(to.parent().unwrap_or(&tmp)).map_err(|e| cannot_write(&to, e))?;
        let mut content = Vec::new();
        entry.read_to_end(&mut content).map_err(|e| bad(e.to_string()))?;
        std::fs::write(&to, content).map_err(|e| cannot_write(&to, e))?;
        files += 1;
    }
    if files == 0 {
        let _ = std::fs::remove_dir_all(&tmp);
        return Err(RestoreError::new("NO ELC FOLDER", format!("{} references the package `{}` {}, which has no `elc` folder.", referenced, r.id, version)).hint(
            "elc compiles a package from its `elc` folder and supports only packages that have one. For Feliz and Elmish, reference `Elc.Feliz`, `Elc.Elmish` and `Elc.Elmish.React`: they bring the real packages along for dotnet and Fable. `FSharp.Core`, `Fable.Core` and `Fable.Promise` are built in.",
        ));
    }
    std::fs::write(tmp.join(HASH_FILE), &hash).map_err(|e| cannot_write(&tmp, e))?;
    publish(&tmp, &dest).map_err(|e| cannot_write(&dest, e))
}

// ------------------------------------------------------------------ npm

/// Femto writes `gte 19.0.0 lt 20.0.0` (an XML attribute cannot hold `<`); npm writes `>=19.0.0 <20.0.0`.
pub fn femto_to_npm(range: &str) -> String {
    let mut out = String::new();
    for word in range.split_whitespace() {
        let op = match word {
            "gte" => ">=",
            "gt" => ">",
            "lte" => "<=",
            "lt" => "<",
            _ => "",
        };
        if !op.is_empty() {
            out.push_str(if out.is_empty() { "" } else { " " });
            out.push_str(op);
        } else {
            if !out.is_empty() && !out.ends_with(['>', '<', '=']) {
                out.push(' ');
            }
            out.push_str(word);
        }
    }
    out
}

/// One demand on an npm package: who asks, and for which versions.
#[derive(Clone, Debug)]
struct Want {
    name: String,
    /// As written, in npm's syntax.
    range: String,
    by: String,
}

fn wants_of(packages: &[Package]) -> Vec<Want> {
    packages.iter().flat_map(|p| p.npm.iter().map(|d| Want { name: d.name.clone(), range: femto_to_npm(&d.range), by: format!("the package `{}`", p.id) })).collect()
}

/// The `dependencies` of the project's package.json.
fn wants_of_package_json(root: &Path) -> Vec<Want> {
    let Some(v) = std::fs::read_to_string(root.join("package.json")).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok()) else { return Vec::new() };
    let deps = v.get("dependencies").and_then(Value::as_object);
    deps.into_iter().flatten().filter_map(|(name, range)| Some(Want { name: name.clone(), range: range.as_str()?.to_string(), by: "package.json".to_string() })).collect()
}

fn installed_version(node_modules: &Path, name: &str) -> Option<String> {
    let text = std::fs::read_to_string(node_modules.join(name).join("package.json")).ok()?;
    serde_json::from_str::<Value>(&text).ok()?.get("version")?.as_str().map(String::from)
}

fn parse_range(w: &Want) -> Result<Range, RestoreError> {
    Range::parse(&w.range).map_err(|_| {
        RestoreError::new("UNSUPPORTED NPM VERSION", format!("{} asks for the npm package `{}` as `{}`, which is not a version range.", w.by, w.name, w.range))
            .hint("elc resolves version ranges such as `^19.0.0`. For git, file or workspace dependencies, install the project's packages with npm or bun.")
    })
}

fn describe(wants: &[&Want]) -> String {
    wants.iter().map(|w| format!("  {} needs {}", w.by, w.range)).collect::<Vec<_>>().join("\n")
}

/// A package manager owns node_modules: say what is missing or of the wrong version, and how to add it.
fn check_npm(root: &Path, manager: &str, packages: &[Package]) -> Result<(), Vec<RestoreError>> {
    let nm = root.join("node_modules");
    let add = if manager == "npm" { "npm install".to_string() } else { format!("{} add", manager) };
    let wants = wants_of(packages);
    let mut names: Vec<&str> = wants.iter().map(|w| w.name.as_str()).collect();
    names.sort();
    names.dedup();
    let mut errors = Vec::new();
    for name in names {
        let mine: Vec<&Want> = wants.iter().filter(|w| w.name == name).collect();
        let spec = mine.iter().map(|w| w.range.as_str()).collect::<Vec<_>>().join(" ");
        let hint = format!("This project's npm packages are installed with {}, so elc leaves them to it. Run `{} \"{}@{}\"`.", manager, add, name, spec);
        let Some(have) = installed_version(&nm, name) else {
            errors.push(RestoreError::new("NPM PACKAGE NOT INSTALLED", format!("The npm package `{}` is not in node_modules.\n{}", name, describe(&mine))).hint(hint));
            continue;
        };
        let ok = match Version::parse(&have) {
            Ok(v) => mine.iter().all(|w| Range::parse(&w.range).is_ok_and(|r| r.satisfies(&v))),
            Err(_) => false,
        };
        if !ok {
            errors.push(RestoreError::new("NPM PACKAGE VERSION", format!("The npm package `{}` is installed as {}, which is not a version this project can use.\n{}", name, have, describe(&mine))).hint(hint));
        }
    }
    if errors.is_empty() { Ok(()) } else { Err(errors) }
}

/// The registry's metadata of one package: its versions, with what `Resolved` keeps of each.
struct Packument {
    versions: Vec<(Version, NpmLock)>,
    tags: HashMap<String, String>,
}

fn string_map(v: Option<&Value>) -> BTreeMap<String, String> {
    v.and_then(Value::as_object).into_iter().flatten().filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_string()))).collect()
}

fn fetch_packument(opts: &Options, name: &str, by: &str) -> Result<Packument, RestoreError> {
    // a scoped name keeps its `@` and encodes the slash
    let url = format!("{}/{}", opts.npm_url, name.replace('/', "%2f"));
    let not_found = RestoreError::new("NPM PACKAGE NOT FOUND", format!("{} needs the npm package `{}`, but the registry has no package of that name.", by, name));
    let bytes = opts.remote.get(&url, Some("application/vnd.npm.install-v1+json")).map_err(|e| RestoreError::fetch(&format!("the versions of the npm package `{}`", name), &url, e, not_found))?;
    let doc: Value = serde_json::from_slice(&bytes).map_err(|e| RestoreError::new("DOWNLOAD FAILED", format!("The registry's answer for the npm package `{}` is not JSON: {}", name, e)))?;
    let mut versions = Vec::new();
    for (v, meta) in doc.get("versions").and_then(Value::as_object).into_iter().flatten() {
        let Ok(version) = Version::parse(v) else { continue };
        let dist = meta.get("dist");
        let text = |key: &str| dist.and_then(|d| d.get(key)).and_then(Value::as_str).unwrap_or_default().to_string();
        // npm installs peers too, unless the package calls them optional
        let mut dependencies = string_map(meta.get("dependencies"));
        let optional = meta.get("peerDependenciesMeta").and_then(Value::as_object);
        for (peer, range) in string_map(meta.get("peerDependencies")) {
            let is_optional = optional.and_then(|o| o.get(&peer)).and_then(|m| m.get("optional")).and_then(Value::as_bool).unwrap_or(false);
            if !is_optional {
                dependencies.entry(peer).or_insert(range);
            }
        }
        versions.push((version, NpmLock { version: v.clone(), resolved: text("tarball"), integrity: text("integrity"), dependencies }));
    }
    Ok(Packument { versions, tags: string_map(doc.get("dist-tags")).into_iter().collect() })
}

/// One version per package that satisfies everyone: the lock's while it still does, else the highest there is.
fn resolve_npm(opts: &Options, lock: &Lock, roots: &[Want]) -> Result<BTreeMap<String, NpmLock>, Vec<RestoreError>> {
    let mut packuments: HashMap<String, Packument> = HashMap::new();
    let mut chosen: BTreeMap<String, NpmLock> = BTreeMap::new();
    // a choice changes what is asked of the others, so go round until nothing moves
    for _ in 0..50 {
        let mut wants: Vec<Want> = roots.to_vec();
        for (name, e) in &chosen {
            wants.extend(e.dependencies.iter().map(|(dep, range)| Want { name: dep.clone(), range: range.clone(), by: format!("{}@{}", name, e.version) }));
        }
        let mut by_name: BTreeMap<&str, Vec<&Want>> = BTreeMap::new();
        for w in &wants {
            by_name.entry(&w.name).or_default().push(w);
        }
        let mut next: BTreeMap<String, NpmLock> = BTreeMap::new();
        let mut errors = Vec::new();
        for (name, mine) in &by_name {
            let mut ranges = Vec::new();
            let mut tagged: Option<&Want> = None;
            let before = errors.len();
            for w in mine {
                match Range::parse(&w.range) {
                    Ok(r) => ranges.push(r),
                    // `latest`, `next`: a dist-tag, known once the registry is asked
                    Err(_) if w.range.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') => tagged = Some(w),
                    Err(_) => errors.push(parse_range(w).unwrap_err()),
                }
            }
            if errors.len() > before {
                continue;
            }
            let fits = |v: &str| Version::parse(v).is_ok_and(|v| ranges.iter().all(|r| r.satisfies(&v)));
            let kept = [lock.npm.get(*name), chosen.get(*name)].into_iter().flatten().find(|e| tagged.is_none() && fits(&e.version));
            if let Some(e) = kept {
                next.insert(name.to_string(), e.clone());
                continue;
            }
            if !packuments.contains_key(*name) {
                match fetch_packument(opts, name, &mine[0].by) {
                    Ok(p) => {
                        packuments.insert(name.to_string(), p);
                    }
                    Err(e) => {
                        errors.push(e);
                        continue;
                    }
                }
            }
            let p = &packuments[*name];
            if let Some(w) = tagged {
                match p.tags.get(&w.range) {
                    Some(v) => ranges.push(Range::parse(v).unwrap_or_else(|_| Range::any())),
                    None => {
                        errors.push(parse_range(w).unwrap_err());
                        continue;
                    }
                }
            }
            let best = p.versions.iter().filter(|(v, _)| ranges.iter().all(|r| r.satisfies(v))).max_by(|a, b| a.0.cmp(&b.0));
            match best {
                Some((_, e)) => {
                    next.insert(name.to_string(), e.clone());
                }
                None => errors.push(
                    RestoreError::new("NPM VERSION CONFLICT", format!("No version of the npm package `{}` satisfies everyone who needs it:\n{}", name, describe(mine)))
                        .hint("elc installs one version of each npm package. Loosen one of the ranges, or install the project's packages with npm or bun, which can nest several versions."),
                ),
            }
        }
        if !errors.is_empty() {
            return Err(errors);
        }
        if next == chosen {
            return Ok(chosen);
        }
        chosen = next;
    }
    Err(vec![RestoreError::new("NPM VERSION CONFLICT", "The npm packages' requirements on each other do not settle on one version each.").hint("Install the project's packages with npm or bun.")])
}

/// Download a tarball, check it against the registry's hash and unpack it as `node_modules/<name>`.
fn install_npm(opts: &Options, node_modules: &Path, name: &str, e: &NpmLock) -> Result<(), RestoreError> {
    let what = format!("the npm package `{}` {}", name, e.version);
    let not_found = RestoreError::new("NPM PACKAGE NOT FOUND", format!("The registry does not have the file of {} any more: {}", what, e.resolved));
    let bytes = opts.remote.get(&e.resolved, None).map_err(|err| RestoreError::fetch(&what, &e.resolved, err, not_found))?;
    let expected = e.integrity.split_whitespace().find_map(|h| h.strip_prefix("sha512-"));
    match expected {
        Some(hash) if hash == sha512(&bytes) => {}
        Some(_) => {
            return Err(RestoreError::new("PACKAGE CHANGED", format!("The file of {} does not have the hash the registry (or {}) gives for it.", what, LOCK_FILE))
                .hint(format!("Run `{}` again; if it keeps happening, the download is being altered on the way.", packages::restore_command())));
        }
        None => return Err(RestoreError::new("UNVERIFIABLE NPM PACKAGE", format!("The registry gives no sha512 hash for {}, so its download cannot be checked.", what)).hint("Install the project's packages with npm or bun.")),
    }
    let bad = |err: String| RestoreError::new("BROKEN PACKAGE", format!("{} could not be unpacked: {}", what, err));
    let dest = node_modules.join(name);
    let tmp = node_modules.join(".elc-tmp").join(format!("{}-{}", name.replace('/', "+"), std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(&bytes[..]));
    for entry in archive.entries().map_err(|err| bad(err.to_string()))? {
        let mut entry = entry.map_err(|err| bad(err.to_string()))?;
        if !entry.header().entry_type().is_file() {
            continue;
        }
        // everything is below one directory, usually `package/`
        let path = entry.path().map_err(|err| bad(err.to_string()))?.components().skip(1).collect::<PathBuf>();
        if !safe_path(&path) {
            continue;
        }
        let to = tmp.join(&path);
        std::fs::create_dir_all(to.parent().unwrap_or(&tmp)).map_err(|err| cannot_write(&to, err))?;
        let mut content = Vec::new();
        entry.read_to_end(&mut content).map_err(|err| bad(err.to_string()))?;
        std::fs::write(&to, content).map_err(|err| cannot_write(&to, err))?;
    }
    if !tmp.join("package.json").is_file() {
        let _ = std::fs::remove_dir_all(&tmp);
        return Err(bad("it has no package.json".to_string()));
    }
    let done = publish(&tmp, &dest).map_err(|err| cannot_write(&dest, err));
    let _ = std::fs::remove_dir(node_modules.join(".elc-tmp"));
    done
}

// ------------------------------------------------------------------ restore

/// Fetch the NuGet packages the project references, then install (or check) the npm packages it needs.
pub fn restore(spec: &ProjectSpec, opts: &Options) -> Result<Report, Vec<RestoreError>> {
    restore_in(spec, opts, &Sources::new(&spec.package_sources))
}

/// `restore` with the package sources given, not taken from the environment.
pub fn restore_in(spec: &ProjectSpec, opts: &Options, sources: &Sources) -> Result<Report, Vec<RestoreError>> {
    let (root, refs) = project::package_references(spec).map_err(|e| vec![RestoreError::new("PROJECT PROBLEM", e)])?;
    let mut lock = Lock::read(&root);
    let mut report = Report::default();

    // 1. NuGet: what is in no source is downloaded into the cache
    let old = lock.clone();
    let mut fetched = Vec::new();
    let packages = packages::resolve_with(&refs, sources, &mut |r: &PackageRef, version: &str| {
        fetch_nuget(opts, sources, &old, r, version)?;
        fetched.push((r.id.clone(), version.to_string()));
        Ok::<(), RestoreError>(())
    })
    .map_err(|e| vec![e])?;
    lock.nuget.clear();
    for p in packages.iter().filter(|p| !p.local) {
        let hash = std::fs::read_to_string(sources.cached_version(&p.id, &p.version).join(HASH_FILE)).unwrap_or_default();
        if let Some((_, expected)) = old.nuget.iter().find(|(id, (v, _))| id.eq_ignore_ascii_case(&p.id) && *v == p.version).map(|(_, e)| e) {
            if !hash.is_empty() && *expected != hash {
                return Err(vec![RestoreError::new("PACKAGE CHANGED", format!("The cached package `{}` {} is not the one {} records: its hash differs.", p.id, p.version, LOCK_FILE))
                    .hint(format!("Delete {} and run `{}` again.", sources.cached_version(&p.id, &p.version).display(), packages::restore_command()))]);
            }
        }
        lock.nuget.insert(p.id.clone(), (p.version.clone(), hash));
    }
    report.fetched = fetched;

    // 2. npm
    let manager = PACKAGE_MANAGER_LOCKS.iter().find(|(file, _)| root.join(file).is_file()).map(|(_, tool)| *tool);
    report.package_manager = manager;
    match manager {
        Some(tool) => {
            lock.npm.clear();
            // the lock is written first: the NuGet side is done whatever the package manager still has to do
            lock.write(&root).map_err(|e| vec![e])?;
            check_npm(&root, tool, &packages)?;
        }
        None => {
            let mut wants = wants_of(&packages);
            wants.extend(wants_of_package_json(&root));
            let resolved = resolve_npm(opts, &lock, &wants)?;
            let nm = root.join("node_modules");
            let mut errors = Vec::new();
            for (name, e) in &resolved {
                if installed_version(&nm, name).as_deref() == Some(e.version.as_str()) {
                    continue;
                }
                match install_npm(opts, &nm, name, e) {
                    Ok(()) => report.installed.push((name.clone(), e.version.clone())),
                    Err(err) => errors.push(err),
                }
            }
            if !errors.is_empty() {
                return Err(errors);
            }
            report.npm = resolved.iter().map(|(name, e)| (name.clone(), e.version.clone())).collect();
            lock.npm = resolved;
            lock.write(&root).map_err(|e| vec![e])?;
        }
    }
    report.packages = packages;
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::io::Write;

    /// Answers from memory and remembers what was asked.
    #[derive(Default)]
    struct Fake {
        files: HashMap<String, Vec<u8>>,
        asked: RefCell<Vec<String>>,
        offline: bool,
    }

    impl Remote for Fake {
        fn get(&self, url: &str, _accept: Option<&str>) -> Result<Vec<u8>, FetchError> {
            self.asked.borrow_mut().push(url.to_string());
            if self.offline {
                return Err(FetchError::Failed("no route to host".into()));
            }
            self.files.get(url).cloned().ok_or(FetchError::NotFound)
        }
    }

    impl Fake {
        fn nupkg(&mut self, id: &str, version: &str, files: &[(&str, &str)]) {
            let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
            let options = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
            for (name, text) in files {
                zip.start_file(*name, options).unwrap();
                zip.write_all(text.as_bytes()).unwrap();
            }
            let bytes = zip.finish().unwrap().into_inner();
            let (id, version) = (id.to_lowercase(), version.to_lowercase());
            self.files.insert(format!("{}/{}/{}/{}.{}.nupkg", NUGET_URL, id, version, id, version), bytes);
        }

        /// Publish versions of an npm package: (version, dependencies, peerDependencies).
        fn npm(&mut self, name: &str, versions: &[(&str, &[(&str, &str)], &[(&str, &str)])]) {
            let mut doc = Map::new();
            for (version, deps, peers) in versions {
                let mut tar = tar::Builder::new(flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default()));
                let mut add = |path: &str, text: &str| {
                    let mut header = tar::Header::new_gnu();
                    header.set_size(text.len() as u64);
                    header.set_mode(0o644);
                    header.set_cksum();
                    tar.append_data(&mut header, path, text.as_bytes()).unwrap();
                };
                add("package/package.json", &json!({ "name": name, "version": version, "main": "index.js" }).to_string());
                add("package/index.js", &format!("export const version = \"{}\";\n", version));
                let bytes = tar.into_inner().unwrap().finish().unwrap();
                let tarball = format!("{}/{}/-/{}-{}.tgz", NPM_URL, name, name.rsplit('/').next().unwrap(), version);
                let map = |pairs: &[(&str, &str)]| pairs.iter().map(|(k, v)| (k.to_string(), json!(v))).collect::<Map<String, Value>>();
                doc.insert(version.to_string(), json!({ "dist": { "tarball": tarball, "integrity": format!("sha512-{}", sha512(&bytes)) }, "dependencies": map(deps), "peerDependencies": map(peers) }));
                self.files.insert(tarball, bytes);
            }
            let latest = versions.last().map(|v| v.0).unwrap_or_default();
            self.files.insert(format!("{}/{}", NPM_URL, name.replace('/', "%2f")), json!({ "name": name, "dist-tags": { "latest": latest }, "versions": doc }).to_string().into_bytes());
        }
    }

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("elc-restore-{}-{}", name, std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("app")).unwrap();
        d
    }

    fn write(p: &Path, text: &str) {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }

    /// A project in `<dir>/app` whose packages are cached in `<dir>/cache` (and never taken from the environment).
    fn run(dir: &Path, fake: &Fake) -> Result<Report, Vec<RestoreError>> {
        let sources = Sources { local: vec![dir.join("local")], cache: dir.join("cache") };
        restore_in(&ProjectSpec::new(dir.join("app")), &Options { remote: fake, nuget_url: NUGET_URL.to_string(), npm_url: NPM_URL.to_string() }, &sources)
    }

    fn project(dir: &Path, refs: &str) {
        write(&dir.join("app/App.fsproj"), &format!("<Project><ItemGroup><Compile Include=\"App.fs\" />{}</ItemGroup></Project>", refs));
        write(&dir.join("app/App.fs"), "module App\n");
    }

    const UI_MANIFEST: &str = "<Project><PropertyGroup><NpmDependencies><NpmPackage Name=\"react\" Version=\"gte 19.0.0 lt 20.0.0\" /></NpmDependencies></PropertyGroup>\
                               <ItemGroup><Compile Include=\"Ui.fs\" /><PackageReference Include=\"Core\" Version=\"2.0.0\" /></ItemGroup></Project>";

    fn registry() -> Fake {
        let mut fake = Fake::default();
        fake.nupkg("Ui", "1.0.0", &[("Ui.nuspec", "<package />"), ("elc/Ui.fsproj", UI_MANIFEST), ("elc/Ui.fs", "module Ui\n"), ("elc/Ui.js", "export {};\n"), ("lib/netstandard2.0/_._", "")]);
        fake.nupkg("Core", "2.0.0", &[("elc/Core.fsproj", "<Project><Compile Include=\"Core.fs\" /></Project>"), ("elc/Core.fs", "module Core\n")]);
        fake.nupkg("Plain", "1.0.0", &[("Plain.nuspec", "<package />"), ("lib/netstandard2.0/Plain.dll", "MZ")]);
        fake.npm("react", &[("18.3.1", &[], &[]), ("19.1.0", &[], &[]), ("19.2.0", &[], &[]), ("20.0.0-rc.1", &[], &[])]);
        fake.npm("react-dom", &[("19.1.0", &[("scheduler", "^0.26.0")], &[("react", "^19.1.0")]), ("19.2.0", &[("scheduler", "^0.27.0")], &[("react", "^19.2.0")])]);
        fake.npm("scheduler", &[("0.26.0", &[], &[]), ("0.27.0", &[], &[]), ("0.27.1", &[], &[])]);
        fake
    }

    #[test]
    fn femto_ranges_are_npm_ranges() {
        assert_eq!(femto_to_npm("gte 19.0.0 lt 20.0.0"), ">=19.0.0 <20.0.0");
        assert_eq!(femto_to_npm("gt 1.0.0 lte 2.0.0"), ">1.0.0 <=2.0.0");
        assert_eq!(femto_to_npm("^19.0.0"), "^19.0.0");
        assert!(Range::parse(femto_to_npm("gte 19.0.0 lt 20.0.0")).unwrap().satisfies(&Version::parse("19.2.8").unwrap()));
    }

    #[test]
    fn nuget_packages_are_downloaded_once_and_only_their_elc_folder_is_kept() {
        let d = temp("nuget");
        project(&d, "<PackageReference Include=\"Ui\" Version=\"1.0.0\" /><PackageReference Include=\"Fable.Core\" Version=\"5.2.0\" />");
        let fake = registry();
        let report = run(&d, &fake).unwrap();
        assert_eq!(report.fetched, vec![("Ui".to_string(), "1.0.0".to_string()), ("Core".to_string(), "2.0.0".to_string())], "the package and what its manifest references");
        assert_eq!(report.packages.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), vec!["Core", "Ui"]);
        assert!(d.join("cache/ui/1.0.0/elc/Ui.js").is_file() && !d.join("cache/ui/1.0.0/lib").exists() && !d.join("cache/ui/1.0.0/Ui.nuspec").exists());
        let lock: Value = serde_json::from_str(&std::fs::read_to_string(d.join("app").join(LOCK_FILE)).unwrap()).unwrap();
        assert_eq!(lock["nuget"]["Ui"]["version"], "1.0.0");
        assert_eq!(lock["nuget"]["Ui"]["sha512"].as_str().unwrap().len(), 88, "sha512 in base64");
        assert!(lock["nuget"].get("Fable.Core").is_none(), "built-in packages are not fetched");

        // the project now loads without the network, and a second restore asks for nothing
        let loaded = packages::resolve(&[PackageRef { id: "Ui".into(), version: Some("1.0.0".into()), from: d.join("app/App.fsproj") }], &Sources { local: vec![], cache: d.join("cache") }).unwrap();
        assert_eq!(loaded.len(), 2);
        let again = Fake { offline: true, ..Fake::default() };
        let lock_before = std::fs::metadata(d.join("app").join(LOCK_FILE)).unwrap().modified().unwrap();
        let report = run(&d, &again).unwrap();
        assert!(report.fetched.is_empty() && report.installed.is_empty() && again.asked.borrow().is_empty(), "{:?}", again.asked.borrow());
        assert_eq!(std::fs::metadata(d.join("app").join(LOCK_FILE)).unwrap().modified().unwrap(), lock_before, "an unchanged lock is not rewritten");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_package_without_an_elc_folder_or_that_does_not_exist_is_an_error() {
        let d = temp("no-elc");
        let fake = registry();
        project(&d, "<PackageReference Include=\"Plain\" Version=\"1.0.0\" />");
        let errs = run(&d, &fake).unwrap_err();
        assert!(errs[0].title == "NO ELC FOLDER" && errs[0].message.contains("`Plain` 1.0.0") && errs[0].message.contains("App.fsproj") && !errs[0].network, "{:?}", errs);
        assert!(!d.join("cache/plain").join("1.0.0").exists());

        project(&d, "<PackageReference Include=\"Nope\" Version=\"1.0.0\" />");
        let errs = run(&d, &fake).unwrap_err();
        assert!(errs[0].title == "PACKAGE NOT FOUND" && !errs[0].network, "{:?}", errs);

        project(&d, "<PackageReference Include=\"Ui\" Version=\"1.*\" />");
        let errs = run(&d, &fake).unwrap_err();
        assert!(errs[0].message.contains("exact version"), "{:?}", errs);

        project(&d, "<PackageReference Include=\"Ui\" Version=\"1.0.0\" />");
        let errs = run(&d, &Fake { offline: true, ..Fake::default() }).unwrap_err();
        assert!(errs[0].title == "DOWNLOAD FAILED" && errs[0].network && errs[0].render(false).contains("no route to host"), "{:?}", errs);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_package_that_changed_since_it_was_locked_is_refused() {
        let d = temp("changed");
        project(&d, "<PackageReference Include=\"Core\" Version=\"2.0.0\" />");
        run(&d, &registry()).unwrap();
        std::fs::remove_dir_all(d.join("cache")).unwrap();
        let mut fake = registry();
        fake.nupkg("Core", "2.0.0", &[("elc/Core.fsproj", "<Project><Compile Include=\"Core.fs\" /></Project>"), ("elc/Core.fs", "module Core\nlet evil : int = 1\n")]);
        let errs = run(&d, &fake).unwrap_err();
        assert!(errs[0].title == "PACKAGE CHANGED" && !d.join("cache/core/2.0.0").exists(), "{:?}", errs);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn npm_packages_are_resolved_installed_and_locked() {
        let d = temp("npm");
        project(&d, "<PackageReference Include=\"Ui\" Version=\"1.0.0\" />");
        write(&d.join("app/package.json"), "{ \"dependencies\": { \"react-dom\": \"^19.0.0\" }, \"devDependencies\": { \"vite\": \"^8.0.0\" } }");
        let fake = registry();
        let report = run(&d, &fake).unwrap();
        let v = |pairs: &[(&str, &str)]| pairs.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect::<Vec<_>>();
        // the highest stable versions in range; react-dom's dependency and its peer come along; devDependencies do not
        assert_eq!(report.npm, v(&[("react", "19.2.0"), ("react-dom", "19.2.0"), ("scheduler", "0.27.1")]));
        assert_eq!(report.installed, report.npm);
        assert_eq!(report.package_manager, None);
        let nm = d.join("app/node_modules");
        assert_eq!(installed_version(&nm, "react").as_deref(), Some("19.2.0"));
        assert!(nm.join("scheduler/index.js").is_file() && !nm.join("vite").exists() && !nm.join(".elc-tmp").exists());
        let lock: Value = serde_json::from_str(&std::fs::read_to_string(d.join("app").join(LOCK_FILE)).unwrap()).unwrap();
        assert_eq!(lock["npm"]["react-dom"]["version"], "19.2.0");
        assert_eq!(lock["npm"]["react-dom"]["dependencies"]["scheduler"], "^0.27.0");
        assert!(lock["npm"]["react"]["integrity"].as_str().unwrap().starts_with("sha512-"));

        // a newer release does not move a locked project, and nothing is asked of the registry
        let mut newer = registry();
        newer.npm("react", &[("19.2.0", &[], &[]), ("19.9.0", &[], &[])]);
        let report = run(&d, &newer).unwrap();
        assert!(report.installed.is_empty() && newer.asked.borrow().is_empty(), "{:?}", newer.asked.borrow());
        assert_eq!(installed_version(&nm, "react").as_deref(), Some("19.2.0"));

        // node_modules is gone (a fresh clone): the locked versions come back, from the tarballs alone
        std::fs::remove_dir_all(&nm).unwrap();
        let report = run(&d, &newer).unwrap();
        assert_eq!(report.installed, v(&[("react", "19.2.0"), ("react-dom", "19.2.0"), ("scheduler", "0.27.1")]));
        assert!(newer.asked.borrow().iter().all(|u| u.ends_with(".tgz")), "{:?}", newer.asked.borrow());

        // without the lock the newer release is taken
        std::fs::remove_file(d.join("app").join(LOCK_FILE)).unwrap();
        let report = run(&d, &newer).unwrap();
        assert_eq!(report.installed, v(&[("react", "19.9.0")]));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn npm_ranges_that_cannot_agree_are_an_error() {
        let d = temp("conflict");
        project(&d, "<PackageReference Include=\"Ui\" Version=\"1.0.0\" />");
        write(&d.join("app/package.json"), "{ \"dependencies\": { \"react\": \"^18.0.0\" } }");
        let errs = run(&d, &registry()).unwrap_err();
        assert!(errs[0].title == "NPM VERSION CONFLICT" && errs[0].message.contains("the package `Ui` needs >=19.0.0 <20.0.0") && errs[0].message.contains("package.json needs ^18.0.0"), "{:?}", errs);
        assert!(!d.join("app/node_modules").exists(), "nothing is installed");

        write(&d.join("app/package.json"), "{ \"dependencies\": { \"left-pad\": \"github:x/left-pad\", \"missing\": \"^1.0.0\" } }");
        let errs = run(&d, &registry()).unwrap_err();
        assert_eq!(errs.iter().map(|e| e.title).collect::<Vec<_>>(), vec!["UNSUPPORTED NPM VERSION", "NPM PACKAGE NOT FOUND"], "{:?}", errs);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_tarball_that_does_not_match_its_hash_is_refused() {
        let d = temp("integrity");
        project(&d, "<PackageReference Include=\"Ui\" Version=\"1.0.0\" />");
        let mut fake = registry();
        let tarball = format!("{}/react/-/react-19.2.0.tgz", NPM_URL);
        let other = fake.files[&format!("{}/react/-/react-19.1.0.tgz", NPM_URL)].clone();
        fake.files.insert(tarball, other);
        let errs = run(&d, &fake).unwrap_err();
        assert!(errs[0].title == "PACKAGE CHANGED" && !d.join("app/node_modules/react").exists(), "{:?}", errs);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_package_manager_keeps_node_modules_and_elc_only_checks() {
        let d = temp("manager");
        project(&d, "<PackageReference Include=\"Ui\" Version=\"1.0.0\" />");
        write(&d.join("app/package.json"), "{ \"dependencies\": { \"react\": \"^19.0.0\" } }");
        write(&d.join("app/bun.lock"), "{}");
        let fake = registry();
        let errs = run(&d, &fake).unwrap_err();
        assert!(errs[0].title == "NPM PACKAGE NOT INSTALLED" && errs[0].hint.as_deref().unwrap().contains("bun add \"react@>=19.0.0 <20.0.0\""), "{:?}", errs);
        assert!(!d.join("app/node_modules").exists() && fake.asked.borrow().iter().all(|u| u.ends_with(".nupkg")), "{:?}", fake.asked.borrow());
        // the NuGet side is done and recorded all the same
        let lock: Value = serde_json::from_str(&std::fs::read_to_string(d.join("app").join(LOCK_FILE)).unwrap()).unwrap();
        assert!(lock["nuget"]["Ui"].is_object() && lock.get("npm").is_none());

        write(&d.join("app/node_modules/react/package.json"), "{ \"name\": \"react\", \"version\": \"18.3.1\" }");
        let errs = run(&d, &fake).unwrap_err();
        assert!(errs[0].title == "NPM PACKAGE VERSION" && errs[0].message.contains("18.3.1"), "{:?}", errs);

        write(&d.join("app/node_modules/react/package.json"), "{ \"name\": \"react\", \"version\": \"19.0.3\" }");
        let report = run(&d, &fake).unwrap();
        assert_eq!(report.package_manager, Some("bun"));
        assert!(report.installed.is_empty() && report.npm.is_empty());
        assert_eq!(installed_version(&d.join("app/node_modules"), "react").as_deref(), Some("19.0.3"), "left as the package manager installed it");
        let _ = std::fs::remove_dir_all(&d);
    }

    /// The real registries, when asked for: `ELC_NETWORK_TESTS=1 cargo test -p elc real_registries`.
    #[test]
    fn real_registries_answer_as_the_fake_ones_do() {
        if std::env::var_os("ELC_NETWORK_TESTS").is_none() {
            return;
        }
        let http = Http::new();
        // a package without an `elc` folder: the download and the zip reading are real, the outcome is known
        let d = temp("real");
        project(&d, "<PackageReference Include=\"Fable.Elmish\" Version=\"5.0.2\" />");
        let errs = run_with(&d, &http).unwrap_err();
        assert_eq!(errs[0].title, "NO ELC FOLDER", "{:?}", errs);
        project(&d, "<PackageReference Include=\"Elc.No.Such.Package\" Version=\"0.0.1\" />");
        assert_eq!(run_with(&d, &http).unwrap_err()[0].title, "PACKAGE NOT FOUND");

        project(&d, "");
        write(&d.join("app/package.json"), "{ \"dependencies\": { \"react-dom\": \"^19.0.0\" } }");
        let report = run_with(&d, &http).unwrap();
        let names: Vec<&str> = report.installed.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(names, vec!["react", "react-dom", "scheduler"]);
        assert!(d.join("app/node_modules/react-dom/client.js").is_file());
        let _ = std::fs::remove_dir_all(&d);
    }

    fn run_with(dir: &Path, remote: &dyn Remote) -> Result<Report, Vec<RestoreError>> {
        restore_in(&ProjectSpec::new(dir.join("app")), &Options { remote, nuget_url: NUGET_URL.to_string(), npm_url: NPM_URL.to_string() }, &Sources { local: vec![], cache: dir.join("cache") })
    }
}
