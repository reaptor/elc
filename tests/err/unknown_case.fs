// expect: UNKNOWN UNION CASE|Maybe you meant `Green`
module M
type Color = Red | Green
let f (c: Color) : int =
    match c with
    | Red -> 1
    | Gren -> 2
    | _ -> 3
