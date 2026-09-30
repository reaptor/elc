module Comprehensions

let evens (n: int) : int list = [ for i in 1 .. n do if i % 2 = 0 then yield i ]
let squares (xs: int list) : int list = [ for x in xs -> x * x ]
let pairs (n: int) : (int * string) list =
    [ for i in 1 .. n do
        for s in [ "a"; "b" ] do
            yield (i, s) ]
let implicit : string list = [ for x in [ 1; 2; 3 ] do string x ]
let arr : int array = [| for i in 1 .. 4 -> i * 10 |]
let withLet : int list = [ for i in 1 .. 3 do let d = i * 2 in yield d + 1 ]
let multi : int list = [ yield 1; yield 2; yield! [ 3; 4 ] ]
let matched : string list =
    [ for x in [ 0; 1; 2 ] do
        match x with
        | 0 -> yield "zero"
        | 1 -> yield "one"
        | _ -> () ]
let nested : int list list = [ for i in 1 .. 3 -> [ for j in 1 .. i -> j ] ]

printfn "%s" (String.concat "," (List.map string (evens 10)))
printfn "%s" (String.concat "," (List.map string (squares [ 1; 2; 3 ])))
printfn "%s" (String.concat "," (List.map (fun (i, s) -> string i + s) (pairs 2)))
printfn "%s" (String.concat "" implicit)
printfn "%d %d" (Array.length arr) (Array.sum arr)
printfn "%s" (String.concat "," (List.map string withLet))
printfn "%s" (String.concat "," (List.map string multi))
printfn "%s" (String.concat "," matched)
printfn "%s" (String.concat ";" (List.map (fun l -> String.concat "," (List.map string l)) nested))
