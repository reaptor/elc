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
