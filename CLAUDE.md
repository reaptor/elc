# elc — F# (subset) → JavaScript dev compiler

`elc` compiles a **strict subset of F#** to JavaScript ES modules and runs a dev server that shows compile
errors in the terminal and in a browser overlay, updating on every save. Written in Rust; needs no dotnet and no
node/bun. UI apps render with React from the project's `node_modules` (installed with bun/npm), and npm packages are
pre-bundled with Rolldown, which is linked into the elc binary as a Rust crate (`elc check` needs no node_modules).

Approved design plan: `/Users/klofberg/.claude/plans/create-a-f-lite-lazy-bumblebee.md` (all its milestones are implemented).
Rolldown-as-a-crate plan (no node/bun, no npm `rolldown`): `/Users/klofberg/.claude/plans/use-rollup-as-a-concurrent-cake.md` (implemented).
Single-bundle build plan (npm packages inside `dist/<Entry>.js`): `/Users/klofberg/.claude/plans/can-we-bundle-and-parsed-kahan.md` (implemented).
React + npm plan (own vdom -> React, Rolldown pre-bundling, imported components): `/Users/klofberg/.claude/plans/can-we-add-support-snappy-spring.md` (implemented).
User-facing docs: `README.md`. JS value representation contract: `docs/REPR.md`.

## Core principles (do not break)

1. **`accepted_by_elc ⊆ accepted_by_(dotnet + Fable)`**, with identical meaning. elc adds no syntax, keywords,
   attributes or semantics of its own; it may only be *stricter* than F#. Anything outside the subset must be
   reported as `NOT SUPPORTED IN ELC` (never silently accepted or interpreted differently).
2. The same project (`.fsproj` + `src/*.fs`) builds with the **real toolchain** (`dotnet build`, `dotnet fable`, real
   Feliz/Elmish/Fable.Core packages) **and** with elc. Under elc those APIs are implemented by our own Feliz DSL and
   Elmish-style loop (`runtime/feliz.js`, `runtime/elmish.js`) rendering with **real React** (react/react-dom from npm;
   the own vdom was removed at the user's request). npm packages (React included) are bundled by **Rolldown**, linked
   in as a Rust crate (src/bundler.rs, driven by src/deps.rs): elc runs no JavaScript itself. `Program.withReactBatched "id"` =
   mount point; `[<ReactComponent>]` without arguments is ignored; `[<ReactComponent("X", "pkg")>] … = React.Imported()`
   binds an npm component (Feliz 3 style). Hooks and other React APIs stay unsupported (user decision: not for now).
3. **Inference policy:** full F#-style HM inference inside a file, except that every **non-private top-level
   function/value and every external binding must be fully annotated** (all parameters + return type). Private
   top-levels, locals, lambdas and patterns are inferred, in textual order (F# define-before-use). Other files only
   see annotated public signatures, so files check in parallel and editing a body never invalidates another file.
4. Errors are Elm-style (title, `file:line:col`, snippet with carets, expected/actual types, did-you-mean, hints), all
   errors of a save at once, shown in terminal + browser overlay.

## Repository layout

```
src/lexer.rs parser.rs      hand-written lexer; recursive descent with F# offside rule (context stack: hard/bracket ctx)
src/ast.rs                  AST (Expr/Pat/TypeExpr/Decl; node ids index side tables)
src/check/
  types.rs                  Ty (Arc), levels-based unification, kind flags (EQ/CMP/NUM/ADD), generalization, printer
  env.rs                    Globals: modules, types, aliases, ValueInfo/MemberSig/TypeDef, JsRef, js_ident/RESERVED
  scope.rs                  name scopes (opens, local types/cases/labels), type-expression resolution, suggestions
  sigs.rs                   PHASE A: type decls + annotated public signatures -> Globals; annotation rule; sig/types hashes
  mod.rs                    PHASE B driver: Checker, Env, top-level let handling, rec groups, generalization, mismatch reports
  expr.rs pat.rs call.rs    expressions, patterns, overload resolution/method groups, printf typing, CEs, comprehensions
  exhaust.rs                Maranget exhaustiveness/redundancy
src/codegen.rs              typed AST -> ES module text (Dest::{Return,Var,Stmt,Comp}, self tail calls -> loops, async/await);
                            package imports -> /_elc/npm/<spec>.js stubs, imported component calls, records NpmUses
src/deps.rs                 npm packages: entry stubs (`write_stubs`), `ensure` = pre-bundling for dev / `--no-minify` (cache
                            .elc/deps/<hash>-dev|prod), CSS copying/linking (`publish_css`), Elm-style errors (DepsError ->
                            driver); `bundle_app`: staging of `elc build`'s single minified bundle of the compiled modules
                            + runtime + npm packages
src/bundler.rs              the ONLY file that uses the `rolldown` crate (pinned `=1.2.12`): tokio runtime, `bundle_npm`
                            (CssPlugin: load + generate_bundle) and `bundle_app` (AppPlugin: resolve_id; CssPlugin;
                            `is_external`), errors rendered to text for deps.rs
src/driver.rs               build pipeline + incremental caches (parse cache, per-file signature snapshots, check cache)
src/server.rs               dev server: HTTP + SSE + notify watcher, module content versioning, hot-swap metadata,
                            serves /_elc/npm/ from the deps dir, reloads when the deps hash changes
src/project.rs              .fsproj reader (<Compile Include> order; PackageReferences ignored)
src/assets.rs               embedded runtime files, index.html/scaffold templates
src/bench.rs                `elc bench` synthetic benchmark
models/*.fs                 API models in F# syntax with `jsNative` bodies, parsed by elc itself (see below)
runtime/                    core.js (lists, equality, sprintf, List/Array/Option/Result/String/Map/Set/Async/Promise,
                            JsInterop.createObj, u2..u5, optErase, importCss), runtime.js (= core only),
                            feliz.js (Feliz DSL -> React elements; React injected by setReact), feliz_tables.js
                            (GENERATED prop/style key+keyword tables), elmish.js (Program/Cmd loop on createRoot),
                            react.js (imports the npm react stubs, wires feliz+elmish; imported as `$R`),
                            client.js (dev overlay + hot update)
tests/err/*.fs              error fixtures; first line `// expect: A|B` (substrings that must appear in output)
tests/cases/*.fs            semantic cases (+ optional *.expected); differential vs `dotnet fsi`
tests/integration.rs        cargo integration tests; tests/runtime/*.test.mjs  node tests for the runtime (fake React + fake DOM)
scripts/                    run-cases.sh, err-oracle.sh, fable-check.sh, conformance.py, gen_feliz_model.py,
                            gen_feliz_tables.py, oracle/ (dotnet project)
examples/                   counter, todo, interop, colorpicker (npm react-colorful); each has a real .fsproj and a
                            package.json (run `bun install` in it before `elc dev`/`build`)
```

## How the pipeline works

1. `Driver::set_files` reads files (mtime/hash cached); `build()` parses changed files (rayon).
2. **Phase A** (`sigs::collect`, sequential in file order): registers types/aliases/cases/labels and the annotated
   public signatures of each file into `Globals`. Per-file snapshot cache (valid while file + earlier files' sig hashes
   are unchanged). Also enforces the annotation rule and duplicate-definition errors.
3. **Phase B** (`check::check_file`, parallel per file, only if content or a dependency's signature hash changed):
   in-order inference, resolution tables (`res`, `pat_binds`, `let_binds`, `calls`, `inst`, `node_ty`), then
   `Codegen` emits the module JS. Results cached in `Driver.cache` with dependency signature hashes.
4. Models (`models/*.fs`) are parsed + Phase-A'd once per process (`driver::load_models`, ~5 ms release).
   `FSharpCore.fs` is auto-opened (`Globals.auto_open`); JS symbol of `module X = let f` is `$.X.f`, of a static member
   `Html.div` is `$R.Html.div` (Feliz/Elmish model paths start with `$R`); `[<CompiledName("x")>]` overrides (used for
   `prop.onChange*` overloads).
5. npm step (only when a module imports a package or uses `$R`): `Driver::npm_requirements` unions each file's
   `NpmUses` (+ react/react-dom stubs for `$R`) into `deps::Requirements`. Dev server and `elc build --no-minify`:
   `deps::ensure` pre-bundles into `.elc/deps/<hash>-<mode>/` (reused while imports, package.json, lockfiles,
   `bundler::VERSION` and mode are unchanged). Errors point at the string literal naming the package/export
   (`Driver::locate_literal`).
6. `elc build` (src/main.rs) does NOT pre-bundle: `deps::bundle_app` stages the compiled modules, the runtime files and
   the npm entry stubs (`_elc/npm/<spec>.js`, same `write_stubs` as the pre-bundle) in `.elc/build-src/` and runs
   Rolldown once (`minify: true`, `process.env.NODE_ENV = "production"`; `AppPlugin` resolves the modules'
   `/<Module>.js`, `/_elc/…` (runtime + stubs) and root-absolute local JS; the stubs' bare specifiers resolve from
   node_modules) -> one `dist/<Entry>.js` that imports nothing (a package's `import()` would be split off into
   `dist/_elc/chunks/`), so the page's `<script src="/<Entry>.js">` is the same in dev and build. External: URLs, and
   bare specifiers imported by the project's own `.js` files (`bundler::is_external` looks at the importer). Stylesheets:
   `CssPlugin` + `publish_css` -> `dist/_elc/npm/_css/` + `<link>`s; the staged entry module gets
   `import "/_elc/npm/$css.js"` appended for `importSideEffects "pkg/x.css"`. `--no-minify` writes the modules
   (`dist/<Module>.js`) + runtime files + the pre-bundled packages (`dist/_elc/npm/`) unbundled instead.
7. Dev server: SSE `/_elc/events` + `/_elc/status` JSON (`ok` with `entryUrl`/`hot`/`reload`, or `error` with diagnostics);
   modules are served from the root with content-hash-versioned imports (`/X.js?v=…`); client dynamic-imports the new entry and
   `Program.run` swaps update/view keeping the model (`hot:"swap"`) or restarts (`"restart"`, when type declarations
   changed); a changed npm bundle forces `reload` (never two React instances in one page).

### Key conventions (details in docs/REPR.md)
int = number with `|0`/`Math.imul`; tuple = array; list = `null`/`{h,t}`; option/Result/unions = `{$:tag,_0,..}`;
records = plain objects; functions as values are **curried**, known full applications of named functions are **n-ary**
(`$.c2..c5` wrap when used as values); union cases with ≥2 fields take a tuple (like F#); `Async<'T>` = `() => Promise`;
chars are 1-char strings (`int 'a'` special-cased in codegen).

## Commands

```bash
export PATH="$HOME/.cargo/bin:$PATH"
cargo build --release
elc new <dir> | dev [dir] [--port N] | build [dir] [--out dist] [--no-minify] | check <dir|file.fs> | bench [--files N --fns M]
```

## Testing (run all before finishing a change)

```bash
cargo test                                   # tests/integration.rs: error fixtures, cases + examples must compile
node --test tests/runtime/*.test.mjs         # runtime unit tests
scripts/run-cases.sh [case ...]              # differential vs `dotnet fsi` (fsi run with invariant globalization)
MINIFY=1 scripts/run-cases.sh                # the same cases through the minified `elc build` bundle
scripts/err-oracle.sh                        # does real F# also reject each tests/err fixture? (elc may only be stricter)
scripts/fable-check.sh                       # real Fable compiles the examples
python3 scripts/conformance.py && (cd scripts/oracle && dotnet build)   # models vs real Feliz/Elmish/FSharp.Core
```
Known conformance artifacts: `List.sum`/`Async.Parallel` style entries where the real signature uses `seq`/SRTP
(our model uses `list` / `numeric`), `Html.fragment`-like helpers that only exist in our runtime, and FS0041 on the
`prop.onError`/`prop.onSelect` `(Event -> unit)` checks (UIEvent/Event overload ambiguity in the real Feliz).
E2E of a UI change: `cd examples/<x> && bun install && elc dev` and drive the page in the browser.
Adding a language feature: add a `tests/cases/*.fs` (valid F#, prints with `printfn`) and confirm it matches dotnet.
Adding an error: add `tests/err/*.fs` with a `// expect:` header and confirm real F# also rejects it (or that it is an
intentional elc-only strictness rule).

## Regenerating the Feliz model
`models/Feliz.fs` and `models/Browser.fs` are generated from the real Feliz 3.3.3 assembly (needs dotnet + NuGet cache):
```bash
cd scripts/oracle && dotnet fsi dump.fsx Feliz.Html > html_dump.txt && dotnet fsi dump_feliz.fsx > feliz_generated.txt 2> feliz_generated.err
cd ../.. && python3 scripts/gen_feliz_model.py && python3 scripts/gen_feliz_tables.py
```
Runtime counterparts are Proxy-based (`prop.*`, `style.*`, `length.*`, `Html.*` fall back to generic attribute/tag creation).
`runtime/feliz_tables.js` (from Feliz's Properties.fs/Styles.fs) supplies the exact React keys (`isChecked`->`checked`,
ARIA names), list joins and nested keyword members (`prop.role.button`, `style.display.flex`); it even reproduces Feliz
quirks (`style.paddingBlock` -> `marginBlock`) because elc must mean what Feliz means. Hand-written special cases (onChange
variants, `dangerouslySetInnerHTML`, `valueOrDefault`, …) live in `propBase` in runtime/feliz.js.

## Status (implemented and verified)

- Lexer/parser (offside rule, attributes, anonymous records, CEs, comprehensions, constraints in type-param lists),
  checker (HM with levels, value restriction, records/unions/generics, exhaustiveness/redundancy, `sprintf` typing,
  overloaded static members with named/optional args, FS0072-style indeterminate lookups, FS0495-style named-arg rule),
  codegen (tail-call loops, async/await CEs, comprehensions, pattern compilation incl. or-patterns with bindings).
- Dev server with live overlay, hot update preserving Elmish model, static file reload, per-module versioning.
- React rendering (own vdom removed) + npm packages via Rolldown (pre-bundled + cached in dev, CSS linking);
  Feliz 3 `[<ReactComponent("X","pkg")>]` bindings verified against real Fable output (same createElement calls);
  `import`/`importDefault`/`importAll`/`importSideEffects`, `createObj` work (they used to compile to missing runtime).
- Language/library subset: modules/namespaces, records, unions, generics, pipes/composition, `sprintf/printfn/$""`,
  `try/with/finally`, `for`, list/array comprehensions, `async/task/promise`, `Map/Set`, most of List/Array/Option/Result/String,
  Feliz (all `Html`/`prop`/`style`/`length` generated), Elmish `Program.mkProgram/mkSimple/run`, `Cmd.*` incl. `OfFunc/OfAsync/OfPromise`,
  Fable.Core `Emit/Import/ImportDefault/ImportAll/Global/Erase`, `jsNative`, `!!`.
- Performance (release): 97k lines / 200 files cold ≈ 45 ms; body edit ≈ 2.5 ms; public-signature change ≈ 7.5 ms; no-op ≈ 1.4 ms.
- `elc build`: one minified, tree-shaken module of the user modules + runtime + npm packages, a single request
  (Rolldown, ~40 ms; 271-285 kB / 80-85 kB gzip for the examples: ~51-56 kB of elc output + React, which is CommonJS
  and therefore not tree-shaken; before, the same bytes were 4-5 files), verified in the browser for all four examples.
  Byte-identical output for node_modules from bun, npm and a hand-made pnpm-style layout (`.pnpm/` + symlinks; real
  pnpm was not installed for this check).
- Rolldown linked in as a crate (was: the project's npm `rolldown` run through node/bun): output verified byte-identical
  to the npm CLI of the same version (all examples, dev + prod, CSS order, error text); npm bundling ~30 ms instead of
  ~80 ms. Cost: release binary 2.3 MB -> 15.5 MB, ~300 crates in Cargo.lock, clean release build 6 s -> ~41 s.
- Tests: 6 cargo integration tests (29 error fixtures; the examples build test needs the examples' node_modules,
  `build_inlines_npm_packages` uses a made-up package (tree-shaking, stylesheets, errors) and needs none; the
  builds run with an empty PATH) + deps/bundler unit tests, 38 runtime tests, 15 differential cases all
  green; examples verified with elc (dev + build, in the browser), `dotnet build` and real Fable.

## Known limitations

- Unsupported by design/for now: classes and instance members, `mutable`/`while`, user-defined computation expressions,
  units of measure, `seq`/`Seq`, BCL/.NET APIs (`System.*`), SRTP, React hooks / function components / context /
  `React.*` API (only `React.Imported()` is modelled), `ReactLegacy.createElement`, `use`.
- npm: relative `.jsx`/`.tsx` component files are not compiled (only `.js`); non-CSS assets imported from package JS
  (`import logo from "./x.svg"`) fail to bundle.
- Option erasure/uncurrying happen only at imported-component call sites; other `[<Import>]` calls pass elc values
  (curried functions, `{$:tag}` options) as they are. Relative `[<Import>]` paths resolve against the *using* file.
- Elmish: no `Program.withSubscription`/`Sub` yet; no `Cmd.ofEffect`; `Program.withReactBatched/Synchronous` only.
- Codegen: `match` compiles to if-chains (no decision trees); TCO only for direct self-recursion (and only when the body
  creates no closures); mutually recursive functions can still overflow the stack.
- `Html.fragment`/`React.Fragment` are not modelled (runtime-only `Html.fragment` exists); SVG is rendered by React.
- Structural `%A`/`show` output is best-effort; `string` on records/unions is not F#-exact; float formatting follows JS.
- `elc build` output is one minified module (user modules + runtime + npm packages) + copied static files: no source
  maps, no content-hashed file names, CSS is not minified or bundled, the npm packages are re-bundled on every build
  (no cache), and bare imports inside local `.js` files are left to the page's import map (not bundled; there is no
  `/_elc/npm/` in the minified `dist` to map them to).
- Only macOS was used for development/testing (notify/fsevents); Linux/Windows untested.
- Type checking of union/record *members*, `inline`, `[<StringEnum>]` and `[<Erase>]` unions is not implemented
  (`StringEnum` attribute is parsed but has no special typing/codegen).

## Next steps (suggested order)

0. **React/npm follow-ups:** `ReactLegacy.createElement` + `React.Fragment` models; compile relative `.jsx/.tsx` components
   through Rolldown; asset imports from packages (Rolldown asset plugin); a node/react-dom smoke test in CI; keep the
   stubs and the `elc build` staging in memory (load hooks) instead of writing `.elc/deps-src` / `.elc/build-src`.
1. **Elmish completeness:** `Program.withSubscription` + `Sub` (timers, window events), `Cmd.ofEffect`, `Program.withConsoleTrace` no-op,
   `Elmish.Navigation`/routing (`Feliz.Router` model + runtime) for multi-page apps.
2. **Elmish Land / project conventions** (long-term goal stated by the user: compile Elmish Land projects): file-based
   routing conventions, `Command` module (Elmish Land's `Command.none/ofMsg/...` instead of `Cmd`), Page/Layout/Shared
   modules. Needs a model of `Elmish.Land` types and, likely, a generator step for routes.
3. **Language gaps with high real-world value:** `Seq` (as list-backed lazy-less subset or proper seq), string methods
   (`Split`, `Join` via `String.Join` if BCL statics are allowed), `StringEnum`, erased unions (`U2<_,_>`), `inline` functions,
   record/union members and static members with bodies (non-binding), `[<ReactComponent>]`-free component helpers,
   `Option`/`Result` computation helpers, `List.*` long tail, `Array.*` long tail.
4. **Better codegen:** decision-tree pattern matching; mutual-recursion trampolines; static prop list → object literal;
   skip `$.c2(...)` wrapping when the consumer is known.
5. **Diagnostics:** warnings channel in the overlay (redundant patterns are warnings but are not shown), multi-line
   snippets, suggested annotation text (infer and print the missing signature), "did you mean" for union cases in expressions,
   related-location notes (e.g. "defined here").
6. **Tooling:** LSP server reusing the checker (hover types, go to definition); `elc fmt`; source maps and content-hashed
   file names for `elc build`; Windows/Linux CI.
7. **Hot-swap refinements:** preserve state across type-declaration changes when fields are only added, CSS hot reload
   without full page refresh, module-level side-effect cleanup.
8. **Hardening:** fuzz the parser against `dotnet fsc` (accept/reject differential on generated programs), grow
   `tests/cases` with real-world Elmish snippets, run `scripts/conformance.py` in CI and treat new diffs as bugs.

## Working notes / gotchas

- Needs `export PATH="$HOME/.cargo/bin:$PATH"` in non-login shells.
- F# reads `M(a = b)` as a named argument (FS0495) — elc mirrors this; don't "fix" it.
- Union cases with ≥2 fields are applied to a tuple and, as first-class values, take a tuple.
- Feliz `Html.x` overloads differ per element (generated from reflection); `[<LowPriority>]` (models only) marks the
  generic `#seq<ReactElement>` overload so `Html.div []` resolves like F# does.
- Overload resolution: one candidate → args checked with expected types; several → args inferred once, then trial
  unification; ambiguity is an error (as in F#, e.g. `prop.onChange (fun x -> ...)` needs an annotation).
- dotnet `fsi` formats floats with the current culture: run with `DOTNET_SYSTEM_GLOBALIZATION_INVARIANT=1` (the scripts do).
- Generated/derived artifacts live in `scripts/oracle/` (html_dump.txt, feliz_generated.*); `bin/obj/` are git-ignored.
- `.elc/` (per project) is the npm bundle cache (`deps/<hash>-dev|prod`, `deps-src/` entry stubs) plus the staging of
  `elc build`'s app bundle (`build-src/` incl. its own copy of the stubs in `_elc/npm/`, `build-out/`); it is safe to
  delete. The stubs must stay inside the project (`.elc/`): Rolldown finds the packages by walking up from the importer
  to `<root>/node_modules`, and `is_external` tells elc's staged files from the project's own by the `/.elc/` prefix.
  Rolldown 1.x: entry paths must be
  absolute/`./`, it no longer bundles CSS (a `Css` module type is a hard error: `CssPlugin` loads `.css` as empty JS
  modules and reports them in evaluation order), `define` sets `process.env.NODE_ENV`, an unresolved import is only a
  warning (`bundler::run` turns `EventKind::UnresolvedImport` into an error; other warnings are dropped).
- The `rolldown` crate's Rust API has NO semver contract (upstream: breaking changes in any version, no docs, Rust-only
  issues are closed). So: exact pins (`=1.2.12` for rolldown, rolldown_common, rolldown_error) + committed Cargo.lock,
  all API use in src/bundler.rs, and `bundler::VERSION` (in the cache key; a unit test checks it against Cargo.toml).
  To upgrade: bump the pins + `VERSION`, read the new source in `~/.cargo/registry/src/*/rolldown*-<ver>/` to fix
  bundler.rs, then diff `elc build` output of the examples before/after. Options that the npm CLI nests
  (`output.*`, `transform.define`) are flat fields of `BundlerOptions`; plugins need `register_hook_usage` (a hook that
  is not listed is never called). Rolldown needs a tokio runtime (`bundler::runtime`, 2 workers) and uses the global
  rayon pool: only `block_on` a build outside rayon jobs. Packages from bun, npm and pnpm layouts verified.
- `mod bundler`, not `mod rolldown`: a module named like the crate makes `use rolldown::…` ambiguous in main.rs.
- The signature hash of a binding includes its JsRef, so changing an `[<Import>]`/`[<ReactComponent>]` path recompiles
  the files that use it.
- Compiled modules have no URL prefix (the user asked for `/App.js` instead of `/m/App.js`): `/<Module>.js` in the dev
  server, `dist/<Module>.js` in the build, `/_elc/` stays elc's namespace (runtime, npm bundle / `npm/_css/`, `chunks/`). They share
  the root with the project's static files, so `Driver::output_collisions` reports `FILE NAME COLLISION` for a root or
  `public/` `.js` file named like a module (ignoring case: macOS/Windows), in `elc dev` and `elc build`. The dev server
  versions imports by rewriting the exact line ` from "/<Module>.js";`.
- Memory notes for this project also exist in `/Users/klofberg/.claude/projects/-Users-klofberg-Projects-elc/memory/`.
