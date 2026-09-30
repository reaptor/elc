// expect: UNKNOWN TYPE|Maybe you meant `Model`
module M
type Model = { A: int }
let f (m: Modl) : int = 1
