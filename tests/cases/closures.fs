module Closures

let add (a: int) (b: int) : int = a + b
let apply (f: int -> int) (x: int) : int = f x
let twice (f: 'a -> 'a) (x: 'a) : 'a = f (f x)
let compose (f: 'b -> 'c) (g: 'a -> 'b) : 'a -> 'c = fun x -> f (g x)
let makeCounter (start: int) : int -> int =
    let step (n: int) : int = start + n
    step

let private add5 = add 5
printfn "%d" (add5 10)
printfn "%d" (apply (add 1) 41)
printfn "%d" (twice (fun x -> x * 2) 3)
printfn "%s" (twice (fun (s: string) -> s + "!") "hi")
let private inc = (+) 1
printfn "%d" (inc 9)
let private f = compose (fun x -> x + 1) (fun x -> x * 10)
printfn "%d" (f 4)
let private g = (fun x -> x + 1) >> (fun x -> x * 10)
printfn "%d" (g 4)
let private h = (fun x -> x + 1) << (fun x -> x * 10)
printfn "%d" (h 4)
printfn "%d" ([ 1; 2; 3 ] |> List.map (fun x -> x * x) |> List.sum)
let private counter = makeCounter 100
printfn "%d" (counter 5)
let rec fact (n: int) : int = if n <= 1 then 1 else n * fact (n - 1)
printfn "%d" (fact 10)
let rec fib (n: int) : int =
    match n with
    | 0 -> 0
    | 1 -> 1
    | _ -> fib (n - 1) + fib (n - 2)
printfn "%d" (fib 20)
let private shadow =
    let x = 1
    let x = x + 1
    let x = x * 10
    x
printfn "%d" shadow
let isEven (n: int) : bool = n % 2 = 0
printfn "%s" (String.concat "," (List.map string (List.filter isEven [ 1; 2; 3; 4 ])))
let private pipeline = 5 |> add 1 |> apply (fun x -> x * 2)
printfn "%d" pipeline
let private curried = fun a b c -> a + b * c
printfn "%d" (curried 1 2 3)
let private partial = curried 1 2
printfn "%d" (partial 10)
let rec even (n: int) : bool = if n = 0 then true else odd (n - 1)
and odd (n: int) : bool = if n = 0 then false else even (n - 1)
printfn "%b %b" (even 10) (odd 7)
