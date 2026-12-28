module Rqa

// [<RequireQualifiedAccess>] keeps a union's cases out of unqualified scope, so `None`, `Home` and `Cmd`
// below do not shadow each other or FSharp.Core's `None`.
[<RequireQualifiedAccess>]
type Command =
    | None
    | Batch of Command list
    | Msg of string

[<RequireQualifiedAccess>]
type Route =
    | Home
    | User of int

[<RequireQualifiedAccess>]
type PageModel =
    | Home
    | User of string

[<RequireQualifiedAccess>]
type Settings = { Name: string; Size: int }

type Plain = { Name: string }

let describe (c: Command) : string =
    match c with
    | Command.None -> "none"
    | Command.Batch cs -> sprintf "batch of %d" (List.length cs)
    | Command.Msg m -> "msg " + m

let orDefault (x: int option) : int =
    match x with
    | Some n -> n
    | None -> -1

let pick (flag: bool) : int option =
    if flag then Some 1 else None

let routeName (r: Route) (m: PageModel) : string =
    match r, m with
    | Route.Home, PageModel.Home -> "home"
    | Route.User id, PageModel.User name -> sprintf "user %d %s" id name
    | _ -> "mismatch"

// a record label of a RequireQualifiedAccess type does not capture `{ Name = ... }`
let plain : Plain = { Name = "plain" }
let settings : Settings = { Settings.Name = "s"; Settings.Size = 2 }

printfn "%s" (describe Command.None)
printfn "%s" (describe (Command.Batch [ Command.None; Command.Msg "a" ]))
printfn "%s" (describe (Command.Msg "hi"))
printfn "%d %d" (orDefault (pick true)) (orDefault (pick false))
printfn "%s" (routeName Route.Home PageModel.Home)
printfn "%s" (routeName (Route.User 7) (PageModel.User "ann"))
printfn "%s" (routeName Route.Home (PageModel.User "ann"))
printfn "%s %s %d" plain.Name settings.Name settings.Size
