// expect: Idle
module RqaUnqualifiedPattern

[<RequireQualifiedAccess>]
type Command =
    | Idle
    | Busy

let isIdle (c: Command) : bool =
    match c with
    | Idle -> true
    | Command.Busy -> false
