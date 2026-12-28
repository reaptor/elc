// expect: UNKNOWN NAME|Batch
module RqaUnqualified

[<RequireQualifiedAccess>]
type Command =
    | Idle
    | Batch of Command list

let empty : Command = Batch []
