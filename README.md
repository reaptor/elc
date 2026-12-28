# elc — a fast F# → JavaScript dev compiler

> [!WARNING]
> **elc is experimental and at an early stage.** It supports only part of F#, anything may change without notice, and
> the `Elc.*` packages are not published on NuGet yet. Do not use it in production.

`elc` compiles a **strict subset of F#** to JavaScript and runs a dev server that shows compile errors in
the terminal *and* in the browser, updating on every save. It is written in Rust and needs no dotnet or node; it compiles
~100 000 lines in ~45 ms, and editing a function body is re-checked and hot-swapped in ~2 ms.

The same project also builds with the standard toolchain: the source is valid F# that uses the real
**Feliz**, **Elmish** and **Fable.Core** APIs, so `dotnet build` / `dotnet fable` (and Ionide/Rider intellisense)
work unchanged. Under `elc` those APIs come from NuGet packages that carry an `elc` folder, the way Fable packages
carry a `fable` folder: `Elc.Feliz`, `Elc.Elmish` and `Elc.Elmish.React` hold a Feliz DSL and an Elm-architecture loop
that render with **React**, and depend on the real packages for dotnet and Fable. `elc restore` fetches them and the
npm packages they need, so neither dotnet nor node is required; React component libraries from npm work too.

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
elc restore             # fetch the project's NuGet packages and the npm packages they need (react, react-dom)
elc dev                 # http://localhost:3000 — errors appear in the browser overlay, saves hot-update
elc build --out dist    # static files: one minified bundle, npm packages included (--no-minify: one file per module)
elc check src/App.fs    # type-check only (needs no node_modules)
```

`elc` reads the compile order and the package references from the project's real `.fsproj`. A referenced package
must have an `elc` folder ([docs/PACKAGES.md](docs/PACKAGES.md)); `FSharp.Core`, `Fable.Core` and `Fable.Promise` are
built in. **Only `elc restore` uses the network**: it downloads the NuGet packages (exact versions) and installs
the npm packages they and your `package.json` ask for into `node_modules`, recording both in `elc.lock.json`. If the
folder has a package manager's lockfile (npm, bun, yarn, pnpm), that tool installs the npm packages and `restore`
only checks them. `dev`, `build` and `check` never fetch: they tell you to restore. elc itself runs no JavaScript:
the bundler (Rolldown) is part of the binary.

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
  `[<Global>]`, `[<Erase>]` static-member bindings (optional/named args), `jsNative`, `!!`, and the functions
  `import`/`importDefault`/`importAll`/`importSideEffects` (string-literal arguments) and `createObj`. Relative
  imports (`./x.js`) are served from the project root; package imports (`"react-colorful"`) come from `node_modules`
  (see below).
* The view renders with React, but React's own API stays out of reach: hooks (`React.useState`, …) and
  `[<ReactComponent>]` function components are not supported — use the Elm architecture. `[<ReactComponent>]`
  without arguments is accepted and ignored, and `Program.withReactBatched "id"` picks the mount point.

## npm packages and React components

Add packages to `package.json` (`elc restore` installs them; so do bun and npm) and bind components the way Feliz 3
documents it — the same file builds with Fable:

```fsharp
// package.json: "dependencies": { "react-colorful": "^5.6.1" }
[<Erase>]
type Colorful =
    [<ReactComponent("HexColorPicker", "react-colorful")>]
    static member HexColorPicker(color: string, onChange: string -> unit, ?className: string) : ReactElement = React.Imported()

// or on a let, with one anonymous record as the props object
[<ReactComponent(import = "RgbaStringColorPicker", from = "react-colorful")>]
let RgbaPicker (props: {| color: string; onChange: string -> unit |}) : ReactElement = React.Imported()

// in a view:  Colorful.HexColorPicker(model.Color, SetColor >> dispatch)
```

A call becomes `createElement(HexColorPicker, {color, onChange})`, exactly as Feliz's compiler plugin emits it:
optional arguments that are not given are left out, multi-argument callbacks are passed uncurried, options are
erased (`Some x` → `x`, `None` → `undefined`), and a `children: ReactElement list` prop becomes the element's children.
Other list-typed props are rejected (use an array). See `examples/colorpicker`.

**How packages reach the browser.** In `elc dev`, like Vite's dependency pre-bundling, elc collects the package
imports of the compiled modules, plus the JavaScript of the project's NuGet packages, and bundles them once with **Rolldown**, the
bundler Vite uses, which is linked into elc as a Rust library, into `.elc/deps/<hash>/`, served as
`/_elc/npm/<package>.js`. Each package gets an entry that exports exactly what is imported, and shared code (React)
ends up in one chunk. The bundle is reused until the imports, `package.json` or the lockfile change; a new bundle
reloads the page. Stylesheets that packages import (and `importSideEffects "pkg/styles.css"`) are copied to
`/_elc/npm/_css/` and linked into the page. Missing packages and exports are reported like compile errors, at the
string in your F# source that names them.

**Production build.** `elc build` runs Rolldown once over everything: the compiled modules, elc's runtime and the npm
packages (production React). `dist/<Entry>.js` (the page's `<script type="module" src="/App.js">`) is a single
minified, tree-shaken module that imports nothing: one request, next to your static files (and the packages'
stylesheets in `dist/_elc/npm/_css/`). Local `.js` files that you `[<Import>]` are bundled in; a bare import
(`import … from "pkg"`) inside such a file is left as it is, for the page's import map, as in `elc dev`. Tree-shaking
removes what you do not use from ES-module packages; React itself is CommonJS and comes in whole (the counter example
is 271 kB, 80 kB gzipped, of which React is about 220 kB). `elc build --no-minify` writes one readable module per F#
file (`dist/<Module>.js`) plus the runtime and the pre-bundled packages (`dist/_elc/npm/`) instead. Compiled modules
live at the root of the site, next to your own files, so a project file named like a module (`App.js` beside `App.fs`'s
output) is reported as an error. Packages installed with bun, npm, pnpm or yarn work (`node_modules` layouts; not
Yarn PnP).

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
models/*.fs                 F# models (jsNative bodies) of FSharp.Core / Fable.Core / Fable.Promise, parsed by elc itself
src/packages.rs             NuGet packages with an `elc` folder: manifest, models, sources, npm requirements
src/restore.rs              `elc restore`: the only code that uses the network; elc.lock.json
src/deps.rs                 npm packages: entry stubs, pre-bundling + cache (dev), the single production bundle, stylesheets
src/bundler.rs              Rolldown as a Rust library (pinned to one exact version): the two builds and their plugins
runtime/*.js                core (lists, equality, sprintf…), dev client
docs/REPR.md                JS value representation contract
docs/PACKAGES.md            the `elc` folder of a package, and where packages come from
packages/                   Elc.Feliz, Elc.Elmish, Elc.Elmish.React: models, their JavaScript, the wrapper projects
```

The Feliz model (`packages/Elc.Feliz/elc/Feliz.fs`, ~3700 lines) is generated from the real Feliz assembly
(`packages/scripts/gen_feliz_model.py`), so signatures and overloads match the real library exactly; the prop
and style tables (`feliz_tables.js`, `gen_feliz_tables.py`) are generated from Feliz's sources, so elc passes
React the same props Feliz does.

## Testing

```bash
cargo test                      # error fixtures (tests/err), semantic cases and examples must compile
node --test tests/runtime/*.test.mjs   # the runtime
(cd packages/tests && node --import ./register.mjs --test *.test.mjs)   # Feliz DSL and Elmish loop, with a fake React and DOM
scripts/run-cases.sh            # differential: compile tests/cases/*.fs, run in node, compare with `dotnet fsi`
MINIFY=1 scripts/run-cases.sh   # the same, through the minified production bundle
scripts/err-oracle.sh           # does real F# also reject each tests/err fixture? (elc may only be stricter)
scripts/fable-check.sh          # the examples compile with the real Fable compiler
python3 scripts/conformance.py && (cd scripts/oracle && dotnet build)   # models vs real Feliz/Elmish
elc bench --files 200 --fns 25  # synthetic benchmark
```

Benchmark (release build, Apple silicon): 97 k lines / 200 files — cold build 45 ms; edit a function body 2.5 ms;
add a public function 7.5 ms; no-op rebuild 1.4 ms.
