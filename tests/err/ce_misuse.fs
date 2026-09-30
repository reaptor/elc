// expect: Only valid inside async/task/promise
module M
let f (x: int) : int =
    let! y = x
    y
