//! Dev server: static files, compiled modules, Server-Sent Events, file watching and incremental rebuilds.
use crate::assets;
use crate::diag::{self, DiagView};
use crate::driver::Driver;
use crate::project::{self, ProjectSpec};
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
    spa_fallback: bool,
}

type Shared = Arc<Mutex<State>>;

/// How to run the dev server. `DevConfig::new(spec, port)` is `elc dev`; a tool that generates part of the project
/// (file-based routes, say) hooks into the build loop instead of running a second watcher.
pub struct DevConfig {
    pub project: ProjectSpec,
    /// 0 = any free port (reported to `on_ready`).
    pub port: u16,
    /// Serve index.html for unknown paths without a file extension, so a path-routed app survives a reload.
    pub spa_fallback: bool,
    /// Directories (relative to the root) whose changes are not a reason to build or reload: what `pre_build` writes.
    pub watch_ignore: Vec<PathBuf>,
    /// File names that trigger a build although they are not F# (inputs of `pre_build`, e.g. `route.json`).
    pub rebuild_on: Vec<String>,
    pub hooks: Hooks,
}

impl DevConfig {
    pub fn new(project: ProjectSpec, port: u16) -> DevConfig {
        DevConfig { project, port, spa_fallback: false, watch_ignore: Vec::new(), rebuild_on: Vec::new(), hooks: Hooks::default() }
    }
}

#[derive(Default)]
pub struct Hooks {
    /// Runs before the project is loaded, on every build. An error is shown like a compile error (terminal and
    /// browser overlay) and the build is skipped.
    pub pre_build: Option<Box<dyn FnMut(&PreBuild) -> Result<(), Vec<HookError>> + Send>>,
    /// Runs after every build, successful or not.
    pub post_build: Option<Box<dyn FnMut(&BuildReport) + Send>>,
    /// Runs once, when the server is listening and the first build is done. Replaces elc's own banner.
    pub on_ready: Option<Box<dyn FnOnce(&ServerInfo) + Send>>,
}

pub struct PreBuild<'a> {
    /// The build that happens before the server starts listening.
    pub first: bool,
    /// The files whose change triggered this build (empty for the first one).
    pub changed: &'a [PathBuf],
}

#[derive(Clone, Debug)]
pub struct HookError {
    pub title: String,
    pub message: String,
    /// The file the problem is in, as it should be shown (relative to the root), if any.
    pub file: Option<String>,
}

pub struct BuildReport {
    pub ok: bool,
    pub errors: usize,
    pub warnings: usize,
    /// Number of source files in the project.
    pub files: usize,
    pub elapsed: Duration,
    pub diagnostics: Vec<DiagView>,
}

#[derive(Clone, Debug)]
pub struct ServerInfo {
    pub port: u16,
    pub url: String,
    pub root: PathBuf,
}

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

/// A build that could not start (the project file, a `pre_build` hook): shown like a compile error.
fn fail_build(shared: &Shared, hooks: &mut Hooks, first: bool, t0: Instant, views: Vec<DiagView>) {
    let mut st = shared.lock().unwrap();
    st.version += 1;
    st.ok = false;
    st.status = json!({"type": "error", "version": st.version, "diagnostics": views.iter().map(|v| v.to_json()).collect::<Vec<_>>()});
    for v in &views {
        let at = if v.file.is_empty() { String::new() } else { format!(" ({})", v.file) };
        eprintln!("\x1b[31;1m-- {}{}\x1b[0m\n\n{}\n", v.title, at, v.message);
    }
    if !first {
        broadcast(&mut st);
    }
    drop(st);
    if let Some(post) = hooks.post_build.as_mut() {
        post(&BuildReport { ok: false, errors: views.len(), warnings: 0, files: 0, elapsed: t0.elapsed(), diagnostics: views });
    }
}

fn rebuild(driver: &mut Driver, spec: &ProjectSpec, hooks: &mut Hooks, shared: &Shared, first: bool, reload: bool, changed: &[PathBuf]) {
    let t0 = Instant::now();
    if let Some(pre) = hooks.pre_build.as_mut() {
        if let Err(errs) = pre(&PreBuild { first, changed }) {
            let views = errs.iter().map(|e| DiagView::project("hook", &e.title, e.file.as_deref().unwrap_or(""), &e.message)).collect();
            return fail_build(shared, hooks, first, t0, views);
        }
    }
    let proj = match project::load_spec(spec) {
        Ok(p) => p,
        Err(e) => return fail_build(shared, hooks, first, t0, vec![DiagView::project("project", "PROJECT PROBLEM", "", &e)]),
    };
    let read_errors = driver.set_project(&proj);
    let res = driver.build();
    let elapsed = t0.elapsed();
    // collect diagnostics
    let mut all: Vec<DiagView> = read_errors.iter().map(|e| DiagView::project("io", "FILE PROBLEM", "", e)).collect();
    all.extend(driver.views(&res));
    let mut text = driver.render_all(&res, true);
    // problems of the project as a whole: a file that clashes with a compiled module, then the npm packages and
    // the JavaScript of the NuGet packages, which are pre-bundled with Rolldown and cached until they change
    let mut deps: Option<crate::deps::DepsOut> = None;
    let mut extra: Vec<(Option<usize>, diag::Diagnostic)> = Vec::new();
    if res.ok && read_errors.is_empty() {
        extra = driver.output_collisions(&proj.root);
        let reqs = driver.npm_requirements(&res);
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
    all.extend(driver.views_of(&extra));
    text.push_str(&driver.render_deps(&extra, true));
    let deps_failed = extra.len();
    let mut st = shared.lock().unwrap();
    st.version += 1;
    st.root = proj.root.clone();
    st.entry = driver.files.last().map(|f| f.id.clone()).unwrap_or_default();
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
                for (id, v) in &vers {
                    js = js.replace(&format!(" from \"/{}.js\";\n", id), &format!(" from \"/{}.js?v={}\";\n", id, v));
                }
                let h = hash_str(&js);
                let ver = match st.mod_vers.get(&f.id) {
                    Some((ph, pv)) if *ph == h => pv.clone(),
                    _ => format!("{:x}-{}", h, build),
                };
                vers.insert(f.id.clone(), ver.clone());
                new_vers.insert(f.id.clone(), (h, ver));
                st.modules.insert(f.id.clone(), js);
            }
        }
        st.mod_vers = new_vers;
        let hot = !reload && st.types_hash == Some(res.types_hash);
        st.types_hash = Some(res.types_hash);
        let entry_url = format!("/{}.js?v={}", st.entry, vers.get(&st.entry).cloned().unwrap_or_default());
        let all_json: Vec<Value> = all.iter().map(|v| v.to_json()).collect();
        st.status = json!({"type": "ok", "version": st.version, "entryUrl": entry_url, "hot": hot, "reload": reload, "warnings": all_json});
    } else {
        let all_json: Vec<Value> = all.iter().map(|v| v.to_json()).collect();
        st.status = json!({"type": "error", "version": st.version, "diagnostics": all_json});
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
    drop(st);
    if let Some(post) = hooks.post_build.as_mut() {
        let errors = res.errors + deps_failed + read_errors.len();
        post(&BuildReport { ok, errors, warnings: res.warnings, files: driver.files.len(), elapsed, diagnostics: all });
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
    // compiled modules are served from the root: /<id>.js
    if let Some(js) = path.strip_prefix('/').and_then(|name| name.strip_suffix(".js")).and_then(|id| st.modules.get(id)) {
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
    let spa_fallback = st.spa_fallback;
    drop(st);
    let rel = path.trim_start_matches('/');
    let index = |stream: &mut TcpStream| {
        let html = std::fs::read_to_string(root.join("index.html")).unwrap_or_else(|_| assets::default_index_html(&entry, false));
        let html = inject_dev(&html, version, &css);
        respond(stream, "200 OK", "text/html; charset=utf-8", html.as_bytes());
    };
    if rel.is_empty() || rel == "index.html" {
        return index(&mut stream);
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
    // a page of a path-routed app (`/admin/users/5`): the app's router takes it from there
    if spa_fallback && !rel.rsplit('/').next().unwrap_or("").contains('.') {
        return index(&mut stream);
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

/// `elc dev`: serve until the process is stopped; a port that cannot be bound ends it.
pub fn run(spec: ProjectSpec, port: u16) {
    if let Err(e) = serve(DevConfig::new(spec, port)) {
        eprintln!("{}", e);
        std::process::exit(1);
    }
}

/// Run the dev server. Returns only on a start-up error (the port is taken); otherwise it serves until the
/// process ends.
pub fn serve(cfg: DevConfig) -> Result<(), String> {
    let DevConfig { project: spec, port, spa_fallback, watch_ignore, rebuild_on, mut hooks } = cfg;
    // the web root: given, else the directory of the entry project
    let dir = spec.root.clone().unwrap_or_else(|| if spec.entry.is_file() { spec.entry.parent().unwrap().to_path_buf() } else { spec.entry.clone() });
    let listener = TcpListener::bind(("127.0.0.1", port)).map_err(|e| format!("cannot listen on port {}: {}", port, e))?;
    let port = listener.local_addr().map(|a| a.port()).unwrap_or(port);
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
        spa_fallback,
    }));
    let mut driver = Driver::new();
    rebuild(&mut driver, &spec, &mut hooks, &shared, true, false, &[]);
    // referenced projects outside the root are watched too
    let watch_dirs = project::load_spec(&spec).map(|p| p.watch).unwrap_or_else(|_| vec![dir.clone()]);
    match hooks.on_ready.take() {
        Some(ready) => ready(&ServerInfo { port, url: format!("http://localhost:{}/", port), root: dir.clone() }),
        None => eprintln!("\n  elc dev server running at \x1b[36mhttp://localhost:{}/\x1b[0m  (watching {})\n", port, dir.display()),
    }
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
        // the watcher reports resolved paths (/private/var/… for /var/… on macOS)
        let roots: Vec<PathBuf> = [Some(dir.clone()), dir.canonicalize().ok()].into_iter().flatten().collect();
        std::thread::spawn(move || {
            let (tx, rx) = mpsc::channel();
            let mut watcher = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
                let _ = tx.send(res);
            })
            .expect("cannot create file watcher");
            for d in &watch_dirs {
                watcher.watch(d, RecursiveMode::Recursive).expect("cannot watch project directory");
            }
            loop {
                let Ok(first) = rx.recv() else { break };
                let mut code = false;
                let mut reload = false;
                let mut changed: Vec<PathBuf> = Vec::new();
                let mut check = |r: notify::Result<notify::Event>| {
                    if let Ok(ev) = r {
                        if matches!(ev.kind, notify::EventKind::Access(_)) {
                            return;
                        }
                        for p in &ev.paths {
                            let rel = roots.iter().find_map(|r| p.strip_prefix(r).ok()).unwrap_or(p);
                            if ignore_path(rel) || watch_ignore.iter().any(|i| rel.starts_with(i)) {
                                continue;
                            }
                            let fname = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                            let mut note = |code: &mut bool| {
                                *code = true;
                                if !changed.contains(p) {
                                    changed.push(p.clone());
                                }
                            };
                            if fname == "package.json" || fname == crate::restore::LOCK_FILE || crate::restore::PACKAGE_MANAGER_LOCKS.iter().any(|(f, _)| *f == fname) {
                                // npm dependencies changed: re-check them (a new bundle reloads the page)
                                note(&mut code);
                                continue;
                            }
                            if rebuild_on.iter().any(|n| *n == fname) {
                                note(&mut code);
                                continue;
                            }
                            let ext = p.extension().map(|e| e.to_string_lossy().to_string()).unwrap_or_default();
                            match ext.as_str() {
                                "fs" => note(&mut code),
                                "fsproj" | "html" => {
                                    note(&mut code);
                                    reload = true;
                                }
                                "js" => {
                                    reload = true;
                                    // named like a compiled module (/<Module>.js): the build reports or clears the collision
                                    let id = rel.with_extension("").to_string_lossy().replace('\\', "/").to_lowercase();
                                    let id = id.strip_prefix("public/").unwrap_or(&id);
                                    if driver.files.iter().any(|f| f.id.to_lowercase() == id) {
                                        note(&mut code);
                                    }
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
                    rebuild(&mut driver, &spec, &mut hooks, &shared, false, reload, &changed);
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
    Ok(())
}
