//! elc: an F# (subset) to JavaScript compiler, dev server and bundler.
//! The `elc` binary (src/main.rs) is a thin CLI over this crate; other tools link it directly.

// The AST and environments keep spans, attributes and names that tooling (and future passes) read.
#![allow(dead_code)]

pub mod assets;
pub mod ast;
pub mod bench;
pub mod bundler;
pub mod check;
pub mod codegen;
pub mod deps;
pub mod diag;
pub mod driver;
pub mod lexer;
pub mod packages;
pub mod parser;
pub mod project;
pub mod restore;
pub mod server;
pub mod span;

pub use project::ProjectSpec;

/// What `check` found.
pub struct CheckOutcome {
    pub ok: bool,
    pub errors: usize,
    pub warnings: usize,
    /// Number of source files compiled.
    pub files: usize,
    pub diagnostics: Vec<diag::DiagView>,
    /// All diagnostics as an Elm-style terminal report, without colors (`render` adds them).
    pub rendered: String,
    /// The same report with ANSI colors.
    pub rendered_color: String,
}

/// Type-check a project (no code is written and no npm packages are needed). `Err` = the project cannot be loaded.
pub fn check(spec: &ProjectSpec) -> Result<CheckOutcome, String> {
    let proj = project::load_spec(spec)?;
    let mut d = driver::Driver::new();
    let read_errors = d.set_project(&proj);
    let res = d.build();
    let mut diagnostics: Vec<diag::DiagView> = read_errors.iter().map(|e| diag::DiagView::project("io", "FILE PROBLEM", "", e)).collect();
    diagnostics.extend(d.views(&res));
    let io: String = read_errors.iter().map(|e| format!("{}\n", e)).collect();
    Ok(CheckOutcome {
        ok: res.ok && read_errors.is_empty(),
        errors: res.errors + read_errors.len(),
        warnings: res.warnings,
        files: d.files.len(),
        diagnostics,
        rendered: format!("{}{}", io, d.render_all(&res, false)),
        rendered_color: format!("{}{}", io, d.render_all(&res, true)),
    })
}

/// Fetch what the project needs over the network: its NuGet packages and the npm packages they ask for
/// (`restore.rs`). Nothing else in this crate downloads anything; `check` and the dev server use what is restored.
pub fn restore(spec: &ProjectSpec) -> Result<restore::Report, Vec<restore::RestoreError>> {
    let http = restore::Http::new();
    restore::restore(spec, &restore::Options::new(&http))
}
