// expect: UNKNOWN FIELD|Maybe you meant `Count`
module M
type Model = { Count: int }
let f (m: Model) : int = m.Cnt
