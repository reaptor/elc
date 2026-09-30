// expect: Wrong number of arguments
module M
type S = Rect of float * float
let f (s: S) : float =
    match s with
    | Rect a -> a
