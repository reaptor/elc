use std::path::{Path, PathBuf};
use std::process::Command;

/// The packages in this repository (`packages/<Id>/elc/`) stand in for restored ones.
fn elc() -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_elc"));
    c.env("ELC_PACKAGE_SOURCES", root().join("packages")).env("ELC_PACKAGES", root().join("target/no-package-cache"));
    c
}

/// A single file cannot reference packages: a fixture that uses Feliz or Elmish is checked as a one-file project
/// that references them.
fn check_target(f: &Path) -> PathBuf {
    let text = std::fs::read_to_string(f).unwrap();
    if !["open Feliz", "open Elmish"].iter().any(|o| text.contains(o)) {
        return f.to_path_buf();
    }
    let dir = std::env::temp_dir().join(format!("elc-fixture-{}-{}", f.file_stem().unwrap().to_string_lossy(), std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let refs: String = ["Elc.Feliz", "Elc.Elmish", "Elc.Elmish.React"].iter().map(|id| format!("<PackageReference Include=\"{}\" Version=\"0.1.0\" />", id)).collect();
    let proj = dir.join("Fixture.fsproj");
    std::fs::write(&proj, format!("<Project Sdk=\"Microsoft.NET.Sdk\"><ItemGroup><Compile Include=\"{}\" />{}</ItemGroup></Project>", f.display(), refs)).unwrap();
    proj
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
        let out = elc().arg("check").arg(check_target(&f)).output().unwrap();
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
        let out = elc().arg("check").arg(check_target(&f)).output().unwrap();
        let combined = strip_ansi(&format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr)));
        assert!(out.status.success(), "{} failed to compile:\n{}", f.display(), combined);
    }
}

#[test]
fn examples_compile() {
    for ex in ["counter", "todo", "interop", "colorpicker", "subscriptions"] {
        let dir = root().join("examples").join(ex);
        let out = elc().arg("check").arg(&dir).output().unwrap();
        let combined = strip_ansi(&format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr)));
        assert!(out.status.success(), "example {} failed:\n{}", ex, combined);
    }
}

/// Minified output keeps the packages' license comments on lines of their own; the code itself has no line breaks.
fn is_minified(js: &str) -> bool {
    js.len() / js.lines().count().max(1) > 1000 || js.lines().count() <= 2
}

/// `elc build` bundles the modules, the runtime and the npm packages into one minified module; `--no-minify` writes
/// them one by one, next to the pre-bundled packages. Needs the examples' npm packages (`bun install`), so an example
/// is skipped without them. The bundler is linked into elc: no JavaScript runtime is on the PATH of these builds.
#[test]
fn build_minifies_examples() {
    let tmp = std::env::temp_dir().join(format!("elc-build-test-{}", std::process::id()));
    for ex in ["counter", "interop", "todo"] {
        let dir = root().join("examples").join(ex);
        if !dir.join("node_modules").join("react").is_dir() {
            eprintln!("skipped {}: its npm packages are not installed", ex);
            continue;
        }
        let build = |out: &Path, extra: &[&str]| {
            let res = elc().arg("build").arg(&dir).arg("--out").arg(out).args(extra).env("PATH", "").output().unwrap();
            let combined = strip_ansi(&format!("{}{}", String::from_utf8_lossy(&res.stdout), String::from_utf8_lossy(&res.stderr)));
            assert!(res.status.success(), "building example {} failed:\n{}", ex, combined);
        };
        // the modules are written next to index.html: the page loads /App.js
        let scripts = |d: &Path| {
            let mut v: Vec<String> = std::fs::read_dir(d).unwrap().filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().to_string()).filter(|n| n.ends_with(".js")).collect();
            v.sort();
            v
        };
        let out = tmp.join(ex);
        build(&out, &["--no-minify"]);
        let plain = std::fs::read_to_string(out.join("App.js")).unwrap();
        assert!(plain.contains("\"/_elc/runtime.js\""), "{}: the unbundled module imports the runtime", ex);
        assert!(out.join("_elc/core.js").is_file(), "{}: the unbundled build ships the runtime", ex);
        assert!(!out.join("m").exists(), "{}: there is no m/ directory", ex);
        assert!(plain.contains("\"/_elc/npm/_pkg/Elc.Feliz/Feliz.js\""), "{}: the unbundled module imports the package's module", ex);
        let feliz = std::fs::read_to_string(out.join("_elc/npm/_pkg/Elc.Feliz/Feliz.js")).expect("the unbundled build ships the packages' JavaScript, pre-bundled");
        assert!(feliz.contains("\"/_elc/runtime.js\"") && !feliz.contains("elc:runtime"), "{}: a package's module imports the one runtime", ex);
        assert!(!feliz.contains("from \"react\"") && out.join("_elc/npm/chunks").is_dir(), "{}: React is bundled, in a chunk the packages share", ex);
        if ex == "todo" {
            assert!(plain.contains("from \"/Types.js\";"), "todo: modules import each other from the root");
            assert_eq!(scripts(&out), vec!["App.js", "Types.js"], "todo: one file per module");
        }

        // same directory: the unbundled files must not be left behind
        build(&out, &[]);
        let min = std::fs::read_to_string(out.join("App.js")).unwrap();
        let local: &[&str] = if ex == "interop" { &["App.js", "greet.js"] } else { &["App.js"] };
        assert_eq!(scripts(&out), local, "{}: one bundled module (next to the project's own files)", ex);
        assert!(!out.join("m").exists() && !out.join("_elc/chunks").exists(), "{}: nothing is split off", ex);
        assert!(!out.join("_elc/core.js").exists(), "{}: the runtime is bundled, not copied", ex);
        assert!(!min.contains("/_elc/runtime.js") && !min.contains("elc:runtime"), "{}: the runtime is inlined", ex);
        assert!(!min.contains("/_elc/npm/") && min.contains("react.fragment"), "{}: the npm packages (React) are inlined", ex);
        assert!(!out.join("_elc/npm").exists(), "{}: no pre-bundled npm packages are shipped (nor left behind)", ex);
        assert!(!min.contains("import ") && !min.contains("import{") && !min.contains("from\""), "{}: the bundle imports nothing", ex);
        assert!(is_minified(&min), "{}: the bundle is minified", ex);
        if ex == "interop" {
            assert!(min.contains("Hello from JavaScript"), "interop: the local greet.js is bundled in");
        }
    }
    let _ = std::fs::remove_dir_all(&tmp);
}

/// `elc build` bundles an npm package into the app's module and tree-shakes it; its stylesheets are copied and linked.
/// The package is a made-up one, so this needs no installed node_modules.
#[test]
fn build_inlines_npm_packages() {
    let tmp = std::env::temp_dir().join(format!("elc-npm-build-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let pkg = tmp.join("node_modules/fakepkg");
    std::fs::create_dir_all(tmp.join("src")).unwrap();
    std::fs::create_dir_all(pkg.join("lib")).unwrap();
    std::fs::write(tmp.join("P.fsproj"), "<Project Sdk=\"Microsoft.NET.Sdk\"><ItemGroup><Compile Include=\"src/App.fs\" /></ItemGroup></Project>").unwrap();
    std::fs::write(tmp.join("package.json"), "{ \"dependencies\": { \"fakepkg\": \"1.0.0\" } }").unwrap();
    std::fs::write(pkg.join("package.json"), "{ \"name\": \"fakepkg\", \"version\": \"1.0.0\", \"type\": \"module\", \"main\": \"index.js\", \"sideEffects\": [\"*.css\"] }").unwrap();
    std::fs::write(pkg.join("index.js"), "import \"./lib/own.css\";\nexport { used } from \"./lib/used.js\";\nexport { unused } from \"./lib/unused.js\";\n").unwrap();
    std::fs::write(pkg.join("lib/used.js"), "export function used(name) { return \"MARK-USED \" + name; }\n").unwrap();
    std::fs::write(pkg.join("lib/unused.js"), "export function unused(name) { return \"MARK-UNUSED \" + name; }\n").unwrap();
    std::fs::write(pkg.join("lib/own.css"), ".own { color: red; }\n").unwrap();
    std::fs::write(pkg.join("style.css"), "@import \"./lib/own.css\";\n.named { color: blue; }\n").unwrap();
    // a local JS module: its bare import is not elc's to bundle (the page's import map resolves it, as in `elc dev`)
    std::fs::write(tmp.join("local.js"), "import { x } from \"somewhere-else\";\nexport const y = x;\n").unwrap();
    let app = |name: &str, local: bool| {
        let local = if local { "[<Import(\"y\", \"../local.js\")>]\nlet y : string = jsNative\n\nprintfn \"%s\" y\n" } else { "" };
        let src = format!("module App\n\nopen Fable.Core\nopen Fable.Core.JsInterop\n\n[<Import(\"{}\", \"fakepkg\")>]\nlet used (name: string) : string = jsNative\n\nimportSideEffects \"fakepkg/style.css\"\n\nprintfn \"%s\" (used \"elc\")\n{}", name, local);
        std::fs::write(tmp.join("src/App.fs"), src).unwrap();
    };
    let build = |extra: &[&str]| {
        let res = elc().arg("build").arg(&tmp).arg("--out").arg(tmp.join("dist")).args(extra).env("PATH", "").output().unwrap();
        (res.status.success(), strip_ansi(&format!("{}{}", String::from_utf8_lossy(&res.stdout), String::from_utf8_lossy(&res.stderr))))
    };
    let links = |html: &str| html.lines().filter(|l| l.contains("rel=\"stylesheet\"")).map(|l| l.trim().to_string()).collect::<Vec<_>>();
    let css_links = vec!["<link rel=\"stylesheet\" href=\"/_elc/npm/_css/fakepkg/lib/own.css\" />", "<link rel=\"stylesheet\" href=\"/_elc/npm/_css/fakepkg/style.css\" />"];

    // unbundled: the pre-bundled package is a module of its own
    app("used", false);
    let (ok, output) = build(&["--no-minify"]);
    assert!(ok, "the unbundled build failed:\n{}", output);
    assert!(std::fs::read_to_string(tmp.join("dist/App.js")).unwrap().contains("\"/_elc/npm/fakepkg.js\""), "the unbundled module imports the package's stub");
    assert!(std::fs::read_to_string(tmp.join("dist/_elc/npm/fakepkg.js")).unwrap().contains("MARK-USED"), "the unbundled build ships the pre-bundled package");
    assert_eq!(links(&std::fs::read_to_string(tmp.join("dist/index.html")).unwrap()), css_links, "the unbundled build links the stylesheets");

    // bundled, into the same directory: one module, without the package's unused export
    let (ok, output) = build(&[]);
    assert!(ok, "the build failed:\n{}", output);
    let min = std::fs::read_to_string(tmp.join("dist/App.js")).unwrap();
    assert!(min.contains("MARK-USED") && !min.contains("/_elc/"), "the package is inlined:\n{}", min);
    assert!(!min.contains("MARK-UNUSED"), "the unused export is tree-shaken:\n{}", min);
    assert!(is_minified(&min) && !min.contains("import"), "one minified module that imports nothing:\n{}", min);
    assert!(!tmp.join("dist/_elc/npm/fakepkg.js").exists() && !tmp.join("dist/_elc/chunks").exists(), "no npm modules are shipped (nor left behind)");
    // the package's own stylesheet first, then the one the F# code names (and what it imports)
    assert_eq!(links(&std::fs::read_to_string(tmp.join("dist/index.html")).unwrap()), css_links, "the stylesheets are linked in order");
    assert!(tmp.join("dist/_elc/npm/_css/fakepkg/style.css").is_file() && tmp.join("dist/_elc/npm/_css/fakepkg/lib/own.css").is_file(), "the stylesheets are copied");

    // a bare import in one of the project's own JS files stays an import
    app("used", true);
    let (ok, output) = build(&[]);
    assert!(ok, "the build with a local module failed:\n{}", output);
    let min = std::fs::read_to_string(tmp.join("dist/App.js")).unwrap();
    assert!(min.contains("\"somewhere-else\"") && min.contains("MARK-USED"), "the local module's bare import is left to the import map:\n{}", min);

    // errors point into the F# source
    app("nope", false);
    let (ok, output) = build(&[]);
    assert!(!ok && output.contains("BUNDLING FAILED") && output.contains("src/App.fs:6") && output.contains("is not exported"), "expected a missing export error:\n{}", output);
    app("used", false);
    std::fs::remove_dir_all(&pkg).unwrap();
    let (ok, output) = build(&[]);
    assert!(!ok && output.contains("PACKAGE NOT INSTALLED") && output.contains("fakepkg"), "expected a missing package error:\n{}", output);
    let _ = std::fs::remove_dir_all(&tmp);
}

/// A project without npm imports has no node_modules at all, and still builds to one minified module.
#[test]
fn build_minifies_without_node_modules() {
    let tmp = std::env::temp_dir().join(format!("elc-plain-build-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(tmp.join("src")).unwrap();
    std::fs::write(tmp.join("P.fsproj"), "<Project Sdk=\"Microsoft.NET.Sdk\"><ItemGroup><Compile Include=\"src/App.fs\" /></ItemGroup></Project>").unwrap();
    std::fs::write(tmp.join("src/App.fs"), "module App\n\nprintfn \"%d\" (List.sum [ 1; 2; 3 ])\n").unwrap();
    let res = elc().arg("build").arg(&tmp).arg("--out").arg(tmp.join("dist")).env("PATH", "").output().unwrap();
    let combined = strip_ansi(&format!("{}{}", String::from_utf8_lossy(&res.stdout), String::from_utf8_lossy(&res.stderr)));
    assert!(res.status.success(), "the build failed:\n{}", combined);
    let min = std::fs::read_to_string(tmp.join("dist/App.js")).unwrap();
    assert!(!min.contains("/_elc/") && min.lines().count() <= 2, "one minified module with the runtime inlined:\n{}", min);
    assert!(!tmp.join("dist/_elc/core.js").exists() && !tmp.join("dist/_elc/npm").exists(), "nothing else is shipped");

    // a module the bundler cannot find is reported as an elc diagnostic
    std::fs::write(tmp.join("src/App.fs"), "module App\n\nopen Fable.Core\n\n[<Import(\"x\", \"../missing.js\")>]\nlet x : string = jsNative\n\nprintfn \"%s\" x\n").unwrap();
    let res = elc().arg("build").arg(&tmp).arg("--out").arg(tmp.join("dist")).env("PATH", "").output().unwrap();
    let combined = strip_ansi(&format!("{}{}", String::from_utf8_lossy(&res.stdout), String::from_utf8_lossy(&res.stderr)));
    assert!(!res.status.success() && combined.contains("BUNDLING FAILED") && combined.contains("missing.js"), "expected a bundling error:\n{}", combined);

    // a project file that a compiled module would shadow (/App.js; app.js is the same file on macOS and Windows)
    std::fs::write(tmp.join("src/App.fs"), "module App\n\nprintfn \"%d\" 1\n").unwrap();
    std::fs::write(tmp.join("app.js"), "export const x = 1;\n").unwrap();
    for extra in [&["--no-minify"][..], &[]] {
        let res = elc().arg("build").arg(&tmp).arg("--out").arg(tmp.join("dist")).args(extra).env("PATH", "").output().unwrap();
        let combined = strip_ansi(&format!("{}{}", String::from_utf8_lossy(&res.stdout), String::from_utf8_lossy(&res.stderr)));
        assert!(!res.status.success() && combined.contains("FILE NAME COLLISION") && combined.contains("app.js"), "expected a collision error:\n{}", combined);
    }
    let _ = std::fs::remove_dir_all(&tmp);
}

/// A project spread over three `.fsproj` files (generated base <- user project <- generated entry), with several files
/// named `Page.fs` / `Layout.fs`: referenced projects are compiled first, every file gets its own module, and the
/// entry stays `/App.js`. The output runs in node when one is installed.
#[test]
fn project_references_and_shared_file_names() {
    let dir = root().join("tests/projects/refs");
    let entry = dir.join("gen/App/App.fsproj");
    let out = elc().arg("check").arg(&entry).arg("--root").arg(&dir).output().unwrap();
    let combined = strip_ansi(&format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr)));
    assert!(out.status.success(), "the project failed to compile:\n{}", combined);

    let tmp = std::env::temp_dir().join(format!("elc-refs-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let res = elc().arg("build").arg(&entry).arg("--root").arg(&dir).arg("--out").arg(&tmp).arg("--no-minify").env("PATH", "").output().unwrap();
    let combined = strip_ansi(&format!("{}{}", String::from_utf8_lossy(&res.stdout), String::from_utf8_lossy(&res.stderr)));
    assert!(res.status.success(), "the build failed:\n{}", combined);
    for module in ["App.js", "Shared.js", "gen/Base/Page.js", "src/Pages/Page.js", "src/Pages/Admin/Page.js", "src/Pages/Layout.js", "src/Pages/Admin/Layout.js"] {
        assert!(tmp.join(module).is_file(), "{} was not written:\n{}", module, combined);
    }
    let app = std::fs::read_to_string(tmp.join("App.js")).unwrap();
    assert!(app.contains("from \"/src/Pages/Page.js\";") && app.contains("from \"/src/Pages/Admin/Page.js\";"), "the entry imports the pages by path:\n{}", app);
    assert!(!tmp.join("src/Removed.js").exists(), "a commented-out Compile item is not compiled");

    let expected = std::fs::read_to_string(dir.join("expected.txt")).unwrap();
    let scripts = root().join("scripts");
    match Command::new("node").arg("--import").arg(scripts.join("register.mjs")).arg(scripts.join("run-entry.mjs")).arg("App").env("ELC_DIST", &tmp).output() {
        Ok(run) => assert_eq!(String::from_utf8_lossy(&run.stdout), expected, "stderr:\n{}", String::from_utf8_lossy(&run.stderr)),
        Err(_) => eprintln!("skipped running the output: node is not installed"),
    }

    // bundled: the same program in one module
    let res = elc().arg("build").arg(&entry).arg("--root").arg(&dir).arg("--out").arg(&tmp).env("PATH", "").output().unwrap();
    let combined = strip_ansi(&format!("{}{}", String::from_utf8_lossy(&res.stdout), String::from_utf8_lossy(&res.stderr)));
    assert!(res.status.success(), "the bundled build failed:\n{}", combined);
    assert!(!tmp.join("src/Pages/Page.js").exists(), "the unbundled modules are not left behind");
    if let Ok(run) = Command::new("node").arg(tmp.join("App.js")).output() {
        assert_eq!(String::from_utf8_lossy(&run.stdout), expected, "stderr:\n{}", String::from_utf8_lossy(&run.stderr));
    }
    let _ = std::fs::remove_dir_all(&tmp);
}

/// A NuGet package with an `elc/` folder: a model bound to the JavaScript module next to it, and an ordinary F# file
/// that is compiled ahead of the project. Both reach the page through the bundle, in either kind of build.
#[test]
fn packages_supply_models_and_sources() {
    let tmp = std::env::temp_dir().join(format!("elc-package-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let pkg = tmp.join("feed/Greeter/elc");
    let app = tmp.join("app");
    std::fs::create_dir_all(&pkg).unwrap();
    std::fs::create_dir_all(app.join("src")).unwrap();
    std::fs::write(pkg.join("Greeter.fsproj"), "<Project Sdk=\"Microsoft.NET.Sdk\"><ItemGroup><Compile Include=\"Greet.fs\" /><Compile Include=\"Helpers.fs\" /></ItemGroup></Project>").unwrap();
    std::fs::write(pkg.join("Greet.fs"), "module Greet\n\nlet hello (name: string) : string = jsNative\nlet count (names: string list) : int = jsNative\n").unwrap();
    std::fs::write(pkg.join("Greet.js"), "import { listToArray } from \"elc:runtime\";\nimport { mark } from \"./mark.js\";\nexport const Greet = { hello: name => mark + name, count: names => listToArray(names).length };\n").unwrap();
    std::fs::write(pkg.join("mark.js"), "export const mark = \"MARK-HELLO \";\n").unwrap();
    std::fs::write(pkg.join("Helpers.fs"), "module Helpers\n\nlet twice (name: string) : string = Greet.hello name + \" & \" + Greet.hello name\n").unwrap();
    let project = |refs: &str| std::fs::write(app.join("P.fsproj"), format!("<Project Sdk=\"Microsoft.NET.Sdk\"><ItemGroup><Compile Include=\"src/App.fs\" />{}</ItemGroup></Project>", refs)).unwrap();
    std::fs::write(app.join("src/App.fs"), "module App\n\nprintfn \"%s\" (Helpers.twice \"elc\")\nprintfn \"%d\" (Greet.count [ \"a\"; \"b\" ])\n").unwrap();
    let run = |args: &[&str]| {
        let res = elc().args(args).env("ELC_PACKAGE_SOURCES", tmp.join("feed")).env("PATH", "").output().unwrap();
        (res.status.code(), strip_ansi(&format!("{}{}", String::from_utf8_lossy(&res.stdout), String::from_utf8_lossy(&res.stderr))))
    };
    let (app_dir, dist) = (app.to_string_lossy().to_string(), tmp.join("dist").to_string_lossy().to_string());
    let expected = "MARK-HELLO elc & MARK-HELLO elc\n2\n";
    let scripts = root().join("scripts");

    project("<PackageReference Include=\"Greeter\" Version=\"1.0.0\" /><PackageReference Include=\"Fable.Core\" Version=\"5.2.0\" />");
    let (code, output) = run(&["check", &app_dir]);
    assert_eq!(code, Some(0), "check failed:\n{}", output);

    // unbundled: the package's module is pre-bundled next to the compiled ones and imports the one runtime
    let (code, output) = run(&["build", &app_dir, "--out", &dist, "--no-minify"]);
    assert_eq!(code, Some(0), "the unbundled build failed:\n{}", output);
    assert!(tmp.join("dist/Helpers.js").is_file(), "the package's F# file is a module of its own");
    let module = std::fs::read_to_string(tmp.join("dist/_elc/npm/_pkg/Greeter/Greet.js")).unwrap();
    assert!(module.contains("MARK-HELLO") && module.contains("\"/_elc/runtime.js\""), "the package's JavaScript is bundled around the runtime:\n{}", module);
    if let Ok(out) = Command::new("node").arg("--import").arg(scripts.join("register.mjs")).arg(scripts.join("run-entry.mjs")).arg("App").env("ELC_DIST", tmp.join("dist")).output() {
        assert_eq!(String::from_utf8_lossy(&out.stdout), expected, "stderr:\n{}", String::from_utf8_lossy(&out.stderr));
    }

    // bundled: one module
    let (code, output) = run(&["build", &app_dir, "--out", &dist]);
    assert_eq!(code, Some(0), "the build failed:\n{}", output);
    let min = std::fs::read_to_string(tmp.join("dist/App.js")).unwrap();
    assert!(min.contains("MARK-HELLO") && !min.contains("import") && !tmp.join("dist/_elc/npm").exists(), "the package is inlined:\n{}", min);
    if let Ok(out) = Command::new("node").arg(tmp.join("dist/App.js")).output() {
        assert_eq!(String::from_utf8_lossy(&out.stdout), expected, "stderr:\n{}", String::from_utf8_lossy(&out.stderr));
    }

    // a package that is not there, and one whose version is not exact
    project("<PackageReference Include=\"Feliz\" Version=\"3.3.3\" />");
    let (code, output) = run(&["check", &app_dir]);
    assert!(code == Some(2) && output.contains("`Feliz` 3.3.3") && output.contains("elc restore"), "expected a package error:\n{}", output);
    project("<PackageReference Include=\"Greeter\" Version=\"1.*\" />");
    let (code, output) = run(&["build", &app_dir, "--out", &dist]);
    assert!(code == Some(2) && output.contains("exact version"), "expected a version error:\n{}", output);
    let _ = std::fs::remove_dir_all(&tmp);
}

/// `elc restore` is the one command that fetches. Here nothing has to be: the package is a local one and a package
/// manager owns node_modules, so restore checks what is installed. An unreachable registry is an error, not a hang.
#[test]
fn restore_checks_what_a_package_manager_installed_and_reports_an_unreachable_registry() {
    let tmp = std::env::temp_dir().join(format!("elc-restore-cli-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let pkg = tmp.join("feed/Ui/elc");
    let app = tmp.join("app");
    std::fs::create_dir_all(&pkg).unwrap();
    std::fs::create_dir_all(app.join("src")).unwrap();
    std::fs::write(pkg.join("Ui.fsproj"), "<Project><PropertyGroup><NpmDependencies><NpmPackage Name=\"fakepkg\" Version=\"gte 2.0.0 lt 3.0.0\" /></NpmDependencies></PropertyGroup><ItemGroup><Compile Include=\"Ui.fs\" /></ItemGroup></Project>").unwrap();
    std::fs::write(pkg.join("Ui.fs"), "module Ui\n\nlet name : string = jsNative\n").unwrap();
    std::fs::write(pkg.join("Ui.js"), "import { name } from \"fakepkg\";\nexport const Ui = { name };\n").unwrap();
    let project = |refs: &str| std::fs::write(app.join("P.fsproj"), format!("<Project Sdk=\"Microsoft.NET.Sdk\"><ItemGroup><Compile Include=\"src/App.fs\" />{}</ItemGroup></Project>", refs)).unwrap();
    std::fs::write(app.join("src/App.fs"), "module App\n\nprintfn \"%s\" Ui.name\n").unwrap();
    std::fs::write(app.join("package-lock.json"), "{}").unwrap();
    let run = |command: &str, extra: &[&str]| {
        let res = elc().arg(command).arg(&app).args(extra).env("ELC_PACKAGE_SOURCES", tmp.join("feed")).env("ELC_PACKAGES", tmp.join("cache")).env("ELC_NUGET_URL", "http://127.0.0.1:1").env("ELC_NPM_URL", "http://127.0.0.1:1").env("PATH", "").output().unwrap();
        (res.status.code(), strip_ansi(&format!("{}{}", String::from_utf8_lossy(&res.stdout), String::from_utf8_lossy(&res.stderr))))
    };

    project("<PackageReference Include=\"Ui\" Version=\"1.0.0\" />");
    let (code, output) = run("restore", &[]);
    assert!(code == Some(1) && output.contains("NPM PACKAGE NOT INSTALLED") && output.contains("npm install \"fakepkg@>=2.0.0 <3.0.0\""), "expected a missing npm package:\n{}", output);
    // the build says the same thing in its own words, and points at restore
    let (code, output) = run("build", &["--out", &tmp.join("dist").to_string_lossy()]);
    assert!(code == Some(1) && output.contains("NPM PACKAGE") && output.contains("elc restore"), "expected the build to point at restore:\n{}", output);

    let npm = app.join("node_modules/fakepkg");
    std::fs::create_dir_all(&npm).unwrap();
    std::fs::write(npm.join("package.json"), "{ \"name\": \"fakepkg\", \"version\": \"2.4.0\", \"type\": \"module\", \"main\": \"index.js\" }").unwrap();
    std::fs::write(npm.join("index.js"), "export const name = \"MARK-FAKEPKG\";\n").unwrap();
    let (code, output) = run("restore", &[]);
    assert!(code == Some(0) && output.contains("1 NuGet package") && output.contains("npm packages are npm's"), "expected a restore with nothing to do:\n{}", output);
    assert!(!app.join("elc.lock.json").exists(), "a local package and a package manager's npm packages leave nothing to lock");
    let (code, output) = run("build", &["--out", &tmp.join("dist").to_string_lossy()]);
    assert_eq!(code, Some(0), "the build failed:\n{}", output);
    assert!(std::fs::read_to_string(tmp.join("dist/App.js")).unwrap().contains("MARK-FAKEPKG"), "the package's npm import is bundled");

    // a package that has to be downloaded, and no registry to download it from
    project("<PackageReference Include=\"Ui\" Version=\"1.0.0\" /><PackageReference Include=\"Elsewhere\" Version=\"1.0.0\" />");
    let (code, output) = run("restore", &[]);
    assert!(code == Some(1) && output.contains("DOWNLOAD FAILED") && output.contains("`Elsewhere` 1.0.0"), "expected a download error:\n{}", output);
    let _ = std::fs::remove_dir_all(&tmp);
}
