// expect: must be string literals
module M

open Fable.Core.JsInterop

let pkg: string = "some-lib"
let lib: obj = importDefault pkg
