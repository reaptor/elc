// The AST and environments keep spans, attributes and names that tooling (and future passes) read.
#![allow(dead_code)]

#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

mod assets;
mod ast;
mod bench;
mod check;
mod codegen;
mod diag;
mod driver;
mod lexer;
mod parser;
mod project;
mod server;
mod span;

use std::path::PathBuf;
use std::time::Instant;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let cmd = args.get(1).map(|s| s.as_str()).unwrap_or("");
    match cmd {
        "check" => {
            let dir = PathBuf::from(args.get(2).map(|s| s.as_str()).unwrap_or("."));
            let proj = match project::load(&dir) {
                Ok(p) => p,
                Err(e) => {
                    eprintln!("error: {}", e);
                    std::process::exit(2);
                }
            };
            let t0 = Instant::now();
            let mut d = driver::Driver::new();
            let t_models = t0.elapsed();
            d.set_files(&proj.files, &proj.root);
            let t1 = Instant::now();
            let res = d.build();
            let t_build = t1.elapsed();
            print!("{}", d.render_all(&res, true));
            eprintln!(
                "{} error(s), {} warning(s); models {:?}, build {:?}",
                res.errors, res.warnings, t_models, t_build
            );
            if !res.ok {
                std::process::exit(1);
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
            std::fs::write(dir.join(".gitignore"), "bin/\nobj/\ndist/\nnode_modules/\n").unwrap();
            eprintln!("created {}\n\n  cd {}\n  elc dev\n", dir.display(), dir.display());
        }
        "bench" => {
            let num = |flag: &str, d: usize| args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1)).and_then(|s| s.parse().ok()).unwrap_or(d);
            bench::run(num("--files", 50), num("--fns", 20));
        }
        "dev" => {
            let dir = PathBuf::from(args.get(2).filter(|a| !a.starts_with("--")).map(|s| s.as_str()).unwrap_or("."));
            let port: u16 = args.iter().position(|a| a == "--port").and_then(|i| args.get(i + 1)).and_then(|s| s.parse().ok()).unwrap_or(3000);
            server::run(dir, port);
        }
        "build" => {
            let dir = PathBuf::from(args.get(2).map(|s| s.as_str()).unwrap_or("."));
            let out = PathBuf::from(args.iter().position(|a| a == "--out").and_then(|i| args.get(i + 1)).map(|s| s.as_str()).unwrap_or("dist"));
            let proj = match project::load(&dir) {
                Ok(p) => p,
                Err(e) => {
                    eprintln!("error: {}", e);
                    std::process::exit(2);
                }
            };
            let mut d = driver::Driver::new();
            d.set_files(&proj.files, &proj.root);
            let res = d.build();
            print!("{}", d.render_all(&res, true));
            if !res.ok {
                eprintln!("{} error(s); nothing written", res.errors);
                std::process::exit(1);
            }
            std::fs::create_dir_all(out.join("m")).unwrap();
            std::fs::create_dir_all(out.join("_elc")).unwrap();
            for (f, o) in d.files.iter().zip(res.outputs.iter()) {
                std::fs::write(out.join("m").join(format!("{}.js", f.stem)), o.js.as_ref().unwrap()).unwrap();
            }
            for (name, text) in assets::RUNTIME_FILES {
                std::fs::write(out.join("_elc").join(name), text).unwrap();
            }
            copy_static(&proj.root, &proj.root, &out);
            let entry = d.files.last().map(|f| f.stem.clone()).unwrap_or_default();
            let user_index = proj.root.join("index.html");
            let html = std::fs::read_to_string(&user_index).unwrap_or_else(|_| assets::default_index_html(&entry, false));
            std::fs::write(out.join("index.html"), html).unwrap();
            eprintln!("wrote {} file(s) to {}", d.files.len(), out.display());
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
                "elc — a fast F# (subset) to JavaScript compiler\n\nusage:\n  elc new <dir>                 create a project\n  elc dev [dir] [--port N]      dev server with live error overlay and hot update\n  elc build [dir] [--out dist]  compile to static files\n  elc check <dir|file.fs>       type-check only\n  elc bench [--files N --fns M] benchmark the compiler on a synthetic project"
            );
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
            if matches!(ext.as_str(), "fs" | "fsproj" | "fsx") || name.starts_with('.') || name == "index.html" {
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
