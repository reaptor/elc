// expect: NOT SUPPORTED IN ELC|AutoOpen
module UnsupportedAutoOpen

[<AutoOpen>]
module Helpers =
    let twice (x: int) : int = x * 2

let four : int = twice 2
