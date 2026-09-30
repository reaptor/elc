module Tailcalls

let rec sumTo (n: int) (acc: int) : int =
    if n = 0 then acc else sumTo (n - 1) (acc + n)

let rec countdown (n: int) : string =
    match n with
    | 0 -> "liftoff"
    | _ -> countdown (n - 1)

let rec collatz (n: int) (steps: int) : int =
    if n = 1 then steps
    elif n % 2 = 0 then collatz (n / 2) (steps + 1)
    else collatz (3 * n + 1) (steps + 1)

let rec lastOf (xs: int list) (def: int) : int =
    match xs with
    | [] -> def
    | x :: rest -> lastOf rest x

let rec gcd (a: int) (b: int) : int = if b = 0 then a else gcd b (a % b)

let localLoop (n: int) : int =
    let rec go (i: int) (acc: int) : int =
        if i > n then acc else go (i + 1) (acc + i * i)
    go 1 0

printfn "%d" (sumTo 1000000 0)
printfn "%s" (countdown 500000)
printfn "%d" (collatz 27 0)
printfn "%d" (lastOf [ 1 .. 100000 ] 0)
printfn "%d" (gcd 1071 462)
printfn "%d" (localLoop 10)
