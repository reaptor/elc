// expect: MISSING RECORD FIELDS|Age
module M
type P = { Name: string; Age: int }
let p : P = { Name = "x" }
