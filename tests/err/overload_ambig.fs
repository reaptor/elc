// expect: Ambiguous overload
module M
open Feliz
let f () : IReactProperty = prop.onChange (fun x -> ())
