module Lets

// `let a, b = …` without parentheses, at the top level of a function body and nested
let swap (t: int * string) : string * int =
    let a, b = t
    b, a

let private pair (n: int) = n, n * 2

let sum3 (n: int) : int =
    let a, b = pair n
    let _, c = pair b
    let (d, _), e = (a, b), c
    a + b + c + d + e

type Kind =
    | Shape of int
    | Other

// a module named like a union case: `Shape.area` is the module's function (F# searches modules before cases)
module Shape =
    let area (w: int) (h: int) : int = w * h

let kindSize (k: Kind) : int =
    match k with
    | Shape n -> Shape.area n n
    | Other -> 0

let private swapped () =
    let x, y = swap (1, "one")
    sprintf "%s %d" x y

printfn "%s" (swapped ())
printfn "%d" (sum3 3)
printfn "%d %d" (kindSize (Shape 4)) (kindSize Other)
