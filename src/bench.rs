//! `elc bench`: generate a synthetic project and time cold and incremental builds.
use crate::driver::Driver;
use std::path::PathBuf;
use std::time::Instant;

fn gen_file(i: usize, fns: usize) -> String {
    let mut s = String::new();
    s.push_str(&format!("module M{}\n\n", i));
    s.push_str(&format!("type Item{i} = {{ Id: int; Name: string; Score: float }}\n\n"));
    s.push_str(&format!("type Shape{i} =\n    | Circle{i} of float\n    | Square{i} of float\n    | Named{i} of string * int\n\n"));
    for j in 0..fns {
        s.push_str(&format!(
            "let area{j} (s: Shape{i}) : float =\n    match s with\n    | Circle{i} r -> 3.14 * r * r + {j}.0\n    | Square{i} w -> w * w\n    | Named{i} (n, k) -> float (String.length n + k)\n\n"
        ));
        s.push_str(&format!(
            "let private helper{j} x = x + {j}\n\nlet process{j} (xs: Item{i} list) : int =\n    xs\n    |> List.filter (fun x -> x.Id > {j})\n    |> List.map (fun x -> helper{j} x.Id * 2)\n    |> List.sum\n\n"
        ));
        let cross = if i > 0 { format!("M{}.fn{j} a b", i - 1) } else { "0".to_string() };
        s.push_str(&format!(
            "let fn{j} (a: int) (b: int) : int =\n    let c = helper{j} a\n    let items = [ {{ Id = c; Name = \"n{j}\"; Score = 1.5 }}; {{ Id = b; Name = \"m\"; Score = 2.5 }} ]\n    if c > b then process{j} items - b else (c + b) * 2 + {cross}\n\n"
        ));
    }
    s
}

pub fn run(files: usize, fns: usize) {
    let dir = std::env::temp_dir().join(format!("elc-bench-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut paths: Vec<PathBuf> = Vec::new();
    let mut lines = 0;
    for i in 0..files {
        let text = gen_file(i, fns);
        lines += text.lines().count();
        let p = dir.join(format!("M{}.fs", i));
        std::fs::write(&p, &text).unwrap();
        paths.push(p);
    }
    println!("synthetic project: {} files, {} functions each, {} lines", files, fns, lines);
    let t = Instant::now();
    let mut d = Driver::new();
    println!("load built-in models:       {:>8.2} ms", t.elapsed().as_secs_f64() * 1000.0);
    let t = Instant::now();
    d.set_files(&paths, &dir);
    let r = d.build();
    let total = t.elapsed().as_secs_f64() * 1000.0;
    let tm = d.last_timings;
    println!(
        "cold build:                 {:>8.2} ms  (parse {:.2}, signatures {:.2}, check+codegen {:.2}; {} files checked)  errors={}",
        total, tm.parse_us as f64 / 1000.0, tm.sigs_us as f64 / 1000.0, tm.check_us as f64 / 1000.0, tm.rechecked, r.errors
    );
    if r.errors > 0 {
        print!("{}", d.render_all(&r, false));
        return;
    }
    // incremental: change a literal inside a function body of a middle file
    let mid = files / 2;
    let p = &paths[mid];
    let text = std::fs::read_to_string(p).unwrap();
    std::fs::write(p, text.replacen("\"n0\"", "\"edited\"", 1)).unwrap();
    let t = Instant::now();
    d.set_files(&paths, &dir);
    let r = d.build();
    let tm = d.last_timings;
    println!(
        "edit function body:         {:>8.2} ms  (parse {:.2}, signatures {:.2}, check+codegen {:.2}; {} file(s) rechecked)  errors={}",
        t.elapsed().as_secs_f64() * 1000.0, tm.parse_us as f64 / 1000.0, tm.sigs_us as f64 / 1000.0, tm.check_us as f64 / 1000.0, tm.rechecked, r.errors
    );
    // incremental: add a public function to the middle file (signature change)
    let text = std::fs::read_to_string(p).unwrap();
    std::fs::write(p, format!("{}\nlet extra (x: int) : int = x + 1\n", text)).unwrap();
    let t = Instant::now();
    d.set_files(&paths, &dir);
    let r = d.build();
    let tm = d.last_timings;
    println!(
        "add public function:        {:>8.2} ms  (parse {:.2}, signatures {:.2}, check+codegen {:.2}; {} file(s) rechecked)  errors={}",
        t.elapsed().as_secs_f64() * 1000.0, tm.parse_us as f64 / 1000.0, tm.sigs_us as f64 / 1000.0, tm.check_us as f64 / 1000.0, tm.rechecked, r.errors
    );
    // no-op rebuild
    let t = Instant::now();
    d.set_files(&paths, &dir);
    let r = d.build();
    println!("no changes:                 {:>8.2} ms  ({} file(s) rechecked)  errors={}", t.elapsed().as_secs_f64() * 1000.0, d.last_timings.rechecked, r.errors);
    let _ = std::fs::remove_dir_all(&dir);
}
