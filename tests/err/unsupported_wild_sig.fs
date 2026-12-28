// expect: NOT SUPPORTED IN ELC|`_`
module UnsupportedWildSig

// F# infers the `_`; elc's public signatures are what other files are checked against, so they are written out
let firstOrZero (xs: _ list) : int =
    match xs with
    | x :: _ -> x
    | [] -> 0
