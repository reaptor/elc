# elc JS value representation (contract between compiler codegen and runtime/*.js)

The compiler emits ES modules that `import * as $ from "/_elc/runtime.js"` (core.js: FSharp.Core subset, helpers).
A module that uses a model of a package ([PACKAGES.md](PACKAGES.md)) also imports that model's JavaScript module:
`import * as $p_Elc_Feliz_Feliz from "/_elc/npm/_pkg/Elc.Feliz/Feliz.js"` (`Html`, `prop`, `style`, `length`,
`component`), likewise `Elc.Elmish/Elmish.js` (`Cmd`, `Sub`, `Program`) and `Elc.Elmish.React/ElmishReact.js`
(`Program.withReact*`). Those modules import React themselves and are bundled with it, so programs without a UI never
load React. The path of a package model's binding starts with `@<PackageId>/<Stem>` (sigs.rs `PACKAGE_MODULE`). A
built-in model entry `module List = let map ...` compiles to a call of `$.List.map`; a package model's static member
`Html.div` compiles to `$p_Elc_Feliz_Feliz.Html.div` (or to its `[<CompiledName("x")>]` name). A package's JavaScript
gets the same runtime as `elc:runtime`, and the values it exchanges with compiled code are the ones below.

## Values
| F# | JS |
|---|---|
| int | number (32-bit; compiler emits `|0` / `Math.imul`; `/` -> `(a/b)|0`) |
| float | number |
| bool | boolean |
| string | string |
| char | string of length 1 |
| unit | `undefined` |
| tuple `a*b*c` | array `[a,b,c]` |
| array | JS array |
| list | `null` = `[]`; cons cell `{h: head, t: tail}` |
| option | `None` = `{$:0}` (runtime exports the constant `$.None`); `Some x` = `{$:1, _0:x}` |
| Result | `Ok x` = `{$:0,_0:x}`; `Error e` = `{$:1,_0:e}` |
| user union | `{$: tagIndex, _0:.., _1:..}`; tagIndex = declaration order of the case |
| record / anonymous record | plain object with the F# field names |
| function `a -> b -> c` | **curried** unary closures `a => b => c` (unit argument is passed as `undefined`) |
| `Async<'T>` | zero-arg JS function returning a Promise (cold): `() => Promise<'T>` |
| `Task<'T>` / `Promise<'T>` | JS Promise |
| `Cmd<'msg>` | F# list (cons cells) of `Sub`, each `Sub` = curried function `dispatch => void` |
| `ReactElement` | a React element from `createElement` (`Html.div …`, imported components), or a string/number (`Html.text`); `Html.none` = `null` |
| `IReactProperty` | 2-element array `[reactKey, value]`, keys/values as Feliz produces them (`Elc.Feliz`'s `feliz_tables.js`) |
| `IStyleAttribute` | 2-element array `[cssProp (camelCase), value]`; numbers are left to React (it adds `px`) |
| Program | opaque JS object created by `Program.mkProgram` |

## Imports and npm packages
`[<Import("x", "path")>]`, `[<ImportDefault>]`, `[<ImportAll>]` and the `import`/`importDefault`/`importAll` functions
(string literals only) become hoisted `import { x as $iN } from "…"` lines. A relative path (`./x.js`) is resolved
against the source file's directory and served from the project root. A package specifier (`react-colorful`,
`@scope/pkg/sub`) imports the entry stub `/_elc/npm/<specifier>.js` produced by src/deps.rs: it exports exactly the
names the program imports, `default`, and `$all` (namespace) for `ImportAll`. The dev server (and `elc build
--no-minify`) serves each stub pre-bundled with its package; `elc build` bundles the stubs and the packages into the
entry module, so no `/_elc/npm/*.js` import is left. `importSideEffects "pkg/x.css"` is linked as a stylesheet
(`/_elc/npm/_css/…`) by the dev server / `elc build`; `importSideEffects "./x.css"` calls `$.importCss(url)`.

## Imported React components
`[<ReactComponent("Name", "pkg")>]` / `[<ReactComponent(import = "Name", from = "pkg")>]` on a `[<Erase>]` static
member or a top-level `let` with body `React.Imported()`: a call compiles to `<Feliz module>.component(Name, {param: arg, …})`
(= `createElement(Name, props)`, like Feliz's plugin). Per parameter (sigs.rs `PropKind`): plain values as is;
optional arguments that are not given are omitted; a curried function of arity n ≥ 2 → `$.u<n>(f)` (n-ary JS
function); `'a option` → `$.optErase` (`Some x` → `x`, `None` → `undefined`); `children: ReactElement list` →
array (passed as createElement children); a single anonymous-record parameter is the props object itself; `key`
is also passed as `$key` (as Feliz does). Other list-typed props and first-class uses are errors.

## Structural equality / comparison
`$.equals(a,b)` and `$.compare(a,b)` are deep and structural: primitives, arrays (tuples/arrays),
lists (null/{h,t}), objects with `$` (unions: compare tag then `_0,_1,..`), other objects (records:
fields in key order). `equals` on functions throws.

## Exceptions
`failwith msg` throws `new Error(msg)`; `raise` throws the value; `try/with` catches and binds the thrown value.
