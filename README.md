# elc — a fast F# → JavaScript dev compiler

`elc` compiles a **strict subset of F#** to JavaScript and runs a dev server that shows compile errors in
the terminal *and* in the browser, updating on every save. It is written in Rust, has no runtime dependencies
(no dotnet, no node, no npm, no React) and compiles ~100 000 lines in ~45 ms; editing a function body is
re-checked and hot-swapped in ~2 ms.

The same project also builds with the standard toolchain: the source is valid F# that uses the real
**Feliz**, **Elmish** and **Fable.Core** APIs, so `dotnet build` / `dotnet fable` (and Ionide/Rider intellisense)
work unchanged. Under `elc` those APIs are implemented by elc's own DSL, virtual DOM and Elm-architecture loop.

```fsharp
module App

open Feliz
open Elmish
open Elmish.React

type Model = { Count: int }
type Msg = Increment | Decrement

let init () : Model * Cmd<Msg> = { Count = 0 }, Cmd.none

let update (msg: Msg) (model: Model) : Model * Cmd<Msg> =
    match msg with
    | Increment -> { model with Count = model.Count + 1 }, Cmd.none
    | Decrement -> { model with Count = model.Count - 1 }, Cmd.none

let view (model: Model) (dispatch: Msg -> unit) : ReactElement =
    Html.div [
        prop.className "counter"
        prop.children [
            Html.button [ prop.onClick (fun _ -> dispatch Decrement); prop.text "-" ]
            Html.span (string model.Count)
            Html.button [ prop.onClick (fun _ -> dispatch Increment); prop.text "+" ]
        ]
    ]

Program.mkProgram init update view
|> Program.withReactBatched "root"   // under elc: "mount into #root"
|> Program.run
```

## Quick start

```bash
cargo build --release
./target/release/elc new my-app && cd my-app
elc dev                 # http://localhost:3000 — errors appear in the browser overlay, saves hot-update
elc build --out dist    # static files
elc check src/App.fs    # type-check only
```

`elc` reads the compile order from the project's real `.fsproj` (`<Compile Include="..."/>`); package
references are ignored (they exist for the real toolchain).

## Rules of the language

* **elc accepts a strict subset of F#**, with F#'s own semantics (32-bit wrapping `int`, structural equality,
  left-to-right inference, define-before-use, …). It adds no syntax or attributes of its own. It may only be
  *stricter*. Anything outside the subset is reported as `NOT SUPPORTED IN ELC`.
* **Public top-level functions and values must be fully annotated** (every parameter and the return type).
  `private` functions, local `let`s, lambdas and patterns are fully inferred. Because other files only see
  annotated signatures, files are checked independently and in parallel, and editing a body never
  invalidates another file.
* Supported: modules/namespaces/`open`, `let`/`let rec … and`, records (incl. `with`, anonymous records),
  discriminated unions, generics, pattern matching (guards, or/as/list/cons/tuple/record patterns, exhaustiveness
  checking), tuples, lists, arrays, `option`/`Result`, pipes and composition, `sprintf`/`printfn`/`$"…"`,
  `try/with/finally`, `for … in … do`, and the built-in computation expressions `async { }`, `task { }`,
  `promise { }`. Not supported: classes/members, mutable/loops, user-defined computation expressions, units of
  measure, .NET/BCL APIs, SRTP, …
* **JS interop** uses Fable.Core's attributes: `[<Emit>]`, `[<Import>]`/`[<ImportDefault>]`/`[<ImportAll>]`,
  `[<Global>]`, `[<Erase>]` static-member bindings (optional/named args), `jsNative`, `!!`. Relative imports
  (`./x.js`) are served from the project root; bare specifiers are left to your own import map.
* React-only constructs are accepted and ignored so one source builds both ways (`Program.withReactBatched "id"`
  = mount target); hooks and `[<ReactComponent>]` are not available — use the Elm architecture.

## Errors

Elm-style, all errors of a save at once, with carets, expected/actual types, *did you mean*, and hints:

```
-- TYPE MISMATCH ------------------------------------------- src/App.fs:17:55

The 2nd argument to `update` is not what I expect:

17 |     update Increment "hello"
                          ^^^^^^^

This argument is `string`, but `update` needs the 2nd argument to be `Model`.
```

## Architecture

```
src/lexer.rs parser.rs      hand-written lexer + recursive descent with F#'s offside rule (context stack)
src/check/sigs.rs           phase A: type declarations + annotated public signatures of all files
src/check/{expr,pat,call}   phase B: per-file, in-order HM inference (levels), overload resolution, exhaustiveness
src/codegen.rs              typed AST → ES modules (tail calls → loops, async/await for CEs)
src/driver.rs               incremental build: cached parses, signature snapshots, dependency-hash check cache
src/server.rs               dev server: HTTP + SSE, file watcher, versioned modules, hot swap, error overlay
models/*.fs                 F# models (jsNative bodies) of FSharp.Core / Feliz / Elmish / Fable.Core, parsed by elc itself
runtime/*.js                core (lists, equality, sprintf…), own vdom + Feliz DSL, Elmish loop, dev client
docs/REPR.md                JS value representation contract
```

The Feliz model (`models/Feliz.fs`, ~3700 lines) is generated from the real Feliz assembly
(`scripts/gen_feliz_model.py`), so signatures and overloads match the real library exactly.

## Testing

```bash
cargo test                      # error fixtures (tests/err), semantic cases and examples must compile
node --test tests/runtime/*.test.mjs   # runtime (core, vdom, elmish) with a fake DOM
scripts/run-cases.sh            # differential: compile tests/cases/*.fs, run in node, compare with `dotnet fsi`
scripts/err-oracle.sh           # does real F# also reject each tests/err fixture? (elc may only be stricter)
scripts/fable-check.sh          # the examples compile with the real Fable compiler
python3 scripts/conformance.py && (cd scripts/oracle && dotnet build)   # models vs real Feliz/Elmish
elc bench --files 200 --fns 25  # synthetic benchmark
```

Benchmark (release build, Apple silicon): 97 k lines / 200 files — cold build 45 ms; edit a function body 2.5 ms;
add a public function 7.5 ms; no-op rebuild 1.4 ms.
