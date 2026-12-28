#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

use elc::project::ProjectSpec;
use elc::{assets, bench, deps, diag, driver, parser, project, restore, server, span};

use std::path::PathBuf;
use std::time::Instant;

/// `[dir|file.fsproj|file.fs] [--root dir]`: what to compile and, when the entry project is not at the web root, where that is.
fn project_spec(args: &[String]) -> ProjectSpec {
    let entry = PathBuf::from(args.get(2).filter(|a| !a.starts_with("--")).map(|s| s.as_str()).unwrap_or("."));
    let root = args.iter().position(|a| a == "--root").and_then(|i| args.get(i + 1)).map(PathBuf::from);
    ProjectSpec { entry, root, package_sources: Vec::new() }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let cmd = args.get(1).map(|s| s.as_str()).unwrap_or("");
    match cmd {
        "check" => {
            let proj = match project::load_spec(&project_spec(&args)) {
                Ok(p) => p,
                Err(e) => {
                    eprintln!("error: {}", e);
                    std::process::exit(2);
                }
            };
            let t0 = Instant::now();
            let mut d = driver::Driver::new();
            let t_models = t0.elapsed();
            let read_errors = d.set_project(&proj);
            let t1 = Instant::now();
            let res = d.build();
            let t_build = t1.elapsed();
            print!("{}", d.render_all(&res, true));
            eprintln!(
                "{} error(s), {} warning(s); models {:?}, build {:?}",
                res.errors, res.warnings, t_models, t_build
            );
            for e in &read_errors {
                eprintln!("error: {}", e);
            }
            if !res.ok || !read_errors.is_empty() {
                std::process::exit(1);
            }
        }
        "restore" => {
            let http = restore::Http::new();
            match restore::restore(&project_spec(&args), &restore::Options::new(&http)) {
                Ok(report) => eprint!("{}", report.summary()),
                Err(errors) => {
                    for e in &errors {
                        print!("{}", e.render(true));
                    }
                    eprintln!("{} error(s); the project is not restored", errors.len());
                    std::process::exit(1);
                }
            }
        }
        "new" => {
            let Some(name) = args.get(2) else {
                eprintln!("usage: elc new <directory>");
                std::process::exit(2);
            };
            let dir = PathBuf::from(name);
            if dir.exists() && std::fs::read_dir(&dir).map(|mut d| d.next().is_some()).unwrap_or(false) {
                eprintln!("error: {} already exists and is not empty", dir.display());
                std::process::exit(1);
            }
            let proj_name = dir.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "App".into());
            std::fs::create_dir_all(dir.join("src")).unwrap();
            std::fs::write(dir.join(format!("{}.fsproj", proj_name)), assets::template_fsproj()).unwrap();
            std::fs::write(dir.join("src/App.fs"), assets::TEMPLATE_APP).unwrap();
            std::fs::write(dir.join("index.html"), assets::TEMPLATE_INDEX.replace("<title>Counter</title>", &format!("<title>{}</title>", proj_name))).unwrap();
            std::fs::write(dir.join("package.json"), assets::template_package_json(&proj_name)).unwrap();
            std::fs::write(dir.join(".gitignore"), "bin/\nobj/\ndist/\nnode_modules/\n.elc/\n").unwrap();
            eprintln!("created {}\n\n  cd {}\n  elc restore\n  elc dev\n", dir.display(), dir.display());
        }
        "bench" => {
            let num = |flag: &str, d: usize| args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1)).and_then(|s| s.parse().ok()).unwrap_or(d);
            bench::run(num("--files", 50), num("--fns", 20));
        }
        "dev" => {
            let port: u16 = args.iter().position(|a| a == "--port").and_then(|i| args.get(i + 1)).and_then(|s| s.parse().ok()).unwrap_or(3000);
            server::run(project_spec(&args), port);
        }
        "build" => {
            let out = PathBuf::from(args.iter().position(|a| a == "--out").and_then(|i| args.get(i + 1)).map(|s| s.as_str()).unwrap_or("dist"));
            let minify = !args.iter().any(|a| a == "--no-minify");
            let proj = match project::load_spec(&project_spec(&args)) {
                Ok(p) => p,
                Err(e) => {
                    eprintln!("error: {}", e);
                    std::process::exit(2);
                }
            };
            let mut d = driver::Driver::new();
            let read_errors = d.set_project(&proj);
            let res = d.build();
            print!("{}", d.render_all(&res, true));
            for e in &read_errors {
                eprintln!("error: {}", e);
            }
            if !res.ok || !read_errors.is_empty() {
                eprintln!("{} error(s); nothing written", res.errors + read_errors.len());
                std::process::exit(1);
            }
            let clashes = d.output_collisions(&proj.root);
            if !clashes.is_empty() {
                print!("{}", d.render_deps(&clashes, true));
                eprintln!("{} error(s); nothing written", clashes.len());
                std::process::exit(1);
            }
            // npm packages and the packages' JavaScript: bundled into the app's module below; the unbundled build
            // pre-bundles them with Rolldown instead, as the dev server does
            let reqs = d.npm_requirements(&res);
            let deps = if reqs.is_empty() || minify {
                None
            } else {
                match deps::ensure(&proj.root, &reqs, deps::Mode::Prod) {
                    Ok(o) => Some(o),
                    Err(errs) => {
                        let ds = d.deps_diagnostics(&errs);
                        print!("{}", d.render_deps(&ds, true));
                        eprintln!("{} error(s); nothing written", ds.len());
                        std::process::exit(1);
                    }
                }
            };
            let entry = d.files.last().map(|f| f.id.clone()).unwrap_or_default();
            // the compiled modules, the elc runtime and the npm packages become one minified module, bundled with Rolldown
            let app = if minify && !d.files.is_empty() {
                let modules: Vec<(&str, &str)> = d.files.iter().zip(res.outputs.iter()).map(|(f, o)| (f.id.as_str(), o.js.as_deref().unwrap())).collect();
                match deps::bundle_app(&proj.root, &modules, &entry, &reqs) {
                    Ok(a) => Some(a),
                    Err(errs) => {
                        let ds = d.deps_diagnostics(&errs);
                        print!("{}", d.render_deps(&ds, true));
                        eprintln!("{} error(s); nothing written", ds.len());
                        std::process::exit(1);
                    }
                }
            } else {
                None
            };
            // the modules and the runtime files are elc's own output: drop what an earlier build (of either kind) left there
            for f in &d.files {
                let _ = std::fs::remove_file(out.join(format!("{}.js", f.id)));
            }
            let _ = std::fs::remove_dir_all(out.join("_elc").join("chunks"));
            let npm_out = out.join("_elc").join("npm");
            let _ = std::fs::remove_dir_all(&npm_out);
            for (name, _) in assets::RUNTIME_FILES {
                let _ = std::fs::remove_file(out.join("_elc").join(name));
            }
            std::fs::create_dir_all(&out).unwrap();
            match &app {
                Some(a) => copy_dir(&a.dir, &out),
                None => {
                    std::fs::create_dir_all(out.join("_elc")).unwrap();
                    for (f, o) in d.files.iter().zip(res.outputs.iter()) {
                        let dest = out.join(format!("{}.js", f.id));
                        std::fs::create_dir_all(dest.parent().unwrap()).unwrap();
                        std::fs::write(dest, o.js.as_ref().unwrap()).unwrap();
                    }
                    for (name, text) in assets::RUNTIME_FILES {
                        std::fs::write(out.join("_elc").join(name), text).unwrap();
                    }
                }
            }
            copy_static(&proj.root, &proj.root, &out);
            if let Some(dep) = &deps {
                copy_dir(&dep.dir, &npm_out);
            }
            let user_index = proj.root.join("index.html");
            let html = std::fs::read_to_string(&user_index).unwrap_or_else(|_| assets::default_index_html(&entry, false));
            let css = app.as_ref().map(|a| &a.css).or(deps.as_ref().map(|dp| &dp.css));
            let html = assets::inject_css_links(&html, css.map_or(&[][..], |c| &c[..]));
            std::fs::write(out.join("index.html"), html).unwrap();
            match &app {
                Some(a) => eprintln!("wrote {} module(s) as {}.js ({:.1} kB, minified) to {}", d.files.len(), entry, a.bytes as f64 / 1000.0, out.display()),
                None => eprintln!("wrote {} file(s) to {}", d.files.len(), out.display()),
            }
        }
        "parse" => {
            let src = std::fs::read_to_string(&args[2]).unwrap();
            let (file, diags) = parser::parse_file(&src);
            let idx = span::LineIndex::new(&src);
            for d in &diags {
                let sf = diag::SourceFile { path: &args[2], text: &src, index: &idx };
                eprintln!("{}", diag::render_terminal(d, Some(&sf), true));
            }
            if std::env::var("DUMP").is_ok() {
                println!("{:#?}", file);
            }
            println!("{} decls, {} nodes, {} diagnostics", file.decls.len(), file.node_count, diags.len());
        }
        _ => {
            eprintln!(
                "elc — a fast F# (subset) to JavaScript compiler\n\nusage:\n  elc new <dir>                 create a project\n  elc restore [dir]             fetch the project's NuGet packages and the npm packages they need\n  elc dev [dir] [--port N]      dev server with live error overlay and hot update\n  elc build [dir] [--out dist]  compile to static files, bundled and minified (--no-minify: one file per module)\n  elc check <dir|file.fs>       type-check only\n  elc bench [--files N --fns M] benchmark the compiler on a synthetic project"
            );
        }
    }
}

/// Copy a directory tree (the npm bundle, the app bundle) without its bookkeeping files.
fn copy_dir(src: &std::path::Path, dest: &std::path::Path) {
    let Ok(rd) = std::fs::read_dir(src) else { return };
    let _ = std::fs::create_dir_all(dest);
    for e in rd.flatten() {
        let p = e.path();
        let name = e.file_name().to_string_lossy().to_string();
        if p.is_dir() {
            copy_dir(&p, &dest.join(&name));
        } else if !matches!(name.as_str(), ".done" | "css-links.json") {
            let _ = std::fs::copy(&p, dest.join(&name));
        }
    }
}

/// Copy non-source project files (html, css, images, local JS modules) into the output directory.
fn copy_static(root: &std::path::Path, dir: &std::path::Path, out: &std::path::Path) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        let name = e.file_name().to_string_lossy().to_string();
        if p.is_dir() {
            if matches!(name.as_str(), "bin" | "obj" | "dist" | "node_modules" | ".git" | ".elc" | "target") || p.starts_with(out) {
                continue;
            }
            copy_static(root, &p, out);
        } else {
            let ext = p.extension().map(|x| x.to_string_lossy().to_string()).unwrap_or_default();
            let npm_file = name == "package.json" || name == restore::LOCK_FILE || restore::PACKAGE_MANAGER_LOCKS.iter().any(|(f, _)| *f == name);
            if matches!(ext.as_str(), "fs" | "fsproj" | "fsx") || name.starts_with('.') || name == "index.html" || npm_file {
                continue;
            }
            let rel = p.strip_prefix(root).unwrap_or(&p);
            let dest = out.join(rel);
            if let Some(parent) = dest.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let _ = std::fs::copy(&p, &dest);
        }
    }
}
