module Patterns

type Token =
    | Num of int
    | Plus
    | Minus
    | Ident of string

let classify (n: int) : string =
    match n with
    | 0 -> "zero"
    | 1 | 2 | 3 -> "small"
    | n when n < 0 -> "negative"
    | n when n > 100 -> "huge"
    | _ -> "medium"

let tokenName (t: Token) : string =
    match t with
    | Num n when n > 9 -> "bignum"
    | Num _ -> "num"
    | Plus | Minus -> "op"
    | Ident s -> "ident " + s

let swap (p: int * string) : string * int =
    let (a, b) = p
    (b, a)

let firstTwo (xs: int list) : int option =
    match xs with
    | a :: b :: _ -> Some (a + b)
    | _ -> None

let private nested (x: (int * int) option) : int =
    match x with
    | Some (a, b) when a > b -> a
    | Some (_, b) -> b
    | None -> -1

let private viaFunction : int -> string =
    function
    | 0 -> "zero"
    | _ -> "other"

let asPattern (xs: int list) : string =
    match xs with
    | (first :: _) as all -> string first + "/" + string (List.length all)
    | [] -> "none"

let boolPat (a: bool) (b: bool) : string =
    match a, b with
    | true, true -> "both"
    | true, false -> "first"
    | false, true -> "second"
    | false, false -> "neither"

printfn "%s" (String.concat "," (List.map classify [ 0; 2; -5; 500; 50 ]))
printfn "%s" (String.concat "," (List.map tokenName [ Num 5; Num 50; Plus; Minus; Ident "x" ]))
let private swapped = swap (1, "a")
printfn "%s %d" (fst swapped) (snd swapped)
printfn "%s" (match firstTwo [ 3; 4; 5 ] with Some v -> string v | None -> "none")
printfn "%s" (match firstTwo [ 3 ] with Some v -> string v | None -> "none")
printfn "%d %d %d" (nested (Some (5, 2))) (nested (Some (1, 9))) (nested None)
printfn "%s %s" (viaFunction 0) (viaFunction 7)
printfn "%s %s" (asPattern [ 9; 8; 7 ]) (asPattern [])
printfn "%s" (String.concat "," [ boolPat true true; boolPat true false; boolPat false true; boolPat false false ])
