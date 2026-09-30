// expect: Too many arguments|is not a function
module M
let one (a: int) : int = a
let r : int = one 1 2
