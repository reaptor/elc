module Patterns2

type Shape =
    | Circle of radius: float
    | Rect of width: float * height: float

type Person = { Name: string; Age: int; Email: string option }

let kind (s: Shape) : string =
    match s with
    | Circle r when r > 10.0 -> "big circle"
    | Circle _ -> "circle"
    | Rect (w, h) when w = h -> "square"
    | Rect _ -> "rect"

let orBind (t: int * int) : int =
    match t with
    | (0, n) | (n, 0) -> n
    | (a, b) -> a + b

let personInfo (p: Person) : string =
    match p with
    | { Name = "root" } -> "admin"
    | { Age = a; Email = Some e } when a >= 18 -> "adult " + e
    | { Age = a; Email = None } -> "no email " + string a
    | { Name = n } -> "minor " + n

let firstTwo (xs: string list) : string =
    match xs with
    | [ a; b; c ] -> "three:" + a + b + c
    | a :: b :: _ -> "many:" + a + b
    | [ a ] -> "one:" + a
    | [] -> "none"

let strPat (s: string) : int =
    match s with
    | "one" -> 1
    | "two" -> 2
    | _ -> 0

let nestedOpt (x: int option option) : string =
    match x with
    | Some (Some n) -> "some some " + string n
    | Some None -> "some none"
    | None -> "none"

let lambdaTuples (xs: (int * string) list) : string list =
    xs |> List.map (fun (n, s) -> s + string n)

let closuresInList : (unit -> int) list = List.map (fun i -> fun () -> i * 10) [ 1; 2; 3 ]

let shadowing (x: int) : int =
    let x = x + 1
    let f = fun x -> x * 2
    let x = f x
    match Some x with
    | Some x -> x + 1
    | None -> 0

let asPat (xs: int list) : string =
    match xs with
    | (x :: _) as all when List.length all > 2 -> "long from " + string x
    | all -> "short " + string (List.length all)

let chars : string =
    let c = 'a'
    string c + string 'b' + string (int c) + string (char 99)

let boolMatch (a: bool option) : string =
    match a with
    | Some true -> "yes"
    | Some false -> "no"
    | None -> "maybe"

printfn "%s" (String.concat "," (List.map kind [ Circle 11.0; Circle 1.0; Rect(2.0, 2.0); Rect(1.0, 2.0) ]))
printfn "%d %d %d" (orBind (0, 5)) (orBind (7, 0)) (orBind (3, 4))
printfn "%s" (personInfo { Name = "root"; Age = 1; Email = None })
printfn "%s" (personInfo { Name = "a"; Age = 30; Email = Some "a@x" })
printfn "%s" (personInfo { Name = "b"; Age = 30; Email = None })
printfn "%s" (personInfo { Name = "c"; Age = 10; Email = Some "c@x" })
printfn "%s" (String.concat "|" [ firstTwo [ "a"; "b"; "c" ]; firstTwo [ "a"; "b"; "c"; "d" ]; firstTwo [ "a" ]; firstTwo [] ])
printfn "%d %d %d" (strPat "one") (strPat "two") (strPat "x")
printfn "%s" (String.concat "|" [ nestedOpt (Some(Some 1)); nestedOpt (Some None); nestedOpt None ])
printfn "%s" (String.concat "," (lambdaTuples [ (1, "a"); (2, "b") ]))
printfn "%s" (String.concat "," (List.map (fun f -> string (f ())) closuresInList))
printfn "%d" (shadowing 4)
printfn "%s %s" (asPat [ 5; 6; 7 ]) (asPat [ 1 ])
printfn "%s" chars
printfn "%s" (String.concat "," [ boolMatch (Some true); boolMatch (Some false); boolMatch None ])
