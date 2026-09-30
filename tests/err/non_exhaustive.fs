// expect: MISSING PATTERNS|`Blue`
module M
type Color = Red | Green | Blue
let name (c: Color) : string =
    match c with
    | Red -> "r"
    | Green -> "g"
