module Layout

type Point = { X: int; Y: int }

type Cmd =
    | Move of int * int
    | Say of string
    | Batch of Cmd list

let private sumAll (xs: int list) : int =
    xs
    |> List.map (fun x ->
        let doubled = x * 2
        doubled + 1)
    |> List.filter (fun x ->
        if x > 5 then
            true
        else
            false)
    |> List.fold (fun acc x -> acc + x) 0

let classify (n: int) : string =
    if n < 0 then "neg"
    elif n = 0 then "zero"
    elif n < 10 then
        "small"
    else
        "big"

let rec run (c: Cmd) (p: Point) : Point =
    match c with
    | Move (dx, dy) ->
        { p with
            X = p.X + dx
            Y = p.Y + dy }
    | Say _ -> p
    | Batch cmds ->
        List.fold
            (fun acc cmd -> run cmd acc)
            p
            cmds

let describe (p: Point) : string =
    let inner (n: int) : string =
        match n with
        | 0 -> "zero"
        | _ ->
            match n % 2 with
            | 0 -> "even"
            | _ -> "odd"
    inner p.X + "/" + inner p.Y

let multiline : string =
    String.concat
        ", "
        [ "a"
          "b"
          "c" ]

let withComments (x: int) : int =
    // leading comment
    let y = x + 1 // trailing comment
    (* block
       comment *)
    let z =
        y
        * 2
        + 1
    z

let longCondition (a: int) (b: int) : bool =
    a > 0
    && b > 0
    || a < -100

let pointList : Point list =
    [ { X = 1; Y = 2 }
      { X = 3; Y = 4 }
      { X = 5
        Y = 6 } ]

let tupled (a: int, b: int) : int = a * b

let applyTwice (f: int -> int) (x: int) : int =
    x
    |> f
    |> f

let parenMulti (x: int) : int =
    (x
     + 1
     + 2)

let semi : int =
    let a = 1
    let b = 2
    a + b

let lambdaInList : (int -> int) list =
    [ (fun x -> x + 1)
      (fun x -> x * 2) ]

printfn "%d" (sumAll [ 1; 2; 3; 4; 5 ])
printfn "%s" (String.concat "," (List.map classify [ -1; 0; 5; 50 ]))
let private final = run (Batch [ Move(1, 2); Say "hi"; Batch [ Move(10, 10) ] ]) { X = 0; Y = 0 }
printfn "%d %d" final.X final.Y
printfn "%s" (describe final)
printfn "%s" multiline
printfn "%d" (withComments 4)
printfn "%b %b" (longCondition 1 1) (longCondition -1 1)
printfn "%d" (List.length pointList)
printfn "%d" (tupled (6, 7))
printfn "%d" (applyTwice (fun x -> x * 3) 2)
printfn "%d" (parenMulti 1)
printfn "%d" semi
printfn "%s" (String.concat "," (List.map (fun f -> string (f 10)) lambdaInList))

// anonymous record types with one field per line (the layout fantomas produces for long signatures)
let private area
    (size:
        {|
            width: int
            height: int
        |})
    : int =
    size.width * size.height

printfn "%d" (area {| width = 3; height = 4 |})
