//! Project discovery: reads the `<Compile Include>` list from a real `.fsproj`, following `<ProjectReference>`s, and
//! finds the packages its `<PackageReference>`s name (`packages.rs`).
use crate::packages::{self, NpmDep, Package, PackageRef};
use std::path::{Component, Path, PathBuf};

/// What to compile: a directory, an `.fsproj` or a single `.fs` file, and optionally where the web root is.
#[derive(Clone, Debug)]
pub struct ProjectSpec {
    pub entry: PathBuf,
    /// The web root (index.html, package.json, node_modules, `.elc/`). Defaults to the entry project's directory;
    /// it differs when the entry `.fsproj` lives in a subdirectory of the app it belongs to.
    pub root: Option<PathBuf>,
    /// Directories holding `<Id>/elc/`, searched for packages before `ELC_PACKAGE_SOURCES` and the cache.
    pub package_sources: Vec<PathBuf>,
}

impl ProjectSpec {
    pub fn new(entry: impl Into<PathBuf>) -> ProjectSpec {
        ProjectSpec { entry: entry.into(), root: None, package_sources: Vec::new() }
    }

    pub fn with_root(entry: impl Into<PathBuf>, root: impl Into<PathBuf>) -> ProjectSpec {
        ProjectSpec { root: Some(root.into()), ..ProjectSpec::new(entry) }
    }
}

pub struct Project {
    pub root: PathBuf,
    pub fsproj: Option<PathBuf>,
    /// Source files in compile order: the packages' own F# files, then referenced projects, the entry project last.
    pub files: Vec<PathBuf>,
    /// Directories to watch: the root, the directory of any project outside it, and packages from a local source.
    pub watch: Vec<PathBuf>,
    /// The packages the projects reference, dependencies first.
    pub packages: Vec<Package>,
}

pub fn find_fsproj(dir: &Path) -> Option<PathBuf> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(dir)
        .ok()?
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.extension().map_or(false, |x| x == "fsproj"))
        .collect();
    found.sort();
    found.into_iter().next()
}

/// An `.fsproj` without its `<!-- -->` comments, so a commented-out item is not picked up.
fn strip_xml_comments(xml: &str) -> String {
    let mut out = String::with_capacity(xml.len());
    let mut rest = xml;
    while let Some(i) = rest.find("<!--") {
        out.push_str(&rest[..i]);
        match rest[i..].find("-->") {
            Some(j) => rest = &rest[i + j + 3..],
            None => return out,
        }
    }
    out.push_str(rest);
    out
}

/// The attribute text of every `<tag …>` element.
fn elements<'a>(xml: &'a str, tag: &str) -> Vec<&'a str> {
    let open = format!("<{}", tag);
    let mut out = Vec::new();
    let mut rest = xml;
    while let Some(i) = rest.find(&open) {
        rest = &rest[i + open.len()..];
        let Some(end) = rest.find('>') else { break };
        let attrs = &rest[..end];
        if attrs.starts_with(|c: char| c.is_whitespace()) {
            out.push(attrs);
        }
    }
    out
}

/// `name="value"` (or with single quotes) in an element's attribute text.
fn attr_value(attrs: &str, name: &str) -> Option<String> {
    let key = format!("{}=", name);
    let mut from = 0;
    while let Some(j) = attrs[from..].find(&key) {
        let at = from + j;
        from = at + key.len();
        // `Include=` must not match inside `NoInclude=`
        if at > 0 && !attrs[..at].ends_with(|c: char| c.is_whitespace()) {
            continue;
        }
        let t = &attrs[from..];
        let q = t.chars().next()?;
        if q == '"' || q == '\'' {
            return t[1..].find(q).map(|k| t[1..1 + k].to_string());
        }
    }
    None
}

/// The `Include` attribute of every `<tag …>` element, with `\` normalised to `/`.
fn include_attrs(xml: &str, tag: &str) -> Vec<String> {
    elements(xml, tag).iter().filter_map(|a| attr_value(a, "Include")).map(|v| v.replace('\\', "/")).collect()
}

pub fn parse_compile_items(xml: &str) -> Vec<String> {
    include_attrs(&strip_xml_comments(xml), "Compile")
}

pub fn parse_project_references(xml: &str) -> Vec<String> {
    include_attrs(&strip_xml_comments(xml), "ProjectReference")
}

/// The `<PackageReference>`s of the project file `from`, with the versions written on them.
pub fn parse_package_references(xml: &str, from: &Path) -> Vec<PackageRef> {
    let xml = strip_xml_comments(xml);
    elements(&xml, "PackageReference")
        .iter()
        .filter_map(|a| attr_value(a, "Include").map(|id| PackageRef { id, version: attr_value(a, "Version"), from: from.to_path_buf() }))
        .collect()
}

/// `<NpmDependencies><NpmPackage Name="react" Version="gte 19.0.0 lt 20.0.0" /></NpmDependencies>` (Femto's format).
pub fn parse_npm_dependencies(xml: &str) -> Vec<NpmDep> {
    let xml = strip_xml_comments(xml);
    elements(&xml, "NpmPackage").iter().filter_map(|a| Some(NpmDep { name: attr_value(a, "Name")?, range: attr_value(a, "Version")? })).collect()
}

/// Central package versions: the `<PackageVersion>`s of the nearest `Directory.Packages.props` at or above `dir`.
fn central_versions(dir: &Path) -> Vec<(String, String)> {
    let Some(props) = dir.ancestors().map(|d| d.join("Directory.Packages.props")).find(|p| p.is_file()) else { return Vec::new() };
    let xml = strip_xml_comments(&std::fs::read_to_string(props).unwrap_or_default());
    elements(&xml, "PackageVersion").iter().filter_map(|a| Some((attr_value(a, "Include")?, attr_value(a, "Version")?))).collect()
}

/// `a/b/../c` -> `a/c`, without touching the file system (the path may not exist yet).
fn normalize(p: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() {
                    out.push("..");
                }
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// Depth-first, references before the project's own files, each project once.
fn collect(fsproj: &Path, visiting: &mut Vec<PathBuf>, done: &mut Vec<PathBuf>, files: &mut Vec<PathBuf>, dirs: &mut Vec<PathBuf>, refs: &mut Vec<PackageRef>) -> Result<(), String> {
    let key = fsproj.canonicalize().unwrap_or_else(|_| fsproj.to_path_buf());
    if done.contains(&key) {
        return Ok(());
    }
    if visiting.contains(&key) {
        return Err(format!("the project references form a cycle through {}", fsproj.display()));
    }
    let xml = std::fs::read_to_string(fsproj).map_err(|e| format!("cannot read {}: {}", fsproj.display(), e))?;
    let base = fsproj.parent().unwrap_or(Path::new(".")).to_path_buf();
    visiting.push(key.clone());
    for r in parse_project_references(&xml) {
        let target = normalize(&base.join(&r));
        if !target.is_file() {
            return Err(format!("{} references {}, which does not exist", fsproj.display(), target.display()));
        }
        collect(&target, visiting, done, files, dirs, refs)?;
    }
    visiting.pop();
    done.push(key);
    let central = central_versions(&base);
    for mut r in parse_package_references(&xml, fsproj) {
        if r.version.is_none() {
            r.version = central.iter().find(|(id, _)| id.eq_ignore_ascii_case(&r.id)).map(|(_, v)| v.clone());
        }
        // the same package from several projects of the graph is one reference
        if !refs.iter().any(|x| x.id.eq_ignore_ascii_case(&r.id) && x.version == r.version) {
            refs.push(r);
        }
    }
    files.extend(parse_compile_items(&xml).iter().map(|i| normalize(&base.join(i))));
    dirs.push(base);
    Ok(())
}

/// Load the project in `dir`: a directory (its first `.fsproj`, else its `.fs` files), an `.fsproj` or one `.fs` file.
pub fn load(dir: &Path) -> Result<Project, String> {
    load_spec(&ProjectSpec::new(dir))
}

/// The web root of a project and the packages its `.fsproj` files reference, as written (for `elc restore`).
pub fn package_references(spec: &ProjectSpec) -> Result<(PathBuf, Vec<PackageRef>), String> {
    let entry = &spec.entry;
    let dir = if entry.is_file() { entry.parent().unwrap_or(Path::new(".")).to_path_buf() } else { entry.to_path_buf() };
    let fsproj = if entry.is_file() && entry.extension().is_some_and(|e| e == "fsproj") { Some(entry.to_path_buf()) } else { find_fsproj(&dir) };
    let mut refs = Vec::new();
    if let Some(proj) = &fsproj {
        collect(proj, &mut Vec::new(), &mut Vec::new(), &mut Vec::new(), &mut Vec::new(), &mut refs)?;
    } else if !dir.is_dir() {
        return Err(format!("no .fsproj or .fs files found in {}", dir.display()));
    }
    let root = spec.root.clone().unwrap_or_else(|| fsproj.as_ref().and_then(|p| p.parent()).map(Path::to_path_buf).unwrap_or(dir));
    Ok((root, refs))
}

pub fn load_spec(spec: &ProjectSpec) -> Result<Project, String> {
    let entry = &spec.entry;
    let is_ext = |ext: &str| entry.is_file() && entry.extension().map_or(false, |e| e == ext);
    if is_ext("fs") {
        let root = spec.root.clone().unwrap_or_else(|| entry.parent().unwrap_or(Path::new(".")).to_path_buf());
        return Ok(Project { watch: vec![root.clone()], root, fsproj: None, files: vec![entry.to_path_buf()], packages: Vec::new() });
    }
    let dir = if entry.is_file() { entry.parent().unwrap_or(Path::new(".")).to_path_buf() } else { entry.to_path_buf() };
    let fsproj = if is_ext("fsproj") { Some(entry.to_path_buf()) } else { find_fsproj(&dir) };
    if let Some(proj) = fsproj {
        let (mut files, mut dirs, mut refs) = (Vec::new(), Vec::new(), Vec::new());
        collect(&proj, &mut Vec::new(), &mut Vec::new(), &mut files, &mut dirs, &mut refs)?;
        if files.is_empty() {
            return Err(format!("{} has no <Compile Include=\"...\" /> items", proj.display()));
        }
        let packages = packages::resolve(&refs, &packages::Sources::new(&spec.package_sources))?;
        // a package's own F# files are compiled ahead of the projects that use it
        files.splice(0..0, packages.iter().flat_map(|p| p.sources.iter().cloned()));
        let root = spec.root.clone().unwrap_or_else(|| proj.parent().unwrap().to_path_buf());
        let mut watch = vec![root.clone()];
        for d in dirs.into_iter().chain(packages.iter().filter(|p| p.local).map(|p| p.dir.clone())) {
            if !watch.iter().any(|w| d.starts_with(w)) {
                watch.push(d);
            }
        }
        Ok(Project { root, fsproj: Some(proj), files, watch, packages })
    } else {
        // fall back to src/*.fs, then *.fs, in name order
        let src = dir.join("src");
        let scan = if src.is_dir() { src } else { dir.clone() };
        let mut files: Vec<PathBuf> = std::fs::read_dir(&scan)
            .map_err(|e| format!("cannot read {}: {}", scan.display(), e))?
            .filter_map(|e| e.ok())
            .map(|e| e.path())
            .filter(|p| p.extension().map_or(false, |x| x == "fs"))
            .collect();
        files.sort();
        if files.is_empty() {
            return Err(format!("no .fsproj or .fs files found in {}", dir.display()));
        }
        let root = spec.root.clone().unwrap_or(dir);
        Ok(Project { watch: vec![root.clone()], root, fsproj: None, files, packages: Vec::new() })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("elc-project-{}-{}", name, std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn write(p: &Path, text: &str) {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }

    #[test]
    fn commented_out_items_are_ignored() {
        let xml = "<ItemGroup>\n<!-- <Compile Include=\"Old.fs\" /> -->\n<Compile Include=\"src\\New.fs\" />\n</ItemGroup>";
        assert_eq!(parse_compile_items(xml), vec!["src/New.fs"]);
    }

    #[test]
    fn referenced_projects_come_first_and_once() {
        let d = temp("refs");
        write(&d.join("gen/Base/Base.fsproj"), "<Project><Compile Include=\"Routes.fs\"/><Compile Include=\"Page.fs\"/></Project>");
        write(&d.join("My.fsproj"), "<Project><Compile Include=\"src/Page.fs\"/><ProjectReference Include=\"gen/Base/Base.fsproj\" /></Project>");
        write(
            &d.join("gen/App/App.fsproj"),
            "<Project><Compile Include=\"App.fs\"/><ProjectReference Include=\"..\\..\\My.fsproj\" /><ProjectReference Include=\"../Base/Base.fsproj\" /></Project>",
        );
        let p = load_spec(&ProjectSpec::with_root(d.join("gen/App/App.fsproj"), &d)).unwrap();
        let rel: Vec<String> = p.files.iter().map(|f| f.strip_prefix(&d).unwrap().to_string_lossy().replace('\\', "/")).collect();
        assert_eq!(rel, vec!["gen/Base/Routes.fs", "gen/Base/Page.fs", "src/Page.fs", "gen/App/App.fs"]);
        assert_eq!(p.root, d);
        assert_eq!(p.watch, vec![d.clone()]);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn the_root_defaults_to_the_entry_project_directory() {
        let d = temp("root");
        write(&d.join("a/A.fsproj"), "<Project><Compile Include=\"A.fs\"/><ProjectReference Include=\"../b/B.fsproj\" /></Project>");
        write(&d.join("b/B.fsproj"), "<Project><Compile Include=\"B.fs\"/></Project>");
        let p = load(&d.join("a")).unwrap();
        assert_eq!(p.root, d.join("a"));
        assert_eq!(p.watch, vec![d.join("a"), d.join("b")]);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_reference_cycle_is_an_error() {
        let d = temp("cycle");
        write(&d.join("A.fsproj"), "<Project><Compile Include=\"A.fs\"/><ProjectReference Include=\"B.fsproj\" /></Project>");
        write(&d.join("B.fsproj"), "<Project><Compile Include=\"B.fs\"/><ProjectReference Include=\"A.fsproj\" /></Project>");
        let err = load_spec(&ProjectSpec::new(d.join("A.fsproj"))).err().unwrap();
        assert!(err.contains("cycle"), "{}", err);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn package_references_take_their_version_from_the_reference_or_the_central_file() {
        let xml = "<Project><ItemGroup>\n<PackageReference Include=\"A\" Version=\"1.2.3\" />\n<PackageReference Version='2.0.0' Include='B'/>\n\
                   <PackageReference Include=\"C\" />\n<!-- <PackageReference Include=\"Old\" Version=\"1.0.0\" /> -->\n<PackageReferenceGroup Include=\"No\" /></ItemGroup></Project>";
        let got: Vec<(String, Option<String>)> = parse_package_references(xml, Path::new("P.fsproj")).into_iter().map(|r| (r.id, r.version)).collect();
        assert_eq!(got, vec![("A".to_string(), Some("1.2.3".to_string())), ("B".to_string(), Some("2.0.0".to_string())), ("C".to_string(), None)]);
    }

    #[test]
    fn npm_dependencies_are_read_from_a_manifest() {
        let xml = "<PropertyGroup><NpmDependencies><NpmPackage Name=\"react\" Version=\"gte 19.0.0 lt 20.0.0\" ResolutionStrategy=\"Max\" />\
                   <NpmPackage Name=\"@scope/x\" Version=\"gte 1.0.0\" /></NpmDependencies></PropertyGroup>";
        let got: Vec<(String, String)> = parse_npm_dependencies(xml).into_iter().map(|d| (d.name, d.range)).collect();
        assert_eq!(got, vec![("react".to_string(), "gte 19.0.0 lt 20.0.0".to_string()), ("@scope/x".to_string(), "gte 1.0.0".to_string())]);
    }

    #[test]
    fn packages_are_resolved_with_central_versions_and_their_files_come_first() {
        let d = temp("packages");
        write(&d.join("feed/Lib/elc/Lib.fsproj"), "<Project><Compile Include=\"Lib.fs\"/><Compile Include=\"Model.fs\"/></Project>");
        write(&d.join("feed/Lib/elc/Lib.fs"), "module Lib\n");
        write(&d.join("feed/Lib/elc/Model.fs"), "module Model\n");
        write(&d.join("feed/Lib/elc/Model.js"), "");
        write(&d.join("app/Directory.Packages.props"), "<Project><ItemGroup><PackageVersion Include=\"Lib\" Version=\"1.0.0\" /><PackageVersion Include=\"Fable.Core\" Version=\"5.2.0\" /></ItemGroup></Project>");
        write(&d.join("app/base/Base.fsproj"), "<Project><Compile Include=\"Base.fs\"/><PackageReference Include=\"Lib\" /><PackageReference Include=\"Fable.Core\" /></Project>");
        write(&d.join("app/App.fsproj"), "<Project><Compile Include=\"App.fs\"/><ProjectReference Include=\"base/Base.fsproj\" /><PackageReference Include=\"Lib\" /></Project>");
        let spec = ProjectSpec { package_sources: vec![d.join("feed")], ..ProjectSpec::new(d.join("app")) };
        let p = load_spec(&spec).unwrap();
        assert_eq!(p.packages.len(), 1);
        assert_eq!((p.packages[0].id.as_str(), p.packages[0].version.as_str()), ("Lib", "1.0.0"));
        assert_eq!(p.packages[0].models, vec![d.join("feed/Lib/elc/Model.fs")]);
        assert_eq!(p.files, vec![d.join("feed/Lib/elc/Lib.fs"), d.join("app/base/Base.fs"), d.join("app/App.fs")]);
        assert_eq!(p.watch, vec![d.join("app"), d.join("feed/Lib/elc")]);

        // without the source the package is not there, and the error says what to run
        let err = load_spec(&ProjectSpec { package_sources: vec![d.join("nowhere")], ..ProjectSpec::new(d.join("app")) }).err().unwrap();
        assert!(err.contains("`Lib` 1.0.0") && err.contains("elc restore"), "{}", err);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_missing_reference_is_an_error() {
        let d = temp("missing");
        write(&d.join("A.fsproj"), "<Project><Compile Include=\"A.fs\"/><ProjectReference Include=\"nope/B.fsproj\" /></Project>");
        let err = load(&d).err().unwrap();
        assert!(err.contains("does not exist"), "{}", err);
        let _ = std::fs::remove_dir_all(&d);
    }
}
