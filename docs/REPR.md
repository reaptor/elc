# elc JS value representation (contract between compiler codegen and runtime/*.js)

The compiler emits ES modules that `import * as $ from "/_elc/runtime.js"`.
`runtime.js` re-exports everything from core.js / vdom.js / elmish.js and exposes
namespace objects named like the F# modules/types (`$.List`, `$.Html`, `$.prop`, `$.Cmd`, `$.Program`, ...).
A model entry `module List = let map ...` compiles to a call of `$.List.map`; a static member
`Html.div` compiles to `$.Html.div` (or to its `[<CompiledName("x")>]` name).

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
| `ReactElement` (vnode) | `{tag: string, props: object, children: vnode[], key?: string}` or text vnode `{text: string}` ; `Html.none` = `{text: ""}`-like empty |
| `IReactProperty` | 2-element array `[key, value]` (Feliz style) |
| `IStyleAttribute` | 2-element array `[cssProp, value]` |
| Program | opaque JS object created by `Program.mkProgram` |

## Structural equality / comparison
`$.equals(a,b)` and `$.compare(a,b)` are deep and structural: primitives, arrays (tuples/arrays),
lists (null/{h,t}), objects with `$` (unions: compare tag then `_0,_1,..`), other objects (records:
fields in key order). `equals` on functions throws.

## Exceptions
`failwith msg` throws `new Error(msg)`; `raise` throws the value; `try/with` catches and binds the thrown value.
