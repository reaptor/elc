module App

open Fable.Core
open Feliz
open Elmish
open Elmish.HMR

// Elmish 4+ subscriptions: `subscribe model` lists what should be running, each with an id; Elmish starts and
// stops them as the list changes. A subscription returns an IDisposable that stops it.
[<Emit("setInterval($0, $1)")>]
let setInterval (callback: unit -> unit) (milliseconds: int) : int = jsNative

[<Emit("clearInterval($0)")>]
let clearInterval (id: int) : unit = jsNative

[<Emit("({ Dispose: $0 })")>]
let disposable (dispose: unit -> unit) : System.IDisposable = jsNative

[<Emit("document.title = $0")>]
let setTitle (title: string) : unit = jsNative

type Model = { Seconds: int; Running: bool }

type Msg =
    | Tick
    | Toggle
    | Reset

let init () : Model * Cmd<Msg> =
    { Seconds = 0; Running = true }, Cmd.ofEffect (fun _ -> setTitle "Stopwatch")

let update (msg: Msg) (model: Model) : Model * Cmd<Msg> =
    match msg with
    | Tick -> { model with Seconds = model.Seconds + 1 }, Cmd.none
    | Toggle -> { model with Running = not model.Running }, Cmd.none
    | Reset -> { model with Seconds = 0 }, Cmd.ofEffect (fun dispatch -> if not model.Running then dispatch Toggle)

let timer (dispatch: Msg -> unit) : System.IDisposable =
    let id = setInterval (fun () -> dispatch Tick) 1000
    disposable (fun () -> clearInterval id)

let subscribe (model: Model) : Sub<Msg> =
    Sub.batch [
        (if model.Running then [ [ "timer" ], timer ] else Sub.none)
        Sub.map "child" id Sub.none
    ]

let view (model: Model) (dispatch: Msg -> unit) : ReactElement =
    Html.div [
        Html.h1 (sprintf "%d s" model.Seconds)
        Html.button [ prop.text (if model.Running then "Stop" else "Start"); prop.onClick (fun _ -> dispatch Toggle) ]
        Html.button [ prop.text "Reset"; prop.onClick (fun _ -> dispatch Reset) ]
    ]

Program.mkProgram init update view
|> Program.withErrorHandler (fun (text, ex) -> printfn "%s: %s" text ex.Message)
|> Program.withSubscription subscribe
|> Program.withReactBatched "root"
|> Program.run
