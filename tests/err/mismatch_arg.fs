// expect: TYPE MISMATCH|2nd argument to `add`
module M
let add (a: int) (b: int) : int = a + b
let r : int = add 1 "two"
