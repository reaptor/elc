module Unions

type Shape =
    | Circle of float
    | Rect of float * float
    | Empty

type Person = { Name: string; Age: int }

type Tree<'a> =
    | Leaf
    | Node of Tree<'a> * 'a * Tree<'a>

let area (s: Shape) : float =
    match s with
    | Circle r -> 3.0 * r * r
    | Rect (w, h) -> w * h
    | Empty -> 0.0

let rec insert (x: int) (t: Tree<int>) : Tree<int> =
    match t with
    | Leaf -> Node(Leaf, x, Leaf)
    | Node (l, v, r) ->
        if x < v then Node(insert x l, v, r)
        elif x > v then Node(l, v, insert x r)
        else t

let rec toList (t: Tree<int>) : int list =
    match t with
    | Leaf -> []
    | Node (l, v, r) -> toList l @ [ v ] @ toList r

let birthday (p: Person) : Person = { p with Age = p.Age + 1 }

let safeDiv (a: int) (b: int) : Result<int, string> =
    if b = 0 then Error "div by zero" else Ok(a / b)

let describe (r: Result<int, string>) : string =
    match r with
    | Ok v -> "ok " + string v
    | Error e -> "error " + e

printfn "%s" (string (area (Circle 2.0)))
printfn "%s" (string (area (Rect(3.0, 4.0))))
printfn "%s" (string (area Empty))
let private tree = List.fold (fun t x -> insert x t) Leaf [ 5; 3; 8; 1; 4; 7; 9; 3 ]
printfn "%s" (String.concat "," (List.map string (toList tree)))
let private p = { Name = "Ann"; Age = 41 }
let private q = birthday p
printfn "%s %d" q.Name q.Age
printfn "%b %b" (p = q) (p = { Name = "Ann"; Age = 41 })
printfn "%s" (describe (safeDiv 10 2))
printfn "%s" (describe (safeDiv 1 0))
printfn "%b" (Circle 1.0 = Circle 1.0)
printfn "%b" (Rect(1.0, 2.0) <> Rect(1.0, 3.0))
let private o: int option = Some 3
printfn "%s" (match o with Some x -> "some " + string x | None -> "none")
printfn "%d" (Option.defaultValue 0 None)
printfn "%b" (compare (Some 1) None > 0)
printfn "%b" ([ 1; 2 ] < [ 1; 3 ])
printfn "%b" ((1, "b") < (1, "c"))
