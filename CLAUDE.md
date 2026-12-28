# elc — F# (subset) → JavaScript dev compiler

`elc` compiles a **strict subset of F#** to JavaScript ES modules and runs a dev server that shows compile
errors in the terminal and in a browser overlay, updating on every save. Written in Rust; needs no dotnet and no
node/bun. elc itself knows nothing about React, Feliz or Elmish: they are NuGet packages with an `elc/` folder
(`docs/PACKAGES.md`, sources in `packages/`), fetched by `elc restore` together with the npm packages they need.
npm packages and the packages' JavaScript are pre-bundled with Rolldown, which is linked into the elc binary as a
Rust crate (`elc check` needs no node_modules).

Approved design plan: `/Users/klofberg/.claude/plans/create-a-f-lite-lazy-bumblebee.md` (all its milestones are implemented).
Rolldown-as-a-crate plan (no node/bun, no npm `rolldown`): `/Users/klofberg/.claude/plans/use-rollup-as-a-concurrent-cake.md` (implemented).
Single-bundle build plan (npm packages inside `dist/<Entry>.js`): `/Users/klofberg/.claude/plans/can-we-bundle-and-parsed-kahan.md` (implemented).
React + npm plan (own vdom -> React, Rolldown pre-bundling, imported components): `/Users/klofberg/.claude/plans/can-we-add-support-snappy-spring.md` (implemented).
Packages plan (React out of elc, `elc/` folders, `elc restore`): milestone M7 in `plans/rust-rewrite.md` (implemented).
User-facing docs: `README.md`. JS value representation contract: `docs/REPR.md`. Package format: `docs/PACKAGES.md`.

elc is a library (`src/lib.rs`) plus a thin `elc` binary (`src/main.rs`), and must stay shippable on its own: it never
depends on the `elmish-land` crate, which links it. This repository is the original: elmish-land has it as a git submodule
in `rust/elc`, pinned to a commit, and builds its CLI (`rust/cli`) against it. A change here reaches elmish-land when the
submodule is moved to a newer commit there, so push here first. Paths in this file that start with `rust/` or `plans/`
are in the elmish-land repository.

## Core principles (do not break)

1. **`accepted_by_elc ⊆ accepted_by_(dotnet + Fable)`**, with identical meaning. elc adds no syntax, keywords,
   attributes or semantics of its own; it may only be *stricter* than F#. Anything outside the subset must be
   reported as `NOT SUPPORTED IN ELC` (never silently accepted or interpreted differently).
2. The same project (`.fsproj` + `src/*.fs`) builds with the **real toolchain** (`dotnet build`, `dotnet fable`, real
   Feliz/Elmish/Fable.Core packages) **and** with elc. Under elc those APIs are implemented by packages: our own Feliz
   DSL (`Elc.Feliz`) and Elmish-style loop (`Elc.Elmish`, `Elc.Elmish.React`), rendering with **real React**
   (react/react-dom from npm; the own vdom was removed at the user's request). Each is a wrapper: its `elc/` folder is
   what elc compiles against, its nuspec depends on the real package, which is how dotnet and Fable get that one
   (verified with `scripts/fable-check.sh`). A project references only packages that have an `elc/` folder (user
   decision); `FSharp.Core`, `Fable.Core` and `Fable.Promise` are built in. npm packages (React included) are bundled
   by **Rolldown**, linked in as a Rust crate (src/bundler.rs, driven by src/deps.rs): elc runs no JavaScript itself.
   `Program.withReactBatched "id"` = mount point (without it the view is called and nothing is rendered, as in Elmish);
   `[<ReactComponent>]` without arguments is ignored; `[<ReactComponent("X", "pkg")>] … = React.Imported()` binds an
   npm component (Feliz 3 style). Hooks and other React APIs stay unsupported (user decision: not for now).
   **Only `elc restore` uses the network** (user decision): `dev`, `build` and `check` never fetch, they report what
   is not restored.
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
                            npm imports -> /_elc/npm/<spec>.js stubs, package models -> /_elc/npm/_pkg/<Id>/<Stem>.js,
                            imported component calls, records NpmUses
src/packages.rs             NuGet packages with an `elc/` folder: the manifest (models = files with a `.js` next to them,
                            sources, npm requirements, references), lookup in local sources and the cache, resolution
                            (dependencies first, exact versions, the project's own reference wins). No network.
src/restore.rs              `elc restore`, the ONLY code that uses the network (`Remote` trait; tests answer from memory):
                            downloads .nupkg files and keeps their `elc/` folder, resolves and installs npm packages (or
                            checks them when a package manager owns node_modules), reads/writes `elc.lock.json`
src/deps.rs                 npm packages: entry stubs (`write_stubs`), the packages' JavaScript staged as extra entries
                            (`stage_packages`), `ensure` = pre-bundling for dev / `--no-minify` (cache
                            .elc/deps/<hash>-dev|prod), CSS copying/linking (`publish_css`), Elm-style errors (DepsError ->
                            driver); `bundle_app`: staging of `elc build`'s single minified bundle of the compiled modules
                            + runtime + packages' JavaScript + npm packages
src/bundler.rs              the ONLY file that uses the `rolldown` crate (pinned `=1.2.12`): tokio runtime, `bundle_npm`
                            (PackagePlugin: `elc:` imports; CssPlugin: load + generate_bundle) and `bundle_app`
                            (AppPlugin: resolve_id; CssPlugin; `is_external`), errors rendered to text for deps.rs
src/driver.rs               build pipeline + incremental caches (parse cache, per-file signature snapshots, check cache);
                            `module_ids`: the output id of every file (pipeline step 6)
src/server.rs               dev server: HTTP + SSE + notify watcher, module content versioning, hot-swap metadata,
                            serves /_elc/npm/ from the deps dir, reloads when the deps hash changes. `DevConfig`:
                            port (0 = any), `spa_fallback`, `watch_ignore`, `rebuild_on`, `Hooks { pre_build,
                            post_build, on_ready }` for tools that generate part of the project
src/project.rs              .fsproj reader: <Compile Include> order, <ProjectReference>s followed depth-first (referenced
                            projects first, each once, cycles are an error), <PackageReference>s (versions from the
                            reference or the nearest Directory.Packages.props), XML comments skipped; `ProjectSpec {
                            entry, root, package_sources }` = what to compile, the web root when the entry .fsproj is
                            in a subdirectory, and extra local package sources. `Project.packages` = the resolved packages
src/lib.rs                  the library API: `check(&ProjectSpec) -> CheckOutcome` (structured `diag::DiagView`s),
                            `server::serve(DevConfig)` (hooks, history fallback), `project::load_spec`, `restore`
src/assets.rs               embedded runtime files, index.html/scaffold templates
src/bench.rs                `elc bench` synthetic benchmark
models/*.fs                 the built-in API models (FSharp.Core, Fable.Core, Fable.Promise) in F# syntax with `jsNative`
                            bodies, parsed by elc itself (see below)
runtime/                    core.js (lists, equality, sprintf, List/Array/Option/Result/String/Map/Set/Async/Promise,
                            JsInterop.createObj, u2..u5, optErase, importCss), runtime.js (= core only; what a package's
                            JavaScript imports as `elc:runtime`), client.js (dev overlay + hot update)
packages/                   the Elc.* packages (NOT part of this crate): `<Id>/elc/` = manifest + models + JavaScript,
                            `<Id>/<Id>.csproj` = the wrapper that `pack.sh` packs, `tests/` = node tests of the
                            JavaScript (fake React), `scripts/` = generators of the Feliz model and tables
tests/err/*.fs              error fixtures; first line `// expect: A|B` (substrings that must appear in output)
tests/cases/*.fs            semantic cases (+ optional *.expected); differential vs `dotnet fsi`
tests/projects/             multi-project fixtures (`refs`: three .fsproj files, several `Page.fs`/`Layout.fs`)
tests/integration.rs        cargo integration tests (the `elc` binary); tests/api.rs  the library API (check, serve + hooks)
tests/runtime/*.test.mjs    node tests for the runtime (core; fake DOM shared with the package tests)
scripts/                    run-cases.sh, err-oracle.sh, fable-check.sh, conformance.py, oracle/ (dotnet project)
examples/                   counter, todo, interop, colorpicker (npm react-colorful), subscriptions (Elmish 5 `Sub`); each
                            has a real .fsproj and a package.json (run `ELC_PACKAGE_SOURCES=../../packages elc restore`
                            or `bun install` in it before `elc dev`/`build`; the Elc.* packages are not on nuget.org yet)
```

## How the pipeline works

1. `Driver::set_files` reads files (mtime/hash cached); `build()` parses changed files (rayon).
2. **Phase A** (`sigs::collect`, sequential in file order): registers types/aliases/cases/labels and the annotated
   public signatures of each file into `Globals`. Per-file snapshot cache (valid while file + earlier files' sig hashes
   are unchanged). Also enforces the annotation rule and duplicate-definition errors.
3. **Phase B** (`check::check_file`, parallel per file, only if content or a dependency's signature hash changed):
   in-order inference, resolution tables (`res`, `pat_binds`, `let_binds`, `calls`, `inst`, `node_ty`), then
   `Codegen` emits the module JS. Results cached in `Driver.cache` with dependency signature hashes.
4. Models: the built-in ones (`models/*.fs`) are parsed + Phase-A'd per `Driver` (`driver::load_models`), then the
   model files of the project's packages (`Driver::set_project` -> `set_packages`; reloaded, and every cache dropped,
   when the package set or a model file changes). `FSharpCore.fs` is auto-opened (`Globals.auto_open`); JS symbol of
   `module X = let f` is `$.X.f`; a package model's `JsRef::Model` path starts with `@<PackageId>/<Stem>`
   (`sigs::PACKAGE_MODULE`, `sigs::Origin::Package`), so `Html.div` is `$p_Elc_Feliz_Feliz.Html.div` with
   `import * as $p_Elc_Feliz_Feliz from "/_elc/npm/_pkg/Elc.Feliz/Feliz.js"`; `[<CompiledName("x")>]` overrides (used
   for `prop.onChange*` overloads). `Globals::component_module` = the package module that declares
   `Feliz.ReactElement`: its `component` export creates `[<ReactComponent("X", "pkg")>]` elements. A package's F#
   files without a `.js` next to them are ordinary sources at the front of `Project.files`.
5. npm step (only when a module imports an npm package or a package module): `Driver::npm_requirements` unions each
   file's `NpmUses` into `deps::Requirements`, plus the JavaScript of all the project's packages once one is used
   (they import each other). Dev server and `elc build --no-minify`: `deps::ensure` pre-bundles into
   `.elc/deps/<hash>-<mode>/` (reused while imports, the packages' files, package.json, lockfiles incl. `elc.lock.json`,
   `bundler::VERSION` and mode are unchanged): one entry per npm stub and per package model module
   (`_pkg/<Id>/<Stem>.js`), React in a shared chunk, `elc:runtime` left as an import of `/_elc/runtime.js`. Errors point
   at the string literal naming the package/export (`Driver::locate_literal`).
6. `elc build` (src/main.rs) does NOT pre-bundle: `deps::bundle_app` stages the compiled modules, the runtime files and
   the npm entry stubs (`_elc/npm/<spec>.js`, same `write_stubs` as the pre-bundle) in `.elc/build-src/` and runs
   Rolldown once (`minify: true`, `process.env.NODE_ENV = "production"`; `AppPlugin` resolves the modules'
   `/<Module>.js`, `/_elc/…` (runtime + stubs) and root-absolute local JS; the stubs' bare specifiers resolve from
   node_modules) -> one `dist/<Entry>.js` that imports nothing (a package's `import()` would be split off into
   `dist/_elc/chunks/`), so the page's `<script src="/<Entry>.js">` is the same in dev and build. External: URLs, and
   bare specifiers imported by the project's own `.js` files (`bundler::is_external` looks at the importer). Stylesheets:
   `CssPlugin` + `publish_css` -> `dist/_elc/npm/_css/` + `<link>`s (`_css` and `_pkg` cannot be npm package names); the staged entry module gets
   `import "/_elc/npm/$css.js"` appended for `importSideEffects "pkg/x.css"`. `--no-minify` writes the modules
   (`dist/<Module>.js`) + runtime files + the pre-bundled packages (`dist/_elc/npm/`) unbundled instead.
   A file whose stem is unique is `/<Stem>.js` / `dist/<Stem>.js`; files that share a stem (`Page.fs` in several
   directories) get their path below the root (`/src/Pages/Admin/Page.js`); the entry (last) file always keeps its stem,
   so `<script src="/App.js">` never depends on what else is in the project (`driver::module_ids`).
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
cargo build --release                        # output in target/
elc new <dir> | restore [dir] | dev [dir] [--port N] | build [dir] [--out dist] [--no-minify] | check <dir|file.fs> | bench [--files N --fns M]
# restore/dev/build/check also take an .fsproj and `--root <dir>`: the web root when the entry project is in a subdirectory
#   elc dev .elmish-land/App/ElmishLand.MyApp.App.fsproj --root .
```

## Testing (run all before finishing a change)

```bash
cargo test -p elc                            # unit tests, tests/integration.rs (fixtures, cases, examples), tests/api.rs
ELC_NETWORK_TESTS=1 cargo test -p elc real_registries   # restore against nuget.org and the npm registry
node --test tests/runtime/*.test.mjs         # runtime unit tests
(cd packages/tests && node --import ./register.mjs --test *.test.mjs)   # the packages' JavaScript (Feliz DSL, Elmish loop)
scripts/run-cases.sh [case ...]              # differential vs `dotnet fsi` (fsi run with invariant globalization)
MINIFY=1 scripts/run-cases.sh                # the same cases through the minified `elc build` bundle
scripts/err-oracle.sh                        # does real F# also reject each tests/err fixture? (elc may only be stricter)
scripts/fable-check.sh                       # real Fable compiles the examples
python3 scripts/conformance.py && (cd scripts/oracle && dotnet build)   # models vs real Feliz/Elmish/FSharp.Core
```
`cargo test` finds the Elc.* packages in `packages/` through `.cargo/config.toml` (`ELC_PACKAGE_SOURCES`);
the integration tests set it themselves. A binary run by hand needs it too until the packages are published.
A single `.fs` file has no project, so no packages: the Feliz/Elmish error fixtures are checked through a generated
one-file project (`check_target` in tests/integration.rs). `fable-check.sh` packs the Elc.* packages into a temporary
feed first (`packages/local-feed.sh`).
Known conformance artifacts: `List.sum`/`Async.Parallel` style entries where the real signature uses `seq`/SRTP
(our model uses `list` / `numeric`), `Html.fragment`-like helpers that only exist in our runtime, and FS0041 on the
`prop.onError`/`prop.onSelect` `(Event -> unit)` checks (UIEvent/Event overload ambiguity in the real Feliz).
E2E of a UI change: `cd examples/<x> && ELC_PACKAGE_SOURCES=../../packages elc restore && elc dev` (same variable) and drive the page in the browser.
Adding a language feature: add a `tests/cases/*.fs` (valid F#, prints with `printfn`) and confirm it matches dotnet.
Adding an error: add `tests/err/*.fs` with a `// expect:` header and confirm real F# also rejects it (or that it is an
intentional elc-only strictness rule).

## Regenerating the Feliz model
`packages/Elc.Feliz/elc/Feliz.fs` (the model, with the `Browser.Types` it names in front: a model binds to the
`.js` next to it, and those types have none) is generated from the real Feliz 3.3.3 assembly (needs dotnet + NuGet
cache), from `packages/`:
```bash
cd scripts/oracle && dotnet fsi dump.fsx Feliz.Html > html_dump.txt && dotnet fsi dump_feliz.fsx > feliz_generated.txt 2> feliz_generated.err
cd ../.. && python3 scripts/gen_feliz_model.py && python3 scripts/gen_feliz_tables.py
```
Runtime counterparts are Proxy-based (`prop.*`, `style.*`, `length.*`, `Html.*` fall back to generic attribute/tag creation).
`Elc.Feliz/elc/feliz_tables.js` (from Feliz's Properties.fs/Styles.fs) supplies the exact React keys (`isChecked`->`checked`,
ARIA names), list joins and nested keyword members (`prop.role.button`, `style.display.flex`); it even reproduces Feliz
quirks (`style.paddingBlock` -> `marginBlock`) because elc must mean what Feliz means. Hand-written special cases (onChange
variants, `dangerouslySetInnerHTML`, `valueOrDefault`, …) live in `propBase` in `Elc.Feliz/elc/Feliz.js`.

## Status (implemented and verified)

- Lexer/parser (offside rule, attributes, anonymous records, CEs, comprehensions, constraints in type-param lists),
  checker (HM with levels, value restriction, records/unions/generics, exhaustiveness/redundancy, `sprintf` typing,
  overloaded static members with named/optional args, FS0072-style indeterminate lookups, FS0495-style named-arg rule),
  codegen (tail-call loops, async/await CEs, comprehensions, pattern compilation incl. or-patterns with bindings).
- Dev server with live overlay, hot update preserving Elmish model, static file reload, per-module versioning.
- Packages (M7): Feliz and Elmish are NuGet packages with an `elc/` folder, not part of the compiler; `elc restore`
  fetches them from nuget.org and the npm packages they need from the registry (or checks what a package manager
  installed), with `elc.lock.json`. Verified: `elc new` -> `restore` -> `build` and `dev` with an empty PATH; real
  `.nupkg` files from `dotnet pack` served over HTTP; the real registries (`ELC_NETWORK_TESTS=1`); dotnet + Fable build
  the examples through the wrapper packages. Not done: publishing the Elc.* packages to nuget.org.
- React rendering (own vdom removed) + npm packages via Rolldown (pre-bundled + cached in dev, CSS linking);
  Feliz 3 `[<ReactComponent("X","pkg")>]` bindings verified against real Fable output (same createElement calls);
  `import`/`importDefault`/`importAll`/`importSideEffects`, `createObj` work (they used to compile to missing runtime).
- Language/library subset: modules/namespaces, records, unions, generics, pipes/composition, `sprintf/printfn/$""`,
  `try/with/finally`, `for`, list/array comprehensions, `async/task/promise`, `Map/Set`, most of List/Array/Option/Result/String,
  Feliz (all `Html`/`prop`/`style`/`length` generated), Elmish `Program.mkProgram/mkSimple/run`, `Cmd.*` incl. `OfFunc/OfAsync/OfPromise`,
  Fable.Core `Emit/Import/ImportDefault/ImportAll/Global/Erase`, `jsNative`, `!!`.
- Elmish 5 subscriptions: `Sub<'msg> = (string list * (Dispatch<'msg> -> IDisposable)) list`, `Sub.none/batch/map`,
  `Program.withSubscription` (diffed by id after every update: stop what is gone, then start what is new),
  `Program.withErrorHandler`, `Cmd.ofEffect`, `System.IDisposable` (at runtime: any object with `Dispose()`), and an
  `Elmish.HMR` namespace so `open Elmish.HMR` (what Fable projects use under Vite) resolves. A hot swap restarts the
  subscriptions: the running ones are closures of the replaced module.
- Name resolution as F# does it: `[<RequireQualifiedAccess>]` keeps a union's cases and a record's labels out of
  unqualified scope; a dotted path that names several namespaces (the root `App` and an `App` below an opened
  namespace) is followed through all of them, in `open`, types, patterns and values; in `A.b` a module or type `A`
  wins over a union case `A`. `let a, b = …` needs no parentheses.
- Multi-project builds: `<ProjectReference>`s, an entry project outside the web root (`--root`), and distinct
  modules for files that share a name (tests/projects/refs).
- Performance (release): 97k lines / 200 files cold ≈ 45 ms; body edit ≈ 2.5 ms; public-signature change ≈ 7.5 ms; no-op ≈ 1.4 ms.
- `elc build`: one minified, tree-shaken module of the user modules + runtime + npm packages, a single request
  (Rolldown, ~40 ms; 271-285 kB / 80-85 kB gzip for the examples: ~51-56 kB of elc output + React, which is CommonJS
  and therefore not tree-shaken; before, the same bytes were 4-5 files), verified in the browser for all four examples.
  Byte-identical output for node_modules from bun, npm and a hand-made pnpm-style layout (`.pnpm/` + symlinks; real
  pnpm was not installed for this check).
- Rolldown linked in as a crate (was: the project's npm `rolldown` run through node/bun): output verified byte-identical
  to the npm CLI of the same version (all examples, dev + prod, CSS order, error text); npm bundling ~30 ms instead of
  ~80 ms. Cost: release binary 2.3 MB -> 15.5 MB, ~300 crates in Cargo.lock, clean release build 6 s -> ~41 s.
- Tests: 9 cargo integration tests (29 error fixtures; the examples build test needs the examples' node_modules,
  `build_inlines_npm_packages` uses a made-up package (tree-shaking, stylesheets, errors) and needs none;
  `packages_supply_models_and_sources` and the restore test use made-up packages; the builds run with an empty PATH)
  + project/packages/restore/deps/bundler unit tests, 17 runtime tests here and 30 for the packages' JavaScript,
  17 differential cases all green; examples verified with elc (dev + build, in the browser), `dotnet build` and real
  Fable.

## Known limitations

- Unsupported by design/for now: classes and instance members, `mutable`/`while`, user-defined computation expressions,
  units of measure, `seq`/`Seq`, BCL/.NET APIs (`System.*`), SRTP, React hooks / function components / context /
  `React.*` API (only `React.Imported()` is modelled), `ReactLegacy.createElement`, `use`.
- npm: relative `.jsx`/`.tsx` component files are not compiled (only `.js`); non-CSS assets imported from package JS
  (`import logo from "./x.svg"`) fail to bundle.
- Packages: exact NuGet versions only, from nuget.org or one mirror (`nuget.config`, private feeds with credentials
  and `.npmrc` are not read); the NuGet hash in `elc.lock.json` is trust on first use (the flat container gives none
  to compare with); `elc restore` installs one version per npm package, flat, without install scripts or optional
  dependencies (a project that needs more installs with npm/bun, which elc then leaves alone); a package's stylesheets
  are not handled; a model can only name types of models loaded before it; a single `.fs` file (no project) has no
  packages.
- Option erasure/uncurrying happen only at imported-component call sites; other `[<Import>]` calls pass elc values
  (curried functions, `{$:tag}` options) as they are. Relative `[<Import>]` paths resolve against the *using* file.
- Elmish: no `Program.withConsoleTrace`, `Program.map`, `Program.runWith`; `Sub.batch` takes a list (not any `seq`).
- Reported as `NOT SUPPORTED IN ELC` rather than silently accepted: `[<AutoOpen>]`, a `_` type in a public signature
  or type declaration, a `private`/`internal` representation (`type T = private | A`). `[<Literal>]`, `[<Struct>]`
  and `[<EntryPoint>]` are still parsed and ignored.
- A file of a referenced project outside the web root has no path below it: its module id is `_ref/<hash>/<Stem>`
  and a relative `[<Import>]` in it does not resolve.
- Every file is checked against the names of all files, later ones included, for modules and types (values of a
  later file are reported as used before defined); F# would reject a reference to a later file's type.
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
1. **Elmish completeness:** `Program.withConsoleTrace` no-op, `Program.map`; subscriptions, `Cmd.ofEffect` and the error
   handler are done. Routing needs no model: Elmish Land generates its router as subset F# over a small JS file.
2. **Elmish Land** compiles with elc (done: `rust/cli` generates `Command`/`Page`/`Layout`/`Routes`/`App` as subset F#
   and drives `server::serve` through the hooks; `rust/cli/tests/fixtures/reference-app` is the project elc must keep
   compiling). Open on the elc side: `build::build` as a library function (the `build` arm still lives in main.rs),
   and what `copy_static` should leave out of `dist` for such a project (`.elmish-land/`, markdown).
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
- The dev server's file watcher reports resolved paths (`/private/var/…` for `/var/…` on macOS): compare against the
  canonical root too (`serve` keeps both), or `watch_ignore` and the module-collision check silently miss.
- A tool that writes files in `pre_build` must write only what changed and list its output directory in
  `watch_ignore`; otherwise its own writes trigger the next build, and a rewritten `.js`/`.json` reloads the page.
- F# reads `M(a = b)` as a named argument (FS0495) — elc mirrors this; don't "fix" it.
- Union cases with ≥2 fields are applied to a tuple and, as first-class values, take a tuple.
- Feliz `Html.x` overloads differ per element (generated from reflection); `[<LowPriority>]` (models only) marks the
  generic `#seq<ReactElement>` overload so `Html.div []` resolves like F# does.
- Overload resolution: one candidate → args checked with expected types; several → args inferred once, then trial
  unification; ambiguity is an error (as in F#, e.g. `prop.onChange (fun x -> ...)` needs an annotation).
- dotnet `fsi` formats floats with the current culture: run with `DOTNET_SYSTEM_GLOBALIZATION_INVARIANT=1` (the scripts do).
- Generated/derived artifacts live in `scripts/oracle/` (html_dump.txt, feliz_generated.*); `bin/obj/` are git-ignored.
- `.elc/` (per project) is the npm bundle cache (`deps/<hash>-dev|prod`, `deps-src/` entry stubs and the packages'
  JavaScript under `_pkg/`) plus the staging of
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
