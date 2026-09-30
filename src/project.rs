//! Project discovery: reads the `<Compile Include>` list from a real `.fsproj`.
use std::path::{Path, PathBuf};

pub struct Project {
    pub root: PathBuf,
    pub fsproj: Option<PathBuf>,
    /// Source files in compile order.
    pub files: Vec<PathBuf>,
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

pub fn parse_compile_items(xml: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = xml;
    while let Some(i) = rest.find("<Compile") {
        rest = &rest[i + 8..];
        let Some(end) = rest.find('>') else { break };
        let tag = &rest[..end];
        if !tag.starts_with(|c: char| c.is_whitespace()) {
            continue;
        }
        if let Some(j) = tag.find("Include=") {
            let t = &tag[j + 8..];
            let q = t.chars().next().unwrap_or('"');
            if q == '"' || q == '\'' {
                if let Some(k) = t[1..].find(q) {
                    out.push(t[1..1 + k].replace('\\', "/"));
                }
            }
        }
    }
    out
}

pub fn load(dir: &Path) -> Result<Project, String> {
    if dir.is_file() && dir.extension().map_or(false, |e| e == "fs") {
        let root = dir.parent().unwrap_or(Path::new(".")).to_path_buf();
        return Ok(Project { root, fsproj: None, files: vec![dir.to_path_buf()] });
    }
    let dir = if dir.is_file() { dir.parent().unwrap_or(Path::new(".")).to_path_buf() } else { dir.to_path_buf() };
    if let Some(proj) = find_fsproj(&dir) {
        let xml = std::fs::read_to_string(&proj).map_err(|e| format!("cannot read {}: {}", proj.display(), e))?;
        let items = parse_compile_items(&xml);
        if items.is_empty() {
            return Err(format!("{} has no <Compile Include=\"...\" /> items", proj.display()));
        }
        let base = proj.parent().unwrap().to_path_buf();
        let files = items.iter().map(|i| base.join(i)).collect();
        Ok(Project { root: base, fsproj: Some(proj), files })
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
        Ok(Project { root: dir, fsproj: None, files })
    }
}
