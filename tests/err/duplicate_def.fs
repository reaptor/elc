// expect: Duplicate definition
module M
let a (x: int) : int = x
let a (x: int) : int = x + 1
