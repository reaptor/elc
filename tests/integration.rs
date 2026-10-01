use std::path::{Path, PathBuf};
use std::process::Command;

fn elc() -> Command {
    Command::new(env!("CARGO_BIN_EXE_elc"))
}

fn strip_ansi(s: &str) -> String {
    let mut out = String::new();
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        if c == '\x1b' {
            while let Some(n) = it.next() {
                if n == 'm' {
                    break;
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).to_path_buf()
}

fn files_in(dir: &str, ext: &str) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(root().join(dir))
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.extension().map_or(false, |e| e == ext))
        .collect();
    v.sort();
    v
}

#[test]
fn error_fixtures_report_expected_diagnostics() {
    let mut failures = Vec::new();
    for f in files_in("tests/err", "fs") {
        let text = std::fs::read_to_string(&f).unwrap();
        let expect = text.lines().next().and_then(|l| l.strip_prefix("// expect: ")).unwrap_or("").to_string();
        let out = elc().arg("check").arg(&f).output().unwrap();
        let combined = strip_ansi(&format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr)));
        if out.status.success() {
            failures.push(format!("{}: expected a failure but it compiled", f.display()));
            continue;
        }
        for alt in expect.split('|') {
            let alt = alt.trim();
            if !alt.is_empty() && !combined.to_lowercase().contains(&alt.to_lowercase()) {
                failures.push(format!("{}: output does not contain `{}`:\n{}", f.display(), alt, combined));
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n---\n"));
}

#[test]
fn semantic_cases_compile() {
    for f in files_in("tests/cases", "fs") {
        let out = elc().arg("check").arg(&f).output().unwrap();
        let combined = strip_ansi(&format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr)));
        assert!(out.status.success(), "{} failed to compile:\n{}", f.display(), combined);
    }
}

#[test]
fn examples_compile() {
    for ex in ["counter", "todo", "interop", "colorpicker"] {
        let dir = root().join("examples").join(ex);
        let out = elc().arg("check").arg(&dir).output().unwrap();
        let combined = strip_ansi(&format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr)));
        assert!(out.status.success(), "example {} failed:\n{}", ex, combined);
    }
}

fn on_path(exe: &str) -> bool {
    std::env::var_os("PATH").map_or(false, |p| std::env::split_paths(&p).any(|d| d.join(exe).is_file()))
}

/// `elc build` bundles the modules and the runtime into one minified module; `--no-minify` writes them one by one.
/// Needs the examples' npm packages (`bun install`) and node or bun, so it is skipped without them.
#[test]
fn build_minifies_examples() {
    if !(on_path("node") || on_path("bun")) {
        eprintln!("skipped: neither node nor bun is on the PATH");
        return;
    }
    let tmp = std::env::temp_dir().join(format!("elc-build-test-{}", std::process::id()));
    for ex in ["counter", "interop"] {
        let dir = root().join("examples").join(ex);
        if !dir.join("node_modules").join("rolldown").is_dir() {
            eprintln!("skipped {}: its npm packages are not installed", ex);
            continue;
        }
        let build = |out: &Path, extra: &[&str]| {
            let res = elc().arg("build").arg(&dir).arg("--out").arg(out).args(extra).output().unwrap();
            let combined = strip_ansi(&format!("{}{}", String::from_utf8_lossy(&res.stdout), String::from_utf8_lossy(&res.stderr)));
            assert!(res.status.success(), "building example {} failed:\n{}", ex, combined);
        };
        let names = |d: PathBuf| {
            let mut v: Vec<String> = std::fs::read_dir(d).unwrap().filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().to_string()).collect();
            v.sort();
            v
        };
        let out = tmp.join(ex);
        build(&out, &["--no-minify"]);
        let plain = std::fs::read_to_string(out.join("m/App.js")).unwrap();
        assert!(plain.contains("\"/_elc/runtime.js\""), "{}: the unbundled module imports the runtime", ex);
        assert!(out.join("_elc/core.js").is_file(), "{}: the unbundled build ships the runtime", ex);

        // same directory: the unbundled files must not be left behind
        build(&out, &[]);
        let min = std::fs::read_to_string(out.join("m/App.js")).unwrap();
        assert_eq!(names(out.join("m")), vec!["App.js"], "{}: one bundled module", ex);
        assert!(!out.join("_elc/core.js").exists(), "{}: the runtime is bundled, not copied", ex);
        assert!(!min.contains("/_elc/runtime.js") && !min.contains("/_elc/react.js"), "{}: the runtime is inlined", ex);
        assert!(min.contains("\"/_elc/npm/react.js\""), "{}: npm packages stay in their own pre-bundled modules", ex);
        assert!(out.join("_elc/npm/react.js").is_file(), "{}: the npm bundle is copied", ex);
        assert!(min.lines().count() <= 2, "{}: the bundle is minified", ex);
        if ex == "interop" {
            assert!(min.contains("Hello from JavaScript"), "interop: the local greet.js is bundled in");
        }
    }
    let _ = std::fs::remove_dir_all(&tmp);
}
