//! The library API other tools link against: `elc::check` and `elc::server::serve` with hooks.
use elc::project::ProjectSpec;
use elc::server::{BuildReport, DevConfig, HookError, Hooks, PreBuild, ServerInfo};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).to_path_buf()
}

fn temp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("elc-api-{}-{}", name, std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(d.join("src")).unwrap();
    // FSEvents reports the canonical path (/private/var/… on macOS)
    d.canonicalize().unwrap()
}

fn project(dir: &Path, app: &str) {
    std::fs::write(dir.join("P.fsproj"), "<Project Sdk=\"Microsoft.NET.Sdk\"><ItemGroup><Compile Include=\"src/App.fs\" /></ItemGroup></Project>").unwrap();
    std::fs::write(dir.join("src/App.fs"), app).unwrap();
}

fn get(port: u16, path: &str) -> (u16, String) {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    write!(s, "GET {} HTTP/1.1\r\nHost: localhost\r\n\r\n", path).unwrap();
    let mut buf = String::new();
    s.read_to_string(&mut buf).unwrap();
    let code = buf.split_whitespace().nth(1).and_then(|c| c.parse().ok()).unwrap_or(0);
    let body = buf.split_once("\r\n\r\n").map(|(_, b)| b.to_string()).unwrap_or_default();
    (code, body)
}

fn wait_for<T>(what: &str, mut f: impl FnMut() -> Option<T>) -> T {
    let start = Instant::now();
    loop {
        if let Some(v) = f() {
            return v;
        }
        assert!(start.elapsed() < Duration::from_secs(10), "timed out waiting for {}", what);
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn check_returns_structured_diagnostics() {
    let dir = root().join("tests/projects/refs");
    let ok = elc::check(&ProjectSpec::with_root(dir.join("gen/App/App.fsproj"), &dir)).unwrap();
    assert!(ok.ok && ok.errors == 0 && ok.diagnostics.is_empty(), "{}", ok.rendered);
    assert_eq!(ok.files, 7);

    let tmp = temp("check");
    project(&tmp, "module App\n\nlet answer : int = \"forty-two\"\n");
    let bad = elc::check(&ProjectSpec::new(&tmp)).unwrap();
    assert!(!bad.ok && bad.errors == 1);
    let d = &bad.diagnostics[0];
    assert_eq!((d.file.as_str(), d.line, d.col), ("src/App.fs", 3, 20));
    assert_eq!(d.title, "TYPE MISMATCH");
    assert!(d.severity == elc::diag::Severity::Error && d.rendered.contains("forty-two") && !d.rendered.contains('\x1b'), "{}", d.rendered);
    assert!(bad.rendered.contains("TYPE MISMATCH"));

    let err = elc::check(&ProjectSpec::new(tmp.join("nowhere"))).err().unwrap();
    assert!(err.contains("nowhere"), "{}", err);
    let _ = std::fs::remove_dir_all(&tmp);
}

#[derive(Default)]
struct Seen {
    pre: Vec<(bool, Vec<PathBuf>)>,
    post: Vec<(bool, usize, Vec<String>)>,
}

fn serve(dir: &Path, spa_fallback: bool, fail_on: Option<&'static str>) -> (u16, Arc<Mutex<Seen>>) {
    let seen = Arc::new(Mutex::new(Seen::default()));
    let (tx, rx) = mpsc::channel::<ServerInfo>();
    let (s1, s2) = (seen.clone(), seen.clone());
    let hooks = Hooks {
        pre_build: Some(Box::new(move |p: &PreBuild| {
            s1.lock().unwrap().pre.push((p.first, p.changed.to_vec()));
            match fail_on {
                Some(name) if p.changed.iter().any(|c| c.ends_with(name)) => Err(vec![HookError { title: "ROUTES".into(), message: "cannot generate routes".into(), file: Some("src/route.json".into()) }]),
                _ => Ok(()),
            }
        })),
        post_build: Some(Box::new(move |r: &BuildReport| {
            s2.lock().unwrap().post.push((r.ok, r.errors, r.diagnostics.iter().map(|d| d.title.clone()).collect()));
        })),
        on_ready: Some(Box::new(move |info: &ServerInfo| {
            let _ = tx.send(info.clone());
        })),
    };
    let mut cfg = DevConfig::new(ProjectSpec::new(dir), 0);
    cfg.spa_fallback = spa_fallback;
    cfg.watch_ignore = vec![PathBuf::from("generated")];
    cfg.rebuild_on = vec!["route.json".into()];
    cfg.hooks = hooks;
    std::thread::spawn(move || {
        let _ = elc::server::serve(cfg);
    });
    let info = rx.recv_timeout(Duration::from_secs(10)).expect("the server did not start");
    assert!(info.port != 0 && info.url == format!("http://localhost:{}/", info.port));
    (info.port, seen)
}

#[test]
fn dev_server_runs_the_hooks_around_every_build() {
    let dir = temp("hooks");
    project(&dir, "module App\n\nprintfn \"%d\" 1\n");
    std::fs::create_dir_all(dir.join("generated")).unwrap();
    let (port, seen) = serve(&dir, false, Some("route.json"));
    {
        let s = seen.lock().unwrap();
        assert_eq!(s.pre.len(), 1, "one build before the server is ready");
        assert!(s.pre[0].0 && s.pre[0].1.is_empty(), "the first build has no changed files");
        assert_eq!(s.post, vec![(true, 0, vec![])]);
    }
    let (code, js) = get(port, "/App.js");
    assert!(code == 200 && js.contains("/_elc/runtime.js"), "{} {}", code, js);
    assert_eq!(get(port, "/some/page").0, 404, "no history fallback unless asked for");

    // an edit: the hook sees the changed file, the report has the diagnostics
    std::thread::sleep(Duration::from_millis(300)); // let the watcher settle on the files written above
    std::fs::write(dir.join("src/App.fs"), "module App\n\nprintfn \"%d\" \"one\"\n").unwrap();
    wait_for("the failing build", || seen.lock().unwrap().post.iter().any(|p| !p.0).then_some(()));
    {
        let s = seen.lock().unwrap();
        let last_pre = s.pre.last().unwrap();
        assert!(!last_pre.0 && last_pre.1.iter().any(|p| p.ends_with("src/App.fs")), "{:?}", last_pre);
        let last = s.post.last().unwrap();
        assert!(last.1 == 1 && last.2 == vec!["TYPE MISMATCH".to_string()], "{:?}", last);
    }
    let (_, status) = get(port, "/_elc/status");
    assert!(status.contains("\"type\":\"error\"") && status.contains("TYPE MISMATCH"), "{}", status);

    // files under an ignored directory do not trigger a build
    let builds = seen.lock().unwrap().pre.len();
    std::fs::write(dir.join("generated/Routes.fs"), "module Routes\n").unwrap();
    std::thread::sleep(Duration::from_millis(400));
    assert_eq!(seen.lock().unwrap().pre.len(), builds, "a change below watch_ignore is not a reason to build");

    // a file named in rebuild_on does; an error from the hook is reported instead of compiling
    std::fs::write(dir.join("src/App.fs"), "module App\n\nprintfn \"%d\" 2\n").unwrap();
    wait_for("the fixed build", || (seen.lock().unwrap().post.last().unwrap().0).then_some(()));
    std::fs::write(dir.join("src/route.json"), "{}").unwrap();
    wait_for("the hook failure", || seen.lock().unwrap().post.last().unwrap().2.contains(&"ROUTES".to_string()).then_some(()));
    let (_, status) = get(port, "/_elc/status");
    assert!(status.contains("\"type\":\"error\"") && status.contains("cannot generate routes") && status.contains("src/route.json"), "{}", status);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn dev_server_history_fallback_serves_the_page_for_unknown_paths() {
    let dir = temp("spa");
    project(&dir, "module App\n\nprintfn \"%d\" 1\n");
    std::fs::write(dir.join("index.html"), "<html><head></head><body>THE PAGE<script type=\"module\" src=\"/App.js\"></script></body></html>").unwrap();
    std::fs::write(dir.join("style.css"), "body {}").unwrap();
    let (port, _) = serve(&dir, true, None);
    let (code, body) = get(port, "/admin/users/5?tab=x");
    assert!(code == 200 && body.contains("THE PAGE") && body.contains("/_elc/client.js"), "{} {}", code, body);
    assert_eq!(get(port, "/style.css").0, 200);
    // a missing file is still missing: only paths without an extension are pages
    assert_eq!(get(port, "/missing.css").0, 404);
    assert_eq!(get(port, "/Missing.js").0, 404);
    assert_eq!(get(port, "/_elc/nope").0, 404);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_port_in_use_is_an_error_not_an_exit() {
    let dir = temp("port");
    project(&dir, "module App\n\nprintfn \"%d\" 1\n");
    let taken = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = taken.local_addr().unwrap().port();
    let err = elc::server::serve(DevConfig::new(ProjectSpec::new(&dir), port)).err().unwrap();
    assert!(err.contains(&port.to_string()), "{}", err);
    let _ = std::fs::remove_dir_all(&dir);
}
