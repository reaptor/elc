//! Dev server: static files, compiled modules, Server-Sent Events, file watching and incremental rebuilds.
use crate::assets;
use crate::diag::{self, SourceFile};
use crate::driver::Driver;
use crate::project;
use notify::{RecursiveMode, Watcher};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

struct State {
    version: u64,
    ok: bool,
    modules: HashMap<String, String>,
    status: Value,
    entry: String,
    root: PathBuf,
    clients: Vec<TcpStream>,
    types_hash: Option<u64>,
    /// per module: (hash of served JS, URL version) of the last successful build
    mod_vers: HashMap<String, (u64, String)>,
    /// Pre-bundled npm packages served as /_elc/npm/ (src/deps.rs), their cache hash and stylesheets.
    deps_dir: Option<PathBuf>,
    deps_hash: Option<u64>,
    deps_css: Vec<String>,
}

type Shared = Arc<Mutex<State>>;

fn ignore_path(p: &Path) -> bool {
    p.components().any(|c| {
        let s = c.as_os_str().to_string_lossy();
        matches!(&*s, "node_modules" | "bin" | "obj" | "dist" | ".git" | ".elc" | "target")
    })
}

fn hash_str(s: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    s.hash(&mut h);
    h.finish()
}

fn rebuild(driver: &mut Driver, dir: &Path, shared: &Shared, first: bool, reload: bool) {
    let t0 = Instant::now();
    let proj = match project::load(dir) {
        Ok(p) => p,
        Err(e) => {
            let mut st = shared.lock().unwrap();
            st.version += 1;
            st.ok = false;
            st.status = json!({"type": "error", "version": st.version, "diagnostics": [{
                "file": "", "line": 0, "col": 0, "endLine": 0, "endCol": 0, "code": "project", "severity": "error",
                "title": "PROJECT PROBLEM", "message": e.clone(), "rendered": e }]});
            eprintln!("\x1b[31merror:\x1b[0m {}", e);
            broadcast(&mut st);
            return;
        }
    };
    let read_errors = driver.set_files(&proj.files, &proj.root);
    let res = driver.build();
    let elapsed = t0.elapsed();
    // collect diagnostics
    let mut all: Vec<Value> = Vec::new();
    for e in &read_errors {
        all.push(json!({"file": "", "line": 0, "col": 0, "endLine": 0, "endCol": 0, "code": "io", "severity": "error", "title": "FILE PROBLEM", "message": e, "rendered": e}));
    }
    for (f, o) in driver.files.iter().zip(res.outputs.iter()) {
        for d in &o.diags {
            let sf = SourceFile { path: &f.display, text: &f.text, index: f.line_index() };
            all.push(diag::to_json(d, Some(&sf)));
        }
    }
    let mut text = driver.render_all(&res, true);
    // problems of the project as a whole: a file that clashes with a compiled module, then the npm packages
    // (and React, for Feliz/Elmish), which are pre-bundled with Rolldown and cached until they change
    let mut deps: Option<crate::deps::DepsOut> = None;
    let mut extra: Vec<(Option<usize>, diag::Diagnostic)> = Vec::new();
    if res.ok && read_errors.is_empty() {
        extra = driver.output_collisions(&proj.root);
        let reqs = Driver::npm_requirements(&res);
        if extra.is_empty() && !reqs.is_empty() {
            let t1 = Instant::now();
            match crate::deps::ensure(&proj.root, &reqs, crate::deps::Mode::Dev) {
                Ok(o) => {
                    if o.bundled {
                        eprintln!("\x1b[36m⬢\x1b[0m bundled npm packages with Rolldown in {:.0}ms", t1.elapsed().as_secs_f64() * 1000.0);
                    }
                    deps = Some(o);
                }
                Err(errs) => extra = driver.deps_diagnostics(&errs),
            }
        }
    }
    for (fi, d) in &extra {
        match fi.and_then(|i| driver.files.get(i)) {
            Some(f) => {
                let sf = SourceFile { path: &f.display, text: &f.text, index: f.line_index() };
                all.push(diag::to_json(d, Some(&sf)));
            }
            None => all.push(diag::to_json(d, None)),
        }
    }
    text.push_str(&driver.render_deps(&extra, true));
    let deps_failed = extra.len();
    let mut st = shared.lock().unwrap();
    st.version += 1;
    st.root = proj.root.clone();
    st.entry = driver.files.last().map(|f| f.stem.clone()).unwrap_or_default();
    let ok = res.ok && read_errors.is_empty() && deps_failed == 0;
    st.ok = ok;
    // new npm bundle: the page must reload (hot-swapping modules across two React instances would break)
    let deps_hash = deps.as_ref().map(|d| d.hash);
    let reload = reload || (ok && !first && deps_hash != st.deps_hash);
    if ok {
        st.deps_hash = deps_hash;
        st.deps_css = deps.as_ref().map(|d| d.css.clone()).unwrap_or_default();
        st.deps_dir = deps.map(|d| d.dir);
    }
    if ok {
        // give every module a version and point imports at the versioned URLs (like a dev bundler),
        // so a hot update re-executes exactly the modules that changed (and their importers).
        // A module whose code is unchanged keeps its URL; a changed one always gets a URL the browser has
        // not seen (content hash + build number), because the browser's module map would otherwise skip
        // re-executing a module that reverts to an earlier version.
        let build = st.version;
        let mut vers: HashMap<String, String> = HashMap::new();
        let mut new_vers: HashMap<String, (u64, String)> = HashMap::new();
        st.modules.clear();
        for (f, o) in driver.files.iter().zip(res.outputs.iter()) {
            if let Some(js) = &o.js {
                let mut js = js.clone();
                for (stem, v) in &vers {
                    js = js.replace(&format!(" from \"/{}.js\";\n", stem), &format!(" from \"/{}.js?v={}\";\n", stem, v));
                }
                let h = hash_str(&js);
                let ver = match st.mod_vers.get(&f.stem) {
                    Some((ph, pv)) if *ph == h => pv.clone(),
                    _ => format!("{:x}-{}", h, build),
                };
                vers.insert(f.stem.clone(), ver.clone());
                new_vers.insert(f.stem.clone(), (h, ver));
                st.modules.insert(f.stem.clone(), js);
            }
        }
        st.mod_vers = new_vers;
        let hot = !reload && st.types_hash == Some(res.types_hash);
        st.types_hash = Some(res.types_hash);
        let entry_url = format!("/{}.js?v={}", st.entry, vers.get(&st.entry).cloned().unwrap_or_default());
        st.status = json!({"type": "ok", "version": st.version, "entryUrl": entry_url, "hot": hot, "reload": reload, "warnings": all});
    } else {
        st.status = json!({"type": "error", "version": st.version, "diagnostics": all});
    }
    drop(st);
    if !text.is_empty() {
        print!("{}", text);
    }
    if ok {
        eprintln!(
            "\x1b[32m✓\x1b[0m compiled {} file{} in {:.1}ms{}",
            driver.files.len(),
            if driver.files.len() == 1 { "" } else { "s" },
            elapsed.as_secs_f64() * 1000.0,
            if res.warnings > 0 { format!(" ({} warning{})", res.warnings, if res.warnings == 1 { "" } else { "s" }) } else { String::new() }
        );
    } else {
        let n = (res.errors + deps_failed + read_errors.len()).max(1);
        eprintln!("\x1b[31m✗\x1b[0m {} error{} ({:.1}ms) — fix them and save; the browser updates automatically", n, if n == 1 { "" } else { "s" }, elapsed.as_secs_f64() * 1000.0);
    }
    let mut st = shared.lock().unwrap();
    if !first {
        broadcast(&mut st);
    }
}

fn broadcast(st: &mut State) {
    let msg = format!("data: {}\n\n", st.status);
    st.clients.retain_mut(|c| c.write_all(msg.as_bytes()).and_then(|_| c.flush()).is_ok());
}

fn respond(stream: &mut TcpStream, code: &str, ctype: &str, body: &[u8]) {
    let head = format!(
        "HTTP/1.1 {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nAccess-Control-Allow-Origin: *\r\nConnection: close\r\n\r\n",
        code,
        ctype,
        body.len()
    );
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(body);
    let _ = stream.flush();
}

fn content_type(path: &str) -> &'static str {
    match path.rsplit('.').next().unwrap_or("") {
        "html" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" => "application/json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "ico" => "image/x-icon",
        "woff2" => "font/woff2",
        "woff" => "font/woff",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "map" => "application/json",
        "txt" => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

fn inject_dev(html: &str, version: u64, css: &[String]) -> String {
    let html = &assets::inject_css_links(html, css);
    let snippet = format!(
        "<script>window.__elc_version={};</script>\n<script type=\"module\" src=\"/_elc/client.js\"></script>",
        version
    );
    if let Some(i) = html.find("</head>") {
        format!("{}{}\n{}", &html[..i], snippet, &html[i..])
    } else if let Some(i) = html.find("<body") {
        format!("{}{}\n{}", &html[..i], snippet, &html[i..])
    } else {
        format!("{}\n{}", snippet, html)
    }
}

fn handle(mut stream: TcpStream, shared: Shared) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let mut line = String::new();
    if reader.read_line(&mut line).is_err() {
        return;
    }
    let mut parts = line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let target = parts.next().unwrap_or("/").to_string();
    // drain headers
    loop {
        let mut h = String::new();
        match reader.read_line(&mut h) {
            Ok(0) | Err(_) => break,
            Ok(_) => {
                if h == "\r\n" || h == "\n" {
                    break;
                }
            }
        }
    }
    if method != "GET" && method != "HEAD" {
        respond(&mut stream, "405 Method Not Allowed", "text/plain", b"method not allowed");
        return;
    }
    let path = target.split('?').next().unwrap_or("/");
    let path = urlencoding_decode(path);
    let st = shared.lock().unwrap();
    if path == "/_elc/events" {
        let head = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-cache\r\nConnection: keep-alive\r\nAccess-Control-Allow-Origin: *\r\n\r\n";
        let _ = stream.write_all(head.as_bytes());
        let first = format!("data: {}\n\n", st.status);
        let _ = stream.write_all(first.as_bytes());
        let _ = stream.flush();
        let _ = stream.set_read_timeout(None);
        let mut st = st;
        st.clients.push(stream);
        return;
    }
    if path == "/_elc/status" {
        let body = st.status.to_string();
        drop(st);
        respond(&mut stream, "200 OK", "application/json", body.as_bytes());
        return;
    }
    if let Some(rel) = path.strip_prefix("/_elc/npm/") {
        let dir = st.deps_dir.clone();
        drop(st);
        let file = dir.filter(|_| !rel.split('/').any(|s| s == ".." || s.is_empty())).map(|d| d.join(rel));
        match file.and_then(|f| std::fs::read(f).ok()) {
            Some(bytes) => respond(&mut stream, "200 OK", content_type(rel), &bytes),
            None => respond(&mut stream, "404 Not Found", "text/plain", b"npm module not found (see the elc terminal for errors)"),
        }
        return;
    }
    if let Some(name) = path.strip_prefix("/_elc/") {
        drop(st);
        match assets::RUNTIME_FILES.iter().find(|(n, _)| *n == name) {
            Some((_, text)) => respond(&mut stream, "200 OK", "text/javascript; charset=utf-8", text.as_bytes()),
            None => respond(&mut stream, "404 Not Found", "text/plain", b"not found"),
        }
        return;
    }
    // compiled modules are served from the root: /<Module>.js
    if let Some(js) = path.strip_prefix('/').and_then(|name| name.strip_suffix(".js")).and_then(|stem| st.modules.get(stem)) {
        let js = js.clone();
        drop(st);
        respond(&mut stream, "200 OK", "text/javascript; charset=utf-8", js.as_bytes());
        return;
    }
    // index & static files from the project root
    let root = st.root.clone();
    let version = st.version;
    let entry = st.entry.clone();
    let css = st.deps_css.clone();
    drop(st);
    let rel = path.trim_start_matches('/');
    if rel.is_empty() || rel == "index.html" {
        let html = std::fs::read_to_string(root.join("index.html")).unwrap_or_else(|_| assets::default_index_html(&entry, false));
        let html = inject_dev(&html, version, &css);
        respond(&mut stream, "200 OK", "text/html; charset=utf-8", html.as_bytes());
        return;
    }
    if rel.contains("..") {
        respond(&mut stream, "403 Forbidden", "text/plain", b"forbidden");
        return;
    }
    let candidates = [root.join(rel), root.join("public").join(rel)];
    for p in candidates {
        if p.is_file() && !ignore_path(p.strip_prefix(&root).unwrap_or(&p)) {
            if let Ok(bytes) = std::fs::read(&p) {
                respond(&mut stream, "200 OK", content_type(rel), &bytes);
                return;
            }
        }
    }
    respond(&mut stream, "404 Not Found", "text/plain", b"not found");
}

fn urlencoding_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() + 0 && i + 2 <= b.len() - 1 {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

pub fn run(dir: PathBuf, port: u16) {
    let dir = if dir.is_file() { dir.parent().unwrap().to_path_buf() } else { dir };
    let shared: Shared = Arc::new(Mutex::new(State {
        version: 0,
        ok: false,
        modules: HashMap::new(),
        status: json!({"type": "error", "version": 0, "diagnostics": []}),
        entry: String::new(),
        root: dir.clone(),
        clients: Vec::new(),
        types_hash: None,
        mod_vers: HashMap::new(),
        deps_dir: None,
        deps_hash: None,
        deps_css: Vec::new(),
    }));
    let mut driver = Driver::new();
    rebuild(&mut driver, &dir, &shared, true, false);
    let listener = match TcpListener::bind(("127.0.0.1", port)) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("cannot listen on port {}: {}", port, e);
            std::process::exit(1);
        }
    };
    eprintln!("\n  elc dev server running at \x1b[36mhttp://localhost:{}/\x1b[0m  (watching {})\n", port, dir.display());
    // keep-alive pings
    {
        let shared = shared.clone();
        std::thread::spawn(move || loop {
            std::thread::sleep(Duration::from_secs(15));
            let mut st = shared.lock().unwrap();
            st.clients.retain_mut(|c| c.write_all(b": keepalive\n\n").and_then(|_| c.flush()).is_ok());
        });
    }
    // watcher + rebuild loop
    {
        let shared = shared.clone();
        let dir2 = dir.clone();
        std::thread::spawn(move || {
            let (tx, rx) = mpsc::channel();
            let mut watcher = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
                let _ = tx.send(res);
            })
            .expect("cannot create file watcher");
            watcher.watch(&dir2, RecursiveMode::Recursive).expect("cannot watch project directory");
            loop {
                let Ok(first) = rx.recv() else { break };
                let mut code = false;
                let mut reload = false;
                let mut check = |r: notify::Result<notify::Event>| {
                    if let Ok(ev) = r {
                        if matches!(ev.kind, notify::EventKind::Access(_)) {
                            return;
                        }
                        for p in &ev.paths {
                            if ignore_path(p.strip_prefix(&dir2).unwrap_or(p)) {
                                continue;
                            }
                            let fname = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                            if matches!(fname.as_str(), "package.json" | "package-lock.json" | "bun.lock" | "bun.lockb" | "yarn.lock" | "pnpm-lock.yaml") {
                                // npm dependencies changed: re-check them (a new bundle reloads the page)
                                code = true;
                                continue;
                            }
                            let ext = p.extension().map(|e| e.to_string_lossy().to_string()).unwrap_or_default();
                            match ext.as_str() {
                                "fs" => code = true,
                                "fsproj" | "html" => {
                                    code = true;
                                    reload = true;
                                }
                                "js" => {
                                    reload = true;
                                    // named like a compiled module (/<Module>.js): the build reports or clears the collision
                                    let stem = p.file_stem().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default();
                                    code |= driver.files.iter().any(|f| f.stem.to_lowercase() == stem);
                                }
                                "css" | "mjs" | "json" | "svg" | "png" | "jpg" | "jpeg" | "gif" | "ico" | "woff2" => reload = true,
                                _ => {}
                            }
                        }
                    }
                };
                check(first);
                // debounce: collect further events for a few ms
                while let Ok(more) = rx.recv_timeout(Duration::from_millis(12)) {
                    check(more);
                }
                if code {
                    rebuild(&mut driver, &dir2, &shared, false, reload);
                } else if reload {
                    let mut st = shared.lock().unwrap();
                    st.version += 1;
                    let v = st.version;
                    if let Some(o) = st.status.as_object_mut() {
                        o.insert("version".into(), json!(v));
                        o.insert("reload".into(), json!(true));
                    }
                    eprintln!("\x1b[36m↻\x1b[0m static file changed — reloading the page");
                    broadcast(&mut st);
                }
            }
        });
    }
    for stream in listener.incoming() {
        if let Ok(s) = stream {
            let shared = shared.clone();
            std::thread::spawn(move || handle(s, shared));
        }
    }
}
