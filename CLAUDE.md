# elc — F# (subset) → JavaScript dev compiler

`elc` compiles a **strict subset of F#** to JavaScript ES modules and runs a dev server that shows compile
errors in the terminal and in a browser overlay, updating on every save. Written in Rust; no runtime
dependencies (no dotnet, node, npm or React needed to *use* it).

Approved design plan: `/Users/klofberg/.claude/plans/create-a-f-lite-lazy-bumblebee.md` (all its milestones are implemented).
User-facing docs: `README.md`. JS value representation contract: `docs/REPR.md`.

## Core principles (do not break)

1. **`accepted_by_elc ⊆ accepted_by_(dotnet + Fable)`**, with identical meaning. elc adds no syntax, keywords,
   attributes or semantics of its own; it may only be *stricter* than F#. Anything outside the subset must be
   reported as `NOT SUPPORTED IN ELC` (never silently accepted or interpreted differently).
2. The same project (`.fsproj` + `src/*.fs`) builds with the **real toolchain** (`dotnet build`, `dotnet fable`, real
   Feliz/Elmish/Fable.Core packages) **and** with elc. Under elc those APIs are implemented by our own DSL, own vdom
   and own Elmish-style loop (`runtime/*.js`). elc depends on no external tool or library. React-only constructs
   (`Program.withReactBatched "id"`, `[<ReactComponent>]`) are accepted and ignored; hooks are unsupported.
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
src/codegen.rs              typed AST -> ES module text (Dest::{Return,Var,Stmt,Comp}, self tail calls -> loops, async/await)
src/driver.rs               build pipeline + incremental caches (parse cache, per-file signature snapshots, check cache)
src/server.rs               dev server: HTTP + SSE + notify watcher, module content versioning, hot-swap metadata
src/project.rs              .fsproj reader (<Compile Include> order; PackageReferences ignored)
src/assets.rs               embedded runtime files, index.html/scaffold templates
src/bench.rs                `elc bench` synthetic benchmark
models/*.fs                 API models in F# syntax with `jsNative` bodies, parsed by elc itself (see below)
runtime/                    core.js (lists, equality, sprintf, List/Array/Option/Result/String/Map/Set/Async/Promise),
                            vdom.js (own vdom + Feliz DSL: Html/prop/style/length, SVG), elmish.js (Program/Cmd loop),
                            client.js (dev overlay + hot update), runtime.js (aggregator)
tests/err/*.fs              error fixtures; first line `// expect: A|B` (substrings that must appear in output)
tests/cases/*.fs            semantic cases (+ optional *.expected); differential vs `dotnet fsi`
tests/integration.rs        cargo integration tests; tests/runtime/*.test.mjs  node tests for the runtime (fake DOM)
scripts/                    run-cases.sh, err-oracle.sh, fable-check.sh, conformance.py, gen_feliz_model.py, oracle/ (dotnet project)
examples/                   counter, todo, interop (each has a real .fsproj)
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
   `Html.div` is `$.Html.div`; `[<CompiledName("x")>]` overrides (used for `prop.onChange*` overloads).
5. Dev server: SSE `/_elc/events` + `/_elc/status` JSON (`ok` with `entryUrl`/`hot`/`reload`, or `error` with diagnostics);
   modules are served with content-hash-versioned imports (`/m/X.js?v=…`); client dynamic-imports the new entry and
   `Program.run` swaps update/view keeping the model (`hot:"swap"`) or restarts (`"restart"`, when type declarations changed).

### Key conventions (details in docs/REPR.md)
int = number with `|0`/`Math.imul`; tuple = array; list = `null`/`{h,t}`; option/Result/unions = `{$:tag,_0,..}`;
records = plain objects; functions as values are **curried**, known full applications of named functions are **n-ary**
(`$.c2..c5` wrap when used as values); union cases with ≥2 fields take a tuple (like F#); `Async<'T>` = `() => Promise`;
chars are 1-char strings (`int 'a'` special-cased in codegen).

## Commands

```bash
export PATH="$HOME/.cargo/bin:$PATH"
cargo build --release
elc new <dir> | dev [dir] [--port N] | build [dir] [--out dist] | check <dir|file.fs> | bench [--files N --fns M]
```

## Testing (run all before finishing a change)

```bash
cargo test                                   # tests/integration.rs: error fixtures, cases + examples must compile
node --test tests/runtime/*.test.mjs         # runtime unit tests
scripts/run-cases.sh [case ...]              # differential vs `dotnet fsi` (fsi run with invariant globalization)
scripts/err-oracle.sh                        # does real F# also reject each tests/err fixture? (elc may only be stricter)
scripts/fable-check.sh                       # real Fable compiles the examples
python3 scripts/conformance.py && (cd scripts/oracle && dotnet build)   # models vs real Feliz/Elmish/FSharp.Core
```
Known conformance artifacts: `List.sum`/`Async.Parallel` style entries where the real signature uses `seq`/SRTP
(our model uses `list` / `numeric`), plus `Html.fragment`-like helpers that only exist in our runtime.
Adding a language feature: add a `tests/cases/*.fs` (valid F#, prints with `printfn`) and confirm it matches dotnet.
Adding an error: add `tests/err/*.fs` with a `// expect:` header and confirm real F# also rejects it (or that it is an
intentional elc-only strictness rule).

## Regenerating the Feliz model
`models/Feliz.fs` and `models/Browser.fs` are generated from the real Feliz 3.3.3 assembly (needs dotnet + NuGet cache):
```bash
cd scripts/oracle && dotnet fsi dump.fsx Feliz.Html > html_dump.txt && dotnet fsi dump_feliz.fsx > feliz_generated.txt 2> feliz_generated.err
cd ../.. && python3 scripts/gen_feliz_model.py
```
Runtime counterparts are Proxy-based (`prop.*`, `style.*`, `length.*`, `Html.*` fall back to generic attribute/tag creation)
so newly generated members work without runtime edits unless they need special handling.

## Status (implemented and verified)

- Lexer/parser (offside rule, attributes, anonymous records, CEs, comprehensions, constraints in type-param lists),
  checker (HM with levels, value restriction, records/unions/generics, exhaustiveness/redundancy, `sprintf` typing,
  overloaded static members with named/optional args, FS0072-style indeterminate lookups, FS0495-style named-arg rule),
  codegen (tail-call loops, async/await CEs, comprehensions, pattern compilation incl. or-patterns with bindings).
- Dev server with live overlay, hot update preserving Elmish model, static file reload, per-module versioning.
- Language/library subset: modules/namespaces, records, unions, generics, pipes/composition, `sprintf/printfn/$""`,
  `try/with/finally`, `for`, list/array comprehensions, `async/task/promise`, `Map/Set`, most of List/Array/Option/Result/String,
  Feliz (all `Html`/`prop`/`style`/`length` generated), Elmish `Program.mkProgram/mkSimple/run`, `Cmd.*` incl. `OfFunc/OfAsync/OfPromise`,
  Fable.Core `Emit/Import/ImportDefault/ImportAll/Global/Erase`, `jsNative`, `!!`.
- Performance (release): 97k lines / 200 files cold ≈ 45 ms; body edit ≈ 2.5 ms; public-signature change ≈ 7.5 ms; no-op ≈ 1.4 ms.
- Tests: 3 cargo integration tests (25 error fixtures), 42 runtime tests, 15 differential cases all green; examples verified
  with elc, `dotnet build` and real Fable.

## Known limitations

- Unsupported by design/for now: classes and instance members, `mutable`/`while`, user-defined computation expressions,
  units of measure, `seq`/`Seq`, BCL/.NET APIs (`System.*`), SRTP, React hooks/`[<ReactComponent>]` semantics, `use`.
- Elmish: no `Program.withSubscription`/`Sub` yet; no `Cmd.ofEffect`; `Program.withReactBatched/Synchronous` only.
- Codegen: `match` compiles to if-chains (no decision trees); TCO only for direct self-recursion (and only when the body
  creates no closures); mutually recursive functions can still overflow the stack.
- `Html.fragment`/`React.*` helpers are not modelled; SVG works via Proxy/namespace handling but is lightly tested.
- Structural `%A`/`show` output is best-effort; `string` on records/unions is not F#-exact; float formatting follows JS.
- `elc build` output is unbundled ES modules + copied static files (no minification/bundling, no npm resolution —
  bare imports are left to the page's import map).
- Only macOS was used for development/testing (notify/fsevents); Linux/Windows untested.
- Type checking of union/record *members*, `inline`, `[<StringEnum>]` and `[<Erase>]` unions is not implemented
  (`StringEnum` attribute is parsed but has no special typing/codegen).

## Next steps (suggested order)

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
6. **Tooling:** LSP server reusing the checker (hover types, go to definition); `elc fmt`; production `elc build` with
   bundling/minification and source maps; Windows/Linux CI.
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
- Memory notes for this project also exist in `/Users/klofberg/.claude/projects/-Users-klofberg-Projects-elc/memory/`.
