module Arith

let add (a: int) (b: int) : int = a + b
let half (a: int) : int = a / 2
let modulo (a: int) (b: int) : int = a % b
let fdiv (a: float) (b: float) : float = a / b
let wrap (a: int) : int = a * 1000003 * 1000003

printfn "%d" (add 2 3)
printfn "%d %d" (half 7) (half -7)
printfn "%d %d" (modulo 7 3) (modulo -7 3)
printfn "%s" (string (fdiv 1.0 4.0))
printfn "%s" (string (fdiv 1.0 3.0))
printfn "%d" (wrap 12345)
printfn "%d" (2147483647 + 1)
printfn "%b %b %b" (1 < 2) (2.5 >= 3.0) ("a" < "b")
printfn "%b" (true && not false || false)
printfn "%s" ("ab" + "cd")
printfn "%.2f" 3.14159
printfn "%5d|%-5d|%05d" 42 42 42
printfn "%d" (int 3.99)
printfn "%s" (string (float 3 / 2.0))
printfn "%b" (1 = 1 && "x" = "x" && 2.0 <> 3.0)
let private big = 100 * 100 * 100 * 100
printfn "%d" big
printfn "%d" (abs -5)
printfn "%d" (max 3 9)
printfn "%s" (string (min 2.5 1.5))
