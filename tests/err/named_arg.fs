// expect: Named argument does not exist
module M
open Feliz
let f (a: int) (b: int) : IReactProperty = prop.disabled (a = b)
