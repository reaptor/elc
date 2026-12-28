//! NuGet packages for elc: a package is supported when it has an `elc/` folder, the way a Fable package has `fable/`.
//!
//! ```text
//! elc/<Id>.fsproj     the manifest: <Compile> order, <PackageReference>s to other elc packages, <NpmDependencies>
//! elc/Feliz.fs        a model: annotated signatures with `jsNative` bodies ...
//! elc/Feliz.js        ... bound to the JavaScript module of the same name next to it
//! elc/Helpers.fs      no `.js` next to it: ordinary subset F#, compiled ahead of the project's files
//! ```
//!
//! Packages come from a local source directory (`<source>/<Id>/elc/`, any version: package authors and tests) or
//! from the cache that `elc restore` fills (`~/.elc/packages/<id>/<version>/elc/`). Nothing here uses the network:
//! `restore.rs` does, through the hook of `resolve_with`.
use crate::project;
use std::path::{Path, PathBuf};

static RESTORE_COMMAND: std::sync::OnceLock<String> = std::sync::OnceLock::new();

/// The command that messages tell the user to run when something is not restored: `elc restore`, unless the tool
/// that links elc has one of its own.
pub fn restore_command() -> &'static str {
    RESTORE_COMMAND.get().map(|s| s.as_str()).unwrap_or("elc restore")
}

/// Name the restore command of the tool that links elc (the first call wins).
pub fn set_restore_command(command: &str) {
    let _ = RESTORE_COMMAND.set(command.to_string());
}

/// Packages the compiler implements itself: referencing them needs no `elc/` folder.
pub const BUILT_IN: &[&str] = &["FSharp.Core", "Fable.Core", "Fable.Promise"];

/// A `<PackageReference>` in a project or in a package's manifest.
#[derive(Clone, Debug, PartialEq)]
pub struct PackageRef {
    pub id: String,
    /// From the reference itself, else from `Directory.Packages.props`.
    pub version: Option<String>,
    /// The `.fsproj` that holds the reference.
    pub from: PathBuf,
}

/// An npm package that a NuGet package's JavaScript imports, with the versions it works with (Femto's syntax:
/// `gte 19.0.0 lt 20.0.0`).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct NpmDep {
    pub name: String,
    pub range: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Package {
    pub id: String,
    pub version: String,
    /// The package's `elc/` folder.
    pub dir: PathBuf,
    /// Model files, in compile order.
    pub models: Vec<PathBuf>,
    /// Ordinary F# files, in compile order.
    pub sources: Vec<PathBuf>,
    pub npm: Vec<NpmDep>,
    /// Found in a local source directory rather than in the cache.
    pub local: bool,
}

impl Package {
    /// `<Id>/<Stem>`: names the JavaScript module of a model file, in `JsRef` paths and in the URL it is served at.
    pub fn module_key(&self, model: &Path) -> String {
        format!("{}/{}", self.id, model.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default())
    }
}

/// Where packages are looked up.
#[derive(Clone, Debug)]
pub struct Sources {
    /// Directories holding `<Id>/elc/`, searched first.
    pub local: Vec<PathBuf>,
    /// Holds `<id>/<version>/elc/` (lower case), filled by `elc restore`.
    pub cache: PathBuf,
}

/// `~/.elc/packages`, or `ELC_PACKAGES`.
pub fn cache_dir() -> PathBuf {
    if let Some(d) = std::env::var_os("ELC_PACKAGES").filter(|d| !d.is_empty()) {
        return PathBuf::from(d);
    }
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    home.join(".elc").join("packages")
}

impl Sources {
    /// `extra` (what the caller configured), then the directories in `ELC_PACKAGE_SOURCES`, then the cache.
    pub fn new(extra: &[PathBuf]) -> Sources {
        let mut local = extra.to_vec();
        if let Some(v) = std::env::var_os("ELC_PACKAGE_SOURCES") {
            local.extend(std::env::split_paths(&v).filter(|p| !p.as_os_str().is_empty()));
        }
        Sources { local, cache: cache_dir() }
    }

    /// The cache directory of one package version: its `elc/` folder and the hash of what it was unpacked from.
    pub fn cached_version(&self, id: &str, version: &str) -> PathBuf {
        self.cache.join(id.to_lowercase()).join(version.to_lowercase())
    }

    /// Where `elc restore` puts a package's `elc/` folder.
    pub fn cached(&self, id: &str, version: &str) -> PathBuf {
        self.cached_version(id, version).join("elc")
    }

    /// The `elc/` folder of a package, and whether it is a local one.
    fn find(&self, id: &str, version: &str) -> Option<(PathBuf, bool)> {
        for s in &self.local {
            // NuGet ids ignore case; a source directory is usually written in the id's own casing
            let named = std::fs::read_dir(s).ok().and_then(|rd| rd.flatten().map(|e| e.path()).find(|p| p.file_name().is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case(id))));
            if let Some(dir) = named.map(|d| d.join("elc")).filter(|d| d.is_dir()) {
                return Some((dir, true));
            }
        }
        Some((self.cached(id, version), false)).filter(|(d, _)| d.is_dir())
    }
}

pub fn is_built_in(id: &str) -> bool {
    BUILT_IN.iter().any(|b| b.eq_ignore_ascii_case(id))
}

/// `1.2.3`, `1.2.3-beta.1`: one version. Ranges (`[1.0,2.0)`) and floating versions (`1.*`) are not.
pub fn is_exact_version(v: &str) -> bool {
    !v.is_empty() && v.starts_with(|c: char| c.is_ascii_digit()) && v.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '+'))
}

fn short(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| p.display().to_string())
}

/// Read a package's manifest: its files, split into models and sources, the packages it references and its npm
/// requirements.
fn read(id: &str, version: &str, dir: &Path, local: bool) -> Result<(Package, Vec<PackageRef>), String> {
    let manifest = project::find_fsproj(dir).ok_or_else(|| format!("The package `{}` {} has no manifest: there is no .fsproj in {}.", id, version, dir.display()))?;
    let xml = std::fs::read_to_string(&manifest).map_err(|e| format!("cannot read {}: {}", manifest.display(), e))?;
    let (mut models, mut sources) = (Vec::new(), Vec::new());
    for item in project::parse_compile_items(&xml) {
        let file = dir.join(&item);
        if !file.is_file() {
            return Err(format!("The package `{}` {} lists {}, which is not in {}.", id, version, item, dir.display()));
        }
        if file.with_extension("js").is_file() { models.push(file) } else { sources.push(file) }
    }
    let refs = project::parse_package_references(&xml, &manifest);
    let npm = project::parse_npm_dependencies(&xml);
    Ok((Package { id: id.to_string(), version: version.to_string(), dir: dir.to_path_buf(), models, sources, npm, local }, refs))
}

/// What to do about a package that is in no source: an error, or (for `elc restore`) fetching it into the cache.
type Missing<'a, E> = &'a mut dyn FnMut(&PackageRef, &str) -> Result<(), E>;

struct Resolver<'a, E> {
    sources: &'a Sources,
    missing: Missing<'a, E>,
    /// Versions the project itself references: they win over what a package asks for.
    pinned: Vec<(String, String)>,
    /// Packages being read, to report a cycle.
    visiting: Vec<String>,
    /// (reference that was resolved, package), dependencies first.
    done: Vec<(PackageRef, Package)>,
}

impl<E: From<String>> Resolver<'_, E> {
    fn resolve(&mut self, r: &PackageRef) -> Result<(), E> {
        if is_built_in(&r.id) {
            return Ok(());
        }
        let wanted = match &r.version {
            Some(v) if is_exact_version(v) => v.clone(),
            Some(v) => {
                return Err(format!("{} references the package `{}` with the version `{}`.\nelc needs one exact version, such as `1.2.3`.", short(&r.from), r.id, v).into());
            }
            None => {
                return Err(format!(
                    "{} references the package `{}` without a version.\nGive it one with `Version=\"1.2.3\"`, or with a `<PackageVersion>` in Directory.Packages.props.",
                    short(&r.from),
                    r.id
                )
                .into());
            }
        };
        let version = self.pinned.iter().find(|(id, _)| id.eq_ignore_ascii_case(&r.id)).map(|(_, v)| v.clone()).unwrap_or(wanted);
        if let Some((first, _)) = self.done.iter().find(|(_, p)| p.id.eq_ignore_ascii_case(&r.id)) {
            let had = first.version.clone().unwrap_or_default();
            if had != version {
                return Err(format!(
                    "The package `{}` is referenced with two versions: {} by {} and {} by {}.\nReference `{}` from the project itself to choose one.",
                    r.id,
                    had,
                    short(&first.from),
                    version,
                    short(&r.from),
                    r.id
                )
                .into());
            }
            return Ok(());
        }
        if self.visiting.iter().any(|v| v.eq_ignore_ascii_case(&r.id)) {
            return Err(format!("The package references form a cycle through `{}`.", r.id).into());
        }
        if self.sources.find(&r.id, &version).is_none() {
            (self.missing)(r, &version)?;
        }
        let Some((dir, local)) = self.sources.find(&r.id, &version) else {
            return Err(not_restored(r, &version).into());
        };
        let (pkg, refs) = read(&r.id, &version, &dir, local)?;
        self.visiting.push(r.id.clone());
        for dep in &refs {
            self.resolve(dep)?;
        }
        self.visiting.pop();
        self.done.push((PackageRef { version: Some(version), ..r.clone() }, pkg));
        Ok(())
    }
}

fn not_restored(r: &PackageRef, version: &str) -> String {
    format!(
        "The package `{}` {}, referenced by {}, is not restored.\nRun `{}`. elc supports the packages that have an `elc` folder; `FSharp.Core`, `Fable.Core` and `Fable.Promise` are built in.",
        r.id,
        version,
        short(&r.from),
        restore_command()
    )
}

/// The packages behind `refs` and everything they reference, each once, dependencies first.
pub fn resolve(refs: &[PackageRef], sources: &Sources) -> Result<Vec<Package>, String> {
    resolve_with(refs, sources, &mut |r, version| Err(not_restored(r, version)))
}

/// `resolve`, calling `missing` for a package that is in no source; it is looked up again afterwards.
pub fn resolve_with<E: From<String>>(refs: &[PackageRef], sources: &Sources, missing: Missing<E>) -> Result<Vec<Package>, E> {
    let pinned = refs.iter().filter_map(|r| r.version.clone().map(|v| (r.id.clone(), v))).collect();
    let mut rs = Resolver { sources, missing, pinned, visiting: Vec::new(), done: Vec::new() };
    for r in refs {
        rs.resolve(r)?;
    }
    Ok(rs.done.into_iter().map(|(_, p)| p).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("elc-packages-{}-{}", name, std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn write(p: &Path, text: &str) {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }

    fn reference(id: &str, version: Option<&str>) -> PackageRef {
        PackageRef { id: id.into(), version: version.map(String::from), from: PathBuf::from("/p/App.fsproj") }
    }

    fn sources(d: &Path) -> Sources {
        Sources { local: vec![d.join("src")], cache: d.join("cache") }
    }

    fn ui_package(dir: &Path) {
        write(
            &dir.join("Ui.fsproj"),
            "<Project><PropertyGroup><NpmDependencies><NpmPackage Name=\"react\" Version=\"gte 19.0.0 lt 20.0.0\" /></NpmDependencies></PropertyGroup>\
             <ItemGroup><Compile Include=\"Ui.fs\" /><Compile Include=\"Helpers.fs\" /></ItemGroup></Project>",
        );
        write(&dir.join("Ui.fs"), "module Ui\n");
        write(&dir.join("Ui.js"), "export const x = 1;\n");
        write(&dir.join("Helpers.fs"), "module Helpers\n");
    }

    #[test]
    fn a_local_package_is_read_from_its_manifest() {
        let d = temp("local");
        ui_package(&d.join("src/Ui/elc"));
        let got = resolve(&[reference("ui", Some("1.0.0")), reference("Fable.Core", Some("5.2.0"))], &sources(&d)).unwrap();
        assert_eq!(got.len(), 1, "built-in packages need no elc folder");
        let p = &got[0];
        assert_eq!((p.id.as_str(), p.version.as_str(), p.local), ("ui", "1.0.0", true));
        assert_eq!(p.models, vec![d.join("src/Ui/elc/Ui.fs")], "a file with a .js next to it is a model");
        assert_eq!(p.sources, vec![d.join("src/Ui/elc/Helpers.fs")]);
        assert_eq!(p.npm, vec![NpmDep { name: "react".into(), range: "gte 19.0.0 lt 20.0.0".into() }]);
        assert_eq!(p.module_key(&p.models[0]), "ui/Ui");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_cached_package_is_found_by_id_and_version() {
        let d = temp("cache");
        ui_package(&d.join("cache/ui/1.2.3/elc"));
        let got = resolve(&[reference("Ui", Some("1.2.3"))], &sources(&d)).unwrap();
        assert!(!got[0].local && got[0].dir == d.join("cache/ui/1.2.3/elc"));
        let err = resolve(&[reference("Ui", Some("2.0.0"))], &sources(&d)).unwrap_err();
        assert!(err.contains("`Ui` 2.0.0") && err.contains("App.fsproj") && err.contains("elc restore"), "{}", err);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn dependencies_come_first_and_once() {
        let d = temp("deps");
        for (id, refs) in [("A", "<PackageReference Include=\"C\" Version=\"1.0.0\" />"), ("B", "<PackageReference Include=\"A\" Version=\"1.0.0\" /><PackageReference Include=\"C\" Version=\"1.0.0\" />"), ("C", "")] {
            write(&d.join(format!("src/{}/elc/{}.fsproj", id, id)), &format!("<Project><ItemGroup><Compile Include=\"{}.fs\" />{}</ItemGroup></Project>", id, refs));
            write(&d.join(format!("src/{}/elc/{}.fs", id, id)), "");
        }
        let got = resolve(&[reference("B", Some("1.0.0")), reference("A", Some("1.0.0"))], &sources(&d)).unwrap();
        assert_eq!(got.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), vec!["C", "A", "B"]);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn versions_must_be_exact_and_agree() {
        let d = temp("versions");
        for v in ["1.0.0", "2.0.0"] {
            write(&d.join(format!("cache/c/{}/elc/C.fsproj", v)), "<Project><Compile Include=\"C.fs\" /></Project>");
            write(&d.join(format!("cache/c/{}/elc/C.fs", v)), "");
        }
        for (id, c) in [("a", "1.0.0"), ("b", "2.0.0")] {
            write(&d.join(format!("cache/{}/1.0.0/elc/P.fsproj", id)), &format!("<Project><Compile Include=\"P.fs\" /><PackageReference Include=\"C\" Version=\"{}\" /></Project>", c));
            write(&d.join(format!("cache/{}/1.0.0/elc/P.fs", id)), "");
        }
        let s = sources(&d);
        for bad in ["1.*", "[1.0,2.0)", ""] {
            let err = resolve(&[reference("C", Some(bad))], &s).unwrap_err();
            assert!(err.contains("exact version"), "{}: {}", bad, err);
        }
        let err = resolve(&[reference("C", None)], &s).unwrap_err();
        assert!(err.contains("without a version") && err.contains("Directory.Packages.props"), "{}", err);
        let err = resolve(&[reference("A", Some("1.0.0")), reference("B", Some("1.0.0"))], &s).unwrap_err();
        assert!(err.contains("two versions") && err.contains("1.0.0") && err.contains("2.0.0"), "{}", err);
        // the project's own reference decides
        let got = resolve(&[reference("A", Some("1.0.0")), reference("B", Some("1.0.0")), reference("C", Some("2.0.0"))], &s).unwrap();
        assert_eq!(got.iter().map(|p| (p.id.as_str(), p.version.as_str())).collect::<Vec<_>>(), vec![("C", "2.0.0"), ("A", "1.0.0"), ("B", "1.0.0")]);
        let _ = std::fs::remove_dir_all(&d);
    }
}
