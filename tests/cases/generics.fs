module Generics

type Pair<'a, 'b> = { First: 'a; Second: 'b }

type Box<'a> =
    | Empty
    | Full of 'a

let swap (p: Pair<'a, 'b>) : Pair<'b, 'a> = { First = p.Second; Second = p.First }
let mapBox (f: 'a -> 'b) (b: Box<'a>) : Box<'b> =
    match b with
    | Empty -> Empty
    | Full x -> Full (f x)
let unbox' (d: 'a) (b: Box<'a>) : 'a =
    match b with
    | Empty -> d
    | Full x -> x
let identity (x: 'a) : 'a = x
let pairUp (a: 'a) (b: 'b) : 'a * 'b = (a, b)

let private p = swap { First = 1; Second = "one" }
printfn "%s %d" p.First p.Second
printfn "%d" (unbox' 0 (mapBox (fun x -> x + 1) (Full 41)))
printfn "%s" (unbox' "none" (mapBox string (Empty: Box<int>)))
printfn "%s %s" (identity "id") (string (identity 7))
let private pu = pairUp 1 "x"
printfn "%d %s" (fst pu) (snd pu)
let private local =
    let twice f x = f (f x)
    (twice (fun n -> n + 1) 0, twice (fun s -> s + "a") "")
printfn "%d %s" (fst local) (snd local)
