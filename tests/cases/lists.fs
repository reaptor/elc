module Lists

let rec sum (xs: int list) : int =
    match xs with
    | [] -> 0
    | x :: rest -> x + sum rest

let rec rev (xs: 'a list) (acc: 'a list) : 'a list =
    match xs with
    | [] -> acc
    | x :: rest -> rev rest (x :: acc)

let describe (xs: int list) : string =
    match xs with
    | [] -> "empty"
    | [ x ] -> "one " + string x
    | [ x; y ] -> "two " + string (x + y)
    | x :: _ -> "many starting " + string x

let private nums = [ 1; 2; 3; 4; 5 ]

printfn "%d" (sum nums)
printfn "%s" (String.concat "," (List.map string (rev nums [])))
printfn "%s" (describe [])
printfn "%s" (describe [ 7 ])
printfn "%s" (describe [ 3; 4 ])
printfn "%s" (describe nums)
printfn "%d" (List.length (List.filter (fun x -> x % 2 = 0) nums))
printfn "%d" (List.fold (fun acc x -> acc * x) 1 nums)
printfn "%s" (String.concat " " (List.map (fun x -> string (x * x)) [ 1 .. 5 ]))
printfn "%s" (String.concat " " (List.map string (List.sort [ 5; 3; 9; 1 ])))
printfn "%s" (String.concat " " (List.map string (List.sortBy (fun x -> -x) [ 5; 3; 9; 1 ])))
printfn "%b" (List.exists (fun x -> x > 4) nums)
printfn "%b" (List.forall (fun x -> x > 4) nums)
printfn "%s" (match List.tryFind (fun x -> x > 3) nums with Some v -> string v | None -> "none")
printfn "%s" (match List.tryFind (fun x -> x > 30) nums with Some v -> string v | None -> "none")
printfn "%d" (List.sum (List.map (fun x -> x * 2) nums))
printfn "%s" (String.concat "," (List.map string (nums @ [ 6; 7 ])))
printfn "%s" (String.concat "," (List.map string (List.take 2 nums)))
printfn "%d" (List.head nums)
printfn "%s" (String.concat "," (List.map string (List.rev nums)))
let private pairs = List.zip [ 1; 2; 3 ] [ "a"; "b"; "c" ]
printfn "%s" (String.concat ";" (List.map (fun (n, s) -> string n + s) pairs))
printfn "%s" (String.concat "," (List.map string (List.choose (fun x -> if x > 2 then Some (x * 10) else None) nums)))
printfn "%s" (String.concat "," (List.map string (List.collect (fun x -> [ x; x ]) [ 1; 2 ])))
printfn "%d" (List.length [])
printfn "%s" (String.concat "," (List.map string (List.init 4 (fun i -> i * i))))
