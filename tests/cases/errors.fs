module Errors

let safe (f: unit -> int) : string =
    try
        string (f ())
    with
    | ex -> "caught " + ex.Message

let failing () : int = failwith "boom"
let fine () : int = 42

printfn "%s" (safe fine)
printfn "%s" (safe failing)
let private r =
    try
        let x = 10 / 0
        string x
    with
    | _ -> "div"
printfn "%s" r
